// SPDX-License-Identifier: GPL-2.0-or-later

//! Several radios on one computer.
//!
//! Each radio keeps a station process of its own, so one that fails takes no
//! other with it. The stations share a folder of the user: one file for each
//! radio, which says what it does. A station asks there before every key.
//!
//! - **One at a time.** While one radio transmits, no other may. Two may only
//!   when the operator allowed it for both, they share nothing and both dials
//!   are known to be in different bands.
//! - **Decided once.** The question and the answer are made under one lock, so
//!   two stations that ask in the same instant do not both get a yes.
//! - **A lost owner blocks.** The mark that a radio transmits is written before
//!   the key and taken back after the radio accepted the unkey. A station that
//!   ends in between leaves it there. Every other radio is then refused until
//!   that station has unkeyed its radio again, or the operator has looked.
//! - **What cannot be read blocks**, as does a folder that cannot be written.
//!
//! The operating system lets go of a lock when its process ends, however that
//! happens, so nothing here goes by age. None of this sees a key that did not
//! come from a station: a foot switch or a microphone needs a hardware
//! interlock.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathom_ipc::{derived_event_id, utc_now_ms, RadioReport, RadioState};
use fathom_rig::ptt::Ptt;
use serde::{Deserialize, Serialize};

/// Radios that are remembered.
pub const MOST_RADIOS: usize = 8;
/// Longest name of a radio or of something shared.
const LONGEST_NAME: usize = 32;
const MOST_SHARED: usize = 8;
/// Longest wait for the lock. Another station holds it for a few reads.
const LOCK_WAIT: Duration = Duration::from_millis(500);
const LOOK_EVERY: Duration = Duration::from_millis(200);

/// How a station takes part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RadiosConfig {
    /// The shared folder.
    pub dir: PathBuf,
    /// What the operator calls this radio.
    pub name: String,
    /// Antennas, amplifiers and other things that only one radio may
    /// transmit through at a time, as the operator calls them.
    pub shares: Vec<String>,
    /// It may transmit beside another radio for which this is set too.
    pub together: bool,
    /// The radio whose dial this one follows.
    pub follow: Option<String>,
}

impl RadiosConfig {
    /// `name` in the folder `dir`, sharing nothing.
    #[must_use]
    pub fn new(dir: impl Into<PathBuf>, name: &str) -> Self {
        Self {
            dir: dir.into(),
            name: name.trim().into(),
            shares: Vec::new(),
            together: false,
            follow: None,
        }
    }

    /// `fathom/radios` in the user's data folder.
    #[must_use]
    pub fn default_dir() -> Option<PathBuf> {
        // The gateway's folder is beside it.
        Some(fathom_gateway::default_dir()?.parent()?.join("radios"))
    }

    fn problem(&self) -> Option<String> {
        if !is_name(&self.name) {
            return Some(format!(
                "a radio's name has 1 to {LONGEST_NAME} letters, digits, spaces, - _ or ."
            ));
        }
        if self.shares.len() > MOST_SHARED || !self.shares.iter().all(|s| is_name(s)) {
            return Some(format!(
                "up to {MOST_SHARED} shared things, each named like a radio"
            ));
        }
        match &self.follow {
            Some(other) if !is_name(other) => Some("name the radio to follow".into()),
            Some(other) if same(other, &self.name) => Some("a radio cannot follow itself".into()),
            _ => None,
        }
    }
}

/// Whether `name` can name a radio.
#[must_use]
pub fn is_name(name: &str) -> bool {
    let plain = |c: char| c.is_alphanumeric() || " -_.".contains(c);
    !name.is_empty()
        && name.trim() == name
        && !name.starts_with('-')
        && name.chars().count() <= LONGEST_NAME
        && name.chars().all(plain)
}

fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// What a radio's file says.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    name: String,
    /// The addresses and devices that only one station may use.
    #[serde(default)]
    uses: Vec<String>,
    #[serde(default)]
    shares: Vec<String>,
    #[serde(default)]
    together: bool,
    #[serde(default)]
    follows: Option<String>,
    #[serde(default)]
    station: Option<SocketAddr>,
    #[serde(default)]
    panel: Option<SocketAddr>,
    #[serde(default)]
    now: Now,
    /// Where it transmits, from before the key until after the unkey.
    #[serde(default)]
    keyed: Option<Vec<u64>>,
    /// The mark is from an earlier run, and no unkey was accepted since.
    #[serde(default)]
    unsure: bool,
}

/// What the station's loop knows about its radio.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Now {
    /// Zero until the radio has answered.
    pub(crate) freq_hz: u64,
    /// Where it would transmit. The dial, unless split.
    pub(crate) tx_hz: u64,
    pub(crate) mode: String,
    pub(crate) answering: bool,
    pub(crate) armed: bool,
    pub(crate) paused: Option<String>,
    pub(crate) decoders: usize,
    /// UTC milliseconds.
    pub(crate) decoded: Option<i64>,
}

#[derive(Default)]
struct Own {
    entry: Entry,
    /// Dials that were asked for and may not have been reached.
    moving: Vec<u64>,
    /// Why this radio has to stop transmitting.
    clash: Option<String>,
}

/// This station's part in the radios of this computer. Drop leaves.
pub(crate) struct Radios {
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

struct Shared {
    dir: PathBuf,
    id: String,
    own: Mutex<Own>,
    seen: Mutex<Vec<RadioReport>>,
    /// Held as long as the station runs.
    _alive: File,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn id_of(name: &str) -> String {
    derived_event_id("radio", &[&name.trim().to_lowercase()])
}

fn open_lock(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).read(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// The one lock around every look and every change.
fn enter(dir: &Path) -> io::Result<File> {
    let file = open_lock(&dir.join("radios.lock"))?;
    let until = Instant::now() + LOCK_WAIT;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::Error(err)) => return Err(err),
            Err(TryLockError::WouldBlock) if Instant::now() >= until => {
                return Err(io::Error::new(
                    ErrorKind::TimedOut,
                    "another station holds the list of radios",
                ));
            }
            Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(2)),
        }
    }
}

/// Whether the station of this radio runs. The caller holds [`enter`].
fn alive(dir: &Path, id: &str) -> io::Result<bool> {
    let file = match File::open(dir.join(format!("{id}.lock"))) {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err),
    };
    match file.try_lock_shared() {
        Ok(()) => Ok(false),
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(err)) => Err(err),
    }
}

fn write(path: &Path, text: &str) -> io::Result<()> {
    // Beside it first, so a failed write leaves the old one whole.
    let partial = path.with_extension("partial");
    let mut file = OpenOptions::new();
    file.create(true).truncate(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut file, 0o600);
    io::Write::write_all(&mut file.open(&partial)?, text.as_bytes())?;
    fs::rename(&partial, path)
}

fn save(dir: &Path, id: &str, entry: &Entry) -> io::Result<()> {
    write(
        &dir.join(format!("{id}.json")),
        &serde_json::to_string(entry)?,
    )
}

struct Known {
    id: String,
    alive: bool,
    /// Why its file cannot be read.
    entry: Result<Entry, String>,
}

/// Every radio in the folder, in the operator's order. The caller holds
/// [`enter`].
fn known(dir: &Path) -> io::Result<Vec<Known>> {
    let mut found = Vec::new();
    for file in fs::read_dir(dir)? {
        let name = file?.file_name().to_string_lossy().into_owned();
        let Some(id) = name
            .strip_suffix(".json")
            .filter(|id| id.starts_with("radio-"))
        else {
            continue;
        };
        found.push(Known {
            alive: alive(dir, id)?,
            entry: load(dir, id).map_err(|e| e.to_string()),
            id: id.into(),
        });
    }
    let order = order(dir);
    let place = |k: &Known| order.iter().position(|o| *o == k.id).unwrap_or(order.len());
    found.sort_by_key(|k| (place(k), k.id.clone()));
    Ok(found)
}

fn load(dir: &Path, id: &str) -> io::Result<Entry> {
    let text = fs::read_to_string(dir.join(format!("{id}.json")))?;
    Ok(serde_json::from_str(&text)?)
}

/// Only what the panel shows first depends on it, so a lost one is no harm.
fn order(dir: &Path) -> Vec<String> {
    fs::read_to_string(dir.join("order.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The widest range that any region gives each amateur band, in kHz.
const BANDS: [(u64, u64); 23] = [
    (135, 138),
    (472, 479),
    (1_800, 2_000),
    (3_500, 4_000),
    (5_250, 5_450),
    (7_000, 7_300),
    (10_100, 10_150),
    (14_000, 14_350),
    (18_068, 18_168),
    (21_000, 21_450),
    (24_890, 24_990),
    (28_000, 29_700),
    (50_000, 54_000),
    (69_900, 70_500),
    (144_000, 148_000),
    (219_000, 225_000),
    (420_000, 450_000),
    (902_000, 928_000),
    (1_240_000, 1_300_000),
    (2_300_000, 2_450_000),
    (3_300_000, 3_500_000),
    (5_650_000, 5_925_000),
    (10_000_000, 10_500_000),
];

/// What the bands are called, in the same order.
const BAND_NAMES: [&str; BANDS.len()] = [
    "2200 m", "630 m", "160 m", "80 m", "60 m", "40 m", "30 m", "20 m", "17 m", "15 m", "12 m",
    "10 m", "6 m", "4 m", "2 m", "1.25 m", "70 cm", "33 cm", "23 cm", "13 cm", "9 cm", "6 cm",
    "3 cm",
];

/// The name of the band this is in.
pub(crate) fn band_named(hz: u64) -> Option<&'static str> {
    band(hz).map(|n| BAND_NAMES[n])
}

pub(crate) fn is_band(name: &str) -> bool {
    BAND_NAMES.contains(&name)
}

/// Which band this is in. None for a dial that is unknown or in none.
pub(crate) fn band(hz: u64) -> Option<usize> {
    BANDS
        .iter()
        .position(|(low, high)| (low * 1000..=high * 1000).contains(&hz))
}

/// Why `own` may not transmit on `hz` beside these. None when it may.
fn in_the_way(own: &Entry, own_id: &str, hz: &[u64], others: &[Known]) -> Option<String> {
    others.iter().filter(|k| k.id != own_id).find_map(|other| {
        let entry = match &other.entry {
            Ok(entry) => entry,
            Err(err) => return Some(format!("what another radio does cannot be read: {err}")),
        };
        let theirs = entry.keyed.as_ref()?;
        let name = &entry.name;
        if !other.alive || entry.unsure {
            return Some(format!(
                "{name} may still transmit: its station ended while it did. Look at the radio, then say so on a station panel"
            ));
        }
        if !own.together || !entry.together {
            return Some(format!("{name} transmits"));
        }
        if let Some(both) = own
            .shares
            .iter()
            .find(|s| entry.shares.iter().any(|t| same(s, t)))
        {
            return Some(format!("{name} transmits, and both use {both}"));
        }
        let apart = !hz.is_empty()
            && !theirs.is_empty()
            && hz.iter().all(|a| {
                theirs
                    .iter()
                    .all(|b| matches!((band(*a), band(*b)), (Some(a), Some(b)) if a != b))
            });
        (!apart).then(|| {
            if hz.iter().chain(theirs).any(|hz| band(*hz).is_none()) {
                format!("{name} transmits, and the band of one of them is not known")
            } else {
                format!("{name} transmits on this band")
            }
        })
    })
}

fn state(known: &Known) -> RadioState {
    match &known.entry {
        Err(_) => RadioState::Unsure,
        Ok(e) if e.keyed.is_some() && (!known.alive || e.unsure) => RadioState::Unsure,
        Ok(_) if !known.alive => RadioState::Off,
        Ok(e) if e.keyed.is_some() => RadioState::Transmits,
        Ok(e) if !e.now.answering => RadioState::Quiet,
        Ok(_) => RadioState::Receives,
    }
}

fn report(known: &Known, own_id: &str) -> RadioReport {
    let state = state(known);
    let Ok(entry) = &known.entry else {
        return RadioReport {
            name: known.id.clone(),
            state,
            ..RadioReport::default()
        };
    };
    let mut report = RadioReport {
        name: entry.name.clone(),
        this: known.id == own_id,
        state,
        together: entry.together,
        shares: entry.shares.clone(),
        follows: entry.follows.clone(),
        ..RadioReport::default()
    };
    // What a station said before it ended is no news.
    if known.alive {
        report.freq_hz = entry.now.freq_hz;
        report.mode.clone_from(&entry.now.mode);
        report.armed = entry.now.armed;
        report.paused.clone_from(&entry.now.paused);
        report.decoders = entry.now.decoders;
        report.decoded_ms = entry
            .now
            .decoded
            .map(|at| u64::try_from(utc_now_ms() - at).unwrap_or(0));
        report.station = entry.station;
        report.panel = entry.panel;
    }
    report
}

impl Radios {
    /// Take a place among the radios. `uses` names what no other station may
    /// use at the same time.
    ///
    /// # Errors
    ///
    /// The name or something in `uses` is taken, there are too many radios,
    /// or the folder is not usable.
    pub(crate) fn join(
        config: &RadiosConfig,
        uses: Vec<String>,
        armed: bool,
        station: SocketAddr,
        panel: Option<SocketAddr>,
    ) -> io::Result<Self> {
        let refuse = |text: String| io::Error::new(ErrorKind::InvalidInput, text);
        if let Some(text) = config.problem() {
            return Err(refuse(text));
        }
        let dir = config.dir.clone();
        make_dir(&dir).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", dir.display())))?;
        let id = id_of(&config.name);
        let held = enter(&dir)?;
        let alive = open_lock(&dir.join(format!("{id}.lock")))?;
        match alive.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                return Err(refuse(format!(
                    "a station for {} already runs. Give this radio another name with --radio",
                    config.name
                )));
            }
            Err(TryLockError::Error(err)) => return Err(err),
        }
        let others = known(&dir)?;
        for other in others.iter().filter(|k| k.alive && k.id != id) {
            let Ok(entry) = &other.entry else { continue };
            if let Some(both) = uses.iter().find(|u| entry.uses.contains(u)) {
                return Err(refuse(format!("{} already uses {both}", entry.name)));
            }
        }
        let before = others.iter().find(|k| k.id == id);
        if before.is_none() && others.len() >= MOST_RADIOS {
            return Err(refuse(format!(
                "{MOST_RADIOS} radios are remembered. Remove one with fathom-stationd radios forget NAME"
            )));
        }
        let keyed = match before.map(|k| &k.entry) {
            None => None,
            Some(Ok(entry)) => entry.keyed.clone(),
            // It may have said so.
            Some(Err(_)) => Some(Vec::new()),
        };
        let own = Own {
            entry: Entry {
                unsure: keyed.is_some(),
                name: config.name.clone(),
                uses,
                shares: config.shares.clone(),
                together: config.together,
                follows: config.follow.clone(),
                station: Some(station),
                panel,
                now: Now {
                    armed,
                    ..Now::default()
                },
                keyed,
            },
            ..Own::default()
        };
        save(&dir, &id, &own.entry)?;
        if before.is_none() {
            let mut order: Vec<String> = others.iter().map(|k| k.id.clone()).collect();
            order.push(id.clone());
            write(&dir.join("order.json"), &serde_json::to_string(&order)?)?;
        }
        drop(held);
        let shared = Arc::new(Shared {
            dir,
            id,
            own: Mutex::new(own),
            seen: Mutex::default(),
            _alive: alive,
        });
        shared.look();
        let stop = Arc::new(AtomicBool::new(false));
        let (of, stopped) = (Arc::clone(&shared), Arc::clone(&stop));
        let join = thread::Builder::new()
            .name("station-radios".into())
            .spawn(move || {
                while !stopped.load(Ordering::SeqCst) {
                    thread::park_timeout(LOOK_EVERY);
                    of.look();
                }
            })?;
        Ok(Self {
            shared,
            stop,
            join: Some(join),
        })
    }

    /// Ask here before every key of `ptt`, and take the mark back after it.
    /// `real` is false when no radio is behind it, so that its unkey proves
    /// nothing.
    pub(crate) fn guard(&self, ptt: Box<dyn Ptt>, real: Arc<AtomicBool>) -> Box<dyn Ptt> {
        Box::new(Guarded {
            ptt,
            shared: Arc::clone(&self.shared),
            real,
        })
    }

    /// Say what the radio does. Cheap: another thread writes it down.
    pub(crate) fn tell(&self, now: Now) {
        lock(&self.shared.own).entry.now = now;
    }

    /// The radio is about to be tuned to `hz`. Why not, when it transmits
    /// beside another and would leave its band.
    pub(crate) fn moving(&self, hz: u64) -> Result<(), String> {
        let mut own = lock(&self.shared.own);
        let leaves = own.entry.keyed.as_ref().is_some_and(|on| {
            on.iter()
                .any(|on| band(*on).is_none() || band(*on) != band(hz))
        });
        if leaves && own.entry.together && !own.entry.unsure {
            return Err("this radio transmits, so it stays on its band. Stop it first".into());
        }
        own.moving.push(hz);
        Ok(())
    }

    /// The oldest tuning that was asked for is done, and [`Radios::tell`] has
    /// said where the radio is.
    pub(crate) fn arrived(&self) {
        let mut own = lock(&self.shared.own);
        if !own.moving.is_empty() {
            own.moving.remove(0);
        }
    }

    /// Every radio, in order, as last looked at.
    pub(crate) fn seen(&self) -> Vec<RadioReport> {
        lock(&self.shared.seen).clone()
    }

    /// Why this radio must stop transmitting. Said once.
    pub(crate) fn clash(&self) -> Option<String> {
        lock(&self.shared.own).clash.take()
    }

    /// What the panel uses.
    pub(crate) fn board(&self) -> RadiosBoard {
        RadiosBoard(Arc::downgrade(&self.shared))
    }
}

impl Drop for Radios {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            join.thread().unpark();
            let _ = join.join();
        }
    }
}

fn make_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

impl Shared {
    /// Write what is new here, and read what the others do.
    fn look(&self) {
        let Ok(_held) = enter(&self.dir) else { return };
        let mut seen = known(&self.dir).unwrap_or_default();
        let mut own = lock(&self.own);
        // It moved while it transmits: whether that is allowed is a new
        // question. The one that stayed where it was goes on.
        if !own.entry.unsure {
            let now = own.entry.now.tx_hz;
            let left = own.entry.keyed.as_ref().is_some_and(|on| {
                own.entry.together && !on.iter().any(|on| band(*on) == band(now))
            });
            if left {
                own.clash = in_the_way(&own.entry, &self.id, &[now], &seen);
                if own.clash.is_none() {
                    own.entry.keyed = Some(vec![now]);
                }
            }
        }
        let entry = own.entry.clone();
        drop(own);
        if let Some(mine) = seen.iter_mut().find(|k| k.id == self.id) {
            if mine.entry.as_ref() != Ok(&entry) && save(&self.dir, &self.id, &entry).is_ok() {
                mine.entry = Ok(entry);
            }
        } else {
            // Somebody took the file away. The next look shows it again.
            let _ = save(&self.dir, &self.id, &entry);
        }
        *lock(&self.seen) = seen.iter().map(|k| report(k, &self.id)).collect();
    }

    /// Put the mark, or say why not.
    fn claim(&self) -> io::Result<()> {
        let busy = |text: String| io::Error::new(ErrorKind::ResourceBusy, text);
        let _held = enter(&self.dir)?;
        let others = known(&self.dir)?;
        let mut own = lock(&self.own);
        if own.entry.unsure {
            return Err(busy(format!(
                "{} may still transmit: its station ended while it did, and the radio has not accepted an unkey since",
                own.entry.name
            )));
        }
        let mut hz = vec![own.entry.now.tx_hz];
        hz.extend(&own.moving);
        if let Some(why) = in_the_way(&own.entry, &self.id, &hz, &others) {
            return Err(busy(why));
        }
        let mut entry = own.entry.clone();
        entry.keyed = Some(hz);
        save(&self.dir, &self.id, &entry)?;
        own.clash = None;
        own.entry = entry;
        Ok(())
    }

    /// The radio accepted an unkey.
    fn done(&self, real: bool) {
        // First the lock, as everywhere. Without it the next look writes it.
        let held = enter(&self.dir);
        let mut own = lock(&self.own);
        if own.entry.keyed.is_none() || (own.entry.unsure && !real) {
            return;
        }
        own.entry.keyed = None;
        own.entry.unsure = false;
        own.clash = None;
        if held.is_ok() {
            let _ = save(&self.dir, &self.id, &own.entry);
        }
    }
}

struct Guarded {
    ptt: Box<dyn Ptt>,
    shared: Arc<Shared>,
    real: Arc<AtomicBool>,
}

impl Ptt for Guarded {
    fn set(&mut self, on: bool) -> io::Result<()> {
        if on {
            self.shared.claim()?;
            return self.ptt.set(true);
        }
        // The radio first: nothing here may delay it.
        self.ptt.set(false)?;
        self.shared.done(self.real.load(Ordering::SeqCst));
        Ok(())
    }

    fn describe(&self) -> String {
        self.ptt.describe()
    }

    fn still_keyed(&mut self) -> bool {
        self.ptt.still_keyed()
    }
}

/// What the operator may do with the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RadiosChange {
    /// Show it one place earlier.
    Up,
    /// Show it one place later.
    Down,
    /// Take one that does not run off the list.
    Forget,
    /// The operator looked: a radio whose station ended does not transmit.
    Clear,
}

/// Does not keep the radio's place when the station is gone.
pub(crate) struct RadiosBoard(Weak<Shared>);

impl RadiosBoard {
    /// The other station that uses one of these, and what.
    pub(crate) fn taken(&self, uses: &[String]) -> Option<String> {
        let radios = self.0.upgrade()?;
        let others = known(&radios.dir).ok()?;
        others.iter().filter(|k| k.alive).find_map(|other| {
            let entry = other.entry.as_ref().ok()?;
            let both = uses.iter().find(|u| entry.uses.contains(u))?;
            Some(format!("{} uses {both} now", entry.name))
        })
    }

    pub(crate) fn change(&self, name: &str, what: RadiosChange) -> Result<(), String> {
        let radios = self.0.upgrade().ok_or("the station is stopping")?;
        if what == RadiosChange::Clear && same(name, &lock(&radios.own).entry.name) {
            let _held = enter(&radios.dir).map_err(|e| e.to_string())?;
            let mut own = lock(&radios.own);
            if !own.entry.unsure {
                return Err("this radio's station runs. Stop transmitting there".into());
            }
            let mut entry = own.entry.clone();
            entry.keyed = None;
            entry.unsure = false;
            save(&radios.dir, &radios.id, &entry).map_err(|e| e.to_string())?;
            own.entry = entry;
        } else {
            change_radio(&radios.dir, name, what)?;
        }
        radios.look();
        Ok(())
    }
}

/// Change the list of radios in `dir` as the operator says.
///
/// # Errors
///
/// No radio has this name, its station runs, or the folder is not usable.
pub fn change_radio(dir: &Path, name: &str, what: RadiosChange) -> Result<(), String> {
    let text = |e: io::Error| format!("{}: {e}", dir.display());
    let _held = enter(dir).map_err(text)?;
    let all = known(dir).map_err(text)?;
    let named = |k: &Known| match &k.entry {
        Ok(entry) => same(&entry.name, name),
        // One that cannot be read is shown by its file.
        Err(_) => k.id == name || k.id == id_of(name),
    };
    let at = all
        .iter()
        .position(named)
        .ok_or_else(|| format!("no radio is named {name}"))?;
    let one = &all[at];
    match what {
        RadiosChange::Up | RadiosChange::Down => {
            let mut order: Vec<&str> = all.iter().map(|k| k.id.as_str()).collect();
            let to = if what == RadiosChange::Up {
                at.saturating_sub(1)
            } else {
                (at + 1).min(all.len() - 1)
            };
            order.swap(at, to);
            let order = serde_json::to_string(&order).map_err(|e| e.to_string())?;
            write(&dir.join("order.json"), &order).map_err(text)
        }
        _ if one.alive => Err(format!("the station of {name} runs. Stop it first")),
        RadiosChange::Clear => match &one.entry {
            Ok(entry) => {
                let mut entry = entry.clone();
                entry.keyed = None;
                entry.unsure = false;
                save(dir, &one.id, &entry).map_err(text)
            }
            Err(_) => remove(dir, &one.id).map_err(text),
        },
        RadiosChange::Forget if state(one) == RadioState::Unsure => Err(format!(
            "{name} may still transmit. Look at the radio and say so first"
        )),
        RadiosChange::Forget => remove(dir, &one.id).map_err(text),
    }
}

fn remove(dir: &Path, id: &str) -> io::Result<()> {
    // The lock file stays: another station may be opening it right now.
    fs::remove_file(dir.join(format!("{id}.json")))
}

/// Every radio in `dir`, in the operator's order.
///
/// # Errors
///
/// The folder is not usable. One that is not there has no radios.
pub fn list_radios(dir: &Path) -> io::Result<Vec<RadioReport>> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let _held = enter(dir)?;
    Ok(known(dir)?.iter().map(|k| report(k, "")).collect())
}
