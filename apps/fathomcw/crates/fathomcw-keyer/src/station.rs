//! The station owner: its transmit lease, and the messages other apps ask for.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathom_client::{Identity, LeasePtt, Session, StationAt, StationLink, SuiteEvent};
use fathom_ipc::{ApiVersion, MessageKind};
use fathom_rig::PttSwitch;

use crate::keyer::{Keyer, Message, Source, Taken};

/// Time between attempts to reach a station that is not running.
const RETRY: Duration = Duration::from_secs(5);
/// How often the listening thread looks up from the session.
const TICK: Duration = Duration::from_millis(20);

/// Takes the transmit lease from the station `at` an address or of the chosen
/// radio. Each time the station is asked whose it is.
pub struct StationSource {
    pub at: StationAt,
    pub who: Identity,
}

impl Source for StationSource {
    fn take(&mut self, max_key: Duration) -> io::Result<Taken> {
        let lease = LeasePtt::request(self.at.clone(), &self.who, max_key)?;
        let (number, hold) = (lease.lease(), lease.hold());
        Ok(Taken {
            switch: PttSwitch::new(Box::new(lease), max_key)?,
            hold,
            lease: Some(number),
        })
    }
}

/// Listens to the station: hands on CW message requests and stops when
/// asked to, and ends sending when the lease or the station goes away.
pub struct Requests {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Requests {
    /// Start listening. `said` hears when the station comes and goes. With
    /// `take` false, messages that other apps ask for are left alone.
    ///
    /// # Errors
    ///
    /// `at` is not loopback, or the thread could not start.
    pub fn start(
        at: StationAt,
        who: Identity,
        keyer: &Keyer,
        take: bool,
        said: impl Fn(&str) + Send + 'static,
    ) -> io::Result<Self> {
        if matches!(at, StationAt::Fixed(addr) if !addr.ip().is_loopback()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the station must be on this computer",
            ));
        }
        let stop = Arc::new(AtomicBool::new(false));
        let ended = Arc::clone(&stop);
        let keyer = keyer.link();
        let thread = thread::Builder::new()
            .name("keyer-requests".into())
            .spawn(move || {
                let lease_client = format!("{}-tx", who.client);
                let mut told = false;
                while !ended.load(Ordering::Relaxed) {
                    let radio = at.name();
                    match fathom_client::connect(at.clone(), &who) {
                        Ok(StationLink::Live(mut session)) => {
                            said("connected to the station");
                            told = false;
                            // Nobody waits for what an earlier link was told.
                            keyer.news();
                            while !ended.load(Ordering::Relaxed) {
                                if at.name() != radio {
                                    keyer.radio_changed();
                                    said("another radio was chosen");
                                    break;
                                }
                                if hear(&mut session, &lease_client, &keyer, take).is_err() {
                                    keyer.station_lost();
                                    said("the station went away");
                                    break;
                                }
                            }
                        }
                        Ok(StationLink::Standalone { reason }) => {
                            if !told {
                                said(&reason);
                                told = true;
                            }
                        }
                        Err(err) => {
                            if !told {
                                said(&err.to_string());
                                told = true;
                            }
                        }
                    }
                    let again = Instant::now() + RETRY;
                    while Instant::now() < again
                        && !ended.load(Ordering::Relaxed)
                        && at.name() == radio
                    {
                        thread::sleep(TICK);
                    }
                }
            })?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Requests {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn hear(
    session: &mut Session,
    lease_client: &str,
    keyer: &crate::keyer::Link,
    take: bool,
) -> io::Result<()> {
    match session.recv_timeout(TICK)? {
        Some(SuiteEvent::MessageRequest { request }) if take && request.kind == MessageKind::Cw => {
            keyer.send(Message {
                client: request.client,
                id: request.request_id,
                label: request.label,
                text: request.text,
                wpm: request.wpm,
            });
        }
        Some(SuiteEvent::MessageChange { change }) if take => {
            keyer.change(change.client, change.request_id, change.text);
        }
        Some(SuiteEvent::MessageStop { stop }) => keyer.stop(&stop.client, &stop.request_id),
        Some(SuiteEvent::PttReleased { client, lease, .. }) if client == lease_client => {
            keyer.lease_ended(lease);
        }
        _ => {}
    }
    for state in keyer.news() {
        if session.peer_api().supports(ApiVersion::MESSAGE_STATE) {
            session.send(&SuiteEvent::MessageState { state })?;
        }
    }
    Ok(())
}
