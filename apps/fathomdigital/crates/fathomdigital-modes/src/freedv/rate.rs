//! From one sample rate to another.

use std::f64::consts::PI;

/// The filter reaches so many samples of the slower rate to each side.
const REACH: f64 = 16.0;
/// Share of the slower rate's band that comes through.
const PASS: f64 = 0.92;

/// Changes the rate of a sound that comes in pieces.
pub struct Rate {
    /// A filter for every place an output sample can have between two inputs.
    filters: Vec<Vec<f32>>,
    from: usize,
    to: usize,
    past: Vec<f32>,
    /// The next output sample, in steps of `1 / to` input samples after the
    /// first of `past`.
    at: usize,
}

impl Rate {
    /// Both in samples a second, and above 0.
    #[must_use]
    pub fn new(from: u32, to: u32) -> Self {
        let common = gcd(from, to);
        let (from, to) = ((from / common) as usize, (to / common) as usize);
        let slower = (to as f64 / from as f64).min(1.0);
        let reach = (REACH / slower).ceil() as usize;
        let cut = PASS * slower;
        let filters = (0..to)
            .map(|step| {
                let taps: Vec<f64> = (0..2 * reach)
                    .map(|n| {
                        let x = n as f64 + 1.0 - reach as f64 - step as f64 / to as f64;
                        let window = 0.5 + 0.5 * (PI * x / (reach as f64 + 1.0)).cos();
                        window * sinc(cut * x)
                    })
                    .collect();
                let sum: f64 = taps.iter().sum();
                taps.iter().map(|t| (t / sum) as f32).collect()
            })
            .collect();
        Self {
            filters,
            from,
            to,
            past: vec![0.0; reach],
            at: 0,
        }
    }

    /// The next piece at the other rate.
    pub fn run(&mut self, samples: &[f32]) -> Vec<f32> {
        self.past.extend_from_slice(samples);
        let taps = self.filters[0].len();
        let mut out = Vec::with_capacity(samples.len() * self.to / self.from + 1);
        while let Some(heard) = self.past.get(self.at / self.to..self.at / self.to + taps) {
            let filter = &self.filters[self.at % self.to];
            out.push(heard.iter().zip(filter).map(|(x, t)| x * t).sum());
            self.at += self.from;
        }
        let done = (self.at / self.to).min(self.past.len());
        self.past.drain(..done);
        self.at -= done * self.to;
        out
    }
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

pub(super) fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-9 {
        1.0
    } else {
        (PI * x).sin() / (PI * x)
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use super::*;

    #[test]
    fn a_tone_keeps_its_pitch_and_level_at_every_rate() {
        for (from, to) in [
            (48_000, 8_000),
            (44_100, 8_000),
            (16_000, 48_000),
            (8_000, 8_000),
        ] {
            let tone = |rate: u32, n: usize| (TAU * 1_500.0 * n as f64 / f64::from(rate)).sin();
            let input: Vec<f32> = (0..from as usize).map(|n| tone(from, n) as f32).collect();
            let mut rate = Rate::new(from, to);
            // The size of the pieces makes no difference.
            let whole = Rate::new(from, to).run(&input);
            let pieces: Vec<f32> = input.chunks(777).flat_map(|c| rate.run(c)).collect();
            assert_eq!(whole, pieces);
            assert!(
                whole.len().abs_diff(to as usize) <= 60,
                "{from} {}",
                whole.len()
            );
            for (n, x) in whole.iter().enumerate().skip(400) {
                // The first output is one input sample late.
                let t = n as f64 / f64::from(to) - 1.0 / f64::from(from);
                let want = (TAU * 1_500.0 * t).sin() as f32;
                assert!((x - want).abs() < 0.01, "{from} to {to}: {n} {x} {want}");
            }
        }
    }

    #[test]
    fn what_the_slower_rate_cannot_hold_is_kept_out() {
        let high = |n: usize| (TAU * 5_500.0 * n as f64 / 48_000.0).sin() as f32;
        let input: Vec<f32> = (0..48_000).map(high).collect();
        let out = Rate::new(48_000, 8_000).run(&input);
        let most = out[100..].iter().fold(0.0_f32, |m, x| m.max(x.abs()));
        assert!(most < 0.005, "{most}");
    }
}
