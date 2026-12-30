// SPDX-License-Identifier: GPL-2.0-or-later

//! Whose station this is: the callsign, grid square and height that the
//! operator wrote on the panel, kept once for all apps of this computer.
//!
//! Several stations on one computer read the same file, so a change made at
//! one reaches the apps of the others. Neither a report nor the log holds it.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use fathom_ipc::StationIdentity;

/// How often the file is looked at for a change by another station.
const LOOK: Duration = Duration::from_secs(1);

/// `fathom/station.json` in the user's data folder.
pub fn default_file() -> Option<PathBuf> {
    Some(crate::setups::default_file()?.with_file_name("station.json"))
}

/// What is kept. Nothing before the first time, or when it cannot be read.
#[must_use]
pub fn read(file: &Path) -> StationIdentity {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str::<StationIdentity>(&text).ok())
        .and_then(|kept| kept.checked().ok())
        .unwrap_or_default()
}

/// Keep `identity`, or nothing when it is empty.
///
/// # Errors
///
/// A value makes no sense, or the file cannot be written.
pub fn write(file: &Path, identity: &StationIdentity) -> Result<StationIdentity, String> {
    let identity = identity.clone().checked()?;
    let problem = |e: std::io::Error| format!("{}: {e}", file.display());
    if identity.is_empty() {
        return match std::fs::remove_file(file) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(problem(e)),
            _ => Ok(identity),
        };
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(problem)?;
    }
    let text = serde_json::to_string_pretty(&identity).map_err(|e| e.to_string())?;
    // Beside it first, so a failed write leaves the old one whole.
    let partial = file.with_extension("partial");
    std::fs::write(&partial, text + "\n").map_err(problem)?;
    std::fs::rename(&partial, file).map_err(problem)?;
    Ok(identity)
}

/// Watches the file for the station's loop.
pub(crate) struct Watch {
    file: PathBuf,
    looked: Option<Instant>,
    /// When the file was changed, and its length. None while there is none.
    stamp: Option<(SystemTime, u64)>,
    now: StationIdentity,
}

impl Watch {
    pub(crate) fn new(file: PathBuf) -> Self {
        let mut watch = Self {
            file,
            looked: None,
            stamp: None,
            now: StationIdentity::default(),
        };
        watch.changed(Instant::now());
        watch
    }

    pub(crate) fn now(&self) -> &StationIdentity {
        &self.now
    }

    /// The identity, when it is another one than at the last look.
    pub(crate) fn changed(&mut self, now: Instant) -> Option<&StationIdentity> {
        if self
            .looked
            .is_some_and(|at| now.saturating_duration_since(at) < LOOK)
        {
            return None;
        }
        self.looked = Some(now);
        let stamp = std::fs::metadata(&self.file)
            .ok()
            .and_then(|m| Some((m.modified().ok()?, m.len())));
        if stamp == self.stamp {
            return None;
        }
        self.stamp = stamp;
        let kept = read(&self.file);
        if kept == self.now {
            return None;
        }
        self.now = kept;
        Some(&self.now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_kept_checked_and_forgotten() {
        let dir = std::env::temp_dir().join(format!("fathom-owner-{}", std::process::id()));
        let file = dir.join("deep").join("station.json");
        assert!(read(&file).is_empty());
        let mut watch = Watch::new(file.clone());
        let mine = StationIdentity {
            call: " n0call ".into(),
            grid: "fn31PR".into(),
            height_m: Some(12.0),
            ..StationIdentity::default()
        };
        let kept = write(&file, &mine).unwrap();
        assert_eq!(
            (kept.call.as_str(), kept.grid.as_str()),
            ("N0CALL", "FN31pr")
        );
        assert_eq!(read(&file), kept);
        let later = Instant::now() + 2 * LOOK;
        assert_eq!(watch.changed(later), Some(&kept));
        assert_eq!(watch.changed(later + LOOK), None);
        let bad = StationIdentity {
            call: "nobody".into(),
            ..StationIdentity::default()
        };
        assert!(write(&file, &bad).is_err());
        assert_eq!(read(&file), kept, "the old one stays");
        write(&file, &StationIdentity::default()).unwrap();
        assert!(!file.exists() && read(&file).is_empty());
        assert!(watch.changed(later + 2 * LOOK).unwrap().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
