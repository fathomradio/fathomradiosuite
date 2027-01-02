//! Confirmed spots on the suite station bus.
//!
//! When `fathom-stationd` answers on loopback, each confirmed spot goes out
//! as a `Spot` event so the logger and the other suite apps can show it.
//! When nothing answers, spots are dropped and the listener carries on; the
//! station is tried again after [`RETRY`]. The bus is loopback only, so
//! nothing here leaves the computer.
//!
//! [`StationSpots::following`] also hears which contest the logger is in. In an
//! unassisted entry no spot leaves the program and none may be shown.
//!
//! [`send_pick`] asks FathomLogger to open one contact the operator picked.

use std::net::SocketAddr;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use fathom_client::{Identity, Session, StationAt, StationLink, SuiteEvent, SuitePeer};
use fathom_core::{SkimQuality, Spot};
pub use fathom_ipc::BandMarker;
use fathom_ipc::{
    new_event_id, utc_now_ms, ActivityNotice, ApiVersion, BandMarkers, ContestState, DraftRequest,
    Selection, SpotNotice,
};

/// The station's default loopback address, `127.0.0.1:7311`.
#[must_use]
pub fn default_addr() -> SocketAddr {
    fathom_client::default_addr()
}

/// How long to wait before trying an absent station again.
pub const RETRY: Duration = Duration::from_secs(30);

/// The same for a program that has to hear the logger's contest soon.
const FOLLOW_RETRY: Duration = Duration::from_secs(5);

/// The logger repeats its contest every 5 seconds. After this long it is gone.
const LOGGER_SILENT: Duration = Duration::from_secs(16);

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
    tx: SyncSender<Say>,
    contest: Contest,
    marks: Marks,
    picked: Elsewhere,
}

/// What goes on the bus.
enum Say {
    Spot(Box<SpotNotice>),
    Picked(Selection),
    Activity(ActivityNotice),
}

/// The station picked last in another app.
type Elsewhere = Arc<Mutex<Option<Picked>>>;

/// A station that the operator picked in another app of the suite.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Picked {
    pub call: String,
    /// The app that says so.
    pub app: String,
    /// Tells two picks of one station apart.
    pub at_ms: i64,
}

/// What the logger said last, and when.
type Contest = Arc<Mutex<Option<(ContestState, Instant)>>>;

/// The stations the logger listed last, and when.
type Marks = Arc<Mutex<Option<(Vec<BandMarker>, Instant)>>>;

fn lock<T>(heard: &Mutex<T>) -> MutexGuard<'_, T> {
    heard.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The logger's contest, for the page. It is no leave to send.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct ContestView {
    /// ADIF's name for the contest, or empty.
    pub contest: String,
    /// The operator enters without a CW decoder and without spots.
    pub unassisted: bool,
    /// The logger has not spoken for a while, so it may have stopped.
    pub silent: bool,
}

impl StationSpots {
    /// Start the publisher for the station at `addr`, which must be
    /// loopback. Nothing is opened until the first spot.
    #[must_use]
    pub fn start(at: impl Into<StationAt>) -> Self {
        Self::spawn(at.into(), None)
    }

    /// The same, but connected from the start, to hear the logger's contest.
    #[must_use]
    pub fn following(at: impl Into<StationAt>) -> Self {
        Self::spawn(at.into(), Some(FOLLOW_RETRY))
    }

    fn spawn(at: StationAt, follow: Option<Duration>) -> Self {
        let (tx, rx) = mpsc::sync_channel(QUEUE);
        let contest = Contest::default();
        let marks = Marks::default();
        let picked = Elsewhere::default();
        let heard = (
            Arc::clone(&contest),
            Arc::clone(&marks),
            Arc::clone(&picked),
        );
        let _ = thread::Builder::new()
            .name("station-spots".into())
            .spawn(move || run(&at, &rx, follow, &heard));
        Self {
            tx,
            contest,
            marks,
            picked,
        }
    }

    /// The logger's contest. It stays after the logger went silent, so that a
    /// crash there does not end an unassisted entry.
    #[must_use]
    pub fn contest(&self) -> ContestView {
        lock(&self.contest)
            .as_ref()
            .map_or_else(ContestView::default, |(state, at)| ContestView {
                contest: state.contest.clone(),
                unassisted: state.unassisted,
                silent: at.elapsed() >= LOGGER_SILENT,
            })
    }

    /// The stations to mark on the waterfall. None in an unassisted entry, and
    /// none once the logger went silent.
    #[must_use]
    pub fn markers(&self) -> Vec<BandMarker> {
        if self.contest().unassisted {
            return Vec::new();
        }
        let over = Duration::from_millis(BandMarkers::OVER_MS);
        lock(&self.marks)
            .as_ref()
            .filter(|(_, at)| at.elapsed() < over)
            .map_or_else(Vec::new, |(markers, _)| markers.clone())
    }

    /// The station picked last in another app. None in an unassisted entry.
    #[must_use]
    pub fn picked_elsewhere(&self) -> Option<Picked> {
        if self.contest().unassisted {
            return None;
        }
        lock(&self.picked).clone()
    }

    /// Tell the other apps which station the operator picked here. Without a
    /// station nobody hears it.
    pub fn say_picked(&self, call: &str, freq_hz: Option<u64>) {
        let selection = Selection {
            call: call.trim().to_ascii_uppercase(),
            freq_hz,
            mode: "CW".into(),
            ..Selection::default()
        };
        if selection.problem().is_none() {
            let _ = self.tx.try_send(Say::Picked(selection));
        }
    }

    /// Add a line to the station's list of what happened. Without a station
    /// nobody hears it, and it is not sent later.
    pub fn say_activity(
        &self,
        kind: &str,
        state: &str,
        text: &str,
        call: &str,
        freq_hz: Option<u64>,
    ) {
        let activity = ActivityNotice {
            event_id: new_event_id(),
            kind: kind.into(),
            state: state.into(),
            text: text
                .chars()
                .filter(|c| !c.is_control())
                .take(ActivityNotice::MAX_TEXT)
                .collect(),
            call: call.trim().to_ascii_uppercase(),
            utc_ms: utc_now_ms(),
            freq_hz,
            source: "fathomcw".into(),
        };
        if activity.problem().is_none() {
            let _ = self.tx.try_send(Say::Activity(activity));
        }
    }

    /// The operator wants spots again although the logger never said so.
    ///
    /// # Errors
    ///
    /// The logger is there, so the switch in it decides.
    pub fn show_again(&self) -> Result<(), String> {
        if self.contest().silent {
            *lock(&self.contest) = None;
            Ok(())
        } else {
            Err("Switch Unassisted off in FathomLogger".into())
        }
    }

    /// Queue the spots that may go on the bus. Spots are dropped when the
    /// queue is full. Each one is a new observation, so it gets a fresh event
    /// id and the time it was offered (station API 1.2); a logger that sees
    /// the same notice again after a reconnect stores it once.
    pub fn offer(&self, spots: &[Spot]) {
        if self.contest().unassisted {
            return;
        }
        for mut spot in spots.iter().filter_map(notice) {
            spot.event_id = new_event_id();
            spot.utc_ms = Some(utc_now_ms());
            if let Err(TrySendError::Disconnected(_)) = self.tx.try_send(Say::Spot(Box::new(spot)))
            {
                return;
            }
        }
    }
}

/// A station the operator picked to log.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pick {
    pub call: String,
    /// Its frequency on the air, in hertz.
    pub rf_hz: f64,
    /// UTC milliseconds since 1970 when it was heard.
    #[serde(default)]
    pub heard_ms: Option<i64>,
    /// The copy it came from.
    #[serde(default)]
    pub copy: String,
}

/// How long the station may take over each answer.
const ANSWER: Duration = Duration::from_secs(2);

/// Ask FathomLogger, through the station at `addr`, to open `pick` for
/// review. Nothing is logged until the operator saves it there. Blocks for
/// up to about four seconds, and the station must be on loopback.
///
/// # Errors
///
/// Words for the operator: no station or logger is running, either is too
/// old, or the pick cannot be logged.
pub fn send_pick(at: impl Into<StationAt>, pick: &Pick) -> Result<(), String> {
    let hz = pick.rf_hz.round();
    if !hz.is_finite() || hz < 1.0 {
        return Err("That station has no frequency.".into());
    }
    let printed: String = pick
        .copy
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    // The end of the copy: the newest words name the station.
    let skip = printed
        .chars()
        .count()
        .saturating_sub(DraftRequest::MAX_NOTE);
    let request = DraftRequest {
        request_id: new_event_id(),
        call: pick.call.trim().to_ascii_uppercase(),
        freq_hz: hz as u64,
        mode: "CW".into(),
        utc_ms: pick.heard_ms,
        note: printed.chars().skip(skip).collect(),
        ..DraftRequest::default()
    };
    if let Some(problem) = request.problem() {
        return Err(format!("That cannot go to the logger: {problem}."));
    }
    let lost = |err: std::io::Error| format!("The station service did not answer: {err}.");
    let mut session = match fathom_client::connect(at, &identity()).map_err(lost)? {
        StationLink::Live(session) => session,
        StationLink::Standalone { .. } => {
            return Err(
                "The station service is not running, so the logger cannot be reached.".into(),
            )
        }
    };
    if !session.peer_api().supports(ApiVersion::DRAFTS) {
        return Err("The station service is too old to reach the logger. Update it.".into());
    }
    let report = session.report(ANSWER).map_err(lost)?;
    let mut loggers = report
        .clients
        .iter()
        .filter(|c| c.peer == SuitePeer::FathomLogger)
        .peekable();
    if loggers.peek().is_none() {
        return Err("FathomLogger is not running.".into());
    }
    if !loggers.any(|c| c.api.supports(ApiVersion::DRAFTS)) {
        return Err("FathomLogger is too old to open a contact from here. Update it.".into());
    }
    let id = request.request_id.clone();
    session
        .send(&SuiteEvent::DraftRequest { request })
        .map_err(lost)?;
    // The station relays the request to every client, this one included.
    let until = Instant::now() + ANSWER;
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match session.recv_timeout(left).map_err(lost)? {
            Some(SuiteEvent::DraftRequest { request }) if request.request_id == id => {
                return Ok(());
            }
            Some(SuiteEvent::Fault { text }) => {
                return Err(format!("The station refused: {text}."))
            }
            _ => {}
        }
    }
    Err("The station service did not confirm it. Check the logger.".into())
}

fn run(
    at: &StationAt,
    rx: &Receiver<Say>,
    follow: Option<Duration>,
    heard: &(Contest, Marks, Elsewhere),
) {
    let who = identity();
    let retry = follow.unwrap_or(RETRY);
    let mut session: Option<Session> = None;
    let mut radio = at.name();
    let mut retry_at = Instant::now();
    loop {
        let say = match rx.recv_timeout(TICK) {
            Ok(say) => Some(say),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if at.name() != radio {
            radio = at.name();
            session = None;
            retry_at = Instant::now();
        }
        if let Some(live) = session.as_mut() {
            if read_all(live, heard).is_err() {
                session = None;
                retry_at = Instant::now() + retry;
            }
        }
        if !matches!(say, Some(Say::Spot(_))) && session.is_none() && follow.is_none() {
            continue;
        }
        if session.is_none() && Instant::now() >= retry_at {
            match fathom_client::connect(at.clone(), &who) {
                Ok(StationLink::Live(live)) => {
                    log::info!("station bus: publishing spots");
                    session = Some(live);
                }
                Ok(StationLink::Standalone { reason }) => {
                    log::debug!("station bus: {reason}");
                    retry_at = Instant::now() + retry;
                }
                Err(err) => {
                    log::warn!("station bus: {err}");
                    retry_at = Instant::now() + retry;
                }
            }
        }
        if let (Some(live), Some(say)) = (session.as_mut(), say) {
            let event = match say {
                Say::Spot(spot) => SuiteEvent::Spot { spot: *spot },
                Say::Picked(_) if !live.peer_api().supports(ApiVersion::SELECTIONS) => continue,
                Say::Activity(_) if !live.peer_api().supports(ApiVersion::ACTIVITY) => continue,
                Say::Activity(activity) => SuiteEvent::Activity { activity },
                Say::Picked(selection) => SuiteEvent::StationSelected { selection },
            };
            if live.send(&event).is_err() {
                session = None;
                retry_at = Instant::now() + retry;
            }
        }
    }
}

/// Read what the station broadcast to us: the logger's contest and stations,
/// and what was picked in another app.
fn read_all(
    session: &mut Session,
    (contest, marks, picked): &(Contest, Marks, Elsewhere),
) -> std::io::Result<()> {
    while let Some(event) = session.recv_timeout(Duration::from_millis(1))? {
        match event {
            SuiteEvent::ContestState { state } => {
                *lock(contest) = Some((state, Instant::now()));
            }
            SuiteEvent::BandMarkers { list } => {
                *lock(marks) = Some((list.markers, Instant::now()));
            }
            SuiteEvent::StationSelected { selection } if selection.problem().is_none() => {
                *lock(picked) = Some(Picked {
                    call: selection.call.to_ascii_uppercase(),
                    app: selection.client,
                    at_ms: utc_now_ms(),
                });
            }
            _ => {}
        }
    }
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

    fn logger(addr: SocketAddr) -> Session {
        let who = Identity::new(SuitePeer::FathomLogger, "fathomlogger", "0.1.0");
        let Ok(StationLink::Live(session)) = fathom_client::connect(addr, &who) else {
            panic!("no station");
        };
        session
    }

    #[test]
    fn an_unassisted_entry_holds_spots_back() {
        let station = fathom_stationd::start(fathom_stationd::Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            ..fathom_stationd::Config::default()
        })
        .unwrap();
        let spots = StationSpots::following(station.addr());
        let mut log = logger(station.addr());
        let mut tell = |unassisted: bool| {
            let state = ContestState {
                contest: "CQ-WW-CW".into(),
                unassisted,
                ..ContestState::default()
            };
            // Nothing of it is kept in the station, so it is said until heard.
            let until = Instant::now() + Duration::from_secs(8);
            while spots.contest().unassisted != unassisted || spots.contest().contest.is_empty() {
                assert!(Instant::now() < until, "the contest was not heard");
                let state = state.clone();
                log.send(&SuiteEvent::ContestState { state }).unwrap();
                thread::sleep(Duration::from_millis(200));
            }
            log.recv_timeout(Duration::from_millis(50)).unwrap();
            spots.offer(&[spot("K1AMXT")]);
            let until = Instant::now() + Duration::from_millis(1_500);
            while Instant::now() < until {
                if let Some(SuiteEvent::Spot { .. }) =
                    log.recv_timeout(Duration::from_millis(100)).unwrap()
                {
                    return true;
                }
            }
            false
        };
        assert!(!tell(true), "a spot left the program");
        assert!(tell(false));
        assert!(spots.show_again().is_err(), "the logger is there");
        // A logger that went away does not bring the spots back by itself.
        let long_ago = Instant::now().checked_sub(LOGGER_SILENT).unwrap();
        *lock(&spots.contest) = Some((
            ContestState {
                unassisted: true,
                ..ContestState::default()
            },
            long_ago,
        ));
        assert!(spots.contest().unassisted && spots.contest().silent);
        spots.show_again().unwrap();
        assert!(!spots.contest().unassisted);
    }

    #[test]
    fn the_loggers_stations_are_marked_while_it_says_so() {
        let station = fathom_stationd::start(fathom_stationd::Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            ..fathom_stationd::Config::default()
        })
        .unwrap();
        let spots = StationSpots::following(station.addr());
        assert!(spots.markers().is_empty());
        let mut log = logger(station.addr());
        let marker = BandMarker {
            call: "K1ABC".into(),
            freq_hz: 14_025_000,
            sources: vec!["rbn".into()],
            ..BandMarker::default()
        };
        let until = Instant::now() + Duration::from_secs(8);
        while spots.markers().is_empty() {
            assert!(Instant::now() < until, "the list was not heard");
            let list = BandMarkers {
                markers: vec![marker.clone()],
                ..BandMarkers::default()
            };
            log.send(&SuiteEvent::BandMarkers { list }).unwrap();
            thread::sleep(Duration::from_millis(200));
        }
        assert_eq!(spots.markers(), std::slice::from_ref(&marker));
        *lock(&spots.contest) = Some((
            ContestState {
                unassisted: true,
                ..ContestState::default()
            },
            Instant::now(),
        ));
        assert!(spots.markers().is_empty(), "unassisted");
        *lock(&spots.contest) = None;
        let long_ago = Instant::now()
            .checked_sub(Duration::from_millis(BandMarkers::OVER_MS))
            .unwrap();
        *lock(&spots.marks) = Some((vec![marker], long_ago));
        assert!(spots.markers().is_empty(), "the logger went away");
    }

    #[test]
    fn a_picked_station_is_told_both_ways_but_not_in_an_unassisted_entry() {
        let station = fathom_stationd::start(fathom_stationd::Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            ..fathom_stationd::Config::default()
        })
        .unwrap();
        let spots = StationSpots::following(station.addr());
        let mut log = logger(station.addr());
        let until = Instant::now() + Duration::from_secs(8);
        while spots.picked_elsewhere().is_none() {
            assert!(Instant::now() < until, "the pick was not heard");
            let selection = Selection {
                call: "k1amxt".into(),
                ..Selection::default()
            };
            log.send(&SuiteEvent::StationSelected { selection })
                .unwrap();
            thread::sleep(Duration::from_millis(200));
        }
        assert_eq!(spots.picked_elsewhere().unwrap().call, "K1AMXT");
        spots.say_picked("not a call", None);
        spots.say_picked("k1amxr", Some(7_030_100));
        let said = loop {
            assert!(Instant::now() < until, "the pick was not told");
            if let Some(SuiteEvent::StationSelected { selection }) =
                log.recv_timeout(Duration::from_millis(100)).unwrap()
            {
                break selection;
            }
        };
        assert_eq!((&*said.call, said.freq_hz), ("K1AMXR", Some(7_030_100)));
        spots.say_activity("Watch!", "heard", "x", "", None);
        spots.say_activity("watch", "heard", "K1AMXR\n heard", "k1amxr", None);
        let line = loop {
            assert!(Instant::now() < until, "the line was not told");
            if let Some(SuiteEvent::Activity { activity }) =
                log.recv_timeout(Duration::from_millis(100)).unwrap()
            {
                break activity;
            }
        };
        assert_eq!((&*line.text, &*line.call), ("K1AMXR heard", "K1AMXR"));
        *lock(&spots.contest) = Some((
            ContestState {
                unassisted: true,
                ..ContestState::default()
            },
            Instant::now(),
        ));
        assert_eq!(spots.picked_elsewhere(), None);
    }

    #[test]
    fn a_pick_reaches_the_logger_through_a_real_station() {
        let station = fathom_stationd::start(fathom_stationd::Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            ..fathom_stationd::Config::default()
        })
        .unwrap();
        let addr = station.addr();
        let pick = Pick {
            call: " k1abc ".into(),
            rf_hz: 7_030_100.4,
            heard_ms: Some(1_760_000_000_000),
            copy: format!("{}\nCQ DE K1ABC", "E ".repeat(150)),
        };
        let err = send_pick(addr, &pick).unwrap_err();
        assert!(err.contains("FathomLogger is not running"), "{err}");

        let mut log = logger(addr);
        send_pick(addr, &pick).unwrap();
        let got = loop {
            match log.recv_timeout(Duration::from_secs(5)).unwrap() {
                Some(SuiteEvent::DraftRequest { request }) => break request,
                Some(SuiteEvent::QsoLogged { .. }) | None => panic!("no draft"),
                Some(_) => {}
            }
        };
        assert_eq!(
            (got.call.as_str(), got.freq_hz, got.mode.as_str()),
            ("K1ABC", 7_030_100, "CW")
        );
        assert_eq!(
            (got.utc_ms, got.client.as_str()),
            (pick.heard_ms, "fathomcw")
        );
        assert!(got.note.ends_with(" CQ DE K1ABC") && got.note.len() == 200);

        for (call, rf_hz) in [("K1 ABC", 7e6), ("K1ABC", f64::NAN)] {
            let bad = Pick {
                call: call.into(),
                rf_hz,
                ..pick.clone()
            };
            assert!(send_pick(addr, &bad).is_err());
        }
    }

    #[test]
    fn a_pick_without_a_station_says_so() {
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = free.local_addr().unwrap();
        drop(free);
        let pick = Pick {
            call: "K1ABC".into(),
            rf_hz: 7e6,
            heard_ms: None,
            copy: String::new(),
        };
        assert!(send_pick(addr, &pick).unwrap_err().contains("not running"));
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
