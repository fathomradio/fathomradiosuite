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
use fathom_core::{score_practice, SendEvent, SendSpeed, Sender};
use fathom_ipc::{
    MessageChange, MessageKind, MessagePhase, MessageRequest, MessageState, MessageStop,
};
use fathom_rig::ptt::FakePtt;
use fathom_rig::Ptt;
use fathom_stationd::{start_with, Config, RadiosConfig, Running};
use fathomcw_keyer::{
    Event, KeyLine, Keyer, KeyerConfig, Message, Requests, StationSource, ToneOut,
};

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
            mode: String::new(),
            client: String::new(),
        };
        self.logger
            .send(&SuiteEvent::MessageRequest { request })
            .unwrap();
    }

    fn change(&mut self, id: &str, text: &str) {
        let change = MessageChange {
            request_id: id.into(),
            text: text.into(),
            client: String::new(),
        };
        self.logger
            .send(&SuiteEvent::MessageChange { change })
            .unwrap();
    }

    /// The next word about request `id`, with its text.
    fn word(&mut self, id: &str) -> MessageState {
        let mut found = None;
        until("a word about the request", || {
            let event = self.logger.recv_timeout(Duration::from_millis(20));
            if let Some(SuiteEvent::MessageState { state }) = event.unwrap() {
                found = Some(state).filter(|s| s.request_id == id);
            }
            found.is_some()
        });
        found.unwrap()
    }

    fn stop(&mut self, id: &str) {
        let stop = MessageStop {
            request_id: id.into(),
            ..MessageStop::default()
        };
        self.logger.send(&SuiteEvent::MessageStop { stop }).unwrap();
    }

    /// What the asking app hears about request `id`, up to its end.
    fn told(&mut self, id: &str) -> Vec<(MessagePhase, String)> {
        let mut told = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(12);
        while !told
            .last()
            .is_some_and(|(phase, _)| *phase != MessagePhase::Sending)
        {
            assert!(Instant::now() < deadline, "{told:?}");
            let event = self.logger.recv_timeout(Duration::from_millis(20));
            if let Some(SuiteEvent::MessageState { state }) = event.unwrap() {
                if state.request_id == id {
                    told.push((state.phase, state.note));
                }
            }
        }
        told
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
    let phases: Vec<_> = b.told("1").into_iter().map(|(phase, _)| phase).collect();
    assert_eq!(phases, [MessagePhase::Sending, MessagePhase::Sent]);
    // The lease is free for another app.
    let who = Identity::new(SuitePeer::FathomDigital, "digital", "0.1.0");
    let addr = b.station.as_ref().unwrap().addr();
    until("the lease", || {
        fathom_client::LeasePtt::request(addr, &who, Duration::from_secs(1)).is_ok()
    });
    assert_eq!(b.keys(), 1);
}

#[test]
fn a_message_on_the_air_gets_the_corrected_text() {
    let mut b = Bench::armed("retext");
    b.ask("1", "TEST TEST TEST K1AB 5NN 001");
    b.ask("2", "TU");
    b.wait_sending("1");
    assert_eq!(b.word("1").text, "TEST TEST TEST K1AB 5NN 001");
    let right = "TEST TEST TEST K1ABC 5NN 001";
    // Another app may not change it.
    let mut other = app(b.station.as_ref().unwrap().addr(), "other");
    let change = MessageChange {
        request_id: "1".into(),
        text: "TEST TEST TEST W1AMXY".into(),
        client: "logger".into(),
    };
    other.send(&SuiteEvent::MessageChange { change }).unwrap();
    b.change("1", right);
    let state = b.word("1");
    assert_eq!(
        (state.phase, state.note.as_str()),
        (MessagePhase::Sending, "")
    );
    assert_eq!(state.text, right);
    // Too late for its beginning, too long, and not Morse.
    for (text, why) in [
        ("CQ TEST", "has been sent"),
        (&*format!("{right} {}", "TEST ".repeat(12)), "longer than"),
    ] {
        b.change("1", text);
        let state = b.word("1");
        assert!(state.note.contains(why), "{state:?}");
        assert_eq!(state.text, right);
    }
    // One that waits, and one that nobody knows.
    b.change("2", "TU N0CALL");
    b.change("77", "TU");
    let state = b.word("1");
    assert_eq!((state.phase, &*state.text), (MessagePhase::Sent, right));
    b.wait(|e| matches!(e, Event::Sent(m) if m.id == "2"));
    assert_eq!(b.word("2").text, "TU N0CALL");
    assert_eq!(b.text(), format!("{right} TU N0CALL"));
    until("unkey", || !b.ptt.is_keyed());
    assert_eq!(b.keys(), 2, "a change keys nothing");
}

#[test]
fn a_message_that_gets_shorter_ends_sooner_at_the_key_jack() {
    let bench = KeyBench::new("shorter", None);
    let keyer = bench.keyer.as_ref().unwrap();
    keyer.send(Message {
        client: "logger".into(),
        id: "1".into(),
        text: "TTTTTTTTTTTTTTTT".into(),
        ..Message::default()
    });
    bench.wait_down();
    keyer.change("logger", "1", "TTT");
    let Event::Sent(message) = bench.ended() else {
        panic!("it was stopped");
    };
    assert_eq!(message.text, "TTT");
    bench.opened_first();
    let dashes = elements(&bench.moves);
    assert_eq!(dashes.len(), 3);
    assert!(dashes.iter().all(|d| d.as_millis() >= 116), "{dashes:?}");
    // What it asked the transmitter for is not used up.
    let log = bench.ptt.log();
    assert!(log.last().unwrap().1 - log[0].1 < Duration::from_millis(1_500));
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
    let end = |told: Vec<(MessagePhase, String)>| told.last().cloned().unwrap();
    let stopped = (MessagePhase::Stopped, "stopped by logger".to_string());
    assert_eq!(end(b.told("2")), stopped);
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
        mode: String::new(),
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
    let told = b.told("1");
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].0, MessagePhase::Refused);
    assert!(told[0].1.contains("not allowed"), "{told:?}");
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
    assert_eq!(b.stopped("1"), "transmitting was turned off");
    assert_eq!(b.stopped("2"), "transmitting was turned off");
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
        mode: String::new(),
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
        mode: String::new(),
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
    // The stations write to the folder until they close.
    drop((logger, b, other));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Every move of a key, with its time.
type Moves = Arc<Mutex<Vec<(Instant, bool)>>>;

/// A radio's key, which can break at a set move.
struct FakeKey {
    moves: Moves,
    breaks_at: Option<usize>,
    broken: bool,
}

impl KeyLine for FakeKey {
    fn set(&mut self, down: bool) -> io::Result<()> {
        let mut moves = self.moves.lock().unwrap();
        if down && self.breaks_at == Some(moves.len()) {
            self.broken = true;
            return Err(io::Error::other("the adapter is gone"));
        }
        moves.push((Instant::now(), down));
        Ok(())
    }
}

impl Drop for FakeKey {
    fn drop(&mut self) {
        self.moves.lock().unwrap().push((Instant::now(), false));
    }
}

impl ToneOut for FakeKey {
    fn rate(&self) -> u32 {
        RATE
    }

    fn queued(&mut self) -> io::Result<usize> {
        if self.broken {
            return Err(io::Error::other("the adapter is gone"));
        }
        Ok(0)
    }

    fn write(&mut self, _: &[f32]) -> io::Result<()> {
        panic!("a key plays no tone");
    }

    fn key(&mut self) -> Option<&mut dyn KeyLine> {
        Some(self)
    }
}

struct KeyBench {
    station: Option<Running>,
    ptt: FakePtt,
    keyer: Option<Keyer>,
    events: Arc<Mutex<Vec<Event>>>,
    moves: Moves,
}

impl KeyBench {
    fn new(name: &str, breaks_at: Option<usize>) -> Self {
        let ptt = FakePtt::new();
        let station = station("127.0.0.1:0".parse().unwrap(), &ptt, |_| {});
        let source = StationSource {
            at: station.addr().into(),
            who: Identity::new(SuitePeer::FathomCw, format!("key-{name}"), "0.1.0"),
        };
        let events = Arc::new(Mutex::new(Vec::new()));
        let (log, moves) = (Arc::clone(&events), Moves::default());
        let key = Arc::clone(&moves);
        let config = KeyerConfig {
            speed: SendSpeed::standard(30.0),
            max_key: Duration::from_secs(12),
            ..KeyerConfig::default()
        };
        let keyer = Keyer::start(
            config,
            Box::new(source),
            move || {
                Ok(Box::new(FakeKey {
                    moves: Arc::clone(&key),
                    breaks_at,
                    broken: false,
                }) as Box<dyn ToneOut>)
            },
            move |event| log.lock().unwrap().push(event),
        )
        .unwrap();
        keyer.arm(true);
        Self {
            station: Some(station),
            ptt,
            keyer: Some(keyer),
            events,
            moves,
        }
    }

    fn send(&self, text: &str) {
        self.keyer.as_ref().unwrap().send(Message {
            text: text.into(),
            ..Message::default()
        });
    }

    fn ended(&self) -> Event {
        let mut end = None;
        until("the message to end", || {
            end = self
                .events
                .lock()
                .unwrap()
                .iter()
                .find(|e| matches!(e, Event::Sent(_) | Event::Stopped(..)))
                .cloned();
            end.is_some()
        });
        end.unwrap()
    }

    /// Wait until a dash is under way.
    fn wait_down(&self) {
        until("the key to close", || {
            self.moves.lock().unwrap().last().is_some_and(|m| m.1)
        });
        assert!(self.ptt.is_keyed());
    }

    /// The key opened and only then was the radio unkeyed.
    fn opened_first(&self) {
        until("the radio to be unkeyed", || !self.ptt.is_keyed());
        let last = *self.moves.lock().unwrap().last().unwrap();
        assert!(!last.1, "the key is open");
        let unkeyed = self.ptt.log().last().unwrap().1;
        let first_open = self
            .moves
            .lock()
            .unwrap()
            .iter()
            .rev()
            .take_while(|m| !m.1)
            .last()
            .unwrap()
            .0;
        assert!(first_open <= unkeyed);
    }
}

#[test]
fn a_radio_is_keyed_at_its_key_jack_while_the_station_transmits() {
    let bench = KeyBench::new("sends", None);
    bench.send("PARIS 5NN");
    assert!(matches!(bench.ended(), Event::Sent(_)));
    bench.opened_first();
    let ptt = bench.ptt.log();
    assert_eq!(ptt.iter().filter(|(on, _)| *on).count(), 1);
    let moves = bench.moves.lock().unwrap().clone();
    // P 4, A 2, R 3, I 2, S 3, 5 5, N 2, N 2 elements.
    let (keyed, unkeyed) = (ptt[0].1, ptt.last().unwrap().1);
    let downs: Vec<Instant> = moves.iter().filter(|m| m.1).map(|m| m.0).collect();
    assert_eq!(downs.len(), 23);
    assert!(downs[0] >= keyed + Duration::from_millis(95));
    let lengths: Vec<Duration> = moves
        .windows(2)
        .filter(|w| w[0].1 && !w[1].1)
        .map(|w| w[1].0 - w[0].0)
        .collect();
    assert!(moves.iter().all(|m| !m.1 || m.0 < unkeyed));
    // At 30 WPM a dot is 40 ms and a dash 120 ms. No element is cut short,
    // and a busy computer may stretch one.
    for (i, length) in lengths.iter().enumerate() {
        let least = if length.as_millis() > 80 { 116 } else { 36 };
        assert!(length.as_millis() >= least, "element {i}: {length:?}");
    }
    let dashes = lengths.iter().filter(|l| l.as_millis() > 80).count();
    assert!((6..=8).contains(&dashes), "{dashes} dashes: {lengths:?}");
}

#[test]
fn a_stop_a_disarm_and_closing_open_the_key_at_once() {
    type End = fn(&mut KeyBench);
    let ways: [(&str, End); 4] = [
        ("stop", |b| b.keyer.as_ref().unwrap().stop()),
        ("disarm", |b| b.keyer.as_ref().unwrap().arm(false)),
        ("close", |b| drop(b.keyer.take())),
        ("station", |b| drop(b.station.take())),
    ];
    for (name, end) in ways {
        let mut bench = KeyBench::new(name, None);
        bench.send("TTTTTTTTTTTTTTTTTTTTTTTT");
        bench.wait_down();
        end(&mut bench);
        assert!(matches!(bench.ended(), Event::Stopped(..)), "{name}");
        let moved = bench.moves.lock().unwrap().len();
        assert!(!bench.moves.lock().unwrap().last().unwrap().1, "{name}");
        thread::sleep(Duration::from_millis(200));
        let later = bench.moves.lock().unwrap()[moved..].to_vec();
        assert!(later.iter().all(|m| !m.1), "{name} closed the key again");
        if name != "station" {
            bench.opened_first();
        }
    }
}

#[test]
fn a_key_line_that_breaks_ends_the_message_and_disarms() {
    let bench = KeyBench::new("breaks", Some(4));
    bench.send("TTTTTTTT");
    let Event::Stopped(_, why) = bench.ended() else {
        panic!("expected a stop");
    };
    assert!(why.contains("the adapter is gone"), "{why}");
    bench.opened_first();
    until("the keyer to disarm", || {
        let events = bench.events.lock().unwrap();
        events.iter().any(|e| matches!(e, Event::NotArmed(_)))
    });
}

/// How long the key was down, each time.
fn elements(moves: &Moves) -> Vec<Duration> {
    let moves = moves.lock().unwrap();
    let pairs = moves.windows(2).filter(|w| w[0].1 && !w[1].1);
    pairs.map(|w| w[1].0 - w[0].0).collect()
}

#[test]
fn a_new_speed_holds_from_the_next_character_at_the_key_jack() {
    let bench = KeyBench::new("speed", None);
    bench.send("TTTTTTTT");
    bench.wait_down();
    let keyer = bench.keyer.as_ref().unwrap();
    keyer.set_speed(SendSpeed::standard(48.0)).unwrap();
    assert!(matches!(bench.ended(), Event::Sent(_)));
    bench.opened_first();
    // A dash takes 120 ms at 30 WPM and 75 ms at 48 WPM.
    let dashes = elements(&bench.moves);
    assert_eq!(dashes.len(), 8, "nothing is lost or sent twice");
    assert!(dashes[0].as_millis() >= 116, "{dashes:?}");
    assert!(dashes.iter().all(|d| d.as_millis() >= 71), "{dashes:?}");
    let quick = dashes[2..].iter().filter(|d| d.as_millis() < 110).count();
    assert!(quick >= 4, "{dashes:?}");
    let keyed = bench.ptt.log().iter().filter(|(on, _)| *on).count();
    assert_eq!(keyed, 1);
}

#[test]
fn a_speed_that_takes_longer_than_was_asked_for_waits_for_the_next_message() {
    let bench = KeyBench::new("slow", None);
    bench.send("TTTTTTTTTTTTTTTT");
    bench.wait_down();
    let keyer = bench.keyer.as_ref().unwrap();
    // 16 dashes take 3 s at 30 WPM, and 12 s at 8 WPM.
    keyer.set_speed(SendSpeed::standard(8.0)).unwrap();
    assert!(matches!(bench.ended(), Event::Sent(_)));
    bench.opened_first();
    let dashes = elements(&bench.moves);
    assert_eq!(dashes.len(), 16);
    let slow = dashes.iter().filter(|d| d.as_millis() > 300).count();
    assert!(slow <= 2, "{dashes:?}");

    bench.events.lock().unwrap().clear();
    bench.moves.lock().unwrap().clear();
    bench.send("T");
    assert!(matches!(bench.ended(), Event::Sent(_)));
    assert!(elements(&bench.moves)[0].as_millis() >= 440);
}

#[test]
fn a_tone_changes_speed_without_losing_a_character() {
    let mut b = Bench::armed("respeed");
    b.ask("1", "CQ TEST DE N0CALL N0CALL TEST");
    b.wait_sending("1");
    let speed = SendSpeed::standard(35.0);
    b.keyer().set_speed(speed).unwrap();
    b.wait(|e| matches!(e, Event::Sent(_)));
    until("unkey", || !b.ptt.is_keyed());
    assert_eq!(b.keys(), 1);
    let text = "CQ TEST DE N0CALL N0CALL TEST";
    assert_eq!(b.text(), text);
    // It took longer than all of it at the bench's 40 WPM.
    let mut plain = Sender::new(SendSpeed::standard(40.0)).unwrap();
    plain.type_text(text, 0).unwrap();
    let keys = plain.advance(u64::MAX).into_iter();
    let last_us = keys.filter_map(|e| match e {
        SendEvent::Key { at_us, .. } => Some(at_us),
        _ => None,
    });
    let heard = b.heard.lock().unwrap();
    let first = heard.iter().position(|x| x.abs() > 0.01).unwrap();
    let last = heard.iter().rposition(|x| x.abs() > 0.01).unwrap();
    let took = (last - first) as f64 / f64::from(RATE);
    let at_40 = last_us.max().unwrap() as f64 / 1e6;
    assert!(took > at_40 * 1.05, "{took} s, not {at_40} s");
}
