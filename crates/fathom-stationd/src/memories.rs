// SPDX-License-Identifier: GPL-2.0-or-later

//! Frequencies the operator keeps under a name, and stepping through them.
//!
//! The list is on this computer and not in the radio, so it is the same for
//! every radio. Stepping only receives: it ends when anything else moves the
//! dial or wants to transmit, and never starts again by itself.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

const MOST: usize = 200;
const LONGEST_NAME: usize = 32;
/// A change is seen by everyone who reads the list.
static CHANGING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// One kept frequency.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Memory {
    pub name: String,
    pub freq_hz: u64,
    /// Empty leaves the mode as it is.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
}

/// `fathom/memories.json` in the user's data folder.
pub fn default_file() -> Option<PathBuf> {
    Some(crate::setups::default_file()?.with_file_name("memories.json"))
}

/// The list, by frequency.
///
/// # Errors
///
/// It is there and cannot be read.
pub fn read(file: &Path) -> Result<Vec<Memory>, String> {
    let problem = |e: &dyn std::fmt::Display| format!("{}: {e}", file.display());
    match std::fs::read_to_string(file) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| problem(&e)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(problem(&e)),
    }
}

fn change(file: &Path, change: impl FnOnce(&mut Vec<Memory>)) -> Result<(), String> {
    let _one = CHANGING.lock().unwrap_or_else(|p| p.into_inner());
    let mut list = read(file)?;
    change(&mut list);
    if list.len() > MOST {
        return Err(format!("at most {MOST} are kept. Remove one first"));
    }
    list.sort_by(|a, b| (a.freq_hz, &a.name).cmp(&(b.freq_hz, &b.name)));
    let problem = |e: std::io::Error| format!("{}: {e}", file.display());
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(problem)?;
    }
    let text = serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?;
    // Beside it first, so a failed write leaves the old one whole.
    let partial = file.with_extension("partial");
    std::fs::write(&partial, text + "\n").map_err(problem)?;
    std::fs::rename(&partial, file).map_err(problem)
}

/// Keep one, over an earlier one of the same name.
///
/// # Errors
///
/// It has no usable name or frequency, or the list cannot be written.
pub fn keep(file: &Path, new: Memory) -> Result<(), String> {
    let name = new.name.trim().to_string();
    if name.is_empty() || name.chars().count() > LONGEST_NAME || name.chars().any(char::is_control)
    {
        return Err(format!("a name has 1 to {LONGEST_NAME} letters"));
    }
    if new.freq_hz == 0 {
        return Err("the radio has not said its frequency".into());
    }
    change(file, |list| {
        list.retain(|m| m.name != name);
        list.push(Memory { name, ..new });
    })
}

/// # Errors
///
/// There is none of that name, or the list cannot be written.
pub fn remove(file: &Path, name: &str) -> Result<(), String> {
    find(file, name)?;
    change(file, |list| list.retain(|m| m.name != name))
}

/// # Errors
///
/// There is none of that name.
pub fn find(file: &Path, name: &str) -> Result<Memory, String> {
    let list = read(file)?;
    let found = list.into_iter().find(|m| m.name == name);
    found.ok_or_else(|| "it is not kept any more".into())
}

/// How far a radio may round the frequency it was given.
const NEAR_HZ: u64 = 100;
/// A radio that is not there after this long was turned by hand.
const ARRIVE: Duration = Duration::from_secs(3);
/// The meter settles first.
const SETTLE: Duration = Duration::from_millis(300);
/// It moves on this long after a signal has gone.
const GONE: Duration = Duration::from_secs(3);

/// What the stepping knows of the radio.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen {
    pub freq_hz: u64,
    /// Tunings that are still under way.
    pub moving: bool,
    /// Decibels over S9, and when it was read.
    pub signal: Option<(i32, Instant)>,
}

/// What to do now.
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    Stay,
    Tune(u64, Option<String>),
    /// It is over, and why.
    End(&'static str),
}

/// Stepping through a list.
pub struct Scan {
    list: Vec<Memory>,
    at: usize,
    dwell: Duration,
    /// Stay while a signal is at least this strong, in decibels over S9.
    above_db: Option<i32>,
    /// When it was sent to the present one. None before the first.
    sent: Option<Instant>,
    arrived: Option<Instant>,
    heard: Option<Instant>,
}

impl Scan {
    /// # Errors
    ///
    /// There are fewer than two.
    pub fn new(list: Vec<Memory>, dwell_s: u8, above_db: Option<i32>) -> Result<Self, String> {
        if list.len() < 2 {
            return Err("keep at least two frequencies first".into());
        }
        Ok(Self {
            at: list.len() - 1,
            list,
            dwell: Duration::from_secs(u64::from(dwell_s.clamp(1, 60))),
            above_db,
            sent: None,
            arrived: None,
            heard: None,
        })
    }

    /// The name of the one it is at, and whether a signal holds it there.
    #[must_use]
    pub fn at(&self) -> (&str, bool) {
        (&self.list[self.at].name, self.heard.is_some())
    }

    pub fn next(&mut self, seen: Seen, now: Instant) -> Next {
        let Some(sent) = self.sent else {
            return self.go(now);
        };
        let here = seen.freq_hz.abs_diff(self.list[self.at].freq_hz) <= NEAR_HZ;
        let Some(arrived) = self.arrived else {
            if here && !seen.moving {
                self.arrived = Some(now);
            } else if now.saturating_duration_since(sent) > ARRIVE {
                return Next::End("the radio did not go there");
            }
            return Next::Stay;
        };
        if !here {
            return Next::End("the dial was turned");
        }
        if let (Some(above), Some((db, at))) = (self.above_db, seen.signal) {
            if at >= arrived + SETTLE && db >= above {
                self.heard = Some(now);
            }
        }
        if let Some(heard) = self.heard {
            if now.saturating_duration_since(heard) < GONE {
                return Next::Stay;
            }
            return self.go(now);
        }
        if now.saturating_duration_since(arrived) < self.dwell {
            return Next::Stay;
        }
        self.go(now)
    }

    fn go(&mut self, now: Instant) -> Next {
        self.at = (self.at + 1) % self.list.len();
        self.sent = Some(now);
        self.arrived = None;
        self.heard = None;
        let to = &self.list[self.at];
        Next::Tune(to.freq_hz, Some(to.mode.clone()).filter(|m| !m.is_empty()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(name: &str, freq_hz: u64, mode: &str) -> Memory {
        Memory {
            name: name.into(),
            freq_hz,
            mode: mode.into(),
        }
    }

    #[test]
    fn the_list_is_kept_by_frequency_and_name() {
        let dir = std::env::temp_dir().join(format!("fathom-memories-{}", std::process::id()));
        let file = dir.join("memories.json");
        assert_eq!(read(&file), Ok(vec![]));
        keep(&file, of(" Net ", 14_300_000, "USB")).unwrap();
        keep(&file, of("CW calling", 7_030_000, "CW")).unwrap();
        keep(&file, of("Net", 14_290_000, "USB")).unwrap();
        let names: Vec<_> = read(&file).unwrap();
        assert_eq!(
            names,
            [
                of("CW calling", 7_030_000, "CW"),
                of("Net", 14_290_000, "USB")
            ]
        );
        assert!(keep(&file, of("  ", 1, "")).is_err() && keep(&file, of("x", 0, "")).is_err());
        assert_eq!(find(&file, "Net").unwrap().freq_hz, 14_290_000);
        remove(&file, "Net").unwrap();
        assert!(remove(&file, "Net").is_err() && read(&file).unwrap().len() == 1);
        // A damaged list is not written over.
        std::fs::write(&file, "{").unwrap();
        assert!(keep(&file, of("Net", 1, "")).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    const S: Duration = Duration::from_secs(1);

    fn at(freq_hz: u64) -> Seen {
        Seen {
            freq_hz,
            ..Seen::default()
        }
    }

    #[test]
    fn it_steps_round_and_a_turned_dial_ends_it() {
        let list = vec![of("a", 7_000_000, "CW"), of("b", 14_000_000, "")];
        assert!(Scan::new(list[..1].to_vec(), 5, None).is_err());
        let mut scan = Scan::new(list, 5, None).unwrap();
        let t = Instant::now();
        assert_eq!(
            scan.next(at(1), t),
            Next::Tune(7_000_000, Some("CW".into()))
        );
        assert_eq!(scan.next(at(1), t + S), Next::Stay, "on its way");
        assert_eq!(scan.next(at(7_000_010), t + 2 * S), Next::Stay);
        assert_eq!(scan.next(at(7_000_010), t + 6 * S), Next::Stay);
        assert_eq!(
            scan.next(at(7_000_010), t + 7 * S),
            Next::Tune(14_000_000, None)
        );
        assert_eq!(scan.at(), ("b", false));
        assert_eq!(scan.next(at(14_000_000), t + 8 * S), Next::Stay);
        assert_eq!(
            scan.next(at(14_003_000), t + 9 * S),
            Next::End("the dial was turned")
        );
        assert_eq!(
            scan.next(at(14_000_000), t + 13 * S),
            Next::Tune(7_000_000, Some("CW".into()))
        );
        assert_eq!(
            scan.next(at(1), t + 17 * S),
            Next::End("the radio did not go there")
        );
    }

    #[test]
    fn a_signal_holds_it_until_it_has_gone() {
        let list = vec![of("a", 7_000_000, ""), of("b", 14_000_000, "")];
        let mut scan = Scan::new(list, 2, Some(-12)).unwrap();
        let t = Instant::now();
        let hears = |db, read| Seen {
            freq_hz: 7_000_000,
            moving: false,
            signal: Some((db, read)),
        };
        assert!(matches!(scan.next(at(1), t), Next::Tune(..)));
        assert_eq!(scan.next(hears(40, t), t + S), Next::Stay);
        assert!(!scan.at().1, "that was the last frequency's signal");
        assert_eq!(scan.next(hears(-6, t + 2 * S), t + 2 * S), Next::Stay);
        assert!(scan.at().1);
        for n in 3..20 {
            assert_eq!(scan.next(hears(-6, t + n * S), t + n * S), Next::Stay);
        }
        assert_eq!(scan.next(hears(-40, t + 20 * S), t + 20 * S), Next::Stay);
        assert!(matches!(
            scan.next(hears(-40, t + 22 * S), t + 22 * S),
            Next::Tune(..)
        ));
    }
}
