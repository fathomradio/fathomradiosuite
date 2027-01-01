// SPDX-License-Identifier: GPL-2.0-or-later

//! The station panel: a page the station serves to a browser on this computer.
//!
//! It shows the station's own diagnostics report. The operator answers a
//! tracking lease here, lets the antenna turn for a pointing request, and can
//! see the exact position of a GPS receiver after a press, and can
//! stop transmitting: that ends the transmit
//! lease and refuses every new one until the operator allows them again.
//! It can start another station from a saved setup, never armed, and stop this
//! one, which unkeys first.
//! It can start this station again with another radio, receive only.
//! It can correct this computer's clock, after the system's password prompt.
//! It can exchange the radio's two dials when the operator named the second,
//! tune to a kept frequency, step through them, set the clarifier and choose
//! an antenna, and write the rules that do so by band and mode. It can switch
//! the radio's tuner and put the amplifier in the line. Nothing else here
//! tunes, and nothing can key the radio or open an audio device. It binds to
//! loopback and answers only a request addressed to loopback, so a website
//! that points its own name at this computer gets nothing, and an answer must
//! come from this page itself.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathom_ipc::{StationIdentity, StationReport};
use fathom_stream::Named;

use crate::apps;
use crate::clock::ClockState;
use crate::connect::{self, Restart, Wanted};
use crate::correct::{Corrections, Shown};
use crate::decoders;
use crate::memories::{self, Memory, Scan};
use crate::place::Exact;
use crate::pointing::Wish;
use crate::radios::{RadiosBoard, RadiosChange};
use crate::rules::{self, Rules};
use crate::scope::ScopeBoard;
use crate::tracking::Answer;
use crate::{owner, setups, signal};

/// How often the station hands over a new report.
pub(crate) const REFRESH: Duration = Duration::from_millis(500);
/// A whole request must arrive within this long.
const PATIENCE: Duration = Duration::from_secs(2);
/// How long a station that stops waits for answers it has begun.
const LAST_ANSWERS: Duration = Duration::from_millis(500);
const MAX_REQUEST: usize = 8 * 1024;
const MAX_BODY: usize = 2 * 1024;
/// Answers that may wait for the station's loop.
const MAX_ANSWERS: usize = 8;
/// A browser opens spare connections and holds them for a while, so two or
/// three open pages need many more than they use.
const MAX_CONNECTIONS: usize = 32;
/// The page asks once a second. A hidden one may ask less often.
const WATCHED: Duration = Duration::from_secs(5);

const PAGE: &str = include_str!("panel/index.html");
const SCRIPT: &str = include_str!("panel/panel.js");
const STYLE: &str = include_str!("panel/panel.css");

/// What the panel and the station's loop pass each other.
#[derive(Default)]
pub(crate) struct Board {
    /// The newest report and when it was made.
    report: Mutex<Option<(Instant, StationReport)>>,
    answers: Mutex<Vec<Click>>,
    wishes: Mutex<Vec<Press>>,
    /// The operator stopped transmitting.
    tx_stopped: AtomicBool,
    /// Where the receiver's position is read from, only when it is asked for.
    clock: OnceLock<Arc<Mutex<ClockState>>>,
    /// The other radios of this computer.
    radios: OnceLock<RadiosBoard>,
    /// The operator's saved setups.
    setups: OnceLock<PathBuf>,
    /// How the station can start again with another radio.
    restart: OnceLock<Restart>,
    /// The setup it is to start again with.
    chosen: Mutex<Option<String>>,
    /// Where the operator's callsign, grid and height are kept.
    identity: OnceLock<PathBuf>,
    /// The operator wants the radio's two dials exchanged.
    swap: AtomicBool,
    /// The operator pressed Follow again, or Pause.
    follow: Mutex<Option<bool>>,
    /// Where the operator's frequencies are kept.
    memories: OnceLock<PathBuf>,
    orders: Mutex<Vec<Order>>,
    /// The operator's rules for this radio.
    rules: OnceLock<Arc<Rules>>,
    /// The radio's band scope, when it is read.
    scope: OnceLock<Arc<ScopeBoard>>,
    beside: Mutex<Beside>,
    corrections: Corrections,
    /// Where the streams of this computer are listed.
    streams: OnceLock<PathBuf>,
    /// Apps that are somewhere else than usual.
    apps: OnceLock<Vec<apps::Place>>,
    /// The list of the apps' recordings.
    recordings: OnceLock<PathBuf>,
    /// When the page last asked for the report.
    looked: Mutex<Option<Instant>>,
}

/// The position on the page. It is in no report.
#[derive(serde::Serialize)]
struct Position {
    #[serde(flatten)]
    exact: Exact,
    grid: String,
    age_ms: u64,
}

/// The page asks for the position, as the operator pressed Show.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Look {
    #[serde(rename = "do")]
    _wants: Showing,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Showing {
    Show,
}

/// What the operator answered, and to which request.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Click {
    #[serde(rename = "do")]
    pub(crate) answer: Answer,
    pub(crate) lease: u64,
}

/// What the operator wants of a pointing request.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Press {
    #[serde(rename = "do")]
    pub(crate) wish: Wish,
    pub(crate) id: u64,
}

/// What the operator wants of transmitting.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Transmit {
    #[serde(rename = "do")]
    wants: Wants,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Wants {
    Stop,
    Allow,
}

/// What the operator wants of one of the radios.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct OfRadio {
    #[serde(rename = "do")]
    what: RadiosChange,
    name: String,
}

/// What the operator wants of following another radio's dial.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Link {
    #[serde(rename = "do")]
    wants: Linked,
}

#[derive(PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Linked {
    Follow,
    Pause,
}

/// Start another station from a saved setup.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    setup: String,
}

/// The modes that the panel sets, by the names that radios are asked with.
const MODES: [&str; 12] = [
    "LSB",
    "USB",
    "CW",
    "CWR",
    "AM",
    "FM",
    "WFM",
    "RTTY",
    "RTTYR",
    "PKTLSB",
    "PKTUSB",
    crate::datamode::DATA,
];

/// What the operator wants of the radio.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields, tag = "do", rename_all = "snake_case")]
enum Control {
    Rit {
        hz: i32,
    },
    Antenna {
        name: String,
    },
    /// Put the radio's own tuner in the line, or take it out.
    Tuner {
        on: bool,
    },
    /// Put the amplifier in the line, or past it.
    Amplifier {
        operate: bool,
    },
    Go {
        name: String,
    },
    Tune {
        freq_hz: u64,
        mode: Option<String>,
    },
    Scan {
        dwell_s: u8,
        above_db: Option<i32>,
    },
    StopScan,
}

/// The same with the kept frequencies looked up, for the station's loop.
pub(crate) enum Order {
    Rit(i32),
    Antenna(String),
    Tuner(bool),
    Amplifier(bool),
    Go(Memory),
    Scan(Scan),
    StopScan,
}

/// Start one of the suite's apps.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Launch {
    app: String,
}

/// Read the list of recordings, or take one off it. No file is touched. The
/// list tells where files are, so it is only for the page itself.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields, tag = "do", rename_all = "snake_case")]
enum Recorded {
    List,
    Forget { id: String },
}

/// Change the kept frequencies, or only read them. Each answer is the list.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields, tag = "do", rename_all = "snake_case")]
enum Keeping {
    List,
    /// Where the radio is now.
    Keep {
        name: String,
    },
    Remove {
        name: String,
    },
}

/// What the page shows of the station's stepping. It is in no report.
#[derive(Clone, Default, serde::Serialize)]
pub(crate) struct Beside {
    /// The name of the frequency that it is at.
    pub(crate) scan: Option<String>,
    /// A signal holds it there.
    pub(crate) held: bool,
    /// Why the last thing was not done, or why the stepping ended.
    pub(crate) said: String,
}

/// Correct this computer's clock once.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Correct {
    #[serde(rename = "do")]
    _wants: Correcting,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Correcting {
    Correct,
}

/// Exchange the radio's two dials.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Exchange {
    #[serde(rename = "do")]
    _wants: Exchanging,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Exchanging {
    Swap,
}

/// What the operator wrote about the station, or nothing to only read it. It
/// is asked for apart from the report, as the position is.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Whose {
    keep: Option<StationIdentity>,
}

/// Stop this station.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Quit {
    #[serde(rename = "do")]
    _wants: Quitting,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Quitting {
    Quit,
}

impl Board {
    /// Let the page start stations from these setups.
    pub(crate) fn follow_setups(&self, file: PathBuf, restart: Option<Restart>) {
        let _ = self.setups.set(file);
        if let Some(restart) = restart {
            let _ = self.restart.set(restart);
        }
    }

    /// The setup that the operator chose for this station, once.
    pub(crate) fn chosen(&self) -> Option<String> {
        self.chosen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    fn connect(&self, wanted: &Wanted) -> Result<(), String> {
        let (Some(file), Some(restart)) = (self.setups.get(), self.restart.get()) else {
            return Err("this station cannot start again by itself".into());
        };
        let name = connect::keep(file, restart, wanted)?;
        *self.chosen.lock().unwrap_or_else(PoisonError::into_inner) = Some(name);
        Ok(())
    }

    /// Listen to a decoder program of this computer.
    fn listen_to(&self, chosen: &decoders::Chosen) -> Result<(), String> {
        let (Some(file), Some(restart)) = (self.setups.get(), self.restart.get()) else {
            return Err("this station cannot start again by itself".into());
        };
        let name = decoders::keep(file, restart, chosen)?;
        *self.chosen.lock().unwrap_or_else(PoisonError::into_inner) = Some(name);
        Ok(())
    }

    /// Whether the radio in the form answers.
    fn try_out(&self, wanted: &connect::Try) -> Result<connect::Answer, String> {
        let Some(restart) = self.restart.get() else {
            return Err("this station cannot try a radio".into());
        };
        connect::try_out(restart, wanted, |uses| self.radios.get()?.taken(uses))
    }

    /// Let the page show and change whose station this is.
    pub(crate) fn follow_identity(&self, file: PathBuf) {
        let _ = self.identity.set(file);
    }

    /// Let the page keep frequencies here.
    pub(crate) fn follow_memories(&self, file: PathBuf) {
        let _ = self.memories.set(file);
    }

    /// Let the page list the streams of this computer.
    pub(crate) fn follow_streams(&self, dir: PathBuf) {
        let _ = self.streams.set(dir);
    }

    /// Let the page start the apps of this computer.
    pub(crate) fn follow_apps(&self, places: Vec<apps::Place>) {
        let _ = self.apps.set(places);
    }

    /// Let the page list the recordings of this computer.
    pub(crate) fn follow_recordings(&self, dir: PathBuf) {
        let _ = self.recordings.set(dir);
    }

    /// The recordings after the change that is wanted.
    fn recorded(&self, wants: Recorded) -> Result<Vec<fathom_recordings::Found>, String> {
        let dir = self.recordings.get().ok_or("no list is kept")?;
        let text = |e: io::Error| e.to_string();
        if let Recorded::Forget { id } = wants {
            fathom_recordings::forget(dir, &id).map_err(text)?;
        }
        fathom_recordings::list(dir).map_err(text)
    }

    /// Let the page show and change the rules.
    pub(crate) fn follow_rules(&self, rules: Arc<Rules>) {
        let _ = self.rules.set(rules);
    }

    /// Let the page show the band scope.
    pub(crate) fn follow_scope(&self, scope: Arc<ScopeBoard>) {
        let _ = self.scope.set(scope);
    }

    pub(crate) fn take_orders(&self) -> Vec<Order> {
        std::mem::take(&mut *self.orders.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub(crate) fn show_beside(&self, beside: Beside) {
        *self.beside.lock().unwrap_or_else(PoisonError::into_inner) = beside;
    }

    /// Whether somebody has the page open.
    pub(crate) fn is_watched(&self) -> bool {
        let looked = *self.looked.lock().unwrap_or_else(PoisonError::into_inner);
        looked.is_some_and(|at| at.elapsed() < WATCHED)
    }

    fn order(&self, control: Control) -> Result<Order, String> {
        let file = || self.memories.get().ok_or("nothing is kept".to_string());
        Ok(match control {
            Control::Rit { hz } => Order::Rit(hz),
            Control::Antenna { name } => Order::Antenna(name),
            Control::Tuner { on } => Order::Tuner(on),
            Control::Amplifier { operate } => Order::Amplifier(operate),
            Control::Go { name } => Order::Go(memories::find(file()?, &name)?),
            // The radio refuses what it cannot receive. This keeps out slips.
            Control::Tune { freq_hz, .. } if !(1_000..=300_000_000_000).contains(&freq_hz) => {
                return Err("that is not a radio frequency".into());
            }
            Control::Tune { mode: Some(m), .. } if !MODES.contains(&m.as_str()) => {
                return Err(format!("{m} is not a mode"));
            }
            Control::Tune { freq_hz, mode } => Order::Go(Memory {
                name: String::new(),
                freq_hz,
                mode: mode.unwrap_or_default(),
            }),
            Control::Scan { dwell_s, above_db } => {
                Order::Scan(Scan::new(memories::read(file()?)?, dwell_s, above_db)?)
            }
            Control::StopScan => Order::StopScan,
        })
    }

    fn keeping(&self, wants: Keeping) -> Result<Vec<Memory>, String> {
        let file = self.memories.get().ok_or("nothing is kept")?;
        match wants {
            Keeping::List => {}
            Keeping::Keep { name } => {
                let report = self.report.lock().unwrap_or_else(PoisonError::into_inner);
                let rig = report.as_ref().map(|(_, r)| r.rig.clone());
                drop(report);
                let rig = rig.ok_or("the station has not reported yet")?;
                memories::keep(
                    file,
                    Memory {
                        name,
                        freq_hz: rig.freq_hz,
                        mode: rig.mode,
                    },
                )?;
            }
            Keeping::Remove { name } => memories::remove(file, &name)?,
        }
        memories::read(file)
    }

    /// Let the page change the list of radios.
    pub(crate) fn follow_radios(&self, radios: RadiosBoard) {
        let _ = self.radios.set(radios);
    }

    /// Whether Swap was pressed.
    pub(crate) fn take_swap(&self) -> bool {
        self.swap.swap(false, Ordering::SeqCst)
    }

    /// Whether the operator wants to follow, when that was pressed.
    pub(crate) fn take_follow(&self) -> Option<bool> {
        self.follow
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Whether the operator stopped transmitting.
    pub(crate) fn tx_stopped(&self) -> bool {
        self.tx_stopped.load(Ordering::SeqCst)
    }

    /// Stop transmitting as the button on the page does.
    pub(crate) fn stop_tx(&self) {
        self.tx_stopped.store(true, Ordering::SeqCst);
    }

    /// Give the page a receiver to ask for the position.
    pub(crate) fn follow_clock(&self, clock: Arc<Mutex<ClockState>>) {
        let _ = self.clock.set(clock);
    }

    fn position(&self) -> Option<Position> {
        let clock = self.clock.get()?;
        let clock = clock.lock().unwrap_or_else(PoisonError::into_inner);
        let (exact, age) = clock.exact(Instant::now())?;
        Some(Position {
            exact,
            grid: exact.grid(),
            age_ms: u64::try_from(age.as_millis()).unwrap_or(u64::MAX),
        })
    }

    fn correct(&self) -> Result<(), String> {
        let clock = self.clock.get().ok_or("there is no reference")?;
        let mut report = newest(self).ok_or("the station has not reported yet")?.1;
        // The report is up to half a second old, and may be from before the
        // last correction.
        report.clock = Some(
            clock
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .report(Instant::now()),
        );
        self.corrections.begin(&report, clock)
    }

    pub(crate) fn show(&self, report: StationReport) {
        *self.report.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((Instant::now(), report));
    }

    pub(crate) fn take_answers(&self) -> Vec<Click> {
        std::mem::take(&mut *self.answers.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub(crate) fn take_wishes(&self) -> Vec<Press> {
        std::mem::take(&mut *self.wishes.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Leave one for the station's loop, when there is room.
fn leave<T>(list: &Mutex<Vec<T>>, one: T) -> bool {
    let mut list = list.lock().unwrap_or_else(PoisonError::into_inner);
    let room = list.len() < MAX_ANSWERS;
    if room {
        list.push(one);
    }
    room
}

pub(crate) type Shared = Arc<Board>;

/// The listener. Drop stops it.
pub(crate) struct Panel {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
    addr: SocketAddr,
    shared: Shared,
}

impl Panel {
    pub(crate) fn start(addr: SocketAddr) -> io::Result<Self> {
        if !addr.ip().is_loopback() {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                format!("the panel listens on loopback only, not {addr}"),
            ));
        }
        let listener = TcpListener::bind(addr)
            .map_err(|e| io::Error::new(e.kind(), format!("panel at {addr}: {e}")))?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let shared = Shared::default();
        let (stop_thread, shared_thread) = (Arc::clone(&stop), Arc::clone(&shared));
        let join = thread::Builder::new()
            .name("station-panel".into())
            .spawn(move || serve(&listener, addr, &stop_thread, &shared_thread))?;
        Ok(Self {
            stop,
            join: Some(join),
            addr,
            shared,
        })
    }

    pub(crate) fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub(crate) fn shared(&self) -> Shared {
        Arc::clone(&self.shared)
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn serve(listener: &TcpListener, addr: SocketAddr, stop: &AtomicBool, shared: &Shared) {
    let open = Arc::new(AtomicUsize::new(0));
    while !stop.load(Ordering::SeqCst) {
        let Ok((stream, _)) = listener.accept() else {
            thread::sleep(Duration::from_millis(20));
            continue;
        };
        if open.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            open.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let slot = Slot(Arc::clone(&open));
        let shared = Arc::clone(shared);
        // A thread that will not start drops the connection and its slot.
        let _ = thread::Builder::new()
            .name("station-panel-page".into())
            .spawn(move || {
                let _slot = slot;
                let _ = answer(stream, addr, &shared);
            });
    }
    // The answer to Quit is still on its way when the station stops. Everything
    // is unkeyed by then.
    let until = Instant::now() + LAST_ANSWERS;
    while open.load(Ordering::SeqCst) > 0 && Instant::now() < until {
        thread::sleep(Duration::from_millis(5));
    }
}

struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn answer(mut stream: TcpStream, addr: SocketAddr, shared: &Shared) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let request = read_request(&mut stream)?;
    let reply = respond(&request, addr, shared);
    stream.write_all(&reply)?;
    stream.flush()
}

/// Read the headers, and as much of the body as they announce.
fn read_request(stream: &mut TcpStream) -> io::Result<String> {
    let until = Instant::now() + PATIENCE;
    let mut got = Vec::new();
    let mut chunk = [0; 1024];
    while missing(&got) {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || got.len() > MAX_REQUEST {
            return Err(ErrorKind::TimedOut.into());
        }
        stream.set_read_timeout(Some(left))?;
        match stream.read(&mut chunk)? {
            0 => return Err(ErrorKind::UnexpectedEof.into()),
            n => got.extend_from_slice(&chunk[..n]),
        }
    }
    String::from_utf8(got).map_err(|_| ErrorKind::InvalidData.into())
}

/// Whether more is to come. A body that is too long is not waited for.
fn missing(got: &[u8]) -> bool {
    let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") else {
        return true;
    };
    let head = String::from_utf8_lossy(&got[..end]);
    let length = field(&head, "content-length").and_then(|v| v.parse::<usize>().ok());
    length.is_some_and(|n| n <= MAX_BODY && got.len() < end + 4 + n)
}

/// The value of a header that is there exactly once.
fn field<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    let mut found = head
        .split("\r\n")
        .skip(1)
        .filter_map(|line| line.split_once(':'))
        .filter(|(is, _)| is.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.trim());
    found.next().filter(|_| found.next().is_none())
}

/// Take an answer from the page. A page from anywhere else is told apart by
/// its origin, which the browser writes.
fn take(head: &str, path: &str, body: &str, host: &str, shared: &Shared) -> Reply {
    let text = "text/plain; charset=utf-8";
    let own = field(head, "origin").is_some_and(|o| o == format!("http://{host}"));
    let is_json = field(head, "content-type").is_some_and(|t| t == "application/json");
    if !own || !is_json {
        let why = "Answer on the panel itself.\n";
        return ("403 Forbidden", text, why.into(), "");
    }
    if path == "/transmit" {
        return match serde_json::from_str::<Transmit>(body) {
            Ok(t) => {
                shared
                    .tx_stopped
                    .store(t.wants == Wants::Stop, Ordering::SeqCst);
                ("204 No Content", text, String::new(), "")
            }
            Err(_) => ("400 Bad Request", text, "Not an answer.\n".into(), ""),
        };
    }
    if path == "/position" {
        return match serde_json::from_str::<Look>(body) {
            Ok(_) => match shared.position() {
                Some(position) => json(Some(position), ""),
                None => ("404 Not Found", text, "No position now.\n".into(), ""),
            },
            Err(_) => ("400 Bad Request", text, "Not an answer.\n".into(), ""),
        };
    }
    if path == "/clock" {
        return match serde_json::from_str::<Correct>(body) {
            Ok(_) => match shared.correct() {
                Ok(()) => ("204 No Content", text, String::new(), ""),
                Err(why) => ("409 Conflict", text, why, ""),
            },
            Err(_) => ("400 Bad Request", text, "Not an answer.\n".into(), ""),
        };
    }
    if path == "/identity" {
        return match serde_json::from_str::<Whose>(body) {
            Ok(whose) => {
                let file = shared.identity.get().ok_or("nothing is kept".to_string());
                let done = file.and_then(|file| match whose.keep {
                    Some(new) => owner::write(file, &new),
                    None => Ok(owner::read(file)),
                });
                match done {
                    Ok(identity) => json(Some(identity), ""),
                    Err(why) => ("409 Conflict", text, why, ""),
                }
            }
            Err(_) => ("400 Bad Request", text, "Not an answer.\n".into(), ""),
        };
    }
    if path == "/memories" {
        return match serde_json::from_str::<Keeping>(body) {
            Ok(wants) => match shared.keeping(wants) {
                Ok(list) => json(Some(list), ""),
                Err(why) => ("409 Conflict", text, why, ""),
            },
            Err(_) => ("400 Bad Request", text, "Not an answer.\n".into(), ""),
        };
    }
    if path == "/launch" {
        return match serde_json::from_str::<Launch>(body) {
            Ok(wanted) => {
                let places = shared.apps.get().map_or(&[][..], Vec::as_slice);
                match apps::start(places, &wanted.app) {
                    Ok(()) => ("204 No Content", text, String::new(), ""),
                    Err(why) => ("409 Conflict", text, why, ""),
                }
            }
            Err(_) => ("400 Bad Request", text, "Not an answer.\n".into(), ""),
        };
    }
    if path == "/recordings" {
        return match serde_json::from_str::<Recorded>(body) {
            Ok(wants) => match shared.recorded(wants) {
                Ok(list) => json(Some(list), ""),
                Err(why) => ("409 Conflict", text, why, ""),
            },
            Err(_) => ("400 Bad Request", text, "Not an answer.\n".into(), ""),
        };
    }
    if path == "/radio" {
        return match serde_json::from_str::<Control>(body) {
            Ok(control) => match shared.order(control) {
                Ok(order) => {
                    if leave(&shared.orders, order) {
                        ("204 No Content", text, String::new(), "")
                    } else {
                        ("503 Service Unavailable", text, "Try again.\n".into(), "")
                    }
                }
                Err(why) => ("409 Conflict", text, why, ""),
            },
            Err(_) => ("400 Bad Request", text, "Not an answer.\n".into(), ""),
        };
    }
    if path == "/scope" {
        return match (serde_json::from_str(body), shared.scope.get()) {
            (Ok(width), Some(scope)) if scope.choose(&width) => {
                ("204 No Content", text, String::new(), "")
            }
            _ => ("400 Bad Request", text, "Not a width.\n".into(), ""),
        };
    }
    if path == "/rules" {
        return match serde_json::from_str::<rules::Change>(body) {
            Ok(change) => {
                let rules = shared.rules.get().ok_or("no rules are kept".to_string());
                match rules.and_then(|r| r.change(change)) {
                    Ok(list) => json(Some(list), ""),
                    Err(why) => ("409 Conflict", text, why, ""),
                }
            }
            Err(_) => ("400 Bad Request", text, "Not a rule.\n".into(), ""),
        };
    }
    if path == "/start" {
        return match serde_json::from_str::<Start>(body) {
            Ok(start) => {
                let file = shared.setups.get().ok_or("no setups are kept".to_string());
                match file.and_then(|file| setups::start(file, &start.setup)) {
                    Ok(()) => ("204 No Content", text, String::new(), ""),
                    Err(why) => ("409 Conflict", text, why, ""),
                }
            }
            Err(_) => ("400 Bad Request", text, "Not an answer.\n".into(), ""),
        };
    }
    if path == "/connect" {
        return match serde_json::from_str::<Wanted>(body) {
            Ok(wanted) => match shared.connect(&wanted) {
                Ok(()) => ("204 No Content", text, String::new(), ""),
                Err(why) => ("409 Conflict", text, why, ""),
            },
            Err(_) => ("400 Bad Request", text, "Not an answer.\n".into(), ""),
        };
    }
    if path == "/decoder" {
        return match serde_json::from_str(body) {
            Ok(chosen) => match shared.listen_to(&chosen) {
                Ok(()) => ("204 No Content", text, String::new(), ""),
                Err(why) => ("409 Conflict", text, why, ""),
            },
            Err(_) => ("400 Bad Request", text, "Not an answer.\n".into(), ""),
        };
    }
    if path == "/try" {
        return match serde_json::from_str::<connect::Try>(body) {
            Ok(wanted) => match shared.try_out(&wanted) {
                Ok(answer) => json(Some(answer), ""),
                Err(why) => ("409 Conflict", text, why, ""),
            },
            Err(_) => ("400 Bad Request", text, "Not an answer.\n".into(), ""),
        };
    }
    if path == "/quit" {
        return match serde_json::from_str::<Quit>(body) {
            Ok(_) => {
                // Unkeys before the answer is sent.
                signal::stop();
                ("204 No Content", text, String::new(), "")
            }
            Err(_) => ("400 Bad Request", text, "Not an answer.\n".into(), ""),
        };
    }
    if path == "/radios" {
        return match serde_json::from_str::<OfRadio>(body) {
            Ok(of) => {
                let radios = shared.radios.get().ok_or("no other radios".to_string());
                match radios.and_then(|r| r.change(&of.name, of.what)) {
                    Ok(()) => ("204 No Content", text, String::new(), ""),
                    Err(why) => ("409 Conflict", text, why, ""),
                }
            }
            Err(_) => ("400 Bad Request", text, "Not an answer.\n".into(), ""),
        };
    }
    if path == "/second" {
        return match serde_json::from_str::<Exchange>(body) {
            Ok(_) => {
                shared.swap.store(true, Ordering::SeqCst);
                ("204 No Content", text, String::new(), "")
            }
            Err(_) => ("400 Bad Request", text, "Not an answer.\n".into(), ""),
        };
    }
    if path == "/follow" {
        return match serde_json::from_str::<Link>(body) {
            Ok(link) => {
                *shared.follow.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some(link.wants == Linked::Follow);
                ("204 No Content", text, String::new(), "")
            }
            Err(_) => ("400 Bad Request", text, "Not an answer.\n".into(), ""),
        };
    }
    let left = if path == "/point" {
        serde_json::from_str(body).map(|press| leave(&shared.wishes, press))
    } else {
        serde_json::from_str(body).map(|click| leave(&shared.answers, click))
    };
    match left {
        Ok(true) => ("204 No Content", text, String::new(), ""),
        Ok(false) => ("503 Service Unavailable", text, "Try again.\n".into(), ""),
        Err(_) => ("400 Bad Request", text, "Not an answer.\n".into(), ""),
    }
}

fn respond(request: &str, addr: SocketAddr, shared: &Shared) -> Vec<u8> {
    let (head, sent) = request.split_once("\r\n\r\n").unwrap_or((request, ""));
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (method, path) = (
        first.next().unwrap_or_default(),
        first.next().unwrap_or_default(),
    );
    let host = field(head, "host").filter(|host| here(host, addr));
    let head_only = method == "HEAD";
    let text = "text/plain; charset=utf-8";
    let (status, kind, body, extra) = if let (
        Some(host),
        "POST",
        "/tracking" | "/transmit" | "/point" | "/position" | "/radios" | "/follow" | "/start"
        | "/connect" | "/launch" | "/recordings" | "/try" | "/quit" | "/second" | "/identity"
        | "/memories" | "/radio" | "/clock" | "/rules" | "/scope" | "/decoder",
    ) = (host, method, path)
    {
        take(head, path, sent, host, shared)
    } else if host.is_none() {
        (
            "421 Misdirected Request",
            text,
            "Open the panel at its own address on this computer.\n".to_string(),
            "",
        )
    } else if method != "GET" && !head_only {
        (
            "405 Method Not Allowed",
            text,
            "The panel only shows the station.\n".to_string(),
            "Allow: GET, HEAD\r\n",
        )
    } else {
        match path.split('?').next().unwrap_or_default() {
            "/" => ("200 OK", "text/html; charset=utf-8", PAGE.into(), ""),
            "/panel.js" => (
                "200 OK",
                "text/javascript; charset=utf-8",
                SCRIPT.into(),
                "",
            ),
            "/panel.css" => ("200 OK", "text/css; charset=utf-8", STYLE.into(), ""),
            "/status.json" => {
                *shared.looked.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some(Instant::now());
                json(status(shared), "")
            }
            "/scope.json" => json(shared.scope.get().map(|s| s.picture()), ""),
            "/setups.json" => json(
                Some(
                    shared
                        .setups
                        .get()
                        .map_or_else(Vec::new, |file| setups::names(file).unwrap_or_default()),
                ),
                "",
            ),
            "/apps.json" => json(
                Some(apps::here(shared.apps.get().map_or(&[][..], Vec::as_slice))),
                "",
            ),
            // Asked for when the operator opens the form.
            "/choices.json" => json(shared.restart.get().map(connect::choices), ""),
            "/decoders.json" => json(shared.restart.get().map(decoders::find), ""),
            // For a support request: no device names, addresses or client ids.
            "/report.json" => json(
                newest(shared).map(|(_, report)| report.redacted()),
                "Content-Disposition: attachment; filename=\"fathom-station-report.json\"\r\n",
            ),
            _ => ("404 Not Found", text, "Not found\n".to_string(), ""),
        }
    };
    let head = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: {kind}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n\
         Cross-Origin-Resource-Policy: same-origin\r\n\
         Referrer-Policy: no-referrer\r\n\
         X-Content-Type-Options: nosniff\r\n\
         {extra}Connection: close\r\n\r\n",
        body.len()
    );
    let mut reply = head.into_bytes();
    if !head_only {
        reply.extend_from_slice(body.as_bytes());
    }
    reply
}

/// Whether a Host header names this listener. A page elsewhere can resolve
/// its own name to loopback, but the browser still sends that name.
fn here(host: &str, addr: SocketAddr) -> bool {
    host.eq_ignore_ascii_case(&format!("localhost:{}", addr.port())) || host == addr.to_string()
}

type Reply = (&'static str, &'static str, String, &'static str);

fn json(value: Option<impl serde::Serialize>, extra: &'static str) -> Reply {
    match value.and_then(|v| serde_json::to_string(&v).ok()) {
        Some(body) => ("200 OK", "application/json", body, extra),
        None => (
            "503 Service Unavailable",
            "text/plain; charset=utf-8",
            "The station has not reported yet.\n".into(),
            "",
        ),
    }
}

/// The report, and how old it is. A station whose loop has stopped keeps its
/// last report, so the page must be able to tell.
#[derive(serde::Serialize)]
struct Status {
    age_ms: u64,
    correct: Shown,
    streams: Vec<Named>,
    report: StationReport,
    beside: Beside,
    /// They are in no report: names are the operator's.
    rules: Vec<rules::Shown>,
    /// The band scope is read, and `scope.json` has it.
    scope: bool,
}

fn status(shared: &Shared) -> Option<Status> {
    newest(shared).map(|(at, report)| Status {
        age_ms: u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX),
        correct: shared.corrections.shown(&report),
        // A folder that cannot be read lists nothing. The streams do not need it.
        streams: shared.streams.get().map_or_else(Vec::new, |dir| {
            fathom_stream::named_streams(dir).unwrap_or_default()
        }),
        report,
        scope: shared.scope.get().is_some(),
        rules: shared.rules.get().map(|r| r.shown()).unwrap_or_default(),
        beside: shared
            .beside
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone(),
    })
}

fn newest(shared: &Board) -> Option<(Instant, StationReport)> {
    shared
        .report
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_listeners_own_address_is_answered() {
        let v4: SocketAddr = "127.0.0.1:7312".parse().unwrap();
        let v6: SocketAddr = "[::1]:7312".parse().unwrap();
        assert!(here("127.0.0.1:7312", v4) && here("LocalHost:7312", v4));
        assert!(here("[::1]:7312", v6));
        for other in [
            "",
            "localhost",
            "127.0.0.1",
            "127.0.0.1:7313",
            "panel.example:7312",
            "127.0.0.1:7312.example",
            "localhost:73120",
        ] {
            assert!(!here(other, v4), "{other}");
        }
    }

    #[test]
    fn the_themes_are_those_of_the_apps() {
        let names = include_str!("../../../packages/theme/src/names.ts");
        let groups = names.split("themes: [").skip(1);
        let themes: Vec<&str> = groups
            .flat_map(|g| g[..g.find(']').unwrap()].split(", "))
            .map(|t| t.trim_matches('"'))
            .collect();
        assert!(themes.contains(&"night") && themes.len() > 20);
        let select = &PAGE[PAGE.find("owner-theme").unwrap()..];
        let select = &select[..select.find("</select>").unwrap()];
        for theme in &themes {
            assert!(select.contains(&format!("value=\"{theme}\"")), "{theme}");
        }
        assert_eq!(select.matches("<option").count(), themes.len() + 1);
    }

    #[test]
    fn a_public_address_is_refused() {
        let err = Panel::start("0.0.0.0:0".parse().unwrap()).err().unwrap();
        assert!(err.to_string().contains("loopback only"), "{err}");
    }
}
