//! Reads FT8 and FT4 periods on a thread of its own.
//!
//! A period can take a second to read, and the sound device waits for less.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;

use fathomdigital_core::SampleRate;
use fathomdigital_modes::ft::decode::{Decode, Depth, PeriodDecoder};
use fathomdigital_modes::ft::message::CallBook;
use fathomdigital_modes::ft::periods::{Period, Periods};
use fathomdigital_modes::ft::FtMode;

/// Periods that may wait for their turn. A computer that is slower than this
/// never catches up, so one is left out instead.
const WAITING: usize = 2;

/// What was read in one period.
#[derive(Clone, Debug, PartialEq)]
pub struct ReadPeriod {
    /// UTC in milliseconds since 1970 at which it started.
    pub start_ms: i64,
    /// `None` when this computer was too slow and the period was left out.
    pub found: Option<Vec<Decode>>,
}

/// Cuts audio into periods and reads them beside whoever brings the audio.
pub struct PeriodReader {
    periods: Periods,
    live: bool,
    work: Sender<Period>,
    done: Receiver<ReadPeriod>,
    waiting: usize,
    left_out: Vec<ReadPeriod>,
}

impl PeriodReader {
    /// `live` audio leaves a period out rather than fall behind.
    #[must_use]
    pub fn new(mode: FtMode, depth: Depth, live: bool) -> Self {
        let (work, periods) = channel::<Period>();
        let (tell, done) = channel();
        // Not joined, so that a window that closes does not wait for a long
        // read. The thread ends after the period it is on.
        thread::spawn(move || {
            let mut decoder = PeriodDecoder::new(mode);
            decoder.set_depth(depth);
            let mut calls = CallBook::default();
            for period in periods {
                let found = Some(decoder.decode(&period.audio, period.rate, &mut calls));
                let start_ms = period.start_ms;
                if tell.send(ReadPeriod { start_ms, found }).is_err() {
                    break;
                }
            }
        });
        Self {
            periods: Periods::new(mode),
            live,
            work,
            done,
            waiting: 0,
            left_out: Vec::new(),
        }
    }

    /// Take `samples`, the last of which was heard at `now_ms`.
    pub fn push(&mut self, samples: &[f32], rate: SampleRate, now_ms: i64) {
        for period in self.periods.push(samples, rate, now_ms) {
            if self.live && self.waiting >= WAITING {
                self.left_out.push(ReadPeriod {
                    start_ms: period.start_ms,
                    found: None,
                });
            } else if self.work.send(period).is_ok() {
                self.waiting += 1;
            }
        }
    }

    /// Periods read since the last call.
    pub fn take(&mut self) -> Vec<ReadPeriod> {
        let mut out = std::mem::take(&mut self.left_out);
        while let Ok(read) = self.done.try_recv() {
            self.waiting -= 1;
            out.push(read);
        }
        out.sort_by_key(|read| read.start_ms);
        out
    }

    /// Wait for the next period that was handed over. `None` when there is
    /// none left, or reading failed.
    pub fn wait(&mut self) -> Option<ReadPeriod> {
        if self.waiting == 0 {
            return None;
        }
        self.waiting -= 1;
        self.done.recv().ok()
    }

    /// Drop the period being collected, after a gap or a retune. Those that
    /// are complete are still read.
    pub fn reset(&mut self) {
        self.periods.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_computer_leaves_periods_out_and_says_so() {
        let quiet = vec![0.0; 8_000 * 75];
        for (live, least) in [(true, 1), (false, 0)] {
            let mut reader = PeriodReader::new(FtMode::Ft4, Depth::Fast, live);
            // Ten periods arrive at once.
            reader.push(&quiet, SampleRate::HZ_8K, 75_000);
            let mut all = std::mem::take(&mut reader.left_out);
            assert_eq!(all.is_empty(), least == 0);
            while let Some(read) = reader.wait() {
                assert_eq!(read.found, Some(Vec::new()));
                all.push(read);
            }
            all.sort_by_key(|read| read.start_ms);
            let starts: Vec<i64> = all.iter().map(|read| read.start_ms).collect();
            assert_eq!(starts, (0..10).map(|n| n * 7_500).collect::<Vec<_>>());
        }
    }
}
