// SPDX-License-Identifier: GPL-2.0-or-later

//! The transmitter through `fathom-stationd`.
//!
//! When the station runs, it owns the radio's CAT and push-to-talk, and
//! FathomModem keys through its transmit lease. [`is_running`] tells the
//! command line which case it is in, so a modem does not open its own
//! rigctld push-to-talk while a station owns the radio.

use std::io;
use std::net::SocketAddr;
use std::time::Duration;

pub use fathom_client::{default_addr, LeasePtt, TxAudio};
use fathom_client::{Identity, StationLink, SuitePeer};

/// FathomModem's name on the station bus.
#[must_use]
pub fn identity() -> Identity {
    Identity::new(
        SuitePeer::FathomModem,
        "fathommodem",
        env!("CARGO_PKG_VERSION"),
    )
}

/// Whether a station answers at `addr`.
///
/// # Errors
///
/// `addr` is not loopback.
pub fn is_running(addr: SocketAddr) -> io::Result<bool> {
    Ok(matches!(
        fathom_client::connect(addr, &identity())?,
        StationLink::Live(_)
    ))
}

/// Take the station's transmit lease for keys of at most `max_key`.
///
/// # Errors
///
/// `addr` is not loopback, no station runs there, it is in passive
/// receive, or another app holds the lease.
pub fn lease(addr: SocketAddr, max_key: Duration) -> io::Result<LeasePtt> {
    LeasePtt::request(addr, &identity(), max_key)
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::Instant;

    use fathom_ipc::{Server, SuiteEvent};
    use fathom_rig::PttSwitch;

    use super::*;

    /// A station that answers hello and the lease messages. It keys nothing.
    struct TestStation {
        addr: SocketAddr,
        keyed: Arc<AtomicBool>,
    }

    impl TestStation {
        fn start(transmit: bool) -> Self {
            let server = Server::bind("127.0.0.1:0".parse().unwrap()).unwrap();
            let addr = server.local_addr().unwrap();
            let keyed = Arc::new(AtomicBool::new(false));
            let flag = Arc::clone(&keyed);
            thread::spawn(move || loop {
                let Ok(mut session) = server.accept() else {
                    return;
                };
                let flag = Arc::clone(&flag);
                thread::spawn(move || loop {
                    let event = match session.recv_timeout(Duration::from_millis(50)) {
                        Ok(Some(event)) => event,
                        Ok(None) => continue,
                        Err(_) => {
                            flag.store(false, Ordering::SeqCst);
                            return;
                        }
                    };
                    let reply = match event {
                        SuiteEvent::Hello { .. } => SuiteEvent::Welcome {
                            version: "test".into(),
                            api: None,
                        },
                        SuiteEvent::PttRequest { client, hold_ms } if transmit => {
                            SuiteEvent::PttGrant {
                                client,
                                lease: 1,
                                hold_ms,
                            }
                        }
                        SuiteEvent::PttRequest { client, .. } => SuiteEvent::PttDeny {
                            client,
                            holder: "passive receive".into(),
                        },
                        SuiteEvent::PttKey { client, lease } => {
                            flag.store(true, Ordering::SeqCst);
                            SuiteEvent::PttState {
                                client,
                                lease,
                                keyed: true,
                            }
                        }
                        SuiteEvent::PttUnkey { client, lease }
                        | SuiteEvent::PttRelease { client, lease } => {
                            flag.store(false, Ordering::SeqCst);
                            SuiteEvent::PttState {
                                client,
                                lease,
                                keyed: false,
                            }
                        }
                        _ => continue,
                    };
                    if session.send(&reply).is_err() {
                        return;
                    }
                });
            });
            Self { addr, keyed }
        }

        fn is_keyed(&self) -> bool {
            self.keyed.load(Ordering::SeqCst)
        }
    }

    fn wait_until(mut pred: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if pred() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("condition was not met");
    }

    #[test]
    fn no_station_is_not_running_and_grants_nothing() {
        let addr = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        assert!(!is_running(addr).unwrap());
        assert_eq!(
            lease(addr, Duration::from_secs(5)).unwrap_err().kind(),
            io::ErrorKind::NotConnected
        );
        assert!(is_running("192.0.2.1:7311".parse().unwrap()).is_err());
    }

    #[test]
    fn a_passive_station_runs_and_refuses_the_lease() {
        let station = TestStation::start(false);
        assert!(is_running(station.addr).unwrap());
        assert_eq!(
            lease(station.addr, Duration::from_secs(5))
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        );
        assert!(!station.is_keyed());
    }

    #[test]
    fn the_modem_keys_through_the_lease_with_its_watchdog() {
        let station = TestStation::start(true);
        let lease = lease(station.addr, Duration::from_secs(45)).unwrap();
        let switch = PttSwitch::new(Box::new(lease), Duration::from_millis(150)).unwrap();
        assert_eq!(switch.max_key(), Duration::from_millis(150));
        let guard = switch.key().unwrap();
        wait_until(|| station.is_keyed());
        wait_until(|| !station.is_keyed());
        assert!(!guard.holds());
        assert!(switch.watchdog_trips() >= 1);
        drop(guard);
        let again = switch.key().unwrap();
        wait_until(|| station.is_keyed());
        drop(again);
        wait_until(|| !station.is_keyed());
    }
}
