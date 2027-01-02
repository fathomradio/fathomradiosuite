// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! The application side of `fathom-stationd`.
//!
//! [`connect`] opens a session to the station on loopback. When nothing
//! answers it returns [`StationLink::Standalone`], and the application
//! keeps receiving with its own radio path.
//!
//! [`LeasePtt`] is a [`Ptt`] that keys through the station's transmit
//! lease. It holds its own session, so a lease is never shared with the
//! session that carries rig state. Wrap it in a
//! [`PttSwitch`](fathom_rig::PttSwitch) so the application's own watchdog,
//! release on drop, and [`release_all`](fathom_rig::release_all) still
//! apply on top of the station's watchdog. Dropping a [`LeasePtt`] gives
//! the lease back, and the station unkeys when the session closes.
//!
//! Every session announces [`ApiVersion::CURRENT`]. A station with another
//! major version is [`StationLink::Standalone`], with a reason that names
//! both versions. [`Session::peer_api`] is the station's version, and
//! [`Session::report`] asks a 1.1 station for its [`StationReport`].
//!
//! A station that runs in passive receive denies every lease, so
//! [`LeasePtt::request`] fails there and nothing is keyed. Each key renews
//! the lease, so a long-running app that keys now and then keeps working
//! after a hold has run out, as long as no other app took the lease.

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

pub use fathom_ipc::{
    identity_of, ApiVersion, CatHealth, ChosenRadio, ClientReport, DecodeNotice, DecoderState,
    LeaseReport, RadioChoices, Session, StationAt, StationIdentity, StationLink, StationReport,
    SuiteEvent, SuitePeer, TxAudio,
};
use fathom_rig::Ptt;

/// How long to wait for the station to answer one lease message.
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(2);

/// Events read each time a keyed lease is checked.
const MAX_EVENTS_PER_CHECK: usize = 64;

/// The station's default loopback address, `127.0.0.1:7311`.
#[must_use]
pub fn default_addr() -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, fathom_ipc::DEFAULT_PORT))
}

/// Who is connecting to the station.
#[derive(Clone, Debug)]
pub struct Identity {
    /// Which application.
    pub peer: SuitePeer,
    /// Client id. A transmit lease uses `"{client}-tx"`.
    pub client: String,
    /// Application version, sent in hello.
    pub version: String,
}

impl Identity {
    /// `peer` with `client` as its id and `version` in hello.
    #[must_use]
    pub fn new(peer: SuitePeer, client: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            peer,
            client: client.into(),
            version: version.into(),
        }
    }

    fn options(&self, addr: SocketAddr, client: String) -> fathom_ipc::ConnectOptions {
        fathom_ipc::ConnectOptions {
            addr,
            peer: self.peer,
            version: self.version.clone(),
            client,
            ..fathom_ipc::ConnectOptions::default()
        }
    }
}

/// Open a session to the station at `addr`, which is an address or the radio
/// that the operator chose ([`StationAt`]).
///
/// # Errors
///
/// `addr` is not loopback. A station that is not running, or is not the one
/// of the chosen radio, is
/// [`StationLink::Standalone`], not an error.
pub fn connect(addr: impl Into<StationAt>, who: &Identity) -> io::Result<StationLink> {
    match addr.into().now() {
        Ok(addr) => fathom_ipc::open(&who.options(addr, who.client.clone())),
        Err(reason) => Ok(StationLink::Standalone { reason }),
    }
}

/// A transmit lease held from the station.
#[derive(Debug)]
pub struct LeasePtt {
    session: Session,
    client: String,
    lease: u64,
    requested: Duration,
    hold: Duration,
    audio: TxAudio,
}

impl LeasePtt {
    /// Ask the station at `addr` for the transmit lease, for at most `hold`.
    ///
    /// # Errors
    ///
    /// `addr` is not loopback, the station is not running, it is in
    /// passive receive, another client holds the lease, or it did not answer.
    /// A station of another radio than the chosen one is never asked.
    pub fn request(at: impl Into<StationAt>, who: &Identity, hold: Duration) -> io::Result<Self> {
        let client = format!("{}-tx", who.client);
        let not = |reason| io::Error::new(io::ErrorKind::NotConnected, reason);
        let at = at.into();
        let addr = at.now().map_err(not)?;
        let mut session = match fathom_ipc::open(&who.options(addr, client.clone()))? {
            StationLink::Live(session) => session,
            StationLink::Standalone { reason } => return Err(not(reason)),
        };
        // Asked on the connection that keys: another station may have come to
        // this address in between.
        if at.name().is_some() {
            let report = session.report(ANSWER_TIMEOUT)?;
            if let Some(problem) = at.problem(&report) {
                return Err(not(problem));
            }
        }
        let (lease, granted) = grant(&mut session, &client, hold)?;
        Ok(Self {
            session,
            client,
            lease,
            requested: hold,
            hold: granted,
            audio: TxAudio::Usual,
        })
    }

    /// Take the audio of each transmission from `audio`. A station older than
    /// API 1.49 keys as usual.
    #[must_use]
    pub fn with_audio(mut self, audio: TxAudio) -> Self {
        self.audio = audio;
        self
    }

    /// Lease number from the grant.
    #[must_use]
    pub fn lease(&self) -> u64 {
        self.lease
    }

    /// Hold the station granted, after its cap.
    #[must_use]
    pub fn hold(&self) -> Duration {
        self.hold
    }

    /// Client id the lease is held under.
    #[must_use]
    pub fn client(&self) -> &str {
        &self.client
    }
}

impl Ptt for LeasePtt {
    /// Keying renews the lease first, so a lease held longer than its hold
    /// between transmissions still keys. Renewal fails while another client
    /// holds the lease.
    fn set(&mut self, on: bool) -> io::Result<()> {
        if on {
            let (lease, hold) = grant(&mut self.session, &self.client, self.requested)?;
            self.lease = lease;
            self.hold = hold;
        }
        let client = self.client.clone();
        let lease = self.lease;
        // With every key: a renewed lease can be a new one.
        if on
            && self.audio != TxAudio::Usual
            && self.session.peer_api().supports(ApiVersion::TUNING)
        {
            self.session.send(&SuiteEvent::PttAudio {
                client: client.clone(),
                lease,
                audio: self.audio,
            })?;
        }
        let request = if on {
            SuiteEvent::PttKey {
                client: client.clone(),
                lease,
            }
        } else {
            SuiteEvent::PttUnkey {
                client: client.clone(),
                lease,
            }
        };
        self.session.send(&request)?;
        wait(&mut self.session, |event| match event {
            SuiteEvent::PttState {
                client: who,
                lease: id,
                keyed,
            } if *who == client && *id == lease && *keyed == on => Some(Ok(())),
            // A lease that already ended has unkeyed the transmitter.
            SuiteEvent::PttReleased {
                client: who,
                lease: id,
                ..
            } if *who == client && *id == lease => {
                if on {
                    Some(Err(io::Error::other("the transmit lease has ended")))
                } else {
                    Some(Ok(()))
                }
            }
            // A refused unkey means this lease no longer keys anything.
            SuiteEvent::PttDeny {
                client: who,
                holder,
            } if *who == client => {
                if on {
                    Some(Err(denied(holder)))
                } else {
                    Some(Ok(()))
                }
            }
            SuiteEvent::Fault { text } => Some(Err(io::Error::other(text.clone()))),
            _ => None,
        })?
    }

    fn describe(&self) -> String {
        format!("station lease {} for {}", self.lease, self.client)
    }

    /// False once the station has unkeyed or ended this lease, or is gone.
    fn still_keyed(&mut self) -> bool {
        // Bounded, so a busy bus cannot hold up an unkey.
        for _ in 0..MAX_EVENTS_PER_CHECK {
            match self.session.recv_timeout(Duration::from_millis(1)) {
                Ok(None) => return true,
                Ok(Some(
                    SuiteEvent::PttReleased { client, lease, .. }
                    | SuiteEvent::PttState {
                        client,
                        lease,
                        keyed: false,
                    },
                )) if client == self.client && lease == self.lease => return false,
                Ok(Some(_)) => {}
                Err(_) => return false,
            }
        }
        true
    }
}

impl Drop for LeasePtt {
    fn drop(&mut self) {
        let _ = self.session.send(&SuiteEvent::PttRelease {
            client: self.client.clone(),
            lease: self.lease,
        });
    }
}

/// Request or renew the lease for `client`. Returns the lease number and
/// the granted hold.
fn grant(session: &mut Session, client: &str, hold: Duration) -> io::Result<(u64, Duration)> {
    let hold_ms = u64::try_from(hold.as_millis()).unwrap_or(u64::MAX).max(1);
    session.send(&SuiteEvent::PttRequest {
        client: client.to_string(),
        hold_ms,
    })?;
    wait(session, |event| match event {
        SuiteEvent::PttGrant {
            client: who,
            lease,
            hold_ms,
        } if who == client => Some(Ok((*lease, Duration::from_millis(*hold_ms)))),
        SuiteEvent::PttDeny {
            client: who,
            holder,
        } if who == client => Some(Err(denied(holder))),
        SuiteEvent::Fault { text } => Some(Err(io::Error::other(text.clone()))),
        _ => None,
    })?
}

fn denied(holder: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("the station did not grant transmit: {holder}"),
    )
}

fn wait<T>(
    session: &mut Session,
    mut answer: impl FnMut(&SuiteEvent) -> Option<T>,
) -> io::Result<T> {
    let deadline = Instant::now() + ANSWER_TIMEOUT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the station did not answer",
            ));
        }
        if let Some(event) = session.recv_timeout(left.min(Duration::from_millis(100)))? {
            if let Some(found) = answer(&event) {
                return Ok(found);
            }
        }
    }
}
