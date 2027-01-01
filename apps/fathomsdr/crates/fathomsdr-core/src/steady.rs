//! Bring a receiver whose sample clock is a little off to the rate it is
//! meant to have, so that everything after it can count on a whole number.

use crate::samples::Iq;

/// Samples on each side that one result is made of. So many keep the capture
/// even to 45% of the rate on both sides, which is all that is used of it.
const HALF: usize = 32;

/// Resamples by a ratio close to 1, with a windowed sinc.
#[derive(Debug)]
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
    let mut sum = [0.0f64; 2];
    for (n, sample) in near.iter().enumerate() {
        let off = part + (HALF - 1) as f64 - n as f64;
        let window = (pi * off / (2 * HALF) as f64).cos().powi(2);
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
