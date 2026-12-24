//! Listening goes on after the window was closed, when the operator wants it.
//! Nothing can be sent while nobody sees the window.
//!
//! The app that runs has a claim on its own folder. The next start asks there
//! for the window, hidden or not, and ends. No socket is opened for this.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use fathom_instance::{Claim, Instance, Only};

const LOOK: Duration = Duration::from_millis(300);

#[derive(Default)]
pub struct Hidden {
    /// The operator wants listening to go on.
    pub keep: AtomicBool,
    /// Something is listened to.
    pub listening: AtomicBool,
    now: AtomicBool,
    /// Another start can bring the window back.
    returns: AtomicBool,
}

impl Hidden {
    /// Whether nobody can see the window.
    pub fn now(&self) -> bool {
        self.now.load(Ordering::SeqCst)
    }

    /// Say that another start can bring the window back.
    pub fn returns(&self) {
        self.returns.store(true, Ordering::SeqCst);
    }

    /// Whether another start can bring the window back.
    pub fn can_return(&self) -> bool {
        self.returns.load(Ordering::SeqCst)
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

/// Take the window's claim, or end because another start's window came up.
///
/// # Errors
///
/// The folder cannot be written, or the app that has it does not answer.
pub fn first(instance: &Instance, folder: &Path) -> Result<Option<Only>, String> {
    match instance.claim(folder).map_err(|e| e.to_string())? {
        Claim::First(only) => Ok(Some(only)),
        Claim::Second => Ok(None),
    }
}

/// Call `show` each time another start wants the window.
pub fn answer(only: Only, show: impl Fn() + Send + 'static) {
    thread::spawn(move || loop {
        if only.asked() {
            show();
        }
        thread::sleep(LOOK);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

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
