// SPDX-License-Identifier: GPL-2.0-or-later

//! The station's rotator, through a rotctld or PstRotator on this computer or
//! on a serial port of the station's own.
//!
//! It has its own thread, so a slow rotator holds up nothing else. It turns
//! only for the app that holds the tracking lease, and never past the limits
//! the operator gave.

use std::io;
use std::net::SocketAddr;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathom_ipc::{PointStep, RotatorLimits, RotatorState};
use fathom_rig::{pstrotator, rotator, rotctld};

use crate::tracking::Gate;

const POLL: Duration = Duration::from_secs(1);
/// A position older than this is not trusted.
const STALE_AFTER: Duration = Duration::from_secs(5);
/// Tries at a stop that the rotator does not take, one each second.
const STOP_TRIES: u32 = 10;

/// How the rotator is reached.
#[derive(Clone, Debug, PartialEq)]
pub enum RotatorLink {
    /// Loopback address of a rotctld.
    Rotctld(SocketAddr),
    /// Loopback address of PstRotator's UDP control.
    PstRotator(SocketAddr),
    /// A controller that the station speaks to itself.
    Port(rotator::Options),
}

/// One of the clients. All read, turn and stop.
enum Client {
    Rotctld(rotctld::Client),
    PstRotator(pstrotator::Client),
    Port(rotator::Client),
}

impl Client {
    fn new(link: &RotatorLink) -> io::Result<Self> {
        Ok(match link {
            RotatorLink::Rotctld(addr) => Self::Rotctld(rotctld::Client::new(*addr)?),
            RotatorLink::PstRotator(addr) => Self::PstRotator(pstrotator::Client::new(*addr)?),
            RotatorLink::Port(options) => Self::Port(rotator::Client::new(options.clone())?),
        })
    }

    fn position(&mut self) -> io::Result<(f64, f64)> {
        match self {
            Self::Rotctld(client) => client.position(),
            Self::PstRotator(client) => client.position(),
            Self::Port(client) => client.position(),
        }
    }

    fn point(&mut self, azimuth_deg: f64, elevation_deg: f64) -> io::Result<()> {
        match self {
            Self::Rotctld(client) => client.point(azimuth_deg, elevation_deg),
            Self::PstRotator(client) => client.point(azimuth_deg, elevation_deg),
            Self::Port(client) => client.point(azimuth_deg, elevation_deg),
        }
    }

    fn stop(&mut self) -> io::Result<()> {
        match self {
            Self::Rotctld(client) => client.stop(),
            Self::PstRotator(client) => client.stop(),
            Self::Port(client) => client.stop(),
        }
    }
}

/// Which rotator, and how far it may turn.
#[derive(Clone, Debug, PartialEq)]
pub struct RotatorConfig {
    pub link: RotatorLink,
    /// Where the antenna may point.
    pub limits: RotatorLimits,
}

enum Cmd {
    Point(u64, PointStep),
    Stop,
    Quit,
}

#[derive(Default)]
struct Seen {
    at: Option<(Instant, f64, f64)>,
    fault: Option<String>,
}

type Shared = Arc<Mutex<Seen>>;

fn lock(seen: &Shared) -> MutexGuard<'_, Seen> {
    seen.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Handle to the rotator thread. Dropping it stops the rotator if it was
/// turned.
pub(crate) struct Rotator {
    commands: Sender<Cmd>,
    seen: Shared,
    limits: RotatorLimits,
    join: Option<JoinHandle<()>>,
}

impl Rotator {
    pub(crate) fn start(config: &RotatorConfig, gate: Arc<Gate>) -> io::Result<Self> {
        let client = Client::new(&config.link)?;
        let (commands, inbox) = mpsc::channel();
        let seen = Shared::default();
        let shared = Arc::clone(&seen);
        let join = thread::Builder::new()
            .name("station-rotator".into())
            .spawn(move || run(client, &inbox, &shared, &gate))?;
        Ok(Self {
            commands,
            seen,
            limits: config.limits,
            join: Some(join),
        })
    }

    pub(crate) fn limits(&self) -> RotatorLimits {
        self.limits
    }

    /// `None` until it has answered once.
    pub(crate) fn state(&self, now: Instant) -> Option<RotatorState> {
        let (at, azimuth_deg, elevation_deg) = lock(&self.seen).at?;
        Some(RotatorState {
            azimuth_deg,
            elevation_deg,
            stale: now.saturating_duration_since(at) > STALE_AFTER,
        })
    }

    /// What went wrong since the last call.
    pub(crate) fn take_fault(&self) -> Option<String> {
        lock(&self.seen).fault.take()
    }

    pub(crate) fn point(&self, lease: u64, to: PointStep) {
        let _ = self.commands.send(Cmd::Point(lease, to));
    }

    pub(crate) fn stop(&self) {
        let _ = self.commands.send(Cmd::Stop);
    }
}

impl Drop for Rotator {
    fn drop(&mut self) {
        let _ = self.commands.send(Cmd::Quit);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn run(mut client: Client, inbox: &Receiver<Cmd>, seen: &Shared, gate: &Gate) {
    let mut next_poll = Instant::now();
    // Turned by us and not stopped yet.
    let mut turned = false;
    let mut stopping = 0;
    loop {
        let wait = next_poll.saturating_duration_since(Instant::now());
        let first = match inbox.recv_timeout(wait) {
            Ok(cmd) => Some(cmd),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => Some(Cmd::Quit),
        };
        // Behind a slow rotator only the newest position counts, and a stop
        // counts more than any position before it.
        let mut to = None;
        let mut quit = false;
        for cmd in first.into_iter().chain(inbox.try_iter()) {
            match cmd {
                Cmd::Point(lease, step) => to = Some((lease, step)),
                Cmd::Stop => {
                    to = None;
                    stopping = STOP_TRIES;
                }
                Cmd::Quit => {
                    to = None;
                    stopping = STOP_TRIES;
                    quit = true;
                }
            }
        }
        if stopping > 0 && turned {
            match client.stop() {
                Ok(()) => (turned, stopping) = (false, 0),
                Err(err) => {
                    if stopping == STOP_TRIES {
                        lock(seen).fault = Some(format!(
                            "The rotator did not take the stop. Check it by hand. {err}"
                        ));
                    }
                    stopping -= 1;
                }
            }
        } else {
            stopping = 0;
        }
        if quit {
            return;
        }
        if let Some((lease, step)) = to.filter(|(lease, _)| gate.lent_to(*lease)) {
            stopping = 0;
            turned = true;
            if let Err(err) = client.point(step.azimuth_deg, step.elevation_deg) {
                // The lease may have ended while the rotator was thinking.
                if gate.lent_to(lease) {
                    lock(seen).fault = Some(format!("The rotator did not turn: {err}"));
                }
            }
        }
        if Instant::now() >= next_poll {
            if let Ok((azimuth, elevation)) = client.position() {
                lock(seen).at = Some((Instant::now(), azimuth, elevation));
            }
            next_poll = Instant::now() + POLL;
        }
    }
}
