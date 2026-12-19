//! Confirmed spots on the suite station bus.
//!
//! When `fathom-stationd` answers on loopback, each confirmed spot goes out
//! as a `Spot` event so the logger and the other suite apps can show it.
//! When nothing answers, spots are dropped and the listener carries on; the
//! station is tried again after [`RETRY`]. The bus is loopback only, so
//! nothing here leaves the computer.

use std::net::SocketAddr;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::thread;
use std::time::{Duration, Instant};

use fathom_client::{Identity, Session, StationLink, SuiteEvent, SuitePeer};
use fathom_core::{SkimQuality, Spot};
use fathom_ipc::{new_event_id, utc_now_ms, SpotNotice};

/// The station's default loopback address, `127.0.0.1:7311`.
#[must_use]
pub fn default_addr() -> SocketAddr {
    fathom_client::default_addr()
}

/// How long to wait before trying an absent station again.
pub const RETRY: Duration = Duration::from_secs(30);

/// Spots held while the station is slow. More are dropped.
const QUEUE: usize = 256;

/// How often the session is read so the station's events do not pile up.
const TICK: Duration = Duration::from_millis(500);

/// Who the listener is on the bus.
#[must_use]
pub fn identity() -> Identity {
    Identity::new(SuitePeer::FathomCw, "fathomcw", env!("CARGO_PKG_VERSION"))
}

/// The bus notice for one spot: confirmed, not busted, a plausible call,
/// and a frequency. The RF frequency is preferred to the dial.
#[must_use]
pub fn notice(spot: &Spot) -> Option<SpotNotice> {
    if !spot.confirmed || spot.quality == SkimQuality::Busted {
        return None;
    }
    let hz = if spot.rf_hz > 0.0 {
        spot.rf_hz
    } else {
        spot.frequency_khz * 1000.0
    };
    if !hz.is_finite() || hz <= 0.0 || !fathom_core::is_plausible_callsign(&spot.callsign) {
        return None;
    }
    let comment = if spot.wpm.is_finite() && spot.wpm > 0.0 {
        format!("{:.0} WPM", spot.wpm)
    } else {
        String::new()
    };
    Some(SpotNotice {
        call: spot.callsign.to_ascii_uppercase(),
        freq_hz: hz.round() as u64,
        mode: "CW".into(),
        snr: if spot.snr_db.is_finite() {
            spot.snr_db.round() as i32
        } else {
            0
        },
        grid: String::new(),
        comment,
        peer: SuitePeer::FathomCw,
        event_id: String::new(),
        utc_ms: None,
    })
}

/// Hands confirmed spots to a background thread that owns the station
/// session. [`StationSpots::offer`] never blocks the decoder.
#[derive(Clone)]
pub struct StationSpots {
    tx: SyncSender<SpotNotice>,
}

impl StationSpots {
    /// Start the publisher for the station at `addr`, which must be
    /// loopback. Nothing is opened until the first spot.
    #[must_use]
    pub fn start(addr: SocketAddr) -> Self {
        let (tx, rx) = mpsc::sync_channel(QUEUE);
        let _ = thread::Builder::new()
            .name("station-spots".into())
            .spawn(move || run(addr, &rx));
        Self { tx }
    }

    /// Queue the spots that may go on the bus. Spots are dropped when the
    /// queue is full. Each one is a new observation, so it gets a fresh event
    /// id and the time it was offered (station API 1.2); a logger that sees
    /// the same notice again after a reconnect stores it once.
    pub fn offer(&self, spots: &[Spot]) {
        for mut spot in spots.iter().filter_map(notice) {
            spot.event_id = new_event_id();
            spot.utc_ms = Some(utc_now_ms());
            if let Err(TrySendError::Disconnected(_)) = self.tx.try_send(spot) {
                return;
            }
        }
    }
}

fn run(addr: SocketAddr, rx: &Receiver<SpotNotice>) {
    let who = identity();
    let mut session: Option<Session> = None;
    let mut retry_at = Instant::now();
    loop {
        let spot = match rx.recv_timeout(TICK) {
            Ok(spot) => Some(spot),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if let Some(live) = session.as_mut() {
            if read_all(live).is_err() {
                session = None;
                retry_at = Instant::now() + RETRY;
            }
        }
        let Some(spot) = spot else { continue };
        if session.is_none() && Instant::now() >= retry_at {
            match fathom_client::connect(addr, &who) {
                Ok(StationLink::Live(live)) => {
                    log::info!("station bus: publishing spots to {addr}");
                    session = Some(live);
                }
                Ok(StationLink::Standalone { reason }) => {
                    log::debug!("station bus: {reason}");
                    retry_at = Instant::now() + RETRY;
                }
                Err(err) => {
                    log::warn!("station bus: {err}");
                    retry_at = Instant::now() + RETRY;
                }
            }
        }
        if let Some(live) = session.as_mut() {
            if live.send(&SuiteEvent::Spot { spot }).is_err() {
                session = None;
                retry_at = Instant::now() + RETRY;
            }
        }
    }
}

/// Read and discard what the station broadcast to us.
fn read_all(session: &mut Session) -> std::io::Result<()> {
    while session.recv_timeout(Duration::from_millis(1))?.is_some() {}
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathom_ipc::Server;

    fn spot(call: &str) -> Spot {
        Spot {
            callsign: call.into(),
            frequency_khz: 14025.0,
            rf_hz: 14_025_040.0,
            frequency_hz: 600.0,
            wpm: 22.4,
            snr_db: 18.4,
            time_utc: "1200".into(),
            text: format!("CQ {call}"),
            confirmed: true,
            copies: 2,
            copies_needed: 2,
            in_master: false,
            stale: false,
            quality: SkimQuality::default(),
        }
    }

    #[test]
    fn only_confirmed_good_spots_go_on_the_bus() {
        let good = notice(&spot("k1amxt")).expect("notice");
        assert_eq!(good.call, "K1AMXT");
        assert_eq!(good.freq_hz, 14_025_040);
        assert_eq!(good.mode, "CW");
        assert_eq!(good.snr, 18);
        assert_eq!(good.comment, "22 WPM");
        assert_eq!(good.peer, SuitePeer::FathomCw);
        let dial = notice(&Spot {
            rf_hz: 0.0,
            ..spot("K1AMXT")
        })
        .expect("dial");
        assert_eq!(dial.freq_hz, 14_025_000);
        assert!(notice(&Spot {
            confirmed: false,
            ..spot("K1AMXT")
        })
        .is_none());
        assert!(notice(&Spot {
            quality: SkimQuality::Busted,
            ..spot("K1AMXT")
        })
        .is_none());
        assert!(notice(&spot("TEST")).is_none());
    }

    #[test]
    fn spots_reach_a_running_station() {
        let server = Server::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = server.local_addr().unwrap();
        let spots = StationSpots::start(addr);
        spots.offer(&[
            Spot {
                confirmed: false,
                ..spot("W1AMXY")
            },
            spot("K1AMXT"),
        ]);
        let mut session = server.accept().unwrap();
        let hello = session.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(
            hello,
            Some(SuiteEvent::Hello {
                peer: SuitePeer::FathomCw,
                ..
            })
        ));
        session
            .send(&SuiteEvent::Welcome {
                version: fathom_ipc::VERSION.into(),
                api: Some(fathom_ipc::ApiVersion::CURRENT),
            })
            .unwrap();
        let event = session.recv_timeout(Duration::from_secs(5)).unwrap();
        let Some(SuiteEvent::Spot { spot }) = event else {
            panic!("expected a spot, got {event:?}");
        };
        assert_eq!(spot.call, "K1AMXT");
        assert_eq!(spot.event_id.len(), 32, "{spot:?}");
        assert!(spot.utc_ms.is_some_and(|ms| ms > 1_700_000_000_000));
    }

    #[test]
    fn no_station_drops_spots_quietly() {
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = free.local_addr().unwrap();
        drop(free);
        let spots = StationSpots::start(addr);
        for _ in 0..(QUEUE * 2) {
            spots.offer(&[spot("K1AMXT")]);
        }
    }
}
