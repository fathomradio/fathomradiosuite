//! A voltage on an antenna socket, for as long as it is wanted.
//!
//! A receiver keeps the voltage when a program just ends, so it is switched
//! off here: at the end, and when the program is told to stop.

use std::sync::{Mutex, MutexGuard, Once, PoisonError};

type Off = Box<dyn Fn() + Send>;

/// How to switch off each voltage that is on.
static ON: Mutex<Vec<(u64, Off)>> = Mutex::new(Vec::new());

/// Only switching off is ever done with it, so a thread that failed while it
/// had this does no harm.
fn on() -> MutexGuard<'static, Vec<(u64, Off)>> {
    ON.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A voltage that is on until this is dropped.
pub struct Supply(u64);

impl Supply {
    /// `off` switches it off. Call this before it is switched on.
    pub fn until_dropped(off: impl Fn() + Send + 'static) -> Result<Self, String> {
        static HANDLER: Once = Once::new();
        let mut set = Ok(());
        HANDLER.call_once(|| {
            set = ctrlc::set_handler(|| {
                // Kept until the end, so that a receiver that is just being
                // closed waits.
                let all = on();
                all.iter().for_each(|(_, off)| off());
                // As a shell reports a program ended by Ctrl-C.
                std::process::exit(130);
            });
        });
        set.map_err(|err| format!("the voltage on the antenna socket: {err}"))?;
        let mut all = on();
        let number = all.last().map_or(0, |(last, _)| last + 1);
        all.push((number, Box::new(off)));
        Ok(Self(number))
    }
}

impl Drop for Supply {
    fn drop(&mut self) {
        let mut all = on();
        if let Some(at) = all.iter().position(|(number, _)| *number == self.0) {
            (all.remove(at).1)();
        }
    }
}
