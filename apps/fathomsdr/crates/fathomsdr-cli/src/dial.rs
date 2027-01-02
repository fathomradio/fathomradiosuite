//! The dial of the station's radio, for a capture that moves with it.
//!
//! This only listens. It asks the station for nothing and tunes nothing.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use fathom_ipc::{ConnectOptions, Session, StationLink, SuiteEvent, SuitePeer};

const ANSWER: Duration = Duration::from_secs(3);
const POLL: Duration = Duration::from_millis(100);
/// Try a station that closed again after this long.
const RETRY: Duration = Duration::from_secs(2);

/// Follows the dial until it is dropped.
pub struct Dial {
    hz: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

impl Dial {
    /// Follow the radio of the station at `addr`.
    pub fn follow(addr: SocketAddr) -> Result<Self, String> {
        let mut session = connect(addr)?;
        let until = Instant::now() + ANSWER;
        let first = loop {
            match session.recv_timeout(POLL).map_err(|e| e.to_string())? {
                Some(SuiteEvent::RigState { snapshot }) if snapshot.radio == "none" => {
                    return Err(format!("the station at {addr} has no radio open"));
                }
                Some(SuiteEvent::RigState { snapshot }) if snapshot.freq_hz > 0 => {
                    break snapshot.freq_hz;
                }
                _ if Instant::now() > until => {
                    return Err(format!("the station at {addr} does not tell its dial"));
                }
                _ => {}
            }
        };
        let dial = Self {
            hz: Arc::new(AtomicU64::new(first)),
            stop: Arc::default(),
        };
        let (hz, stop) = (Arc::clone(&dial.hz), Arc::clone(&dial.stop));
        thread::spawn(move || run(addr, session, &hz, &stop));
        Ok(dial)
    }

    /// Where the radio was last heard to be.
    pub fn hz(&self) -> f64 {
        self.hz.load(Ordering::Relaxed) as f64
    }
}

impl Drop for Dial {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn connect(addr: SocketAddr) -> Result<Session, String> {
    let link = fathom_ipc::open(&ConnectOptions {
        addr,
        peer: SuitePeer::FathomSdr,
        version: env!("CARGO_PKG_VERSION").into(),
        client: "fathomsdr-dial".into(),
        timeout: ANSWER,
    })
    .map_err(|e| e.to_string())?;
    match link {
        StationLink::Live(session) => Ok(session),
        StationLink::Standalone { reason } => Err(format!("there is no dial to follow: {reason}")),
    }
}

fn run(addr: SocketAddr, first: Session, hz: &AtomicU64, stop: &AtomicBool) {
    let mut session = Some(first);
    let mut stale = false;
    while !stop.load(Ordering::Relaxed) {
        let Some(live) = &mut session else {
            thread::sleep(RETRY);
            if let Ok(again) = connect(addr) {
                eprintln!("the station is back");
                session = Some(again);
            }
            continue;
        };
        match live.recv_timeout(POLL) {
            Ok(Some(SuiteEvent::RigState { snapshot }))
                if snapshot.radio != "none" && snapshot.freq_hz > 0 =>
            {
                hz.store(snapshot.freq_hz, Ordering::Relaxed);
            }
            Ok(Some(SuiteEvent::CatHealth { health })) => {
                if health.stale && !stale {
                    eprintln!("the radio does not answer, so frequencies count from its last dial");
                }
                stale = health.stale;
            }
            Ok(_) => {}
            Err(_) => {
                eprintln!("the station closed, so frequencies count from the last dial");
                session = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use fathom_ipc::{ApiVersion, RigSnapshot, Server};

    use super::*;

    fn rig(radio: &str, freq_hz: u64) -> SuiteEvent {
        let snapshot = RigSnapshot {
            radio: radio.into(),
            freq_hz,
            ..RigSnapshot::default()
        };
        SuiteEvent::RigState { snapshot }
    }

    /// A station that says what the test gives it, for each connection anew.
    fn station(first: SuiteEvent) -> (SocketAddr, std::sync::mpsc::Sender<SuiteEvent>) {
        let server = Server::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = server.local_addr().unwrap();
        let (say, said) = channel();
        thread::spawn(move || {
            let mut session = server.accept().unwrap();
            let hello = session.recv_timeout(ANSWER).unwrap();
            assert!(matches!(hello, Some(SuiteEvent::Hello { .. })), "{hello:?}");
            let version = "test".into();
            let api = Some(ApiVersion::CURRENT);
            session.send(&SuiteEvent::Welcome { version, api }).unwrap();
            session.send(&first).unwrap();
            while let Ok(event) = said.recv() {
                session.send(&event).unwrap();
            }
        });
        (addr, say)
    }

    #[test]
    fn the_dial_is_followed_and_kept_when_the_station_goes() {
        let (addr, say) = station(rig("test", 7_050_000));
        let dial = Dial::follow(addr).unwrap();
        assert_eq!(dial.hz(), 7_050_000.0);
        say.send(rig("test", 7_060_000)).unwrap();
        // A radio that is closed has no dial, and the last one stays.
        say.send(rig("none", 0)).unwrap();
        let end = Instant::now() + ANSWER;
        while dial.hz() != 7_060_000.0 {
            assert!(Instant::now() < end, "still at {}", dial.hz());
            thread::sleep(Duration::from_millis(5));
        }
        drop(say);
        thread::sleep(Duration::from_millis(300));
        assert_eq!(dial.hz(), 7_060_000.0);
    }

    #[test]
    fn no_radio_or_no_station_is_told() {
        let (addr, _say) = station(rig("none", 0));
        let why = Dial::follow(addr).err().unwrap();
        assert!(why.contains("no radio"), "{why}");
        let nobody = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .unwrap();
        assert!(Dial::follow(nobody).is_err());
    }
}
