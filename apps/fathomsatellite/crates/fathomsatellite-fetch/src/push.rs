//! Sends announcements to the one address that the operator set up, such as a
//! topic of a push service. The text is the whole request.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use serde::Serialize;

use crate::{Clock, Get, Push};

/// Characters in one announcement.
pub const MAX_TEXT: usize = 500;
/// Seconds after which an announcement that waited is not sent any more.
pub const STALE: i64 = 60;
/// Seconds in which the same announcement is sent only once.
const AGAIN: i64 = 300;
/// Announcements that may wait at once.
const WAITING: usize = 10;

/// How the last announcement went.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    /// UTC Unix seconds at which the site last took one.
    pub good: Option<i64>,
    /// What went wrong with the last one.
    pub error: Option<String>,
}

#[derive(Default)]
struct State {
    waiting: VecDeque<(Push, String, i64)>,
    /// Taken lately. A second open page says the same again.
    taken: VecDeque<(String, i64)>,
    last: Sent,
    /// Raised when the address changes, so that an answer from the old one is
    /// not taken for the new one's.
    round: u64,
    stop: bool,
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    get: Arc<dyn Get>,
    clock: Clock,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Has its own thread, so that a slow download does not hold up a pass. Drop
/// waits for the one that is being sent and drops the rest.
pub(crate) struct Pusher {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Pusher {
    pub(crate) fn start(get: Arc<dyn Get>, clock: Clock) -> Result<Self, String> {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            wake: Condvar::new(),
            get,
            clock,
        });
        let work = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("announcements".into())
            .spawn(move || run(&work))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }

    pub(crate) fn last(&self) -> Sent {
        self.shared.lock().last.clone()
    }

    pub(crate) fn drop_waiting(&self) {
        self.shared.lock().waiting.clear();
    }

    /// Drop what waits, because the address changed.
    pub(crate) fn forget(&self) {
        let mut state = self.shared.lock();
        state.waiting.clear();
        state.last = Sent::default();
        state.round += 1;
    }

    pub(crate) fn say(&self, to: Push, text: &str, again: bool) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() || text.chars().count() > MAX_TEXT || text.chars().any(char::is_control)
        {
            return Err("this announcement cannot be sent".into());
        }
        let mut state = self.shared.lock();
        if state.waiting.len() >= WAITING {
            return Err("too many announcements are waiting".into());
        }
        let now = (self.shared.clock)();
        state
            .taken
            .retain(|(_, at)| (now - AGAIN..=now).contains(at));
        if !again && state.taken.iter().any(|(old, _)| old == text) {
            return Ok(());
        }
        state.taken.push_back((text.to_owned(), now));
        state.waiting.push_back((to, text.to_owned(), now));
        self.shared.wake.notify_all();
        Ok(())
    }
}

impl Drop for Pusher {
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.wake.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(shared: &Shared) {
    let mut state = shared.lock();
    while !state.stop {
        let Some((to, text, since)) = state.waiting.pop_front() else {
            state = shared
                .wake
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
            continue;
        };
        if (shared.clock)() - since > STALE {
            state.last.error = Some("An announcement came too late and was not sent".into());
            continue;
        }
        let round = state.round;
        drop(state);
        let answer = shared.get.post(&to, &text);
        state = shared.lock();
        if state.round != round {
            continue;
        }
        let site = to.site();
        let wrong = match answer {
            Ok(200..=299) => None,
            Ok(status @ (401 | 403)) => {
                Some(format!("{site} does not accept the login, error {status}"))
            }
            Ok(429) => Some(format!("{site} is sent too much from here")),
            Ok(status) => Some(format!("{site} answered with error {status}")),
            Err(failure) => Some(format!("No answer: {}", failure.why)),
        };
        if wrong.is_none() {
            state.last.good = Some((shared.clock)());
        }
        state.last.error = wrong;
    }
}
