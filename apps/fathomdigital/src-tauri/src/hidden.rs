//! Listening goes on after the window was closed, when the operator wants it.
//! Nothing can be sent while nobody sees the window.
//!
//! A hidden app leaves a file in its own folder. The next start asks there for
//! the window and ends. No socket is opened for this.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

const LOOK: Duration = Duration::from_millis(300);
/// How long the next start waits for a hidden app. One that crashed leaves its
/// file behind and never answers.
const ANSWER: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct Hidden {
    /// The operator wants listening to go on.
    pub keep: AtomicBool,
    /// Something is listened to.
    pub listening: AtomicBool,
    now: AtomicBool,
}

impl Hidden {
    /// Whether nobody can see the window.
    pub fn now(&self) -> bool {
        self.now.load(Ordering::SeqCst)
    }

    /// The window is hidden, or back. True when that is a change.
    pub fn set(&self, hidden: bool) -> bool {
        self.now.swap(hidden, Ordering::SeqCst) != hidden
    }

    /// Whether closing the window should only hide it.
    pub fn should(&self) -> bool {
        self.keep.load(Ordering::SeqCst) && self.listening.load(Ordering::SeqCst)
    }

    /// Why nothing may be sent now.
    pub fn may_send(&self) -> Result<(), String> {
        if self.now() {
            return Err("the window is closed, so nothing is sent".into());
        }
        Ok(())
    }
}

fn mark(folder: &Path) -> PathBuf {
    folder.join("window.hidden")
}

fn wish(folder: &Path) -> PathBuf {
    folder.join("window.wanted")
}

/// Say that the app is hidden, and wait until another start wants the window or
/// `back` says that it is here again. True when another start wanted it.
pub fn wait(folder: &Path, back: impl Fn() -> bool) -> Result<bool, String> {
    let _ = std::fs::remove_file(wish(folder));
    std::fs::write(mark(folder), b"").map_err(|e| e.to_string())?;
    let wanted = loop {
        if wish(folder).exists() {
            break true;
        }
        if back() {
            break false;
        }
        thread::sleep(LOOK);
    };
    let _ = std::fs::remove_file(wish(folder));
    let _ = std::fs::remove_file(mark(folder));
    Ok(wanted)
}

/// Ask a hidden app for its window. True when it answered, so this start is
/// not needed.
pub fn ask(folder: &Path) -> bool {
    ask_for(folder, ANSWER)
}

fn ask_for(folder: &Path, most: Duration) -> bool {
    if !mark(folder).exists() || std::fs::write(wish(folder), b"").is_err() {
        return false;
    }
    let until = Instant::now() + most;
    while Instant::now() < until {
        thread::sleep(LOOK / 6);
        if !mark(folder).exists() {
            return true;
        }
    }
    let _ = std::fs::remove_file(wish(folder));
    let _ = std::fs::remove_file(mark(folder));
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("fathomdigital-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn another_start_brings_the_window_back_and_is_not_needed() {
        let folder = folder("hidden");
        assert!(!ask(&folder), "nothing is hidden");
        let there = folder.clone();
        let app = thread::spawn(move || wait(&there, || false));
        let until = Instant::now() + Duration::from_secs(5);
        while !mark(&folder).exists() && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(ask(&folder));
        assert_eq!(app.join().unwrap(), Ok(true));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        // It came back by itself.
        assert_eq!(wait(&folder, || true), Ok(false));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_a_crash_left_behind_does_not_stop_the_next_start() {
        let folder = folder("crashed");
        std::fs::write(mark(&folder), b"").unwrap();
        assert!(!ask_for(&folder, Duration::from_millis(200)));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn nothing_is_sent_while_it_is_hidden() {
        let hidden = Hidden::default();
        hidden.keep.store(true, Ordering::SeqCst);
        assert!(!hidden.should(), "it does not listen");
        hidden.listening.store(true, Ordering::SeqCst);
        assert!(hidden.should());
        assert!(hidden.may_send().is_ok());
        assert!(hidden.set(true) && !hidden.set(true));
        assert!(hidden.may_send().is_err());
        assert!(hidden.set(false) && hidden.may_send().is_ok());
    }
}
