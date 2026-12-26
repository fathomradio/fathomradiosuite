//! `fathomsdr hunt`: hear at which of the logger's stations there is a signal.
//!
//! It takes the list that the logger sends to every app, listens at all of
//! them at once and tells the station what it hears. It only receives: it
//! tunes and keys nothing, and what it says is no spot.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathom_ipc::{
    ApiVersion, BandMarker, BandMarkers, ConnectOptions, Session, SignalAt, SignalsHeard,
    StationLink, SuiteEvent, SuitePeer,
};
use fathomsdr_core::{Found, Hunt, Wanted};

use crate::live::{self, Input};
use crate::{split_flags, tell, USAGE};

const ANSWER: Duration = Duration::from_secs(3);
const POLL: Duration = Duration::from_millis(50);
const RETRY: Duration = Duration::from_secs(2);
const TELL: Duration = Duration::from_millis(SignalsHeard::REPEAT_MS);
const OVER: Duration = Duration::from_millis(BandMarkers::OVER_MS);
/// Receivers need a moment after the own transmitter went off.
const RECOVER: Duration = Duration::from_millis(500);

/// What the station said, and what it is to be told.
#[derive(Default)]
struct Shared {
    markers: Vec<BandMarker>,
    /// When the logger sent them.
    at: Option<Instant>,
    /// The radio transmits.
    keyed: bool,
    /// When it stopped.
    unkeyed: Option<Instant>,
    tell: Option<SignalsHeard>,
}

impl Shared {
    fn hear(&mut self, event: SuiteEvent, now: Instant) {
        match event {
            SuiteEvent::BandMarkers { list } => {
                self.markers = list.markers;
                self.at = Some(now);
            }
            SuiteEvent::PttState { keyed, .. } | SuiteEvent::RadioKeyed { on: keyed } => {
                if self.keyed && !keyed {
                    self.unkeyed = Some(now);
                }
                self.keyed = keyed;
            }
            _ => {}
        }
    }

    /// The stations to listen for. None after the logger fell silent.
    fn wanted(&self, now: Instant) -> &[BandMarker] {
        let fresh = |at: &Instant| now.saturating_duration_since(*at) < OVER;
        if self.at.as_ref().is_some_and(fresh) {
            &self.markers
        } else {
            &[]
        }
    }

    /// What comes in now is the own transmitter.
    fn deaf(&self, now: Instant) -> bool {
        let just = |at: Instant| now.saturating_duration_since(at) < RECOVER;
        self.keyed || self.unkeyed.is_some_and(just)
    }
}

type Board = Arc<Mutex<Shared>>;

fn lock(board: &Board) -> MutexGuard<'_, Shared> {
    board.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Talks with the station until it is dropped.
struct Link {
    board: Board,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Link {
    fn open(addr: SocketAddr) -> Result<Self, String> {
        let first = connect(addr)?;
        let board = Board::default();
        let stop = Arc::new(AtomicBool::new(false));
        let (theirs, over) = (Arc::clone(&board), Arc::clone(&stop));
        let thread = thread::spawn(move || run(addr, first, &theirs, &over));
        Ok(Self {
            board,
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn connect(addr: SocketAddr) -> Result<Session, String> {
    let link = fathom_ipc::open(&ConnectOptions {
        addr,
        peer: SuitePeer::FathomSdr,
        version: env!("CARGO_PKG_VERSION").into(),
        // Each receiver has its own, so that two do not replace each other.
        client: format!("fathomsdr-hunt-{}", std::process::id()),
        timeout: ANSWER,
    })
    .map_err(|e| e.to_string())?;
    match link {
        StationLink::Live(session) if session.peer_api().supports(ApiVersion::SIGNALS) => {
            Ok(session)
        }
        StationLink::Live(_) => Err(format!("the station at {addr} is too old for this")),
        StationLink::Standalone { reason } => {
            Err(format!("no station tells what to listen for: {reason}"))
        }
    }
}

fn run(addr: SocketAddr, first: Session, board: &Board, stop: &AtomicBool) {
    let mut session = Some(first);
    while !stop.load(Ordering::Relaxed) {
        let Some(live) = &mut session else {
            thread::sleep(RETRY);
            if let Ok(again) = connect(addr) {
                eprintln!("the station is back");
                session = Some(again);
            }
            continue;
        };
        let told = lock(board).tell.take();
        let sent = told.is_none_or(|heard| live.send(&SuiteEvent::SignalsHeard { heard }).is_ok());
        match live.recv_timeout(POLL) {
            Ok(event) if sent => {
                if let Some(event) = event {
                    lock(board).hear(event, Instant::now());
                }
            }
            _ => {
                eprintln!("the station closed. Waiting for it");
                *lock(board) = Shared::default();
                session = None;
            }
        }
    }
}

/// What to say of `found`, which was heard between `low` and `high`.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn report(found: &[Found], (low, high): (f64, f64), label: &str) -> SignalsHeard {
    let signals = found.iter().take(SignalsHeard::MAX).map(|f| SignalAt {
        freq_hz: f.wanted.freq_hz as u64,
        mode: f.wanted.mode.clone(),
        snr_db: f.snr_db.map(|db| (db * 10.0).round() as f32 / 10.0),
    });
    SignalsHeard {
        low_hz: low.max(1.0) as u64,
        high_hz: high.ceil() as u64,
        signals: signals.collect(),
        label: label.into(),
        client: String::new(),
    }
}

#[allow(clippy::cast_precision_loss)]
fn wanted(marker: &BandMarker) -> Wanted {
    Wanted {
        freq_hz: marker.freq_hz as f64,
        mode: marker.mode.clone(),
    }
}

/// `fathomsdr hunt live:NAME RECEIVER OPTIONS`.
pub fn hunt(from: &str, args: &[String]) -> Result<(), String> {
    let known = [&live::OPTIONS[..], &["--station", "--as"]].concat();
    let (positional, mut flags) = split_flags(args, &known, &[])?;
    if !positional.is_empty() {
        return Err(USAGE.into());
    }
    let usual = SocketAddr::from((Ipv4Addr::LOCALHOST, fathom_ipc::DEFAULT_PORT));
    let station = tell::station_option(&mut flags)?.unwrap_or(usual);
    let mut label = String::from("FathomSDR");
    for (_, value) in flags.extract_if(.., |(flag, _)| *flag == "--as") {
        label = value.unwrap_or_default().trim().to_string();
        if label.is_empty() || label.chars().count() > SignalsHeard::MAX_LABEL {
            return Err("--as needs a name of at most 40 characters".into());
        }
    }
    let input = Input::open(from, None, &mut flags)?;
    if !input.is_live() {
        return Err("hunt needs a receiver that runs now, such as live:sound".into());
    }
    let mut hunt = Hunt::new(input.sample_rate()).ok_or("this rate cannot be used")?;
    let link = Link::open(station)?;
    eprintln!("listening for the stations that FathomLogger lists. Ctrl+C ends it");
    let mut next = Instant::now() + TELL;
    let mut heard: HashMap<(u64, String), bool> = HashMap::new();
    for block in input.blocks("") {
        let block = block?;
        let now = Instant::now();
        let deaf = {
            let board = lock(&link.board);
            hunt.want(board.wanted(now).iter().map(wanted).collect());
            board.deaf(now)
        };
        if deaf || block.clipped > 0 {
            hunt.skip();
        } else {
            hunt.push(&block);
        }
        if now < next {
            continue;
        }
        next = now + TELL;
        // While it is deaf nothing is said, and what was said goes stale.
        let Some(range) = hunt.range().filter(|_| !deaf) else {
            continue;
        };
        let found = hunt.found();
        let mut board = lock(&link.board);
        changes(&found, board.wanted(now), &mut heard);
        board.tell = Some(report(&found, range, &label));
    }
    Ok(())
}

/// A line for each station where a signal came up or went.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn changes(found: &[Found], markers: &[BandMarker], before: &mut HashMap<(u64, String), bool>) {
    let key = |f: &Found| (f.wanted.freq_hz as u64, f.wanted.mode.clone());
    before.retain(|at, _| found.iter().any(|f| key(f) == *at));
    for f in found {
        let at = key(f);
        let was = before.insert(at.clone(), f.snr_db.is_some());
        if was.unwrap_or(false) == f.snr_db.is_some() {
            continue;
        }
        let calls: Vec<&str> = markers
            .iter()
            .filter(|m| (m.freq_hz, &m.mode) == (at.0, &at.1))
            .map(|m| m.call.as_str())
            .collect();
        let what = match f.snr_db {
            Some(db) => format!("a signal, {db:.0} dB"),
            None => "nothing any more".into(),
        };
        println!(
            "{:.3} kHz {} | {what} | listed: {}",
            f.wanted.freq_hz / 1e3,
            at.1,
            calls.join(", ")
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_listens_only_while_the_logger_speaks_and_the_radio_receives() {
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        let mut shared = Shared::default();
        assert!(shared.wanted(start).is_empty() && !shared.deaf(start));
        let marker = BandMarker {
            call: "K1ABC".into(),
            freq_hz: 14_025_000,
            ..BandMarker::default()
        };
        let list = BandMarkers {
            markers: vec![marker],
            ..BandMarkers::default()
        };
        shared.hear(SuiteEvent::BandMarkers { list }, start);
        assert_eq!(shared.wanted(after(14_000)).len(), 1);
        assert!(shared.wanted(after(15_000)).is_empty());
        let keyed = |keyed| SuiteEvent::PttState {
            client: "cw".into(),
            lease: 1,
            keyed,
        };
        shared.hear(keyed(true), after(1_000));
        assert!(shared.deaf(after(9_000)));
        shared.hear(keyed(false), after(9_000));
        assert!(shared.deaf(after(9_400)) && !shared.deaf(after(9_600)));
    }

    #[test]
    fn what_is_said_passes_the_station() {
        let found = [(14_025_000.0, Some(12.34)), (14_030_000.0, None)].map(|(freq_hz, snr_db)| {
            let mode = "CW".into();
            Found {
                wanted: Wanted { freq_hz, mode },
                snr_db,
            }
        });
        let said = report(&found, (14_006_400.0, 14_093_600.0), "Loop");
        assert_eq!(said.problem(), None);
        assert_eq!(said.signals[0].snr_db, Some(12.3));
        assert_eq!(said.signals[1].snr_db, None);
        assert_eq!((said.low_hz, said.label.as_str()), (14_006_400, "Loop"));
    }
}
