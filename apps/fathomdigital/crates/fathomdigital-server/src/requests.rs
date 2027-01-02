//! Texts that another app of this computer's station asks for, such as the
//! page of a paired device.
//!
//! They are taken only while the operator turned that on in the window. It is
//! never kept, and it ends when the station goes away, is stopped, or another
//! radio is chosen. A text is sent once, in the mode and place of the window,
//! by the same sender as the Send button. Nothing waits in a queue.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender as Tell};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use fathom_client::{Identity, Session, StationAt, StationLink, SuiteEvent, SuitePeer};
use fathom_ipc::{ApiVersion, MessageKind, MessagePhase, MessageRequest, MessageState};
use serde::Deserialize;

use crate::compose::{Ending, Order, Sending};

const TICK: Duration = Duration::from_millis(20);
const WAITS: &str = "It waits for its period";

/// How a text would be sent now, or why it cannot be.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ready {
    /// The order, whose text is not used.
    As(Box<Order>),
    Not(String),
}

/// Hears how a text goes.
pub type Hear = Box<dyn FnMut(&Sending) + Send>;

/// The sender of the app.
pub trait Mouth: Send + 'static {
    /// Send this once.
    ///
    /// # Errors
    ///
    /// It cannot start now.
    fn send(&mut self, order: Order, hear: Hear) -> Result<(), String>;
    /// End what goes out now.
    fn stop(&mut self);
}

/// Takes texts until it is dropped. That also stops the one that goes out.
pub struct Requests {
    ready: Arc<Mutex<Ready>>,
    ended: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Requests {
    /// Take texts from the station. `over` hears why it ended by itself.
    ///
    /// # Errors
    ///
    /// The station does not run, or is older than API 1.39.
    pub fn start(
        at: impl Into<StationAt>,
        ready: Ready,
        mut mouth: impl Mouth,
        over: impl FnOnce(&str) + Send + 'static,
    ) -> Result<Self, String> {
        let at = at.into();
        let radio = at.name();
        let who = Identity::new(
            SuitePeer::FathomDigital,
            fathomdigital_core::instance().title("fathomdigital-requests"),
            env!("CARGO_PKG_VERSION"),
        );
        let mut session = match fathom_client::connect(at.clone(), &who) {
            Ok(StationLink::Live(session)) => session,
            Ok(StationLink::Standalone { reason }) => return Err(reason),
            Err(why) => return Err(why.to_string()),
        };
        if !session.peer_api().supports(ApiVersion::DIGITAL_MESSAGES) {
            return Err("the station is too old for this, it needs API 1.39".into());
        }
        let ready = Arc::new(Mutex::new(ready));
        let ended = Arc::new(AtomicBool::new(false));
        let (now, stop) = (Arc::clone(&ready), Arc::clone(&ended));
        let thread = thread::spawn(move || {
            let mut open: Option<Open> = None;
            let why = loop {
                if stop.load(Ordering::Relaxed) {
                    break None;
                }
                if at.name() != radio {
                    break Some("Another radio was chosen");
                }
                match hear(&mut session, &now, &mut mouth, &mut open) {
                    Ok(false) => {}
                    Ok(true) => break Some("The station was stopped"),
                    Err(_) => break Some("The station went away"),
                }
            };
            if let Some(open) = open {
                mouth.stop();
                let _ = session.send(&open.state(MessagePhase::Stopped, ""));
            }
            if let Some(why) = why {
                over(why);
            }
        });
        Ok(Self {
            ready,
            ended,
            thread: Some(thread),
        })
    }

    /// The mode, the place or the sound output changed.
    pub fn set(&self, ready: Ready) {
        *self.ready.lock().unwrap_or_else(PoisonError::into_inner) = ready;
    }

    /// It ended by itself.
    #[must_use]
    pub fn is_over(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for Requests {
    fn drop(&mut self) {
        self.ended.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The text that is being sent for another app.
struct Open {
    client: String,
    id: String,
    news: Receiver<Sending>,
}

impl Open {
    fn state(&self, phase: MessagePhase, note: &str) -> SuiteEvent {
        state(&self.id, phase, note)
    }
}

fn state(id: &str, phase: MessagePhase, note: &str) -> SuiteEvent {
    SuiteEvent::MessageState {
        state: MessageState {
            request_id: id.into(),
            phase,
            note: note.chars().filter(|c| !c.is_control()).take(200).collect(),
            text: String::new(),
            client: String::new(),
        },
    }
}

/// One look at the station and at the text on its way. True when the station
/// was stopped.
fn hear(
    session: &mut Session,
    ready: &Mutex<Ready>,
    mouth: &mut impl Mouth,
    open: &mut Option<Open>,
) -> std::io::Result<bool> {
    match session.recv_timeout(TICK)? {
        Some(SuiteEvent::MessageRequest { request }) if request.kind == MessageKind::Digital => {
            let id = request.request_id.clone();
            if open.is_some() {
                let busy = state(&id, MessagePhase::Refused, "a message is being sent");
                session.send(&busy)?;
            } else {
                let ready = ready.lock().unwrap_or_else(PoisonError::into_inner).clone();
                match take(request, ready, mouth) {
                    Ok(taken) => *open = Some(taken),
                    Err(why) => session.send(&state(&id, MessagePhase::Refused, &why))?,
                }
            }
        }
        Some(SuiteEvent::MessageStop { stop }) => {
            let own = |o: &Open| {
                o.client == stop.client && (stop.request_id.is_empty() || o.id == stop.request_id)
            };
            // Its end is told when the radio is unkeyed.
            if open.as_ref().is_some_and(own) {
                mouth.stop();
            }
        }
        Some(SuiteEvent::StationStop { .. }) => return Ok(true),
        _ => {}
    }
    while let Some(news) = open.as_ref().and_then(|o| o.news.try_recv().ok()) {
        let (phase, note, over) = match news {
            Sending::Waiting { .. } => (MessagePhase::Sending, WAITS.to_string(), false),
            Sending::Started { .. } => (MessagePhase::Sending, String::new(), false),
            Sending::Ended {
                outcome,
                why,
                keyed,
            } => {
                let (phase, note) = match outcome {
                    Ending::Sent => (MessagePhase::Sent, ""),
                    Ending::Stopped => (MessagePhase::Stopped, ""),
                    Ending::Watchdog => (MessagePhase::Stopped, "The watchdog ended it"),
                    Ending::Station => (MessagePhase::Stopped, "The station ended it"),
                    Ending::Failed if keyed => (MessagePhase::Stopped, ""),
                    Ending::Failed => (MessagePhase::Refused, ""),
                };
                (phase, why.unwrap_or_else(|| note.into()), true)
            }
        };
        if let Some(now) = &*open {
            session.send(&now.state(phase, &note))?;
        }
        if over {
            *open = None;
        }
    }
    Ok(false)
}

/// Why a text for the mode with ADIF's name `asked` cannot go out in `mode`.
fn wrong_mode(asked: &str, mode: &str) -> Option<String> {
    let asked = asked.trim().to_uppercase();
    // `OLIVIA` is any Olivia and ADIF cuts some names, but `PSK31` is not `PSK63`.
    let here = mode.split('-').next().unwrap_or(mode).to_uppercase();
    let same = if asked.ends_with(|c: char| c.is_ascii_digit()) {
        here == asked
    } else {
        here.starts_with(&asked)
    };
    (!asked.is_empty() && !same)
        .then(|| format!("FathomDigital is set to {here}, and this text is for {asked}"))
}

fn take(request: MessageRequest, ready: Ready, mouth: &mut impl Mouth) -> Result<Open, String> {
    let mut order = match ready {
        Ready::As(order) => *order,
        Ready::Not(why) => return Err(why),
    };
    if let Some(why) = wrong_mode(&request.mode, &order.mode) {
        return Err(why);
    }
    order.text = request.text;
    order.own_line = true;
    order.picture = None;
    order.parcel = None;
    // Nobody but the operator here opens the microphone.
    order.microphone = None;
    // Without the station there is nobody who could stop it.
    order.rigctld = None;
    let (tell, news): (Tell<Sending>, _) = channel();
    mouth.send(
        order,
        Box::new(move |now| {
            let _ = tell.send(now.clone());
        }),
    )?;
    Ok(Open {
        client: request.client,
        id: request.request_id,
        news,
    })
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use fathom_ipc::MessageStop;
    use fathom_stationd::{Config, Running};

    use super::*;

    #[test]
    fn a_text_goes_out_only_in_the_mode_it_is_for() {
        for (asked, mode) in [
            ("", "psk31"),
            ("RTTY", "rtty-45"),
            ("rtty", "rtty-75"),
            ("PSK31", "psk31"),
            ("PSK", "psk63"),
            ("OLIVIA", "olivia-8-250"),
            ("CONTESTI", "contestia-4-250"),
            ("MT63", "mt63-500-short"),
            ("MFSK16", "mfsk16"),
            ("DOMINO", "dominoex-11"),
        ] {
            assert_eq!(wrong_mode(asked, mode), None, "{asked} in {mode}");
        }
        for (asked, mode) in [
            ("RTTY", "psk31"),
            ("PSK31", "psk63"),
            ("PSK31", "qpsk31"),
            ("RTTY", "ft8"),
            ("MFSK16", "mfsk8"),
        ] {
            assert!(wrong_mode(asked, mode).is_some(), "{asked} in {mode}");
        }
    }

    const WAIT: Duration = Duration::from_secs(5);

    /// What was sent, who hears about it, and how often it was stopped.
    type Told = (Vec<Order>, Option<Hear>, u32);

    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<Told>>);

    impl Mouth for Fake {
        fn send(&mut self, order: Order, hear: Hear) -> Result<(), String> {
            let mut fake = self.0.lock().unwrap();
            fake.0.push(order);
            fake.1 = Some(hear);
            Ok(())
        }
        fn stop(&mut self) {
            self.0.lock().unwrap().2 += 1;
            self.tell(&ended(Ending::Stopped));
        }
    }

    impl Fake {
        fn tell(&self, news: &Sending) {
            (self.0.lock().unwrap().1.as_mut().unwrap())(news);
        }
        fn texts(&self) -> Vec<String> {
            let fake = self.0.lock().unwrap();
            fake.0.iter().map(|o| o.text.clone()).collect()
        }
        fn stops(&self) -> u32 {
            self.0.lock().unwrap().2
        }
    }

    fn ended(outcome: Ending) -> Sending {
        Sending::Ended {
            outcome,
            why: None,
            keyed: true,
        }
    }

    fn started() -> Sending {
        Sending::Started {
            text: String::new(),
            seconds: 1.0,
            through: String::new(),
        }
    }

    fn ready() -> Ready {
        Ready::As(
            serde_json::from_str(
                r#"{"text":"old","mode":"psk31","center_hz":1000,"output":{"kind":"none"},
                    "rigctld":null,"max_tx_s":60}"#,
            )
            .unwrap(),
        )
    }

    fn station() -> Running {
        fathom_stationd::start(Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            ..Config::default()
        })
        .unwrap()
    }

    fn app(station: &Running, name: &str) -> Session {
        let who = Identity::new(SuitePeer::FathomLogger, name, "0");
        match fathom_client::connect(station.addr(), &who).unwrap() {
            StationLink::Live(session) => session,
            StationLink::Standalone { reason } => panic!("{reason}"),
        }
    }

    fn ask(app: &mut Session, id: &str, kind: MessageKind) {
        let request = MessageRequest {
            request_id: id.into(),
            kind,
            text: "test N0CALL".into(),
            ..MessageRequest::default()
        };
        app.send(&SuiteEvent::MessageRequest { request }).unwrap();
    }

    fn answer(app: &mut Session) -> (String, MessagePhase, String) {
        let end = Instant::now() + WAIT;
        while Instant::now() < end {
            if let Some(SuiteEvent::MessageState { state }) = app.recv_timeout(TICK).unwrap() {
                return (state.request_id, state.phase, state.note);
            }
        }
        panic!("no answer");
    }

    fn until(what: impl Fn() -> bool) {
        let end = Instant::now() + WAIT;
        while !what() {
            assert!(Instant::now() < end);
            thread::sleep(TICK);
        }
    }

    #[test]
    fn a_text_is_sent_once_and_its_way_is_told() {
        let station = station();
        let mouth = Fake::default();
        let requests = Requests::start(station.addr(), ready(), mouth.clone(), |why| {
            panic!("{why}")
        })
        .unwrap();
        let mut app = app(&station, "asks");
        ask(&mut app, "morse", MessageKind::Cw);
        ask(&mut app, "a", MessageKind::Digital);
        until(|| mouth.texts() == ["test N0CALL"]);
        ask(&mut app, "b", MessageKind::Digital);
        let (id, phase, _) = answer(&mut app);
        assert_eq!((id.as_str(), phase), ("b", MessagePhase::Refused));
        mouth.tell(&Sending::Waiting {
            text: String::new(),
            starts_ms: 0,
        });
        assert_eq!(answer(&mut app).2, WAITS);
        mouth.tell(&started());
        assert_eq!(answer(&mut app).1, MessagePhase::Sending);
        mouth.tell(&ended(Ending::Sent));
        assert_eq!(answer(&mut app).1, MessagePhase::Sent);

        requests.set(Ready::Not("Pages are only received".into()));
        ask(&mut app, "c", MessageKind::Digital);
        let (_, phase, note) = answer(&mut app);
        assert_eq!(phase, MessagePhase::Refused);
        assert_eq!(note, "Pages are only received");
        assert_eq!((mouth.texts().len(), mouth.stops()), (1, 0));
    }

    #[test]
    fn only_who_asked_can_stop_it_and_turning_off_stops_it_too() {
        let station = station();
        let mouth = Fake::default();
        let requests = Requests::start(station.addr(), ready(), mouth.clone(), |_| {}).unwrap();
        let (mut mine, mut other) = (app(&station, "mine"), app(&station, "other"));
        ask(&mut mine, "a", MessageKind::Digital);
        until(|| mouth.texts().len() == 1);
        let stop = || SuiteEvent::MessageStop {
            stop: MessageStop {
                request_id: "a".into(),
                client: String::new(),
            },
        };
        other.send(&stop()).unwrap();
        thread::sleep(Duration::from_millis(300));
        assert_eq!(mouth.stops(), 0);
        mine.send(&stop()).unwrap();
        assert_eq!(answer(&mut mine).1, MessagePhase::Stopped);
        assert_eq!(mouth.stops(), 1);

        ask(&mut mine, "b", MessageKind::Digital);
        until(|| mouth.texts().len() == 2);
        drop(requests);
        assert_eq!(mouth.stops(), 2);
    }

    #[test]
    fn it_ends_with_the_station_and_does_not_come_back() {
        let running = station();
        let mouth = Fake::default();
        let (tell, over) = channel();
        let requests = Requests::start(running.addr(), ready(), mouth.clone(), move |why| {
            tell.send(why.to_string()).unwrap();
        })
        .unwrap();
        let mut asks = app(&running, "asks");
        ask(&mut asks, "a", MessageKind::Digital);
        until(|| mouth.texts().len() == 1);
        drop(running);
        assert_eq!(over.recv_timeout(WAIT).unwrap(), "The station went away");
        assert_eq!(mouth.stops(), 1);
        until(|| requests.is_over());

        let running = station();
        let (tell, over) = channel();
        let _requests = Requests::start(running.addr(), ready(), mouth, move |why| {
            tell.send(why.to_string()).unwrap();
        })
        .unwrap();
        let halt = SuiteEvent::StationStop {
            client: String::new(),
            by: String::new(),
        };
        let mut asks = app(&running, "asks");
        asks.send(&halt).unwrap();
        assert_eq!(over.recv_timeout(WAIT).unwrap(), "The station was stopped");
    }

    #[test]
    fn without_a_station_it_does_not_start() {
        let nobody = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = nobody.local_addr().unwrap();
        drop(nobody);
        assert!(Requests::start(addr, ready(), Fake::default(), |_| {}).is_err());
    }
}
