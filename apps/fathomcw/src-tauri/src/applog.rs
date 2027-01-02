//! The desktop app's log file.
//!
//! Lines go to `fathom.log` in the log folder and to a short in-memory list
//! that Settings → Diagnostics shows and copies. The file is rotated at
//! [`MAX_BYTES`]: `fathom.log` becomes `fathom.1.log`, and so on, keeping
//! [`KEEP`] old files. `FATHOM_LOG=debug` logs more; `FATHOM_LOG_DIR` moves
//! the folder.
//!
//! The folder is `$XDG_STATE_HOME/fathom` (or `~/.local/state/fathom`) on
//! Linux, `%LOCALAPPDATA%\Fathom\logs` on Windows, and `~/Library/Logs/Fathom`
//! on macOS.

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;

/// Size at which the file is rotated.
pub const MAX_BYTES: u64 = 1024 * 1024;
/// Rotated files kept beside the current one.
pub const KEEP: usize = 3;
/// Lines kept in memory for the diagnostics view.
const RECENT: usize = 400;

pub struct AppLog {
    dir: PathBuf,
    level: log::LevelFilter,
    file: Mutex<Option<(File, u64)>>,
    recent: Mutex<VecDeque<String>>,
}

static LOG: OnceLock<AppLog> = OnceLock::new();

/// The log folder for this computer.
#[must_use]
pub fn log_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("FATHOM_LOG_DIR").filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir);
    }
    let home = || {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map_or_else(|| PathBuf::from("."), PathBuf::from)
    };
    if cfg!(target_os = "windows") {
        if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|dir| !dir.is_empty()) {
            return PathBuf::from(local).join("Fathom").join("logs");
        }
        return home()
            .join("AppData")
            .join("Local")
            .join("Fathom")
            .join("logs");
    }
    if cfg!(target_os = "macos") {
        return home().join("Library").join("Logs").join("Fathom");
    }
    if let Some(state) = std::env::var_os("XDG_STATE_HOME").filter(|dir| !dir.is_empty()) {
        return PathBuf::from(state).join("fathom");
    }
    home().join(".local").join("state").join("fathom")
}

/// Starts logging to `dir`. Later calls do nothing.
pub fn init(dir: PathBuf) {
    let level = match std::env::var("FATHOM_LOG")
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "trace" => log::LevelFilter::Trace,
        "debug" => log::LevelFilter::Debug,
        "warn" => log::LevelFilter::Warn,
        "error" => log::LevelFilter::Error,
        "off" => log::LevelFilter::Off,
        _ => log::LevelFilter::Info,
    };
    let app = AppLog::new(dir, level);
    if LOG.set(app).is_ok() {
        if let Some(app) = LOG.get() {
            if log::set_logger(app).is_ok() {
                log::set_max_level(level);
            }
        }
    }
}

/// The current log file, when logging started.
#[must_use]
pub fn file_path() -> Option<PathBuf> {
    LOG.get().map(AppLog::path)
}

/// The newest lines, oldest first.
#[must_use]
pub fn recent() -> Vec<String> {
    LOG.get().map(AppLog::lines).unwrap_or_default()
}

impl AppLog {
    #[must_use]
    pub fn new(dir: PathBuf, level: log::LevelFilter) -> Self {
        Self {
            dir,
            level,
            file: Mutex::new(None),
            recent: Mutex::new(VecDeque::new()),
        }
    }

    #[must_use]
    pub fn path(&self) -> PathBuf {
        self.dir.join("fathom.log")
    }

    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        self.recent.lock().iter().cloned().collect()
    }

    /// Adds one line to the file and the in-memory list.
    pub fn write_line(&self, line: &str) {
        {
            let mut recent = self.recent.lock();
            if recent.len() == RECENT {
                recent.pop_front();
            }
            recent.push_back(line.to_string());
        }
        let mut file = self.file.lock();
        if file.is_none() {
            *file = self.open();
        }
        let Some((handle, size)) = file.as_mut() else {
            return;
        };
        if handle
            .write_all(line.as_bytes())
            .and_then(|()| handle.write_all(b"\n"))
            .is_err()
        {
            *file = None;
            return;
        }
        *size += line.len() as u64 + 1;
        if *size >= MAX_BYTES {
            *file = None;
            rotate(&self.dir);
        }
    }

    fn open(&self) -> Option<(File, u64)> {
        std::fs::create_dir_all(&self.dir).ok()?;
        let path = self.path();
        let handle = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok()?;
        let size = handle.metadata().map(|meta| meta.len()).unwrap_or(0);
        Some((handle, size))
    }
}

/// `fathom.log` → `fathom.1.log` → … → `fathom.KEEP.log`, the oldest dropped.
fn rotate(dir: &Path) {
    let name = |n: usize| {
        if n == 0 {
            dir.join("fathom.log")
        } else {
            dir.join(format!("fathom.{n}.log"))
        }
    };
    let _ = std::fs::remove_file(name(KEEP));
    for n in (0..KEEP).rev() {
        let _ = std::fs::rename(name(n), name(n + 1));
    }
}

impl log::Log for AppLog {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= self.level && !noisy(metadata.target(), metadata.level())
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!(
            "{} {:<5} {}: {}",
            utc_stamp(SystemTime::now()),
            record.level(),
            short_target(record.target()),
            record.args()
        );
        self.write_line(&line);
    }

    fn flush(&self) {
        if let Some((handle, _)) = self.file.lock().as_mut() {
            let _ = handle.flush();
        }
    }
}

/// Libraries that log every request at info: only their warnings are kept.
fn noisy(target: &str, level: log::Level) -> bool {
    let ours = target.starts_with("fathom") || target == "rigctld";
    !ours && level > log::Level::Warn
}

fn short_target(target: &str) -> &str {
    target.rsplit("::").next().unwrap_or(target)
}

/// `2026-12-11T23:40:12Z`.
#[must_use]
pub fn utc_stamp(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let rest = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        (rest / 60) % 60,
        rest % 60
    )
}

/// Days since 1970-01-01 to a calendar date (proleptic Gregorian).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn stamps_are_utc_dates() {
        assert_eq!(utc_stamp(UNIX_EPOCH), "1970-01-01T00:00:00Z");
        let leap = UNIX_EPOCH + Duration::from_secs(951_782_400 + 3661);
        assert_eq!(utc_stamp(leap), "2000-02-29T01:01:01Z");
        let later = UNIX_EPOCH + Duration::from_secs(1_796_944_212);
        assert_eq!(utc_stamp(later), "2026-12-10T23:10:12Z");
    }

    #[test]
    fn the_file_rotates_and_keeps_a_few_old_ones() {
        let dir = std::env::temp_dir().join(format!("fathom-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = AppLog::new(dir.clone(), log::LevelFilter::Info);
        let line = "x".repeat(4095);
        // Enough for five rotations.
        for _ in 0..(5 * MAX_BYTES as usize / 4096 + 10) {
            log.write_line(&line);
        }
        assert!(dir.join("fathom.log").exists());
        for n in 1..=KEEP {
            let old = dir.join(format!("fathom.{n}.log"));
            let size = std::fs::metadata(&old).unwrap().len();
            assert!(
                (MAX_BYTES..MAX_BYTES + 4096 + 1).contains(&size),
                "{n}: {size}"
            );
        }
        assert!(!dir.join(format!("fathom.{}.log", KEEP + 1)).exists());
        assert_eq!(log.lines().len(), RECENT);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn library_chatter_below_warn_is_dropped() {
        assert!(noisy("tao::platform", log::Level::Info));
        assert!(!noisy("tao::platform", log::Level::Warn));
        assert!(!noisy("fathom_desktop::spots", log::Level::Info));
        assert!(!noisy("rigctld", log::Level::Info));
    }
}
