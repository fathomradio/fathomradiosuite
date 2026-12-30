// SPDX-License-Identifier: GPL-2.0-or-later

#![allow(unsafe_code)]

//! Correct this computer's clock, after the operator's press and the system's
//! own password prompt.
//!
//! The station runs as the operator and may not set the clock. It asks
//! `pkexec` to run `fathom-stationd step-clock MS` once, and that does nothing
//! but move the clock by so much. The amount is a difference, so it does not
//! matter how long the password takes. The kernel says whether something keeps
//! the clock right over the network, and then nobody moves it. Only Linux has
//! this so far.

use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Instant;

use fathom_ipc::{ClockReport, StationReport};

use crate::clock::ClockState;

/// The most that is corrected. More is a wrong date, which has other causes.
const MOST_MS: i64 = 86_400_000;
/// Corrections that the panel shows.
const KEEP: usize = 10;
/// A receiver that sends its time later than this is not understood.
const LATEST_MS: i64 = 2_000;

/// Whether something keeps this clock right over the network. `None` when the
/// system does not say.
#[must_use]
pub fn kept_by_network() -> Option<bool> {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: all zero is a valid `timex`, and with no mode set the call
        // only fills it in.
        let (state, time) = unsafe {
            let mut time: libc::timex = std::mem::zeroed();
            (libc::adjtimex(&raw mut time), time)
        };
        (state >= 0).then_some(time.status & libc::STA_UNSYNC == 0)
    }
    #[cfg(not(target_os = "linux"))]
    None
}

/// Move the clock by `ms`, as the program that `pkexec` runs.
///
/// # Errors
///
/// Why the clock was not moved.
#[allow(
    clippy::useless_conversion,
    clippy::unnecessary_fallible_conversions,
    irrefutable_let_patterns
)]
pub fn step(ms: i64) -> Result<(), String> {
    if ms == 0 || ms.abs() > MOST_MS {
        return Err("the clock moves by 1 ms to one day".into());
    }
    if kept_by_network() == Some(true) {
        return Err("the network keeps this clock right already".into());
    }
    #[cfg(target_os = "linux")]
    {
        // SAFETY: both calls get a valid pointer to a value that lives here.
        let done = unsafe {
            let mut now: libc::timespec = std::mem::zeroed();
            libc::clock_gettime(libc::CLOCK_REALTIME, &raw mut now) == 0 && {
                let (seconds, nanos) = moved(now.tv_sec.into(), now.tv_nsec.into(), ms);
                // These have 32 bits on a 32-bit ARM, where 2038 is the end.
                let (Ok(seconds), Ok(nanos)) = (seconds.try_into(), nanos.try_into()) else {
                    return Err("this system cannot hold that time".into());
                };
                (now.tv_sec, now.tv_nsec) = (seconds, nanos);
                libc::clock_settime(libc::CLOCK_REALTIME, &raw const now) == 0
            }
        };
        if done {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error().to_string())
        }
    }
    #[cfg(not(target_os = "linux"))]
    Err("set the clock in the settings of this system".into())
}

/// Seconds and nanoseconds, `ms` later.
#[cfg(any(target_os = "linux", test))]
fn moved(seconds: i64, nanos: i64, ms: i64) -> (i64, i64) {
    let nanos = nanos + ms.rem_euclid(1000) * 1_000_000;
    (
        seconds + ms.div_euclid(1000) + nanos / 1_000_000_000,
        nanos % 1_000_000_000,
    )
}

/// What the panel shows beside the clock. It is in no report.
#[derive(Default, serde::Serialize)]
pub(crate) struct Shown {
    /// Correct can be pressed.
    can: bool,
    /// Why not, or empty.
    why: String,
    /// The password prompt is open.
    waiting: bool,
    /// How late the receiver's times come, when the network keeps the clock
    /// right and so the difference is only that.
    late_ms: Option<i64>,
    /// Newest first.
    done: Vec<Line>,
}

#[derive(serde::Serialize)]
struct Line {
    ago_ms: u64,
    text: String,
}

#[derive(Default)]
struct Work {
    waiting: bool,
    done: Vec<(Instant, String)>,
}

/// The corrections of one station.
#[derive(Clone, Default)]
pub(crate) struct Corrections(Arc<Mutex<Work>>);

/// By how much to correct, or why not to.
fn amount(clock: &ClockReport, in_use: bool, kept: Option<bool>) -> Result<i64, String> {
    let offset = clock.offset_ms.ok_or("nothing was compared yet")?;
    let no = |why: &str| Err(why.to_string());
    if kept.is_none() {
        return no("set the clock in the settings of this system");
    }
    if kept == Some(true) {
        return no("the network keeps this clock right already");
    }
    if clock.stale {
        return no("the last time from the receiver is too old");
    }
    if offset.abs() > MOST_MS {
        return no("the two are more than a day apart; check both dates");
    }
    if offset == 0 {
        return no("there is no difference");
    }
    if offset.unsigned_abs() <= clock.uncertainty_ms.unwrap_or(0) {
        return no("the difference is no larger than the reference is unsure");
    }
    if in_use {
        return no("an app is using the transmitter");
    }
    Ok(offset)
}

/// An app that transmits, or follows a pass, counts on an even clock.
fn in_use(report: &StationReport) -> bool {
    report.lease.is_some() || report.tracking.is_some()
}

impl Corrections {
    fn work(&self) -> MutexGuard<'_, Work> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn shown(&self, report: &StationReport) -> Shown {
        let Some(clock) = &report.clock else {
            return Shown::default();
        };
        let kept = kept_by_network();
        let can = amount(clock, in_use(report), kept);
        let work = self.work();
        Shown {
            can: can.is_ok() && !work.waiting,
            why: can.err().unwrap_or_default(),
            waiting: work.waiting,
            late_ms: late(clock, kept),
            done: work
                .done
                .iter()
                .rev()
                .map(|(at, text)| Line {
                    ago_ms: u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX),
                    text: text.clone(),
                })
                .collect(),
        }
    }

    /// Ask for the password and correct the clock once. It does not wait.
    pub(crate) fn begin(
        &self,
        report: &StationReport,
        state: &Arc<Mutex<ClockState>>,
    ) -> Result<(), String> {
        let clock = report.clock.as_ref().ok_or("there is no reference")?;
        let ms = amount(clock, in_use(report), kept_by_network())?;
        let program = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut ask = Command::new("pkexec");
        ask.arg(program).args(["step-clock", &ms.to_string()]);
        self.run(ask, ms, Arc::clone(state))
    }

    fn run(&self, mut ask: Command, ms: i64, state: Arc<Mutex<ClockState>>) -> Result<(), String> {
        if std::mem::replace(&mut self.work().waiting, true) {
            return Err("the password prompt is open already".into());
        }
        let end = |this: &Self, text: String| {
            let mut work = this.work();
            work.waiting = false;
            work.done.push((Instant::now(), text));
            if work.done.len() > KEEP {
                work.done.remove(0);
            }
        };
        let child = ask
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn();
        let child = match child {
            Ok(child) => child,
            Err(err) => {
                let why = format!("this system cannot ask for the password (pkexec): {err}");
                end(self, format!("Not corrected: {why}"));
                return Err(why);
            }
        };
        let this = self.clone();
        // Without the thread the child still runs, so the wait must not fail.
        thread::spawn(move || {
            let text = match child.wait_with_output() {
                Ok(out) if out.status.success() => {
                    state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .corrected(ms);
                    format!("Moved by {ms:+} ms")
                }
                // What pkexec itself answers with.
                Ok(out) if out.status.code() == Some(126) => {
                    "Not corrected: the password prompt was closed".into()
                }
                Ok(out) if out.status.code() == Some(127) => {
                    "Not corrected: this system did not allow it".into()
                }
                Ok(out) => {
                    let said = String::from_utf8_lossy(&out.stderr);
                    let last = said.lines().last().unwrap_or("no reason was given");
                    format!(
                        "Not corrected: {}",
                        last.trim_start_matches("fathom-stationd: ")
                    )
                }
                Err(err) => format!("Not corrected: {err}"),
            };
            end(&this, text);
        });
        Ok(())
    }
}

/// With a clock that is right, the difference is the receiver's own delay.
fn late(clock: &ClockReport, kept: Option<bool>) -> Option<i64> {
    let late = -clock.offset_ms?;
    (kept == Some(true)
        && !clock.stale
        && clock.source == fathom_ipc::ClockSource::Gps
        && (1..=LATEST_MS).contains(&late))
    .then_some(late)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use fathom_ipc::ClockSource;

    use super::*;

    fn clock(offset_ms: i64) -> ClockReport {
        ClockReport {
            source: ClockSource::Gps,
            offset_ms: Some(offset_ms),
            uncertainty_ms: Some(500),
            age_ms: Some(10),
            stale: false,
            satellites: None,
            note: None,
            broadcast: None,
        }
    }

    #[test]
    fn a_step_carries_into_the_seconds_both_ways() {
        assert_eq!(moved(100, 900_000_000, 250), (101, 150_000_000));
        assert_eq!(moved(100, 100_000_000, -250), (99, 850_000_000));
        assert_eq!(moved(100, 0, -3_000), (97, 0));
    }

    #[test]
    fn nothing_out_of_reach_is_tried() {
        // Refused before the clock is touched.
        for ms in [0, MOST_MS + 1, -MOST_MS - 1, i64::MIN + 1] {
            assert!(step(ms).is_err());
        }
    }

    #[test]
    fn only_a_sure_and_needed_correction_is_offered() {
        let free = Some(false);
        assert_eq!(amount(&clock(-1_200), false, free), Ok(-1_200));
        let stale = ClockReport {
            stale: true,
            ..clock(1_200)
        };
        for (clock, in_use, kept, why) in [
            (clock(1_200), false, Some(true), "network"),
            (clock(1_200), false, None, "settings"),
            (clock(1_200), true, free, "transmitter"),
            (clock(400), false, free, "unsure"),
            (clock(MOST_MS + 1), false, free, "day"),
            (stale, false, free, "old"),
        ] {
            let said = amount(&clock, in_use, kept).unwrap_err();
            assert!(said.contains(why), "{said}");
        }
    }

    #[test]
    fn the_delay_of_a_receiver_is_told_only_beside_a_right_clock() {
        assert_eq!(late(&clock(-240), Some(true)), Some(240));
        assert_eq!(late(&clock(-240), Some(false)), None);
        assert_eq!(late(&clock(240), Some(true)), None);
        assert_eq!(late(&clock(-9_000), Some(true)), None);
    }

    /// Stand-ins for `pkexec`. None of them can touch the clock.
    #[cfg(unix)]
    #[test]
    fn each_end_of_the_prompt_is_noted_and_only_one_is_open() {
        let state = Arc::new(Mutex::new(ClockState::manual(1_200)));
        let all = Corrections::default();
        let ask = |script: &str| {
            let mut ask = Command::new("sh");
            ask.args(["-c", script]);
            ask
        };
        let left = || state.lock().unwrap().report(Instant::now()).offset_ms;
        let run = |script: &str| {
            all.run(ask(script), 1_200, Arc::clone(&state)).unwrap();
            assert!(all.run(ask("exit 0"), 1_200, Arc::clone(&state)).is_err());
            let until = Instant::now() + Duration::from_secs(10);
            while all.work().waiting {
                assert!(Instant::now() < until);
                thread::sleep(Duration::from_millis(5));
            }
            all.work().done.last().unwrap().1.clone()
        };
        assert!(run("sleep 0.2; exit 126").contains("closed"));
        assert!(run("sleep 0.2; exit 127").contains("allow"));
        assert_eq!(
            run("sleep 0.2; echo 'fathom-stationd: no luck' >&2; exit 1"),
            "Not corrected: no luck"
        );
        assert_eq!(left(), Some(1_200));
        assert_eq!(run("sleep 0.2"), "Moved by +1200 ms");
        assert_eq!(left(), Some(0));
        let none = Command::new("/nowhere/pkexec");
        assert!(all.run(none, 1, Arc::clone(&state)).is_err());
        assert!(!all.work().waiting);
    }
}
