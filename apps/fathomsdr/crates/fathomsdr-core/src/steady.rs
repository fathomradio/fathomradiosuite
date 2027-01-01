//! Bring a receiver whose sample clock is a little off to the rate it is
//! meant to have, so that everything after it can count on a whole number.
//! The same brings audio to a whole rate when the capture's rate does not
//! divide evenly.

use crate::samples::Iq;

/// Samples on each side that one result is made of. So many keep the capture
/// even to 45% of the rate on both sides, which is all that is used of it.
const HALF: usize = 32;

/// Resamples by a ratio close to 1, with a windowed sinc.
#[derive(Debug, Clone)]
pub struct Steady {
    /// Samples taken for each one given.
    step: f64,
    /// Samples around the next result, and where in them it is.
    held: Vec<Iq>,
    at: f64,
}

impl Steady {
    /// `from` and `to` are samples a second. None unless both are positive
    /// and within 1% of each other: further apart this would need a filter.
    #[must_use]
    pub fn new(from: f64, to: f64) -> Option<Self> {
        let step = from / to;
        (from > 0.0 && to > 0.0 && (step - 1.0).abs() <= 0.01).then(|| Self {
            step,
            held: Vec::new(),
            at: HALF as f64 - 1.0,
        })
    }

    /// From `from` down to the whole number below it, and that number. None
    /// when `from` is whole already, or too low for this.
    pub(crate) fn to_whole(from: f64) -> Option<(Self, f64)> {
        if (from - from.round()).abs() <= 1e-6 {
            return None;
        }
        let to = from.floor();
        Self::new(from, to).map(|steady| (steady, to))
    }

    /// Input samples until nothing of a result comes from before a restart.
    pub(crate) const SPAN: usize = 2 * HALF;

    /// Take one sample and give at most one. Only for a rate that goes down.
    pub(crate) fn next(&mut self, sample: Iq) -> Option<Iq> {
        debug_assert!(self.step >= 1.0);
        self.held.push(sample);
        let first = self.at as usize + 1 - HALF;
        let out = between(self.held.get(first..first + 2 * HALF)?, self.at.fract());
        self.at += self.step;
        // Seldom, so that moving the rest costs little.
        if first >= 16 * HALF {
            self.held.drain(..first);
            self.at -= first as f64;
        }
        Some(out)
    }

    /// Forget what came before, as what comes next does not join on to it.
    pub fn restart(&mut self) {
        self.held.clear();
        self.at = HALF as f64 - 1.0;
    }

    /// Take `samples` and add what they give to `out`. The last few wait for
    /// the next call.
    pub fn push(&mut self, samples: &[Iq], out: &mut Vec<Iq>) {
        self.held.extend_from_slice(samples);
        loop {
            let first = self.at as usize + 1 - HALF;
            let Some(near) = self.held.get(first..first + 2 * HALF) else {
                break;
            };
            out.push(between(near, self.at.fract()));
            self.at += self.step;
        }
        let done = (self.at as usize + 1 - HALF).min(self.held.len());
        self.held.drain(..done);
        self.at -= done as f64;
    }
}

/// The value `part` of a sample after the one in the middle of `near`.
fn between(near: &[Iq], part: f64) -> Iq {
    if part < 1e-9 {
        return near[HALF - 1];
    }
    let pi = std::f64::consts::PI;
    // The sine is the same for all of them but for its sign.
    let sine = (pi * part).sin() / pi;
    // The window is (1 + cos)/2, and the cosine is stepped by a turn of 1/HALF.
    let (sin_step, cos_step) = (pi / HALF as f64).sin_cos();
    let (mut sin, mut cos) = (pi * (part + (HALF - 1) as f64) / HALF as f64).sin_cos();
    let mut sum = [0.0f64; 2];
    for (n, sample) in near.iter().enumerate() {
        let off = part + (HALF - 1) as f64 - n as f64;
        let window = 0.5 + 0.5 * cos;
        (sin, cos) = (
            sin * cos_step - cos * sin_step,
            cos * cos_step + sin * sin_step,
        );
        let sign = if n % 2 == (HALF - 1) % 2 { 1.0 } else { -1.0 };
        let weight = sign * sine / off * window;
        sum[0] += weight * f64::from(sample[0]);
        sum[1] += weight * f64::from(sample[1]);
    }
    sum.map(|x| x as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f64, rate: f64, count: usize) -> Vec<Iq> {
        let turn = |n| (std::f64::consts::TAU * (hz * n as f64 / rate).fract()).sin_cos();
        let sample = |(q, i): (f64, f64)| [(i * 0.5) as f32, (q * 0.5) as f32];
        (0..count).map(|n| sample(turn(n))).collect()
    }

    #[test]
    fn a_tone_keeps_its_frequency_and_its_level_in_any_pieces() {
        let (from, to) = (12_001.135, 12_000.0);
        for hz in [-5_400.0, -3_000.0, 0.0, 700.0, 5_400.0] {
            let taken = tone(hz, from, 60_000);
            let mut out = Vec::new();
            let mut steady = Steady::new(from, to).unwrap();
            for piece in taken.chunks(513) {
                steady.push(piece, &mut out);
            }
            let whole = 60_000.0 * to / from;
            assert!((out.len() as f64 - whole).abs() < 80.0, "{}", out.len());
            // What is left after taking the tone away again, over 5 s. The
            // first result stands on the 32nd sample.
            let began = (HALF - 1) as f64 / from;
            let worst = out.iter().enumerate().map(|(n, s)| {
                let turns = hz * (began + n as f64 / to);
                let (q, i) = (std::f64::consts::TAU * turns.fract()).sin_cos();
                (f64::from(s[0]) - 0.5 * i).hypot(f64::from(s[1]) - 0.5 * q)
            });
            let worst = worst.fold(0.0, f64::max);
            assert!(worst < 0.01, "{hz} Hz is off by {worst}");
        }
    }

    #[test]
    fn one_at_a_time_gives_the_same_at_the_whole_rate_below() {
        let taken = tone(3_000.0, 21_786.44, 40_000);
        let (steady, to) = Steady::to_whole(21_786.44).unwrap();
        assert_eq!(to, 21_786.0);
        let (mut by_one, mut at_once) = (steady.clone(), steady);
        let one: Vec<Iq> = taken.iter().filter_map(|s| by_one.next(*s)).collect();
        let mut all = Vec::new();
        at_once.push(&taken, &mut all);
        assert!(all.len() > 39_900);
        assert_eq!(one.len(), all.len());
        for (a, b) in one.iter().zip(&all) {
            assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 1e-5);
        }
        for whole in [21_786.0, 48_000.000_000_1, 20.5] {
            assert!(Steady::to_whole(whole).is_none(), "{whole}");
        }
    }

    #[test]
    fn the_same_rate_changes_nothing_and_a_far_one_is_refused() {
        let taken = tone(1_000.0, 12_000.0, 1_000);
        let mut steady = Steady::new(12_000.0, 12_000.0).unwrap();
        let mut out = Vec::new();
        steady.push(&taken, &mut out);
        assert_eq!(out[..], taken[HALF - 1..][..out.len()]);
        assert!(out.len() > 900);
        steady.restart();
        out.clear();
        steady.push(&taken[..HALF], &mut out);
        assert!(out.is_empty());
        for (from, to) in [(12_000.0, 20_250.0), (0.0, 12_000.0), (f64::NAN, 1.0)] {
            assert!(Steady::new(from, to).is_none());
        }
    }
}
