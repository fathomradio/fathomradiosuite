//! The radio of this computer's station: where its dial is, and a new place
//! for it when the operator asks for one.
//!
//! It never keys, asks for the lease or tunes by itself. An order that finds
//! no station is refused and not kept for later. It also shows which mode reads
//! a signal that another app follows, such as a satellite pass.

use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use fathom_client::{Identity, Session, StationAt, StationLink, SuiteEvent, SuitePeer};
use fathom_ipc::{ApiVersion, DecoderWanted, EventKind, StationEvent};
use serde::Serialize;

/// Try a station that is not there again after this long.
const RETRY: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(50);
/// A fault this soon after an order is taken as the answer to it.
const ANSWER: Duration = Duration::from_secs(4);
/// Ask the station what changed this often.
const LOOK: Duration = Duration::from_secs(3);
/// Changes kept.
const EVENTS: usize = 20;
/// The highest dial that can be asked for, in hertz.
pub const MAX_HZ: u64 = 300_000_000_000;

/// The radio as the station tells it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RadioView {
    /// There is a station, and it has a radio.
    pub connected: bool,
    /// The dial in hertz, or zero while it is not known.
    pub hz: u64,
    /// The radio's own name for its mode.
    pub mode: String,
    /// The radio does not answer the station.
    pub stale: bool,
    /// Why there is no radio, or why the last order was not carried out.
    pub why: Option<String>,
    /// What another app follows now, and the mode that reads it.
    pub wanted: Option<Wanted>,
    /// What changed at the station lately, newest first.
    pub events: Vec<Happened>,
}

/// One change at the station, as its report tells it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Happened {
    /// Milliseconds since 1970, UTC.
    pub at_ms: i64,
    pub kind: EventKind,
    pub peer: Option<SuitePeer>,
    pub name: String,
}

/// The newest changes of a report that came at `now_ms`. The report says how
/// long ago each was, so an event that was known keeps its first time.
fn happened(before: &[Happened], events: &[StationEvent], now_ms: i64) -> Vec<Happened> {
    let ours = |e: &&StationEvent| {
        e.peer == Some(SuitePeer::FathomDigital)
            && matches!(e.kind, EventKind::AppJoined | EventKind::AppLeft)
    };
    let mut old = before.iter().peekable();
    events
        .iter()
        .filter(|e| !ours(e))
        .take(EVENTS)
        .map(|e| {
            let at_ms = now_ms - i64::try_from(e.ago_ms).unwrap_or(now_ms);
            let same = |b: &Happened| {
                b.kind == e.kind
                    && b.peer == e.peer
                    && b.name == e.name
                    && b.at_ms.abs_diff(at_ms) < 1_500
            };
            // Both lists are in order, so an old one is taken once.
            let mut rest = old.clone();
            if let Some(known) = rest.find(|b| same(b)) {
                old = rest;
                return known.clone();
            }
            Happened {
                at_ms,
                kind: e.kind,
                peer: e.peer,
                name: e.name.clone(),
            }
        })
        .collect()
}

/// Another app follows a signal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Wanted {
    /// The same for as long as the signal lasts.
    pub id: String,
    pub mode: String,
    pub target: String,
}

/// Follow what other apps say about their signals. The latest one counts, and
/// one that is not said again is over.
fn hear_wanted(view: &mut RadioView, said: Option<&DecoderWanted>, heard: &mut Instant) {
    let ours = |view: &RadioView, id: &str| view.wanted.as_ref().is_some_and(|w| w.id == id);
    match said {
        Some(w) if w.problem().is_some() => {}
        Some(w) if w.on => {
            *heard = Instant::now();
            if !ours(view, &w.event_id) {
                view.wanted = Some(Wanted {
                    id: w.event_id.clone(),
                    mode: w.mode.clone(),
                    target: w.target.clone(),
                });
            }
        }
        Some(w) if ours(view, &w.event_id) => view.wanted = None,
        Some(_) => {}
        None if heard.elapsed() > Duration::from_millis(DecoderWanted::OVER_MS) => {
            view.wanted = None;
        }
        None => {}
    }
}

struct Order {
    hz: u64,
    mode: Option<String>,
}

/// Follows the radio until it is dropped.
pub struct Radio {
    orders: Sender<Order>,
}

impl Radio {
    /// Follow the station at an address, or the radio that is chosen. `show` gets the radio on each change.
    pub fn start(at: impl Into<StationAt>, show: impl FnMut(RadioView) + Send + 'static) -> Self {
        let (orders, inbox) = channel();
        let at = at.into();
        thread::spawn(move || run(&at, &inbox, show));
        Self { orders }
    }

    /// Move the dial, and set the mode if one is named. The answer is the
    /// next view.
    ///
    /// # Errors
    ///
    /// The place or the mode cannot be asked for.
    pub fn tune(&self, hz: u64, mode: Option<String>) -> Result<(), String> {
        if !(1_000..=MAX_HZ).contains(&hz) {
            return Err("that is no frequency for a radio".into());
        }
        let word = |m: &String| {
            (1..=16).contains(&m.len()) && m.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        };
        if !mode.as_ref().is_none_or(word) {
            return Err("that is no mode of a radio".into());
        }
        self.orders
            .send(Order { hz, mode })
            .map_err(|_| "the radio is no longer followed".into())
    }
}

fn connect(at: impl Into<StationAt>) -> Result<Session, String> {
    let who = Identity::new(
        SuitePeer::FathomDigital,
        fathomdigital_core::instance().title("fathomdigital-dial"),
        env!("CARGO_PKG_VERSION"),
    );
    match fathom_client::connect(at, &who).map_err(|e| e.to_string())? {
        StationLink::Live(session) => Ok(session),
        StationLink::Standalone { reason } => Err(reason),
    }
}

fn run(at: &StationAt, inbox: &Receiver<Order>, mut show: impl FnMut(RadioView)) {
    let mut session: Option<Session> = None;
    let mut retry_at = Instant::now();
    let mut view = RadioView::default();
    let mut shown: Option<RadioView> = None;
    let mut asked: Option<Instant> = None;
    let mut heard = Instant::now();
    let mut look_at = Instant::now();
    let mut chosen = at.name();
    loop {
        if at.name() != chosen {
            // An order for the radio before is not for this one.
            while inbox.try_recv().is_ok() {}
            chosen = at.name();
            (session, retry_at) = (None, Instant::now());
            view = RadioView::default();
        }
        if session.is_none() && Instant::now() >= retry_at {
            match connect(at.clone()) {
                Ok(live) => {
                    session = Some(live);
                    view = RadioView::default();
                }
                Err(why) => {
                    retry_at = Instant::now() + RETRY;
                    view.why = Some(why);
                }
            }
        }
        let order = match inbox.recv_timeout(POLL) {
            Ok(order) => Some(order),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if let Some(live) = &mut session {
            let mut lost = false;
            loop {
                match live.recv_timeout(Duration::from_millis(1)) {
                    Ok(Some(SuiteEvent::DecoderWanted { wanted })) => {
                        hear_wanted(&mut view, Some(&wanted), &mut heard);
                    }
                    Ok(Some(event)) => hear(&mut view, &event, &mut asked),
                    Ok(None) => break,
                    Err(_) => {
                        lost = true;
                        break;
                    }
                }
            }
            if let Some(Order { hz, mode }) = order {
                if !lost && view.connected {
                    let event = SuiteEvent::SetDial {
                        freq_hz: hz,
                        mode,
                        passband_hz: None,
                    };
                    view.why = None;
                    asked = Some(Instant::now());
                    lost = live.send(&event).is_err();
                }
            }
            // Not while an order waits for its answer.
            if !lost && asked.is_none() && Instant::now() >= look_at {
                look_at = Instant::now() + LOOK;
                if live.peer_api().supports(ApiVersion::DIAGNOSTICS) {
                    match live.report(Duration::from_secs(1)) {
                        Ok(report) => {
                            let now = crate::receive::now_ms();
                            view.events = happened(&view.events, &report.events, now);
                        }
                        // The next look may do better.
                        Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {}
                        Err(_) => lost = true,
                    }
                }
            }
            if lost {
                session = None;
                retry_at = Instant::now() + RETRY;
                view = RadioView {
                    why: Some("the station closed".into()),
                    ..RadioView::default()
                };
            }
        }
        hear_wanted(&mut view, None, &mut heard);
        if shown.as_ref() != Some(&view) {
            show(view.clone());
            shown = Some(view.clone());
        }
    }
}

fn hear(view: &mut RadioView, event: &SuiteEvent, asked: &mut Option<Instant>) {
    match event {
        SuiteEvent::RigState { snapshot } => {
            view.connected = snapshot.radio != "none";
            view.hz = if view.connected { snapshot.freq_hz } else { 0 };
            view.mode = if view.connected {
                snapshot.mode.clone()
            } else {
                String::new()
            };
            view.why = (!view.connected).then(|| "the station has no radio open".into());
            *asked = None;
        }
        SuiteEvent::CatHealth { health } => view.stale = health.stale,
        SuiteEvent::Fault { text } if asked.is_some_and(|at| at.elapsed() < ANSWER) => {
            view.why = Some(text.clone());
            *asked = None;
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathom_client::ChosenRadio;
    use fathom_rig::rigctld::fake::FakeRigctld;
    use fathom_rig::{Backend, RigOptions};
    use fathom_stationd::Config;
    use std::sync::mpsc::Receiver;
    use std::sync::Arc;

    const WAIT: Duration = Duration::from_secs(5);

    fn follow(addr: std::net::SocketAddr) -> (Radio, Receiver<RadioView>) {
        let (tell, views) = channel();
        let radio = Radio::start(addr, move |view| {
            let _ = tell.send(view);
        });
        (radio, views)
    }

    fn until(views: &Receiver<RadioView>, want: impl Fn(&RadioView) -> bool) -> RadioView {
        let end = Instant::now() + WAIT;
        let mut last = None;
        while Instant::now() < end {
            if let Ok(view) = views.recv_timeout(POLL) {
                if want(&view) {
                    return view;
                }
                last = Some(view);
            }
        }
        panic!("last seen {last:?}");
    }

    #[test]
    fn a_followed_signal_is_shown_until_it_is_over() {
        let station = fathom_stationd::start(Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            ..Config::default()
        })
        .unwrap();
        let (_radio, views) = follow(station.addr());
        until(&views, |v| v.why.is_some() && v.wanted.is_none());
        let mut satellite = connect(station.addr()).unwrap();
        let mut say = |id: &str, on| {
            let wanted = DecoderWanted {
                event_id: id.into(),
                mode: "packet-1200".into(),
                target: "TEST-1".into(),
                on,
                source: "fathomsatellite".into(),
            };
            satellite
                .send(&SuiteEvent::DecoderWanted { wanted })
                .unwrap();
        };
        say("p1", true);
        let view = until(&views, |v| v.wanted.is_some());
        let wanted = view.wanted.unwrap();
        assert_eq!(
            (wanted.mode.as_str(), wanted.target.as_str()),
            ("packet-1200", "TEST-1")
        );
        // The end of another one is not the end of this.
        say("p0", false);
        say("p2", true);
        until(&views, |v| v.wanted.as_ref().is_some_and(|w| w.id == "p2"));
        say("p2", false);
        until(&views, |v| v.wanted.is_none());
    }

    #[test]
    fn another_radio_is_followed_as_soon_as_it_is_chosen() {
        let dir = std::env::temp_dir().join(format!("fathomdigital-radios-{}", std::process::id()));
        let start = |name: &str, hz: u64| {
            let rig = FakeRigctld::start();
            rig.state().frequency = hz;
            let running = fathom_stationd::start(Config {
                listen: "127.0.0.1:0".parse().unwrap(),
                rig: RigOptions {
                    passive_rx: true,
                    backend: Backend::Rigctld { addr: rig.addr() },
                },
                radios: Some(fathom_stationd::RadiosConfig::new(&dir, name)),
                ..Config::default()
            })
            .unwrap();
            (rig, running)
        };
        let (_a, main) = start("Main", 14_070_000);
        let (_b, _second) = start("Second", 7_040_000);
        let chosen = ChosenRadio::open(Some(dir.join("radio.json")), SuitePeer::FathomDigital);
        let chosen = Arc::new(chosen.usual(main.addr()));
        let (tell, views) = channel();
        let _radio = Radio::start(Arc::clone(&chosen), move |view| {
            let _ = tell.send(view);
        });
        until(&views, |v| v.hz == 14_070_000);
        let end = Instant::now() + WAIT;
        while chosen.look().radios.len() < 2 {
            assert!(Instant::now() < end, "both are listed");
            thread::sleep(POLL);
        }
        chosen.choose(Some("Second")).unwrap();
        until(&views, |v| v.hz == 7_040_000);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_changed_at_the_station_is_shown_once_with_its_time() {
        let station = fathom_stationd::start(Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            ..Config::default()
        })
        .unwrap();
        let (_radio, views) = follow(station.addr());
        until(&views, |v| v.why.is_some());
        let who = Identity::new(SuitePeer::FathomLogger, "logger", "0.0.0");
        let StationLink::Live(_other) = fathom_client::connect(station.addr(), &who).unwrap()
        else {
            panic!("the station is there");
        };
        let view = until(&views, |v| !v.events.is_empty());
        let [event] = &view.events[..] else {
            panic!("its own link is not told: {view:?}");
        };
        assert_eq!(
            (event.kind, event.peer),
            (EventKind::AppJoined, Some(SuitePeer::FathomLogger))
        );
        assert!((crate::receive::now_ms() - event.at_ms).abs() < 5_000);
        // Asking again says nothing new.
        assert!(views
            .recv_timeout(LOOK + Duration::from_millis(500))
            .is_err());
    }

    #[test]
    fn two_equal_changes_stay_two_and_keep_their_times() {
        let event = |ago_ms| StationEvent {
            kind: EventKind::Watchdog,
            ago_ms,
            ..StationEvent::default()
        };
        let first = happened(&[], &[event(100), event(900)], 100_000);
        let again = happened(&first, &[event(20), event(2_110), event(2_890)], 102_000);
        assert_eq!(again[1..], first[..]);
        assert_eq!(again[0].at_ms, 101_980);
    }

    #[test]
    fn a_signal_that_is_not_told_again_is_over() {
        let mut view = RadioView::default();
        let mut heard = Instant::now();
        let wanted = DecoderWanted {
            event_id: "p1".into(),
            mode: "sstv".into(),
            target: "TEST-1".into(),
            on: true,
            source: "fathomsatellite".into(),
        };
        hear_wanted(&mut view, Some(&wanted), &mut heard);
        hear_wanted(&mut view, None, &mut heard);
        assert!(view.wanted.is_some());
        let Some(long_ago) = heard.checked_sub(Duration::from_secs(31)) else {
            return;
        };
        heard = long_ago;
        hear_wanted(&mut view, None, &mut heard);
        assert_eq!(view.wanted, None);
    }

    #[test]
    fn the_dial_is_shown_and_moves_only_when_asked() {
        let fake = FakeRigctld::start();
        let station = fathom_stationd::start(Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            rig: RigOptions {
                passive_rx: true,
                backend: Backend::Rigctld { addr: fake.addr() },
            },
            ..Config::default()
        })
        .unwrap();
        let before = fake.state().frequency;
        let (radio, views) = follow(station.addr());
        let view = until(&views, |v| v.hz == before);
        assert!(view.connected && view.why.is_none(), "{view:?}");
        assert_eq!(fake.state().frequency, before, "following moves nothing");

        radio.tune(14_074_000, Some("USB".into())).unwrap();
        let view = until(&views, |v| v.hz == 14_074_000);
        assert_eq!(view.mode, "USB");
        assert_eq!(fake.state().frequency, 14_074_000);

        for (hz, mode) in [
            (0, None),
            (MAX_HZ + 1, None),
            (14_074_000, Some("USB\nT 1")),
            (14_074_000, Some("")),
        ] {
            assert!(radio.tune(hz, mode.map(String::from)).is_err());
        }
        drop(station);
        let view = until(&views, |v| !v.connected);
        assert_eq!((view.hz, view.why.is_some()), (0, true));
        // Refused, not kept for the next station.
        radio.tune(7_074_000, None).unwrap();
        thread::sleep(Duration::from_millis(200));
        assert_eq!(fake.state().frequency, 14_074_000);
    }
}
