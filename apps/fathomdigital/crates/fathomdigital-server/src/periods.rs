//! Reads the periods of FT8, FT4, JS8, WSPR, JT65, JT9 and JT4 on a thread of its own.
//!
//! A period can take a second to read, and the sound device waits for less.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use fathomdigital_core::SampleRate;
use fathomdigital_modes::ft::decode::{Decode, Depth, PeriodDecoder};
use fathomdigital_modes::ft::known::Expected;
use fathomdigital_modes::ft::message::CallBook;
use fathomdigital_modes::ft::periods::{Period, Periods};
use fathomdigital_modes::ft::FtMode;
use fathomdigital_modes::jt::{self, Jt};
use fathomdigital_modes::{ft_mode, jt_mode, wspr};

/// Periods that may wait for their turn. A computer that is slower than this
/// never catches up, so one is left out instead.
const WAITING: usize = 2;

/// A mode that is read a period at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeriodMode {
    Ft(FtMode),
    Wspr,
    Jt(Jt),
}

impl From<FtMode> for PeriodMode {
    fn from(mode: FtMode) -> Self {
        Self::Ft(mode)
    }
}

impl PeriodMode {
    /// The mode with this catalog id.
    #[must_use]
    pub fn named(id: &str) -> Option<Self> {
        match id {
            "wspr" => Some(Self::Wspr),
            _ => ft_mode(id)
                .map(Self::Ft)
                .or_else(|| jt_mode(id).map(Self::Jt)),
        }
    }

    /// Catalog id.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Ft(mode) => mode.id(),
            Self::Wspr => "wspr",
            Self::Jt(mode) => mode.id,
        }
    }

    /// Width of a signal, from the lowest tone to past the highest.
    #[must_use]
    pub fn width_hz(self) -> f64 {
        match self {
            Self::Ft(mode) => mode.width_hz(),
            Self::Wspr => 4.0 / wspr::SYMBOL_S,
            Self::Jt(mode) => mode.width_hz(),
        }
    }

    fn periods(self) -> Periods {
        match self {
            Self::Ft(mode) => Periods::new(mode),
            Self::Wspr => Periods::timed(wspr::timing()),
            Self::Jt(mode) => Periods::timed(mode.timing()),
        }
    }
}

/// A message of another mode as those of FT8 are told.
fn told(text: String, bits: u128, [snr_db, dt_s, quality]: [f32; 3], lowest_hz: f64) -> Decode {
    Decode {
        text,
        bits,
        snr_db,
        dt_s,
        freq_hz: lowest_hz as f32,
        drift_hz: None,
        quality,
        subtracted: false,
        guessed: false,
        focused: false,
        assumed: false,
        combined: false,
    }
}

/// What was read in one period.
#[derive(Clone, Debug, PartialEq)]
pub struct ReadPeriod {
    /// UTC in milliseconds since 1970 at which it started.
    pub start_ms: i64,
    /// `None` when this computer was too slow and the period was left out.
    pub found: Option<Vec<Decode>>,
    /// A first look before the period was over. The whole of it follows.
    pub early: bool,
}

/// Where to look, and for what. It counts from the next period on.
#[derive(Clone, Debug, Default)]
struct Looks {
    /// Where to look closer.
    near: Option<f64>,
    /// How far up to look.
    top: f64,
    expected: Expected,
}

/// Cuts audio into periods and reads them beside whoever brings the audio.
pub struct PeriodReader {
    periods: Periods,
    live: bool,
    looks: Arc<Mutex<Looks>>,
    work: Sender<Period>,
    done: Receiver<ReadPeriod>,
    /// Whole periods that are not read yet.
    waiting: usize,
    left_out: Vec<ReadPeriod>,
}

impl PeriodReader {
    /// `live` audio leaves a period out rather than fall behind. Only FT8
    /// and FT4 are read differently by the depth and the place.
    #[must_use]
    pub fn new(mode: impl Into<PeriodMode>, depth: Depth, live: bool) -> Self {
        let mode = mode.into();
        let (work, periods) = channel::<Period>();
        let (tell, done) = channel();
        let looks = Arc::new(Mutex::new(Looks::default()));
        let chosen = Arc::clone(&looks);
        // Not joined, so that a window that closes does not wait for a long
        // read. The thread ends after the period it is on.
        thread::spawn(move || {
            let mode = match mode {
                PeriodMode::Ft(mode) => mode,
                PeriodMode::Wspr => {
                    let mut decoder = wspr::decode::PeriodDecoder::default();
                    let middle = 1.5 / wspr::SYMBOL_S;
                    return read_whole(&periods, &tell, |period| {
                        let found = decoder.decode(&period.audio, period.rate);
                        let told = found.into_iter().map(|d| {
                            let levels = [d.snr_db, d.dt_s, d.quality];
                            Decode {
                                drift_hz: Some(d.drift_hz),
                                ..told(d.text, d.bits.into(), levels, d.freq_hz - middle)
                            }
                        });
                        told.collect()
                    });
                }
                PeriodMode::Jt(mode) => {
                    let mut decoder = jt::decode::PeriodDecoder::new(mode);
                    return read_whole(&periods, &tell, |period| {
                        let found = decoder.decode(&period.audio, period.rate);
                        let told = found.into_iter().map(|d| {
                            told(d.text, d.bits, [d.snr_db, d.dt_s, d.quality], d.freq_hz)
                        });
                        told.collect()
                    });
                }
            };
            let mut decoder = PeriodDecoder::new(mode);
            let mut calls = CallBook::default();
            for period in periods {
                // The early look has to be a quick one. The weak ones come later.
                decoder.set_depth(if period.early { Depth::Fast } else { depth });
                let looks: Looks = chosen
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                decoder.set_focus(looks.near.filter(|_| !period.early));
                decoder.set_top(looks.top);
                decoder.expect(&looks.expected);
                // The first look at a period is no other period.
                decoder.set_start(Some(period.start_ms));
                let read = ReadPeriod {
                    start_ms: period.start_ms,
                    found: Some(decoder.decode(&period.audio, period.rate, &mut calls)),
                    early: period.early,
                };
                if tell.send(read).is_err() {
                    break;
                }
            }
        });
        Self {
            periods: mode.periods(),
            live,
            looks,
            work,
            done,
            waiting: 0,
            left_out: Vec::new(),
        }
    }

    /// Read each period of FT8 also a first time, two seconds before the rest.
    pub fn set_early(&mut self, early: bool) {
        self.periods.set_early(early);
    }

    /// Look closer at the signals near this place, by their lowest tone.
    pub fn set_focus(&mut self, hz: Option<f64>) {
        self.looks().near = hz;
    }

    /// What a message near that place is expected to hold.
    pub fn expect(&mut self, expected: Expected) {
        self.looks().expected = expected;
    }

    fn looks(&self) -> MutexGuard<'_, Looks> {
        self.looks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Look for signals up to this place, for a receiver that is wider than
    /// usual. Below 3500 Hz nothing changes.
    pub fn set_top(&mut self, hz: f64) {
        self.looks().top = hz;
    }

    /// Take `samples`, the last of which was heard at `now_ms`.
    pub fn push(&mut self, samples: &[f32], rate: SampleRate, now_ms: i64) {
        for period in self.periods.push(samples, rate, now_ms) {
            let early = period.early;
            if early && self.waiting > 0 {
                // This computer has enough to do. The whole period follows.
                continue;
            }
            if self.live && !early && self.waiting >= WAITING {
                self.left_out.push(ReadPeriod {
                    start_ms: period.start_ms,
                    found: None,
                    early,
                });
            } else if self.work.send(period).is_ok() {
                self.waiting += usize::from(!early);
            }
        }
    }

    /// Periods read since the last call.
    pub fn take(&mut self) -> Vec<ReadPeriod> {
        let mut out = std::mem::take(&mut self.left_out);
        while let Ok(read) = self.done.try_recv() {
            self.waiting -= usize::from(!read.early);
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
        let read = self.done.recv().ok()?;
        self.waiting -= usize::from(!read.early);
        Some(read)
    }

    /// Drop the period being collected, after a gap or a retune. Those that
    /// are complete are still read.
    pub fn reset(&mut self) {
        self.periods.reset();
    }
}

/// Read each period once and in the same way.
fn read_whole(
    periods: &Receiver<Period>,
    tell: &Sender<ReadPeriod>,
    mut read: impl FnMut(&Period) -> Vec<Decode>,
) {
    for period in periods {
        let read = ReadPeriod {
            start_ms: period.start_ms,
            found: Some(read(&period)),
            early: false,
        };
        if tell.send(read).is_err() {
            break;
        }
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
