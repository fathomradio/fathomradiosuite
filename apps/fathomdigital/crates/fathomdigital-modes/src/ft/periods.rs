//! Cuts live audio into the periods the UTC clock sets.

use fathomdigital_core::SampleRate;

use super::decode::START_S;
use super::wave::FtMode;

/// Later than usual that a signal can start and still be heard to its end.
const LATE_S: f64 = 0.9;
/// Audio kept of a period that is not whole, as a share of it. A signal needs
/// most of its tones.
const LEAST_PART: f64 = 0.6;

/// When a period of FT8 can be read for the first time, from its start. All
/// parts of a message on time have been heard then, and only the last known
/// tones are missing.
const EARLY_S: f64 = 12.0;

/// The audio of one period, from its start.
#[derive(Clone, Debug, PartialEq)]
pub struct Period {
    /// UTC in milliseconds since 1970 at which it started.
    pub start_ms: i64,
    pub rate: SampleRate,
    /// Shorter than a period: it ends when every usual signal has ended, so
    /// that there is time to read it before the next one starts.
    pub audio: Vec<f32>,
    /// Not all of it yet. The rest follows with the whole period.
    pub early: bool,
}

/// How long the periods of a mode are, and how much of each is listened to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timing {
    pub period_ms: u32,
    /// From the start of a period until every usual signal has ended.
    pub listened_s: f64,
}

impl From<FtMode> for Timing {
    fn from(mode: FtMode) -> Self {
        Self {
            period_ms: mode.period_ms(),
            listened_s: START_S + mode.length_s() + LATE_S,
        }
    }
}

/// Collects audio until a period is complete.
///
/// Sound arrives in pieces and a little late, now more and now less. The
/// piece that was the least late says how the samples lie on the clock.
#[derive(Debug)]
pub struct Periods {
    timing: Timing,
    /// Whether there is time to read a period before it is over.
    can_early: bool,
    early: bool,
    rate: Option<SampleRate>,
    /// Samples taken since the start or the last [`reset`](Self::reset).
    taken: u64,
    /// UTC of the first sample, by the least late piece of this period and of
    /// the one before.
    origin_ms: Option<f64>,
    fresh_origin_ms: f64,
    /// Period being collected, by number since 1970.
    current: Option<i64>,
    audio: Vec<f32>,
}

impl Periods {
    #[must_use]
    pub fn new(mode: FtMode) -> Self {
        Self {
            can_early: mode == FtMode::Ft8,
            ..Self::timed(mode.into())
        }
    }

    /// Periods of another length, which are only given whole.
    #[must_use]
    pub fn timed(timing: Timing) -> Self {
        Self {
            timing,
            can_early: false,
            early: false,
            rate: None,
            taken: 0,
            origin_ms: None,
            fresh_origin_ms: f64::INFINITY,
            current: None,
            audio: Vec::new(),
        }
    }

    /// Give each period of FT8 also before it is over.
    pub fn set_early(&mut self, early: bool) {
        self.early = early && self.can_early;
    }

    /// Forget what was collected, after a gap or a retune.
    pub fn reset(&mut self) {
        *self = Self {
            can_early: self.can_early,
            early: self.early,
            ..Self::timed(self.timing)
        };
    }

    /// Take `samples`, the last of which was heard at `now_ms`. Gives the
    /// periods this completes.
    pub fn push(&mut self, samples: &[f32], rate: SampleRate, now_ms: i64) -> Vec<Period> {
        if self.rate.is_some_and(|known| known != rate) {
            self.reset();
        }
        self.rate = Some(rate);
        let per_ms = f64::from(rate.hz()) / 1_000.0;
        let first = self.taken;
        self.taken += samples.len() as u64;
        let origin = now_ms as f64 - self.taken as f64 / per_ms;
        self.fresh_origin_ms = self.fresh_origin_ms.min(origin);
        // Another clock setting, not a late piece.
        if self
            .origin_ms
            .is_some_and(|old| (origin - old).abs() > 2_000.0)
        {
            self.reset();
            return self.push(samples, rate, now_ms);
        }
        let origin = *self.origin_ms.get_or_insert(origin);
        let origin = origin.min(self.fresh_origin_ms);
        self.origin_ms = Some(origin);

        let length = f64::from(self.timing.period_ms);
        let whole = (self.timing.listened_s * f64::from(rate.hz())) as usize;
        let soon = (EARLY_S * f64::from(rate.hz())) as usize;
        let mut out = Vec::new();
        for (n, &sample) in samples.iter().enumerate() {
            let at = (origin + (first + n as u64) as f64 / per_ms) / length;
            let number = at.floor() as i64;
            if self.current.is_none_or(|current| number > current) {
                // A clock that runs apart from the sound card is followed here.
                if self.fresh_origin_ms.is_finite() {
                    self.origin_ms = Some(self.fresh_origin_ms);
                    self.fresh_origin_ms = f64::INFINITY;
                }
                // What was missed at the start stays silent.
                let missed = ((at - at.floor()) * length * per_ms).round() as usize;
                self.current = Some(number);
                self.audio.clear();
                self.audio.resize(missed.min(whole), 0.0);
                if missed as f64 > (1.0 - LEAST_PART) * whole as f64 {
                    self.audio.resize(whole, 0.0);
                }
            }
            if self.audio.len() < whole {
                self.audio.push(sample);
                let early = self.early && self.audio.len() == soon;
                if early || self.audio.len() == whole {
                    out.push(Period {
                        start_ms: self.current.unwrap_or(0) * i64::from(self.timing.period_ms),
                        rate,
                        audio: self.audio.clone(),
                        early,
                    });
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: SampleRate = SampleRate::HZ_8K;

    /// Each sample is its own time in seconds after 12:00:00, in pieces that
    /// come up to `jitter` ms late.
    fn feed(periods: &mut Periods, from_ms: i64, seconds: usize, jitter: i64) -> Vec<Period> {
        let noon = 20_000 * 86_400_000 + 43_200_000;
        let mut out = Vec::new();
        for piece in 0..seconds * 10 {
            let start = from_ms + piece as i64 * 100;
            let samples: Vec<f32> = (0..800)
                .map(|n| (start as f32 + n as f32 / 8.0) / 1_000.0)
                .collect();
            let late = (piece as i64 * 37) % (jitter + 1);
            out.extend(periods.push(&samples, RATE, noon + start + 100 + late));
        }
        out
    }

    #[test]
    fn periods_start_on_the_clock_whatever_the_pieces_do() {
        // Of the first period 3 s are missing. That leaves too little of FT4.
        for (mode, length, count, part) in [(FtMode::Ft8, 15.0, 3, 1), (FtMode::Ft4, 7.5, 7, 0)] {
            let mut periods = Periods::new(mode);
            let got = feed(&mut periods, 3_000, 57, 60);
            assert_eq!(got.len(), count + part, "{mode:?}");
            for (n, period) in got.iter().enumerate() {
                assert_eq!(period.start_ms % i64::from(mode.period_ms()), 0);
                let whole = (mode.length_s() + 1.4) * 8_000.0;
                assert!((period.audio.len() as f64 - whole).abs() < 2.0);
                if n < part {
                    assert_eq!(period.audio[0], 0.0);
                } else {
                    let off = period.audio[0] - (n + 1 - part) as f32 * length;
                    assert!(off.abs() < 0.065, "{mode:?} {n}: {off}");
                }
            }
        }
    }

    #[test]
    fn a_first_look_comes_before_the_whole_period() {
        let mut periods = Periods::new(FtMode::Ft8);
        periods.set_early(true);
        // A gap does not turn it off.
        periods.reset();
        let got = feed(&mut periods, 0, 30, 0);
        let said: Vec<_> = got.iter().map(|p| (p.early, p.audio.len())).collect();
        let whole = got[1].audio.len();
        assert_eq!(
            said,
            [
                (true, 96_000),
                (false, whole),
                (true, 96_000),
                (false, whole)
            ]
        );
        assert_eq!(got[0].start_ms, got[1].start_ms);
        // FT4 has no time for it.
        let mut short = Periods::new(FtMode::Ft4);
        short.set_early(true);
        assert!(feed(&mut short, 0, 30, 0).iter().all(|p| !p.early));
    }

    #[test]
    fn one_long_piece_is_cut_as_well() {
        let mut periods = Periods::new(FtMode::Ft4);
        let samples: Vec<f32> = (0..8_000 * 30).map(|n| n as f32).collect();
        let got = periods.push(&samples, RATE, 30_000);
        let starts: Vec<_> = got.iter().map(|p| (p.start_ms, p.audio[0])).collect();
        let expected = [
            (0, 0.0),
            (7_500, 60_000.0),
            (15_000, 120_000.0),
            (22_500, 180_000.0),
        ];
        assert_eq!(starts, expected);
    }

    #[test]
    fn a_period_that_was_mostly_missed_is_left_out() {
        let mut periods = Periods::new(FtMode::Ft8);
        let got = feed(&mut periods, 9_000, 25, 0);
        assert_eq!(got.len(), 1);
        assert!((got[0].audio[0] - 15.0).abs() < 0.002);
        periods.reset();
        assert!(feed(&mut periods, 60_000 + 9_000, 5, 0).is_empty());
    }
}
