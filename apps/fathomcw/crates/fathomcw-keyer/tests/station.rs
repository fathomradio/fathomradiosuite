//! The keyer against the real station service with a fake transmitter. No
//! test opens a sound card or a radio.

use std::io;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use fathom_client::{
    connect, ChosenRadio, Identity, Session, StationAt, StationLink, SuiteEvent, SuitePeer,
};
use fathom_core::{score_practice, SendSpeed};
use fathom_ipc::{MessageKind, MessageRequest, MessageStop};
use fathom_rig::ptt::FakePtt;
use fathom_rig::Ptt;
use fathom_stationd::{start_with, Config, RadiosConfig, Running};
use fathomcw_keyer::{Event, Keyer, KeyerConfig, Message, Requests, StationSource, ToneOut};

const RATE: u32 = 8_000;

/// A sound card that plays at its rate, or not at all.
struct FakeCard {
    heard: Arc<Mutex<Vec<f32>>>,
    dead: bool,
    /// When what was written runs out.
    until: Instant,
    /// Time of each write, and when it finishes playing.
    played: Played,
}

type Played = Arc<Mutex<Vec<(Instant, Instant)>>>;

impl ToneOut for FakeCard {
    fn rate(&self) -> u32 {
        RATE
    }

    fn queued(&mut self) -> io::Result<usize> {
        if self.dead {
            return Ok(self.heard.lock().unwrap().len());
        }
        let left = self.until.saturating_duration_since(Instant::now());
        Ok((left.as_secs_f64() * f64::from(RATE)) as usize)
    }

    fn write(&mut self, samples: &[f32]) -> io::Result<()> {
        self.heard.lock().unwrap().extend_from_slice(samples);
        let length = Duration::from_secs_f64(samples.len() as f64 / f64::from(RATE));
        self.until = self.until.max(Instant::now()) + length;
        self.played
            .lock()
            .unwrap()
            .push((Instant::now(), self.until));
        Ok(())
    }
}

/// A station, a keyer on it, and an app that asks for messages.
struct Bench {
    station: Option<Running>,
    ptt: FakePtt,
    keyer: Option<Keyer>,
    requests: Option<Requests>,
    events: Arc<Mutex<Vec<Event>>>,
    heard: Arc<Mutex<Vec<f32>>>,
    played: Played,
    logger: Session,
}

fn station(listen: SocketAddr, ptt: &FakePtt, change: impl FnOnce(&mut Config)) -> Running {
    let mut config = Config {
        listen,
        passive_rx: false,
        max_key: Duration::from_secs(20),
        max_lease: Duration::from_secs(20),
        ..Config::default()
    };
    change(&mut config);
    start_with(config, Some(Box::new(ptt.clone()) as Box<dyn Ptt>)).unwrap()
}

fn app(addr: SocketAddr, name: &str) -> Session {
    let who = Identity::new(SuitePeer::FathomLogger, name, "0.1.0");
    match connect(addr, &who).unwrap() {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => panic!("{reason}"),
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    while !done() {
        assert!(Instant::now() < deadline, "waited for {what}");
        thread::sleep(Duration::from_millis(3));
    }
}

impl Bench {
    fn with(name: &str, change: impl FnOnce(&mut Config), dead_card: bool) -> Self {
        Self::through(name, change, dead_card, |addr| addr)
    }

    /// `way` gives the address the keyer uses for the station's.
    fn through<A: Into<StationAt>>(
        name: &str,
        change: impl FnOnce(&mut Config),
        dead_card: bool,
        way: impl FnOnce(SocketAddr) -> A,
    ) -> Self {
        let ptt = FakePtt::new();
        let station = station("127.0.0.1:0".parse().unwrap(), &ptt, change);
        let real = station.addr();
        let at = way(real).into();
        let who = Identity::new(SuitePeer::FathomCw, format!("keyer-{name}"), "0.1.0");
        let (events, heard) = (Arc::default(), Arc::default());
        let (log, card) = (Arc::clone(&events), Arc::clone(&heard));
        let log: Arc<Mutex<Vec<Event>>> = log;
        let played = Played::default();
        let tape = Arc::clone(&played);
        let config = KeyerConfig {
            speed: SendSpeed::standard(40.0),
            max_key: Duration::from_secs(12),
            ..KeyerConfig::default()
        };
        let source = StationSource {
            at: at.clone(),
            who: who.clone(),
        };
        let keyer = Keyer::start(
            config,
            Box::new(source),
            move || {
                Ok(Box::new(FakeCard {
                    heard: Arc::clone(&card),
                    dead: dead_card,
                    until: Instant::now(),
                    played: Arc::clone(&tape),
                }) as Box<dyn ToneOut>)
            },
            move |event| log.lock().unwrap().push(event),
        )
        .unwrap();
        let up = Arc::new(Mutex::new(false));
        let told = Arc::clone(&up);
        let requests = Requests::start(at, who, &keyer, true, move |_| {
            *told.lock().unwrap() = true;
        })
        .unwrap();
        until("the keyer to connect", || *up.lock().unwrap());
        Self {
            logger: app(real, "logger"),
            station: Some(station),
            ptt,
            keyer: Some(keyer),
            requests: Some(requests),
            events,
            heard,
            played,
        }
    }

    fn armed(name: &str) -> Self {
        let bench = Self::with(name, |_| {}, false);
        bench.keyer().arm(true);
        bench.wait(|e| *e == Event::Armed);
        bench
    }

    fn keyer(&self) -> &Keyer {
        self.keyer.as_ref().unwrap()
    }

    fn ask(&mut self, id: &str, text: &str) {
        let request = MessageRequest {
            request_id: id.into(),
            kind: MessageKind::Cw,
            text: text.into(),
            wpm: None,
            label: "F2".into(),
            client: String::new(),
        };
        self.logger
            .send(&SuiteEvent::MessageRequest { request })
            .unwrap();
    }

    fn stop(&mut self, id: &str) {
        let stop = MessageStop {
            request_id: id.into(),
            ..MessageStop::default()
        };
        self.logger.send(&SuiteEvent::MessageStop { stop }).unwrap();
    }

    fn events(&self) -> Vec<Event> {
        self.events.lock().unwrap().clone()
    }

    fn wait(&self, want: impl Fn(&Event) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(12);
        while !self.events().iter().any(&want) {
            assert!(Instant::now() < deadline, "{:?}", self.events());
            thread::sleep(Duration::from_millis(3));
        }
    }

    fn wait_sending(&self, id: &str) {
        self.wait(|e| matches!(e, Event::Sending(m) if m.id == id));
        // Well into the text.
        until("some tone", || self.heard.lock().unwrap().len() > 4_000);
        assert!(self.ptt.is_keyed());
    }

    fn stopped(&self, id: &str) -> String {
        self.wait(|e| matches!(e, Event::Stopped(m, _) if m.id == id));
        self.events()
            .into_iter()
            .find_map(|e| match e {
                Event::Stopped(m, why) if m.id == id => Some(why),
                _ => None,
            })
            .unwrap()
    }

    /// Times the transmitter was keyed.
    fn keys(&self) -> usize {
        self.ptt.log().iter().filter(|(on, _)| *on).count()
    }

    fn text(&self) -> String {
        let heard = self.heard.lock().unwrap();
        score_practice(&heard, RATE, "").text.trim().to_string()
    }
}

const LONG: &str = "CQ TEST CQ TEST CQ TEST DE N0CALL";

#[test]
fn an_armed_keyer_keys_once_for_a_request_and_gives_the_lease_back() {
    let mut b = Bench::armed("once");
    b.ask("1", "K1ABC 5NN 001 <AR>");
    // A retry of the same request is the same message.
    b.ask("1", "K1ABC 5NN 001 <AR>");
    b.wait(|e| matches!(e, Event::Sent(_)));
    until("unkey", || !b.ptt.is_keyed());
    assert_eq!(b.keys(), 1);
    assert_eq!(b.text().replace("<AR>", "+"), "K1ABC 5NN 001 +");
    let Some(Event::Sent(m)) = b
        .events()
        .into_iter()
        .rev()
        .find(|e| matches!(e, Event::Sent(_)))
    else {
        unreachable!()
    };
    assert_eq!((m.client.as_str(), m.label.as_str()), ("logger", "F2"));
    // The lease is free for another app.
    let who = Identity::new(SuitePeer::FathomDigital, "digital", "0.1.0");
    let addr = b.station.as_ref().unwrap().addr();
    until("the lease", || {
        fathom_client::LeasePtt::request(addr, &who, Duration::from_secs(1)).is_ok()
    });
    assert_eq!(b.keys(), 1);
}

#[test]
fn a_stop_unkeys_at_once_and_drops_what_that_app_queued() {
    let mut b = Bench::armed("stop");
    b.ask("1", LONG);
    b.ask("2", "TU");
    b.wait_sending("1");
    // Another app's stop, and one for another request, change nothing.
    let mut other = app(b.station.as_ref().unwrap().addr(), "other");
    other
        .send(&SuiteEvent::MessageStop {
            stop: MessageStop::default(),
        })
        .unwrap();
    b.stop("77");
    thread::sleep(Duration::from_millis(150));
    assert!(b.ptt.is_keyed());
    let asked = Instant::now();
    b.stop("");
    until("unkey", || !b.ptt.is_keyed());
    assert!(
        asked.elapsed() < Duration::from_millis(400),
        "{:?}",
        asked.elapsed()
    );
    assert_eq!(b.stopped("1"), "stopped by logger");
    assert_eq!(b.stopped("2"), "stopped by logger");
    // The next request goes out whole, without what the card still held.
    b.heard.lock().unwrap().clear();
    b.ask("3", "TU N0CALL");
    b.wait(|e| matches!(e, Event::Sent(m) if m.id == "3"));
    assert_eq!(b.text(), "TU N0CALL");
    assert_eq!(b.keys(), 2);
}

#[test]
fn a_lost_station_ends_the_message_and_it_never_resumes() {
    let mut b = Bench::armed("lost");
    b.ask("1", LONG);
    b.ask("2", "TU");
    b.wait_sending("1");
    let running = b.station.take().unwrap();
    let addr = running.addr();
    drop(running);
    until("unkey", || !b.ptt.is_keyed());
    b.stopped("1");
    b.stopped("2");
    // The station comes back. The keyer finds it and sends nothing old.
    let again = FakePtt::new();
    let _station = station(addr, &again, |_| {});
    let mut logger = app(addr, "logger");
    let deadline = Instant::now() + Duration::from_secs(7);
    while Instant::now() < deadline {
        assert!(!again.is_keyed());
        thread::sleep(Duration::from_millis(20));
    }
    let request = MessageRequest {
        request_id: "3".into(),
        kind: MessageKind::Cw,
        text: "TU".into(),
        wpm: Some(50),
        label: String::new(),
        client: String::new(),
    };
    logger
        .send(&SuiteEvent::MessageRequest { request })
        .unwrap();
    b.wait(|e| matches!(e, Event::Sent(m) if m.id == "3"));
    assert_eq!(again.log().iter().filter(|(on, _)| *on).count(), 1);
}

#[test]
fn an_unarmed_keyer_shows_requests_and_never_asks_to_transmit() {
    let mut b = Bench::with("unarmed", |_| {}, false);
    let mut watcher = app(b.station.as_ref().unwrap().addr(), "watcher");
    b.ask("1", "CQ TEST");
    b.keyer().send(Message {
        text: "CQ".into(),
        ..Message::default()
    });
    b.wait(|e| matches!(e, Event::Unarmed(m) if m.id == "1"));
    b.wait(|e| matches!(e, Event::Unarmed(m) if m.id.is_empty()));
    // Arming later does not bring them back.
    b.keyer().arm(true);
    b.wait(|e| *e == Event::Armed);
    let deadline = Instant::now() + Duration::from_millis(500);
    while Instant::now() < deadline {
        let event = watcher.recv_timeout(Duration::from_millis(20)).unwrap();
        assert!(!matches!(
            event,
            Some(SuiteEvent::PttGrant { .. } | SuiteEvent::PttDeny { .. })
        ));
    }
    assert_eq!(b.keys(), 0);
    assert!(b.heard.lock().unwrap().is_empty());
}

#[test]
fn a_station_in_passive_receive_keys_nothing() {
    let mut b = Bench::with("passive", |c| c.passive_rx = true, false);
    b.keyer().arm(true);
    b.ask("1", "CQ TEST");
    assert!(b.stopped("1").contains("did not grant"));
    assert_eq!(b.keys(), 0);
    assert!(b.heard.lock().unwrap().is_empty());
}

#[test]
fn disarming_or_closing_mid_message_unkeys() {
    let mut b = Bench::armed("disarm");
    b.ask("1", LONG);
    b.ask("2", "TU");
    b.wait_sending("1");
    b.keyer().arm(false);
    assert_eq!(b.stopped("1"), "disarmed");
    assert_eq!(b.stopped("2"), "disarmed");
    until("unkey", || !b.ptt.is_keyed());
    b.ask("3", "TU");
    b.wait(|e| matches!(e, Event::Unarmed(m) if m.id == "3"));

    b.keyer().arm(true);
    b.heard.lock().unwrap().clear();
    b.ask("4", LONG);
    b.wait_sending("4");
    let asked = Instant::now();
    b.requests = None;
    b.keyer = None;
    until("unkey", || !b.ptt.is_keyed());
    assert!(asked.elapsed() < Duration::from_millis(500));
    assert_eq!(b.keys(), 2);
}

#[test]
fn a_stalled_sound_card_does_not_hold_the_transmitter() {
    let mut b = Bench::with("stalled", |_| {}, true);
    b.keyer().arm(true);
    b.ask("1", LONG);
    assert_eq!(b.stopped("1"), "the sound card stopped");
    until("unkey", || !b.ptt.is_keyed());
    let log = b.ptt.log();
    let on = log.iter().position(|(on, _)| *on).unwrap();
    assert!(log[on + 1].1 - log[on].1 < Duration::from_secs(2));
}

#[test]
fn messages_that_cannot_be_sent_are_refused_before_keying() {
    let mut b = Bench::armed("refused");
    // 200 characters at 40 WPM take longer than the 12 s allowed here.
    b.ask("1", &"PARIS ".repeat(33));
    b.wait(|e| matches!(e, Event::Refused(m, why) if m.id == "1" && why.contains("limit is 12 s")));
    b.keyer().send(Message {
        text: "CQ ~".into(),
        ..Message::default()
    });
    b.wait(|e| matches!(e, Event::Refused(m, _) if m.text == "CQ ~"));
    // Every character the station lets through can be sent.
    b.ask("2", ".,?/=+-'():;@\"!&_$");
    b.wait(|e| matches!(e, Event::Sent(m) if m.id == "2"));
    // Another app holds the transmitter.
    let who = Identity::new(SuitePeer::FathomDigital, "digital", "0.1.0");
    let addr = b.station.as_ref().unwrap().addr();
    let lease = fathom_client::LeasePtt::request(addr, &who, Duration::from_secs(10)).unwrap();
    b.ask("3", "TU");
    assert!(b.stopped("3").contains("digital"), "{:?}", b.events());
    drop(lease);
    assert_eq!(b.keys(), 1);
}

#[test]
fn a_lease_taken_away_ends_the_message_and_the_queue() {
    // The station's own watchdog is shorter than the message.
    let mut b = Bench::with("revoked", |c| c.max_key = Duration::from_secs(2), false);
    b.keyer().arm(true);
    b.ask("1", LONG);
    b.ask("2", "TU");
    assert_eq!(b.stopped("1"), "the transmit lease ended");
    assert_eq!(b.stopped("2"), "the transmit lease ended");
    until("unkey", || !b.ptt.is_keyed());
    thread::sleep(Duration::from_millis(300));
    assert_eq!(b.keys(), 1);
}

#[test]
fn a_connection_that_dies_without_a_word_ends_the_message() {
    // Stands between the keyer and the station, and then cuts the line, as
    // a crash would. The station says nothing first.
    let lines: Arc<Mutex<Vec<TcpStream>>> = Arc::default();
    let cut = Arc::clone(&lines);
    let mut b = Bench::through(
        "cut",
        |_| {},
        false,
        move |real| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            thread::spawn(move || {
                for near in listener.incoming() {
                    let near = near.unwrap();
                    let far = TcpStream::connect(real).unwrap();
                    for (from, to) in [(&near, &far), (&far, &near)] {
                        let (mut from, mut to) =
                            (from.try_clone().unwrap(), to.try_clone().unwrap());
                        thread::spawn(move || io::copy(&mut from, &mut to));
                    }
                    lines.lock().unwrap().extend([near, far]);
                }
            });
            addr
        },
    );
    b.keyer().arm(true);
    b.ask("1", LONG);
    b.ask("2", "TU");
    b.wait_sending("1");
    for line in cut.lock().unwrap().iter() {
        let _ = line.shutdown(Shutdown::Both);
    }
    assert_eq!(b.stopped("1"), "the station went away");
    assert_eq!(b.stopped("2"), "the station went away");
    until("unkey", || !b.ptt.is_keyed());
}

#[test]
fn the_end_of_a_stopped_message_is_not_heard_in_the_next() {
    let mut b = Bench::armed("drain");
    let mut other = app(b.station.as_ref().unwrap().addr(), "other");
    b.ask("1", LONG);
    b.wait_sending("1");
    let request = MessageRequest {
        request_id: "2".into(),
        kind: MessageKind::Cw,
        text: "TU".into(),
        wpm: None,
        label: String::new(),
        client: String::new(),
    };
    other.send(&SuiteEvent::MessageRequest { request }).unwrap();
    b.wait(|e| matches!(e, Event::Queued(m) if m.id == "2"));
    b.stop("1");
    b.wait(|e| matches!(e, Event::Sent(m) if m.id == "2"));
    let keyed = b.ptt.log().iter().filter(|(on, _)| *on).nth(1).unwrap().1;
    let left = b
        .played
        .lock()
        .unwrap()
        .iter()
        .filter(|(written, _)| *written < keyed)
        .map(|(_, end)| *end)
        .max()
        .unwrap();
    assert!(left <= keyed, "{:?} left", left - keyed);
}

#[test]
fn another_radio_stops_the_message_and_only_it_is_keyed_afterwards() {
    let dir = std::env::temp_dir().join(format!("fathomcw-radios-{}", std::process::id()));
    let named = |name: &'static str| {
        let dir = dir.clone();
        move |c: &mut Config| c.radios = Some(RadiosConfig::new(&dir, name))
    };
    let second = FakePtt::new();
    let other = station("127.0.0.1:0".parse().unwrap(), &second, named("Second"));
    let mut radio = None;
    let mut b = Bench::through("radios", named("Main"), false, |addr| {
        let chosen = ChosenRadio::open(Some(dir.join("radio.json")), SuitePeer::FathomCw);
        Arc::clone(radio.insert(Arc::new(chosen.usual(addr))))
    });
    let radio = radio.unwrap();
    until("both are listed", || radio.look().radios.len() == 2);
    b.keyer().arm(true);
    b.wait(|e| *e == Event::Armed);
    b.ask("1", LONG);
    b.wait_sending("1");

    radio.choose(Some("Second")).unwrap();
    b.stopped("1");
    until("unkey", || !b.ptt.is_keyed());
    b.wait(|e| matches!(e, Event::Disarmed));
    assert!(!second.is_keyed());

    b.events.lock().unwrap().clear();
    b.keyer().arm(true);
    b.wait(|e| *e == Event::Armed);
    let mut logger = app(other.addr(), "logger-2");
    let request = MessageRequest {
        request_id: "2".into(),
        kind: MessageKind::Cw,
        text: "K1ABC".into(),
        wpm: None,
        label: "F2".into(),
        client: String::new(),
    };
    until("the keyer to listen at the second radio", || {
        logger
            .send(&SuiteEvent::MessageRequest {
                request: request.clone(),
            })
            .unwrap();
        second.is_keyed()
    });
    assert_eq!(b.keys(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}
