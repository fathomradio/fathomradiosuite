//! Gives the FT8 and FT4 messages, the stations that name themselves in PSK
//! and RTTY, and the packet positions read here to the station of this computer, which passes them to the logger and the map. Off unless the operator turns it on.
//!
//! It only tells. It never tunes, asks for the lease or keys, and messages
//! read while no station was there are not sent later.

use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use fathom_client::{
    ApiVersion, DecodeNotice, DecoderState, Identity, Session, StationAt, StationLink, SuiteEvent,
    SuitePeer,
};
use fathom_ipc::{new_event_id, wsjtx, MapNotice};
use fathomdigital_modes::ft::FtMode;

use crate::named::{Named, Names};
use crate::receive::{now_ms, Heard, Message};

/// Try a station that is not there again after this long.
const RETRY: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(50);
/// The dial must have been still for this long before a call was read.
const CALLING_MS: i64 = 10_000;

/// What the sharer is told.
enum News {
    /// The source changed. A receiver that knows its own dial says it next.
    Source,
    Dial(Option<f64>),
    /// The dial that is heard is not the first one.
    Second(Option<OtherDial>),
    Period {
        mode: FtMode,
        start_ms: i64,
        messages: Vec<Message>,
    },
    Place(Box<MapNotice>),
    /// Something of a signal with text.
    Text(Heard),
}

/// What is known of the radio's second dial while the audio comes from it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OtherDial {
    /// Zero while it is not known.
    pub hz: u64,
    /// What is heard lies below the dial.
    pub lower: bool,
}

/// Shares until it is dropped.
pub struct Sharer {
    news: Sender<News>,
}

impl Sharer {
    /// Share with the station at an address, or the one of the chosen radio. `say` hears why it cannot, or `None`
    /// once it can.
    pub fn start(
        at: impl Into<StationAt>,
        say: impl FnMut(Option<String>) + Send + 'static,
    ) -> Self {
        let (tell, news) = channel();
        let at = at.into();
        thread::spawn(move || run(&at, &news, say));
        Self { news: tell }
    }

    /// The audio comes from somewhere else now.
    pub fn new_source(&self) {
        let _ = self.news.send(News::Source);
    }

    /// The audio is that of the radio's second dial, or with none of the first.
    pub fn second(&self, dial: Option<OtherDial>) {
        let _ = self.news.send(News::Second(dial));
    }

    /// Pass on what is worth sharing in `heard`, live from the air.
    pub fn hear(&self, heard: &Heard) {
        let news = match heard {
            Heard::Dial { hz } => News::Dial(*hz),
            Heard::Station(news) => match news.map_notice() {
                Some(notice) => News::Place(Box::new(notice)),
                None => return,
            },
            Heard::Period {
                mode,
                start_ms,
                messages,
                left_out: false,
                early,
                ..
            } => {
                let Some(mode) = FtMode::ALL.into_iter().find(|m| m.id() == mode) else {
                    return;
                };
                News::Period {
                    mode,
                    start_ms: *start_ms,
                    // The early ones went out with the first look.
                    messages: messages
                        .iter()
                        .filter(|m| *early || !m.early)
                        .cloned()
                        .collect(),
                }
            }
            Heard::Started { .. }
            | Heard::Signal { .. }
            | Heard::Text { .. }
            | Heard::Lost { .. } => News::Text(heard.clone()),
            _ => return,
        };
        let _ = self.news.send(news);
    }
}

fn connect(at: impl Into<StationAt>) -> Result<Session, String> {
    let who = Identity::new(
        SuitePeer::FathomDigital,
        fathomdigital_core::instance().title("fathomdigital-decodes"),
        env!("CARGO_PKG_VERSION"),
    );
    match fathom_client::connect(at, &who).map_err(|e| e.to_string())? {
        StationLink::Live(session) if session.peer_api().supports(ApiVersion::APP_DECODES) => {
            Ok(session)
        }
        StationLink::Live(_) => Err("the station is too old to take messages".into()),
        StationLink::Standalone { reason } => Err(reason),
    }
}

/// The radio's dial, as the station tells it.
#[derive(Default)]
struct Radio {
    hz: u64,
    /// When it came to be there.
    since_ms: i64,
    stale: bool,
    /// What is heard lies below the dial, when the station says so.
    lower: bool,
}

impl Radio {
    fn hear(&mut self, event: &SuiteEvent) {
        if let SuiteEvent::RigState { snapshot } = event {
            self.lower = snapshot.mode.to_uppercase().contains("LSB");
        }
        match event {
            SuiteEvent::RigState { snapshot } => self.moved(snapshot.freq_hz),
            SuiteEvent::CatHealth { health } => self.stale = health.stale,
            _ => {}
        }
    }

    fn moved(&mut self, hz: u64) {
        if hz != self.hz {
            // The first one that is told has been there for longer than this.
            self.since_ms = if self.hz == 0 { 0 } else { now_ms() };
            self.hz = hz;
        }
    }

    /// The dial for a period that began at `start_ms`. Zero when it is not
    /// known or was changed in the middle.
    fn dial(&self, start_ms: i64) -> u64 {
        if self.stale || self.since_ms > start_ms {
            0
        } else {
            self.hz
        }
    }
}

fn run(at: &StationAt, news: &Receiver<News>, mut say: impl FnMut(Option<String>)) {
    let mut session: Option<Session> = None;
    let mut retry_at = Instant::now();
    let mut said: Option<Option<String>> = None;
    let mut radio = Radio::default();
    let mut second: Option<Radio> = None;
    // The dial of a receive stream, which is not the station's.
    let mut own: Option<Option<f64>> = None;
    let mut told: Option<DecoderState> = None;
    let mut chosen = at.name();
    let mut names = Names::default();
    loop {
        if at.name() != chosen {
            chosen = at.name();
            (session, retry_at) = (None, Instant::now());
        }
        if session.is_none() && Instant::now() >= retry_at {
            let now = match connect(at.clone()) {
                Ok(live) => {
                    session = Some(live);
                    (radio, told) = (Radio::default(), None);
                    None
                }
                Err(why) => {
                    retry_at = Instant::now() + RETRY;
                    Some(why)
                }
            };
            if said.as_ref() != Some(&now) {
                say(now.clone());
                said = Some(now);
            }
        }
        let heard = match news.recv_timeout(POLL) {
            Ok(heard) => Some(heard),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if let Some(News::Second(dial)) = heard {
            second = dial.map(|dial| {
                let mut other = second.take().unwrap_or_default();
                other.moved(dial.hz);
                other.lower = dial.lower;
                other
            });
        }
        // Read without a station too, so that a CQ it comes in the middle of is whole.
        let named = match &heard {
            Some(News::Text(heard)) => names.hear(heard),
            _ => None,
        };
        let Some(live) = &mut session else {
            // Still told where the dial is, for when the station comes.
            match heard {
                Some(News::Source) => own = None,
                Some(News::Dial(hz)) => own = Some(hz),
                _ => {}
            }
            continue;
        };
        let mut lost = false;
        loop {
            match live.recv_timeout(Duration::from_millis(1)) {
                Ok(Some(event)) => radio.hear(&event),
                Ok(None) => break,
                Err(_) => {
                    lost = true;
                    break;
                }
            }
        }
        let radio = second.as_ref().unwrap_or(&radio);
        match heard {
            Some(News::Source) => own = None,
            Some(News::Dial(hz)) => own = Some(hz),
            Some(News::Period {
                mode,
                start_ms,
                messages,
            }) if !lost => {
                let dial_hz = match own {
                    Some(hz) => hz.map_or(0, |hz| hz.round() as u64),
                    None => radio.dial(start_ms),
                };
                let period_s = mode.period_ms().div_ceil(1_000);
                let state = state(dial_hz, mode.id().to_uppercase(), period_s);
                let mut events = Vec::from_iter(news_of(&mut told, state));
                let decodes = messages.iter().map(|m| SuiteEvent::Decode {
                    decode: notice(m, mode, start_ms, dial_hz),
                });
                events.extend(decodes);
                lost = events.iter().any(|event| live.send(event).is_err());
            }
            Some(News::Text(_)) if !lost && named.is_some() => {
                let Some(named) = named else { continue };
                // The words began a while before the last of them.
                let (dial_hz, lower) = match own {
                    Some(hz) => (hz.map_or(0, |hz| hz.round() as u64), false),
                    None => (radio.dial(named.at_ms - CALLING_MS), radio.lower),
                };
                let state = state(dial_hz, named.mode.clone(), 0);
                let mut events = Vec::from_iter(news_of(&mut told, state));
                let decode = keyed(named, dial_hz, lower);
                events.push(SuiteEvent::Decode { decode });
                lost = events.iter().any(|event| live.send(event).is_err());
            }
            Some(News::Place(observation)) if !lost => {
                let observation = *observation;
                lost = live
                    .send(&SuiteEvent::MapObservation { observation })
                    .is_err();
            }
            _ => {}
        }
        if lost {
            session = None;
            retry_at = Instant::now() + RETRY;
            let why = Some("the station closed".to_string());
            say(why.clone());
            said = Some(why);
        }
    }
}

fn state(dial_hz: u64, mode: String, period_s: u32) -> DecoderState {
    DecoderState {
        program: fathomdigital_core::instance().title(SuitePeer::FathomDigital.as_str()),
        dial_hz,
        mode,
        period_s,
        ..DecoderState::default()
    }
}

/// `state`, when the station has not been told it.
fn news_of(told: &mut Option<DecoderState>, state: DecoderState) -> Option<SuiteEvent> {
    if told.as_ref() == Some(&state) {
        return None;
    }
    *told = Some(state.clone());
    Some(SuiteEvent::DecoderState { state })
}

fn keyed(named: Named, dial_hz: u64, lower: bool) -> DecodeNotice {
    let above = named.center_hz.max(0.0).round() as u64;
    DecodeNotice {
        event_id: new_event_id(),
        utc_ms: named.at_ms,
        program: fathomdigital_core::instance().title(SuitePeer::FathomDigital.as_str()),
        message: named.text,
        mode: named.mode,
        freq_hz: match dial_hz {
            0 => 0,
            dial if lower => dial.saturating_sub(above),
            dial => dial + above,
        },
        dial_hz,
        snr: named.snr_db.unwrap_or(0.0).round() as i32,
        call: named.call,
        to: named.to,
        ..DecodeNotice::default()
    }
}

fn notice(message: &Message, mode: FtMode, start_ms: i64, dial_hz: u64) -> DecodeNotice {
    let text = &message.text;
    DecodeNotice {
        event_id: new_event_id(),
        utc_ms: start_ms,
        program: fathomdigital_core::instance().title(SuitePeer::FathomDigital.as_str()),
        message: text.clone(),
        mode: mode.id().to_uppercase(),
        freq_hz: match dial_hz {
            0 => 0,
            dial => dial + message.freq_hz.max(0.0).round() as u64,
        },
        dial_hz,
        snr: message.snr_db.round() as i32,
        dt_ms: (message.dt_s * 1_000.0).round() as i32,
        call: wsjtx::sender_call(text).unwrap_or_default(),
        to: wsjtx::called_call(text).unwrap_or_default(),
        grid: wsjtx::message_grid(text).unwrap_or_default(),
        ..DecodeNotice::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathom_rig::rigctld::fake::FakeRigctld;
    use fathom_rig::{Backend, RigOptions};
    use fathom_stationd::{start, Config};
    use fathomdigital_modes::packet::stations::Stations;
    use fathomdigital_modes::packet::{Frame, Receiver};

    use crate::stations::news;

    fn period(start_ms: i64, texts: &[&str]) -> Heard {
        let message = |(id, text): (usize, &&str)| Message {
            id: id as u32,
            text: (*text).into(),
            snr_db: -12.4,
            dt_s: 0.25,
            freq_hz: 1_200.0,
            drift_hz: None,
            quality: 0.5,
            early: false,
            subtracted: false,
            guessed: false,
            focused: false,
            assumed: false,
            combined: false,
        };
        Heard::Period {
            mode: "ft8".into(),
            start_ms,
            width_hz: 50.0,
            messages: texts.iter().enumerate().map(message).collect(),
            left_out: false,
            early: false,
        }
    }

    #[test]
    fn messages_reach_the_others_with_the_radios_frequency() {
        let fake = FakeRigctld::start();
        let station = start(Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            rig: RigOptions {
                passive_rx: true,
                backend: Backend::Rigctld { addr: fake.addr() },
            },
            ..Config::default()
        })
        .unwrap();
        let who = Identity::new(SuitePeer::FathomLogger, "logger", "0");
        let StationLink::Live(mut logger) = fathom_client::connect(station.addr(), &who).unwrap()
        else {
            panic!("no station");
        };
        let (tell, said) = channel();
        let sharer = Sharer::start(station.addr(), move |why| {
            let _ = tell.send(why);
        });
        let wait = Duration::from_secs(5);
        assert_eq!(said.recv_timeout(wait).unwrap(), None);
        // Until the station has read the dial.
        thread::sleep(Duration::from_millis(1_500));
        let now = now_ms();
        sharer.hear(&period(
            now,
            &["CQ K1ABC FN31", "K1ABC <K1ABD> R-09", "TNX 73"],
        ));
        sharer.hear(&Heard::Retuned);
        // A receive stream has a dial of its own.
        sharer.hear(&Heard::Dial { hz: Some(7.074e6) });
        sharer.hear(&period(now + 15_000, &["CQ N0CALL"]));
        sharer.new_source();
        sharer.hear(&period(now + 30_000, &["CQ N0CALL"]));
        let (mut decodes, mut dials) = (Vec::new(), Vec::new());
        let end = Instant::now() + wait;
        while decodes.len() < 5 && Instant::now() < end {
            match logger.recv_timeout(POLL).unwrap() {
                Some(SuiteEvent::Decode { decode }) => decodes.push(decode),
                Some(SuiteEvent::DecoderState { state }) => dials.push(state.dial_hz),
                _ => {}
            }
        }
        let dial = fake.state().frequency;
        assert_eq!(dials, [dial, 7_074_000, dial]);
        let seen: Vec<_> = decodes
            .iter()
            .map(|d| (d.freq_hz, d.call.as_str(), d.to.as_str(), d.grid.as_str()))
            .collect();
        assert_eq!(
            seen,
            [
                (dial + 1_200, "K1ABC", "", "FN31"),
                (dial + 1_200, "K1ABD", "K1ABC", ""),
                (dial + 1_200, "", "", ""),
                (7_075_200, "N0CALL", "", ""),
                (dial + 1_200, "N0CALL", "", ""),
            ]
        );
        let first = &decodes[0];
        assert_eq!((first.utc_ms, first.snr, first.dt_ms), (now, -12, 250));
        assert_eq!(
            (first.mode.as_str(), first.program.as_str()),
            ("FT8", "fathomdigital")
        );
        // A station that calls in RTTY, below the dial in lower sideband.
        fake.state().mode = "LSB".into();
        thread::sleep(Duration::from_millis(1_500));
        sharer.hear(&Heard::Signal {
            id: 1,
            mode: "rtty-45".into(),
            center_hz: 2_210.0,
            width_hz: 215.0,
            snr_db: None,
            reversed: false,
        });
        for text in [
            "CQ CQ DE K1A",
            "BC K1ABC K\r\n",
            "CQ CQ DE K1ABC K1ABC K\r\n",
        ] {
            sharer.hear(&Heard::Text {
                id: 1,
                text: text.into(),
                at_ms: now_ms(),
            });
        }
        let (mut calls, mut modes) = (Vec::new(), Vec::new());
        let end = Instant::now() + Duration::from_secs(1);
        while Instant::now() < end {
            match logger.recv_timeout(POLL).unwrap() {
                Some(SuiteEvent::Decode { decode }) => calls.push(decode),
                Some(SuiteEvent::DecoderState { state }) => modes.push(state.mode),
                _ => {}
            }
        }
        assert_eq!((calls.len(), modes), (1, vec!["RTTY".to_string()]));
        assert_eq!(
            (calls[0].message.as_str(), calls[0].call.as_str()),
            ("CQ CQ DE K1ABC K1ABC", "K1ABC")
        );
        assert_eq!((calls[0].freq_hz, calls[0].dt_ms), (dial - 2_210, 0));

        // A position goes to the map, once.
        let frame = Frame::ui("K1ABC", "APZ001", &[], b"!4130.00N/07300.00W>").unwrap();
        let (mut frames, mut stations) = (Receiver::new(), Stations::new());
        for _ in 0..2 {
            let report = frames.frame(0, &frame.encode(), now_ms()).unwrap();
            thread::sleep(Duration::from_millis(5));
            sharer.hear(&Heard::Station(news(&mut stations, &report).unwrap()));
        }
        let mut places = Vec::new();
        let end = Instant::now() + Duration::from_secs(1);
        while Instant::now() < end {
            if let Some(SuiteEvent::MapObservation { observation }) =
                logger.recv_timeout(POLL).unwrap()
            {
                places.push(observation);
            }
        }
        assert_eq!(places.len(), 1);
        assert_eq!(
            (places[0].label.as_str(), places[0].lat),
            ("K1ABC", Some(41.5))
        );

        // The radio was only read.
        assert!(!fake
            .state()
            .commands
            .iter()
            .any(|c| c.starts_with(['F', 'M', 'T', 't'])));

        // A station that goes is named, and what is read meanwhile is lost.
        drop(logger);
        drop(station);
        assert!(said.recv_timeout(wait).unwrap().is_some());
    }

    #[test]
    fn what_the_second_dial_hears_has_its_frequency_or_none() {
        let fake = FakeRigctld::start();
        let station = start(Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            rig: RigOptions {
                passive_rx: true,
                backend: Backend::Rigctld { addr: fake.addr() },
            },
            ..Config::default()
        })
        .unwrap();
        let who = Identity::new(SuitePeer::FathomLogger, "logger", "0");
        let StationLink::Live(mut logger) = fathom_client::connect(station.addr(), &who).unwrap()
        else {
            panic!("no station");
        };
        let (tell, said) = channel();
        let sharer = Sharer::start(station.addr(), move |why| {
            let _ = tell.send(why);
        });
        assert_eq!(said.recv_timeout(Duration::from_secs(5)).unwrap(), None);
        thread::sleep(Duration::from_millis(1_500));
        let (first, now) = (fake.state().frequency, now_ms());
        let other = |hz| Some(OtherDial { hz, lower: false });
        let mut dials = Vec::new();
        for second in [other(0), other(7_040_000), other(7_074_000), None] {
            sharer.second(second);
            sharer.hear(&period(now - 15_000, &["CQ K1ABC FN31"]));
            let end = Instant::now() + Duration::from_secs(5);
            loop {
                assert!(Instant::now() < end);
                if let Some(SuiteEvent::Decode { decode }) = logger.recv_timeout(POLL).unwrap() {
                    dials.push(decode.dial_hz);
                    break;
                }
            }
        }
        // It moved in the middle of the third period.
        assert_eq!(dials, [0, 7_040_000, 0, first]);
    }

    #[test]
    fn a_dial_that_moved_in_the_period_is_not_used() {
        let mut radio = Radio::default();
        assert_eq!(radio.dial(1), 0);
        let mut state = |hz: u64| {
            let snapshot = fathom_ipc::RigSnapshot {
                freq_hz: hz,
                ..Default::default()
            };
            radio.hear(&SuiteEvent::RigState { snapshot });
            (radio.dial(now_ms() - 15_000), radio.dial(now_ms() + 1))
        };
        assert_eq!(state(14_074_000), (14_074_000, 14_074_000));
        assert_eq!(state(7_074_000), (0, 7_074_000));
    }
}
