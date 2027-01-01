// SPDX-License-Identifier: GPL-2.0-or-later

//! The radio's own band scope, for the panel. It is asked for while somebody
//! looks at the panel, and the radio's scope is left as it was after that. A
//! radio that sends none only leaves the picture empty.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use fathom_rig::native::{Sweep, SCOPE_WIDTHS};

/// A picture older than this is not shown.
const OLD: Duration = Duration::from_secs(3);
/// How long the radio gets for its first picture.
const FIRST: Duration = Duration::from_secs(5);
/// How long until a radio that refused is asked again.
const AGAIN: Duration = Duration::from_secs(10);
/// How long one look may hold the radio.
const LOOK: Duration = Duration::from_millis(60);

/// Said when the radio took the request and sends nothing.
const SILENT: &str = "The radio sends no scope. If it is on a USB port, in its menu set CI-V USB Port to Unlink from [REMOTE] and CI-V USB Baud Rate to 115200.";

/// What the panel shows.
#[derive(Default)]
pub(crate) struct ScopeBoard {
    newest: Mutex<(Option<(Instant, Sweep)>, String)>,
    /// The width that the operator chose and the radio does not have yet.
    width: Mutex<Option<u32>>,
}

/// The operator chose a width.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Width {
    width_hz: u32,
}

/// The picture on the page.
#[derive(serde::Serialize)]
pub(crate) struct Picture {
    #[serde(flatten)]
    line: Option<Points>,
    /// Why there is none.
    #[serde(skip_serializing_if = "String::is_empty")]
    problem: String,
}

#[derive(serde::Serialize)]
struct Points {
    low_hz: i64,
    high_hz: i64,
    top: u8,
    levels: Vec<u8>,
}

impl ScopeBoard {
    fn put(&self, sweep: Option<Sweep>, problem: &str) {
        let mut newest = self.newest.lock().unwrap_or_else(PoisonError::into_inner);
        *newest = (sweep.map(|s| (Instant::now(), s)), problem.into());
    }

    /// Keep a width for the radio. False when it has no such width.
    pub(crate) fn choose(&self, width: &Width) -> bool {
        let known = SCOPE_WIDTHS.contains(&width.width_hz);
        if known {
            *self.width.lock().unwrap_or_else(PoisonError::into_inner) = Some(width.width_hz);
        }
        known
    }

    fn take_width(&self) -> Option<u32> {
        self.width
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    pub(crate) fn picture(&self) -> Picture {
        let newest = self.newest.lock().unwrap_or_else(PoisonError::into_inner);
        let line = newest.0.as_ref().filter(|(at, _)| at.elapsed() < OLD);
        Picture {
            line: line.map(|(_, s)| Points {
                low_hz: s.low_hz,
                high_hz: s.high_hz,
                top: s.top,
                levels: s.levels.clone(),
            }),
            problem: newest.1.clone(),
        }
    }
}

/// What reads the scope: the native radio.
pub(crate) trait Source {
    fn start_scope(&mut self) -> std::io::Result<()>;
    fn read_scope(&mut self, until: Instant) -> std::io::Result<Option<Sweep>>;
    fn set_scope_width(&mut self, width_hz: u32) -> std::io::Result<()>;
    fn stop_scope(&mut self) -> std::io::Result<()>;
}

impl Source for fathom_rig::native::Session {
    fn start_scope(&mut self) -> std::io::Result<()> {
        Self::start_scope(self)
    }
    fn read_scope(&mut self, until: Instant) -> std::io::Result<Option<Sweep>> {
        Self::read_scope(self, until)
    }
    fn set_scope_width(&mut self, width_hz: u32) -> std::io::Result<()> {
        Self::set_scope_width(self, width_hz)
    }
    fn stop_scope(&mut self) -> std::io::Result<()> {
        Self::stop_scope(self)
    }
}

/// When the scope is started, read and stopped.
#[derive(Default)]
pub(crate) struct Watch {
    /// Since when it runs without a picture, or since its last one.
    running: Option<Instant>,
    /// When a radio that refused may be asked again.
    again: Option<Instant>,
    /// Why the radio did not take the width, until the next choice.
    refused: String,
}

impl Watch {
    /// One turn of the worker.
    pub(crate) fn work(&mut self, radio: &mut dyn Source, looked: bool, board: &ScopeBoard) {
        if !looked {
            self.stop(radio);
            return;
        }
        if self.again.is_some_and(|at| Instant::now() < at) {
            return;
        }
        if self.running.is_none() {
            if let Err(err) = radio.start_scope() {
                self.again = Some(Instant::now() + AGAIN);
                board.put(None, &format!("The band scope did not start: {err}"));
                return;
            }
            self.running = Some(Instant::now());
        }
        if let Some(width) = board.take_width() {
            self.refused = match radio.set_scope_width(width) {
                Ok(()) => String::new(),
                Err(err) => format!("The width was not set: {err}"),
            };
        }
        match radio.read_scope(Instant::now() + LOOK) {
            Ok(Some(sweep)) => {
                self.running = Some(Instant::now());
                board.put(Some(sweep), &self.refused);
            }
            Ok(None) => {
                if self.running.is_some_and(|since| since.elapsed() >= FIRST) {
                    board.put(None, SILENT);
                }
            }
            // The port is gone. It is started anew once the dial is read again.
            Err(_) => self.running = None,
        }
    }

    /// Leave the radio's scope as it was.
    pub(crate) fn stop(&mut self, radio: &mut dyn Source) {
        self.again = None;
        if self.running.take().is_some() {
            let _ = radio.stop_scope();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        did: Vec<&'static str>,
        refuses: bool,
        lost: bool,
    }

    impl Source for Fake {
        fn start_scope(&mut self) -> std::io::Result<()> {
            self.did.push("start");
            if self.refuses {
                return Err(std::io::Error::other("CI-V command refused"));
            }
            Ok(())
        }
        fn read_scope(&mut self, _: Instant) -> std::io::Result<Option<Sweep>> {
            if self.lost {
                return Err(std::io::ErrorKind::NotConnected.into());
            }
            Ok(Some(Sweep {
                low_hz: 1,
                high_hz: 2,
                levels: vec![3],
                top: 160,
            }))
        }
        fn set_scope_width(&mut self, width_hz: u32) -> std::io::Result<()> {
            self.did.push("width");
            if width_hz == 5_000 {
                return Err(std::io::Error::other("CI-V command refused"));
            }
            Ok(())
        }
        fn stop_scope(&mut self) -> std::io::Result<()> {
            self.did.push("stop");
            Ok(())
        }
    }

    #[test]
    fn it_runs_only_while_somebody_looks() {
        let (mut radio, mut watch, board) = <(Fake, Watch, ScopeBoard)>::default();
        watch.work(&mut radio, false, &board);
        assert!(radio.did.is_empty());
        watch.work(&mut radio, true, &board);
        watch.work(&mut radio, true, &board);
        assert_eq!(board.picture().line.unwrap().levels, [3]);
        watch.work(&mut radio, false, &board);
        watch.stop(&mut radio);
        assert_eq!(radio.did, ["start", "stop"]);
    }

    #[test]
    fn a_width_is_sent_once_and_a_refusal_is_said() {
        let (mut radio, mut watch, board) = <(Fake, Watch, ScopeBoard)>::default();
        assert!(!board.choose(&Width { width_hz: 7 }));
        assert!(board.choose(&Width { width_hz: 5_000 }));
        watch.work(&mut radio, true, &board);
        watch.work(&mut radio, true, &board);
        assert_eq!(radio.did, ["start", "width"]);
        let picture = board.picture();
        assert!(picture.line.is_some() && picture.problem.contains("width"));
        assert!(board.choose(&Width { width_hz: 10_000 }));
        watch.work(&mut radio, true, &board);
        assert!(board.picture().problem.is_empty());
    }

    #[test]
    fn a_refusal_is_said_and_not_repeated_at_once() {
        let (mut radio, mut watch, board) = <(Fake, Watch, ScopeBoard)>::default();
        radio.refuses = true;
        watch.work(&mut radio, true, &board);
        watch.work(&mut radio, true, &board);
        assert_eq!(radio.did, ["start"]);
        assert!(board.picture().problem.contains("refused"));
        // A lost port starts it anew.
        let (mut radio, mut watch) = <(Fake, Watch)>::default();
        radio.lost = true;
        watch.work(&mut radio, true, &board);
        radio.lost = false;
        watch.work(&mut radio, true, &board);
        assert_eq!(radio.did, ["start", "start"]);
        assert!(board.picture().problem.is_empty());
    }
}
