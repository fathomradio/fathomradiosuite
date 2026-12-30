// SPDX-License-Identifier: GPL-2.0-or-later

//! The station's power amplifier, through an ampctld on this computer.
//!
//! It has its own thread, so a slow amplifier holds up neither the dial nor
//! an unkey. The amplifier is told where the radio is, and while it operates
//! on another band every key waits. It is put in the line only by the
//! operator. Nothing here transmits.

use std::io::{self, ErrorKind};
use std::net::SocketAddr;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathom_ipc::AmplifierReport;
use fathom_rig::ampctld::{Client, Status};

use crate::radios::band_named;

const POLL: Duration = Duration::from_secs(1);
/// What was read longer ago is not trusted.
const STALE_AFTER: Duration = Duration::from_secs(5);
/// A move of the dial that an amplifier with its own tuner wants to know.
const STEP_HZ: u64 = 5_000;
/// It is not told where the radio is any more after this many refusals.
const REFUSALS: u8 = 3;

enum Cmd {
    Operate(bool),
    Quit,
}

#[derive(Default)]
struct Seen {
    at: Option<(Instant, Status)>,
    power_w: Option<u32>,
    swr_hundredths: Option<u32>,
    fault: String,
    /// Why the last thing that the operator wanted was not done.
    problem: String,
    /// Where the radio is, and where the amplifier was told that it is.
    dial: u64,
    told: Option<u64>,
    refused: u8,
}

impl Seen {
    fn status(&self) -> Option<Status> {
        let (at, status) = self.at?;
        (at.elapsed() < STALE_AFTER).then_some(status)
    }
}

/// What the other threads see of it.
#[derive(Clone)]
pub(crate) struct Board {
    seen: Arc<Mutex<Seen>>,
    /// The station may transmit. Without that the amplifier has no work.
    armed: bool,
}

impl Board {
    fn lock(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The radio is here now.
    pub(crate) fn follow(&self, hz: u64) {
        self.lock().dial = hz;
    }

    /// Why a key would go into an amplifier that is on another band. One that
    /// does not follow, or does not answer, is the operator's to look after.
    pub(crate) fn behind(&self) -> Option<String> {
        let seen = self.lock();
        let amplifies = matches!(seen.status()?, Status::Operate | Status::On);
        let band = band_named(seen.dial);
        let there = seen.told.map(band_named) == Some(band);
        (self.armed && amplifies && seen.refused < REFUSALS && !there).then(|| {
            let band = band.unwrap_or("the radio's frequency");
            format!("the amplifier is not on {band} yet")
        })
    }

    pub(crate) fn report(&self) -> AmplifierReport {
        let seen = self.lock();
        let state = match seen.status() {
            None => "",
            Some(Status::Off) => "off",
            Some(Status::On) => "on",
            Some(Status::Standby) => "standby",
            Some(Status::Operate) => "operate",
            Some(Status::Unknown) => "unknown",
        };
        let problem = if state.is_empty() {
            "ampctld does not answer".to_string()
        } else if !seen.problem.is_empty() {
            seen.problem.clone()
        } else if self.armed && seen.refused >= REFUSALS {
            "it does not take the band from here".into()
        } else {
            String::new()
        };
        AmplifierReport {
            state: state.into(),
            power_w: seen.power_w.filter(|_| !state.is_empty()),
            swr_hundredths: seen.swr_hundredths.filter(|_| !state.is_empty()),
            fault: seen.fault.clone(),
            problem,
        }
    }
}

/// Handle to its thread. Dropping it leaves the amplifier as it is.
pub(crate) struct Amplifier {
    commands: Sender<Cmd>,
    board: Board,
    join: Option<JoinHandle<()>>,
}

impl Amplifier {
    pub(crate) fn start(addr: SocketAddr, armed: bool) -> io::Result<Self> {
        let client = Client::new(addr)?;
        let (commands, inbox) = mpsc::channel();
        let board = Board {
            seen: Arc::default(),
            armed,
        };
        let shared = board.clone();
        let join = thread::Builder::new()
            .name("station-amplifier".into())
            .spawn(move || run(client, &inbox, &shared))?;
        Ok(Self {
            commands,
            board,
            join: Some(join),
        })
    }

    pub(crate) fn board(&self) -> Board {
        self.board.clone()
    }

    pub(crate) fn operate(&self, on: bool) {
        self.board.lock().problem.clear();
        let _ = self.commands.send(Cmd::Operate(on));
    }
}

impl Drop for Amplifier {
    fn drop(&mut self) {
        let _ = self.commands.send(Cmd::Quit);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn run(mut client: Client, inbox: &Receiver<Cmd>, board: &Board) {
    let mut next_poll = Instant::now();
    let mut levels: Option<Vec<String>> = None;
    loop {
        // Short, because a key may wait for the band.
        match inbox.recv_timeout(Duration::from_millis(50)) {
            Ok(Cmd::Operate(on)) => {
                if let Err(err) = client.operate(on) {
                    let what = if on { "operate" } else { "standby" };
                    board.lock().problem = format!("it did not go to {what}: {err}");
                }
                next_poll = Instant::now();
            }
            Ok(Cmd::Quit) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        follow(&mut client, board);
        if Instant::now() < next_poll {
            continue;
        }
        next_poll = Instant::now() + POLL;
        match client.status() {
            Ok(status) => board.lock().at = Some((Instant::now(), status)),
            // It answers, but does not say what it does.
            Err(err) if err.kind() == ErrorKind::Other => {
                board.lock().at = Some((Instant::now(), Status::Unknown));
            }
            Err(_) => {
                let mut seen = board.lock();
                // Another one may come back, on another band.
                seen.told = None;
                seen.refused = 0;
                levels = None;
                continue;
            }
        }
        if levels.is_none() {
            levels = match client.levels() {
                Ok(list) => Some(list),
                Err(err) if err.kind() == ErrorKind::Other => Some(Vec::new()),
                Err(_) => None,
            };
        }
        let mut level = |name: &str| {
            let told = levels.as_ref().is_some_and(|l| l.iter().any(|x| x == name));
            told.then(|| client.level(name).ok()).flatten()
        };
        let number = |text: Option<String>, most: f64| {
            let value = text?.parse::<f64>().ok();
            value.filter(|v| (0.0..=most).contains(v))
        };
        let power = number(level("PWRFORWARD"), 100_000.0);
        let swr = number(level("SWR"), 999.0).filter(|v| *v >= 1.0);
        let fault = level("FAULT").unwrap_or_default();
        let mut seen = board.lock();
        seen.power_w = power.map(|v| v.round() as u32);
        seen.swr_hundredths = swr.map(|v| (v * 100.0).round() as u32);
        let plain = fault.chars().filter(|c| !c.is_control());
        seen.fault = plain.take(80).collect();
    }
}

/// Tell the amplifier where the radio is, when that is news.
fn follow(client: &mut Client, board: &Board) {
    let (dial, told) = {
        let seen = board.lock();
        if !board.armed || seen.dial == 0 || seen.refused >= REFUSALS || seen.status().is_none() {
            return;
        }
        (seen.dial, seen.told)
    };
    let near = |hz: u64| hz.abs_diff(dial) < STEP_HZ && band_named(hz) == band_named(dial);
    if told.is_some_and(near) {
        return;
    }
    let done = client.set_frequency(dial);
    let mut seen = board.lock();
    match done {
        Ok(()) => (seen.told, seen.refused) = (Some(dial), 0),
        Err(err) if err.kind() == ErrorKind::Other => seen.refused += 1,
        // The next status finds out.
        Err(_) => seen.at = None,
    }
}
