// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! A desktop app's log for diagnosis.
//!
//! Lines of the [`log`] crate go to `APP.log` in the folder the app names, and
//! to a short list in memory that its help page shows. A named instance gives
//! a folder of its own. At [`MAX_BYTES`] the file becomes `APP.1.log`, and
//! [`KEEP`] old ones stay. Nothing is sent anywhere.
//!
//! `FATHOM_LOG` is `error`, `warn`, `info`, `debug`, `trace` or `off`. When it
//! is set, the lines go to the console, too. Without it the level is `info`
//! and the console stays quiet.
//!
//! What an app writes should not hold calls, names, places or passwords. The
//! help page takes them out again before the operator copies the lines.
//!
//! Writing takes a lock and touches the disk, so never log from an audio
//! callback.

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError, TryLockError};
use std::time::{SystemTime, UNIX_EPOCH};

use log::{Level, LevelFilter};
use serde::Serialize;

/// Size at which the file is put aside.
pub const MAX_BYTES: u64 = 1024 * 1024;
/// Old files kept beside the current one.
pub const KEEP: usize = 3;
/// Lines kept in memory.
const RECENT: usize = 400;
/// Longest line, in characters.
const LONGEST: usize = 1000;

/// What a help page shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct View {
    /// The current file.
    pub file: String,
    /// Why nothing can be written there.
    pub problem: Option<String>,
    /// The newest lines, oldest first.
    pub lines: Vec<String>,
}

#[derive(Default)]
struct Kept {
    file: Option<(File, u64)>,
    problem: Option<String>,
    recent: VecDeque<String>,
    /// The last thing said, and how often it was said again since.
    last: String,
    again: u32,
}

struct AppLog {
    app: String,
    folder: PathBuf,
    level: LevelFilter,
    console: bool,
    kept: Mutex<Kept>,
}

static LOG: OnceLock<AppLog> = OnceLock::new();

/// Starts the log of `app` in `folder`, and writes down a panic from here on.
/// Later calls do nothing.
pub fn start(app: &str, version: &str, folder: PathBuf) {
    let asked = std::env::var("FATHOM_LOG").unwrap_or_default();
    let level = level_of(&asked);
    let new = AppLog::new(app, folder, level, !asked.trim().is_empty());
    if LOG.set(new).is_err() {
        return;
    }
    let Some(ours) = LOG.get() else { return };
    if log::set_logger(ours).is_err() {
        return;
    }
    log::set_max_level(level);
    // What was there goes first: it may let a transmitter go.
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        previous(info);
        ours.panicked(&info.to_string());
    }));
    ours.say(Level::Info, app, &format!("{app} {version} started"));
}

/// The log as it is now. None before [`start`].
#[must_use]
pub fn view() -> Option<View> {
    LOG.get().map(AppLog::view)
}

/// Writes down what the window showed to the operator.
pub fn from_window(problem: bool, text: &str) {
    if let Some(ours) = LOG.get() {
        let level = if problem { Level::Warn } else { Level::Info };
        if level <= ours.level {
            ours.say(level, "window", text);
        }
    }
}

fn level_of(asked: &str) -> LevelFilter {
    asked.trim().parse().unwrap_or(LevelFilter::Info)
}

impl AppLog {
    fn new(app: &str, folder: PathBuf, level: LevelFilter, console: bool) -> Self {
        Self {
            app: app.into(),
            folder,
            level,
            console,
            kept: Mutex::default(),
        }
    }

    fn name(&self, old: usize) -> PathBuf {
        self.folder.join(match old {
            0 => format!("{}.log", self.app),
            n => format!("{}.{n}.log", self.app),
        })
    }

    fn view(&self) -> View {
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let mut lines: Vec<String> = kept.recent.iter().cloned().collect();
        lines.extend(more(kept.again));
        View {
            file: self.name(0).display().to_string(),
            problem: kept.problem.clone(),
            lines,
        }
    }

    fn say(&self, level: Level, who: &str, text: &str) {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        self.write(&mut kept, level, who, text);
    }

    /// The thread that panics may be the one that is writing.
    fn panicked(&self, text: &str) {
        let mut kept = match self.kept.try_lock() {
            Ok(kept) => kept,
            Err(TryLockError::Poisoned(kept)) => kept.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        self.write(&mut kept, Level::Error, "panic", text);
    }

    fn write(&self, kept: &mut Kept, level: Level, who: &str, text: &str) {
        // One line each, whatever is in it.
        let text: String = text
            .chars()
            .take(LONGEST)
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let said = format!("{level:<5} {who}: {text}");
        // A fault that is met every second is not written every second.
        if said == kept.last {
            kept.again = kept.again.saturating_add(1);
            return;
        }
        if let Some(line) = more(kept.again) {
            self.line(kept, &line);
        }
        kept.again = 0;
        self.line(kept, &format!("{} {said}", utc(SystemTime::now())));
        kept.last = said;
    }

    fn line(&self, kept: &mut Kept, line: &str) {
        if self.console {
            // A console that is gone is no reason to stop.
            let _ = writeln!(std::io::stderr(), "{line}");
        }
        if kept.recent.len() == RECENT {
            kept.recent.pop_front();
        }
        kept.recent.push_back(line.to_owned());
        kept.problem = self
            .keep(kept, line)
            .err()
            .map(|e| format!("nothing is written: {e}"));
    }

    fn keep(&self, kept: &mut Kept, line: &str) -> std::io::Result<()> {
        // A file that failed is opened again for the next line.
        let (mut file, size) = match kept.file.take() {
            Some(open) => open,
            None => self.open()?,
        };
        file.write_all(format!("{line}\n").as_bytes())?;
        let size = size + line.len() as u64 + 1;
        if size < MAX_BYTES {
            kept.file = Some((file, size));
            return Ok(());
        }
        drop(file);
        let _ = std::fs::remove_file(self.name(KEEP));
        for old in (0..KEEP).rev() {
            let _ = std::fs::rename(self.name(old), self.name(old + 1));
        }
        Ok(())
    }

    fn open(&self) -> std::io::Result<(File, u64)> {
        std::fs::create_dir_all(&self.folder)?;
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(self.name(0))?;
        let size = file.metadata()?.len();
        Ok((file, size))
    }
}

fn more(again: u32) -> Option<String> {
    (again > 0).then(|| {
        let times = if again == 1 { "time" } else { "times" };
        format!("                     the same {again} more {times}")
    })
}

impl log::Log for AppLog {
    fn enabled(&self, about: &log::Metadata<'_>) -> bool {
        // Of the libraries only what went wrong, unless more was asked for.
        let ours = about.target().starts_with("fathom");
        let quiet = !ours && self.level <= LevelFilter::Info && about.level() > Level::Warn;
        about.level() <= self.level && !quiet
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            let who = record.target().rsplit("::").next().unwrap_or_default();
            self.say(record.level(), who, &record.args().to_string());
        }
    }

    fn flush(&self) {}
}

/// `2026-12-11T23:40:12Z`.
fn utc(time: SystemTime) -> String {
    let secs = time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (year, month, day) = date(i64::try_from(secs / 86_400).unwrap_or(0));
    let (hour, minute, second) = (secs / 3600 % 24, secs / 60 % 60, secs % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// The Gregorian date so many days after 1970-01-01.
fn date(days: i64) -> (i64, i64, i64) {
    // Years counted from March, in eras of 400 years, so a leap day is last.
    let from_march = days + 719_468;
    let era = from_march.div_euclid(146_097);
    let day = from_march.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let of_month = day - (153 * month + 2) / 5 + 1;
    let (month, next) = if month < 10 {
        (month + 3, 0)
    } else {
        (month - 9, 1)
    };
    (year + era * 400 + next, month, of_month)
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fathom-applog-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn log_in(dir: &Path) -> AppLog {
        AppLog::new("test", dir.into(), LevelFilter::Info, false)
    }

    #[test]
    fn times_are_utc_dates() {
        for (secs, says) in [
            (0, "1970-01-01T00:00:00Z"),
            (951_782_400 + 3661, "2000-02-29T01:01:01Z"),
            (951_868_800, "2000-03-01T00:00:00Z"),
            (1_796_944_212, "2026-12-10T23:10:12Z"),
        ] {
            assert_eq!(utc(UNIX_EPOCH + Duration::from_secs(secs)), says);
        }
    }

    #[test]
    fn old_files_are_kept_and_the_oldest_goes() {
        let dir = folder("rotate");
        let log = log_in(&dir);
        for n in 0..(5 * MAX_BYTES / 900) {
            log.say(Level::Info, "me", &format!("{n} {}", "x".repeat(900)));
        }
        for old in 1..=KEEP {
            let size = std::fs::metadata(log.name(old)).unwrap().len();
            assert!(
                (MAX_BYTES..MAX_BYTES + 2000).contains(&size),
                "{old}: {size}"
            );
        }
        assert!(log.name(0).exists() && !log.name(KEEP + 1).exists());
        assert_eq!(log.view().lines.len(), RECENT);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_fault_met_again_and_again_is_written_once_and_counted() {
        let dir = folder("again");
        let log = log_in(&dir);
        for _ in 0..5 {
            log.say(Level::Warn, "radio", "it does not\nanswer");
        }
        let seen = log.view().lines;
        assert!(
            seen[0].ends_with("WARN  radio: it does not answer"),
            "{seen:?}"
        );
        assert_eq!(seen.len(), 2);
        assert!(seen[1].ends_with("the same 4 more times"), "{seen:?}");
        log.say(Level::Info, "radio", "it answers");
        assert_eq!(log.view().lines.len(), 3);
        let written = std::fs::read_to_string(log.name(0)).unwrap();
        assert_eq!(written.lines().count(), 3);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_folder_that_cannot_be_written_is_told_and_the_lines_are_still_shown() {
        let dir = folder("blocked");
        std::fs::write(&dir, "a file").unwrap();
        let log = log_in(&dir);
        log.say(Level::Info, "me", "one");
        assert!(log
            .view()
            .problem
            .unwrap()
            .starts_with("nothing is written"));
        assert_eq!(log.view().lines.len(), 1);
        std::fs::remove_file(&dir).unwrap();
        log.say(Level::Info, "me", "two");
        assert_eq!(log.view().problem, None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_panic_while_a_line_is_written_does_not_wait_for_ever() {
        let dir = folder("panic");
        let log = log_in(&dir);
        let writing = log.kept.lock().unwrap();
        log.panicked("in the middle");
        drop(writing);
        log.panicked("afterwards");
        let seen = log.view().lines;
        assert_eq!(seen.len(), 1);
        assert!(seen[0].ends_with("ERROR panic: afterwards"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn libraries_are_quiet_until_more_is_asked_for() {
        use log::{Log, Metadata};
        let about = |target, level| Metadata::builder().target(target).level(level).build();
        let mut log = log_in(Path::new("."));
        assert!(log.enabled(&about("fathom_ipc::link", Level::Info)));
        assert!(!log.enabled(&about("fathom_ipc::link", Level::Debug)));
        assert!(!log.enabled(&about("tao::window", Level::Info)));
        assert!(log.enabled(&about("tao::window", Level::Warn)));
        log.level = level_of("Debug");
        assert!(log.enabled(&about("tao::window", Level::Debug)));
        assert_eq!(level_of("loud"), LevelFilter::Info);
        assert_eq!(level_of("off"), LevelFilter::Off);
    }
}
