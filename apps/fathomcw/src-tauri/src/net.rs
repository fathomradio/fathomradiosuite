//! One switch that keeps the desktop app off the internet.
//!
//! Two things here use it: PSK Reporter uploads and the look for newer
//! versions. Both are off until chosen, and both ask [`Net`] first. The radio,
//! the spot port, the station and receivers on the operator's own network are
//! not the internet and go on.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;
use tauri::State;

use crate::spots::SpotDesk;

/// What a feature says while the switch is on.
pub const OFFLINE: &str =
    "FathomCW is kept off the internet. Change it under Settings, Diagnostics";

/// The switch as it was left. It lives with the settings of this instance and
/// not in the window, so that nothing is asked before the window is there.
pub struct Net {
    file: PathBuf,
    off: AtomicBool,
    changing: Mutex<()>,
}

impl Net {
    pub fn open(folder: &Path) -> Self {
        let file = folder.join("offline");
        Self {
            // A file that cannot be looked at counts as offline.
            off: AtomicBool::new(file.try_exists().unwrap_or(true)),
            file,
            changing: Mutex::new(()),
        }
    }

    pub fn is_off(&self) -> bool {
        self.off.load(Ordering::SeqCst)
    }

    /// Runs `ask`, or says why not while the switch is on.
    pub fn when_on<T>(&self, ask: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        if self.is_off() {
            return Err(OFFLINE.into());
        }
        ask()
    }

    fn set(&self, off: bool) -> Result<(), String> {
        let _one = self.changing.lock();
        // Off at once, whatever the disk says. On only when that is kept.
        if off {
            self.off.store(true, Ordering::SeqCst);
        }
        let done = if off {
            let folder = self.file.parent().unwrap_or(Path::new(""));
            std::fs::create_dir_all(folder).and_then(|()| {
                std::fs::write(&self.file, "FathomCW asks nothing on the internet.\n")
            })
        } else {
            match std::fs::remove_file(&self.file) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                done => done,
            }
        };
        done.map_err(|e| format!("the switch was not kept: {e}"))?;
        self.off.store(off, Ordering::SeqCst);
        Ok(())
    }
}

#[tauri::command]
pub fn net_offline(net: State<'_, Arc<Net>>) -> bool {
    net.is_off()
}

/// The page turns PSK Reporter on again itself, when it was chosen.
#[tauri::command(async)]
pub fn net_set_offline(
    net: State<'_, Arc<Net>>,
    desk: State<'_, SpotDesk>,
    off: bool,
) -> Result<(), String> {
    let kept = net.set(off);
    if net.is_off() {
        // What waits to be sent is dropped.
        desk.psk.configure(false, "", "", "")?;
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_holds_requests_back_and_is_kept_for_the_next_start() {
        let dir = std::env::temp_dir().join(format!("fathomcw-net-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let net = Net::open(&dir);
        assert_eq!(net.when_on(|| Ok(7)), Ok(7));
        net.set(true).unwrap();
        let refused = net.when_on(|| -> Result<(), String> { panic!("it was asked") });
        assert_eq!(refused, Err(OFFLINE.into()));
        assert!(Net::open(&dir).is_off());
        net.set(false).unwrap();
        net.set(false).unwrap();
        assert!(!net.is_off() && !Net::open(&dir).is_off());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn it_goes_off_even_when_that_cannot_be_kept() {
        let file = std::env::temp_dir().join(format!("fathomcw-net-file-{}", std::process::id()));
        std::fs::write(&file, "x").unwrap();
        // A folder cannot be made below a file.
        let net = Net {
            file: file.join("sub").join("offline"),
            off: AtomicBool::new(false),
            changing: Mutex::new(()),
        };
        assert!(net.set(true).is_err());
        assert!(net.is_off());
        std::fs::remove_file(&file).unwrap();
    }
}
