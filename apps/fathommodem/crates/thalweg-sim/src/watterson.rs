// SPDX-License-Identifier: GPL-2.0-or-later

//! Two-path Watterson fading model for HF sky-wave channels.
//!
//! Each path has its own complex tap gain. A tap gain is circular complex
//! Gaussian noise shaped so its power spectrum is Gaussian, which gives
//! Rayleigh fading with a Gaussian Doppler spectrum. The two paths are
//! independent, have equal mean power, and are `delay` apart. Total mean
//! power through the channel is 1.
//!
//! The frequency spread is twice the standard deviation of the Doppler
//! spectrum. The path delay is rounded to a whole number of samples.
//!
//! Tap gains are generated at a low rate (at least 100 Hz, and at least
//! 20 times the spread) and interpolated linearly to the audio rate, so
//! the cost per audio sample is small and does not depend on the spread.

use std::f64::consts::PI;

use crate::complex::Complex;
use crate::error::SimError;
use crate::rng::{derive_seed, Rng};

/// Shortest allowed frequency spread, in hertz.
pub const MIN_SPREAD_HZ: f64 = 0.01;
/// Widest allowed frequency spread, in hertz.
pub const MAX_SPREAD_HZ: f64 = 50.0;
/// Longest allowed differential path delay, in seconds.
pub const MAX_DELAY_S: f64 = 0.020;

/// Standard severity levels for mid-latitude paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// 0.5 ms delay, 0.1 Hz spread.
    Good,
    /// 1 ms delay, 0.5 Hz spread.
    Moderate,
    /// 2 ms delay, 1 Hz spread.
    Poor,
}

impl Profile {
    /// Delay and spread for this profile.
    #[must_use]
    pub fn params(self) -> FadingParams {
        match self {
            Self::Good => FadingParams {
                delay_s: 0.0005,
                spread_hz: 0.1,
            },
            Self::Moderate => FadingParams {
                delay_s: 0.001,
                spread_hz: 0.5,
            },
            Self::Poor => FadingParams {
                delay_s: 0.002,
                spread_hz: 1.0,
            },
        }
    }

    /// Lower-case name, as the command line spells it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Good => "good",
            Self::Moderate => "moderate",
            Self::Poor => "poor",
        }
    }
}

/// Differential delay and frequency spread of a two-path channel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FadingParams {
    /// Delay of the second path relative to the first, in seconds.
    pub delay_s: f64,
    /// Frequency spread (twice the Doppler standard deviation), in hertz.
    pub spread_hz: f64,
}

impl FadingParams {
    fn validate(&self) -> Result<(), SimError> {
        if !self.delay_s.is_finite() || !(0.0..=MAX_DELAY_S).contains(&self.delay_s) {
            return Err(SimError::BadDelay);
        }
        if !self.spread_hz.is_finite() || !(MIN_SPREAD_HZ..=MAX_SPREAD_HZ).contains(&self.spread_hz)
        {
            return Err(SimError::BadSpread);
        }
        Ok(())
    }
}

/// One fading tap gain: Gaussian-filtered complex noise, interpolated to
/// the audio rate.
#[derive(Clone, Debug)]
pub(crate) struct TapGain {
    rng: Rng,
    /// Gaussian filter, normalised to unit energy.
    filter: Vec<f64>,
    /// Two copies of the last `filter.len()` noise draws.
    noise: Vec<Complex>,
    pos: usize,
    previous: Complex,
    next: Complex,
    /// Tap-rate samples per audio sample.
    step: f64,
    frac: f64,
}

impl TapGain {
    pub(crate) fn new(seed: u64, spread_hz: f64, sample_rate: f64) -> Self {
        let tap_rate = (20.0 * spread_hz).max(100.0).min(sample_rate);
        let sigma_f = spread_hz / 2.0;
        // Filtering white noise with a Gaussian impulse response of
        // standard deviation sigma_t gives a Gaussian power spectrum with
        // standard deviation 1 / (2 * sqrt(2) * pi * sigma_t).
        let sigma_t = 1.0 / (2.0 * 2.0_f64.sqrt() * PI * sigma_f);
        let half = (4.0 * sigma_t * tap_rate).ceil() as usize;
        let mut filter: Vec<f64> = (0..=2 * half)
            .map(|k| {
                let t = (k as f64 - half as f64) / tap_rate;
                (-t * t / (2.0 * sigma_t * sigma_t)).exp()
            })
            .collect();
        let energy = filter.iter().map(|h| h * h).sum::<f64>().sqrt();
        for h in &mut filter {
            *h /= energy;
        }
        let len = filter.len();
        let mut rng = Rng::new(seed).unwrap_or_else(|| Rng::new(1).expect("non-zero"));
        // Fill the history so the first gains are already stationary.
        let mut noise = vec![Complex::ZERO; 2 * len];
        for k in 0..len {
            let z = rng.next_complex_normal();
            noise[k] = z;
            noise[k + len] = z;
        }
        let mut tap = Self {
            rng,
            filter,
            noise,
            pos: 0,
            previous: Complex::ZERO,
            next: Complex::ZERO,
            step: tap_rate / sample_rate,
            frac: 0.0,
        };
        tap.previous = tap.next_tap();
        tap.next = tap.next_tap();
        tap
    }

    /// Next gain at the tap rate.
    pub(crate) fn next_tap(&mut self) -> Complex {
        let len = self.filter.len();
        let z = self.rng.next_complex_normal();
        self.noise[self.pos] = z;
        self.noise[self.pos + len] = z;
        self.pos += 1;
        if self.pos == len {
            self.pos = 0;
        }
        let window = &self.noise[self.pos..self.pos + len];
        let mut acc = Complex::ZERO;
        for (h, z) in self.filter.iter().zip(window) {
            acc += z.scale(*h);
        }
        acc
    }

    /// Next gain at the audio rate.
    pub(crate) fn next_sample(&mut self) -> Complex {
        let gain = self.previous.scale(1.0 - self.frac) + self.next.scale(self.frac);
        self.frac += self.step;
        while self.frac >= 1.0 {
            self.frac -= 1.0;
            self.previous = self.next;
            self.next = self.next_tap();
        }
        gain
    }
}

/// Two-path fading channel acting on analytic (complex) samples.
#[derive(Clone, Debug)]
pub struct WattersonChannel {
    paths: [TapGain; 2],
    delay: usize,
    line: Vec<Complex>,
    pos: usize,
}

impl WattersonChannel {
    /// Build a channel at `sample_rate`. `seed` selects the fading
    /// realisation and must be non-zero.
    pub fn new(params: FadingParams, sample_rate: u32, seed: u64) -> Result<Self, SimError> {
        params.validate()?;
        if seed == 0 {
            return Err(SimError::BadSeed);
        }
        let fs = f64::from(sample_rate);
        let delay = (params.delay_s * fs).round() as usize;
        Ok(Self {
            paths: [
                TapGain::new(derive_seed(seed, 1), params.spread_hz, fs),
                TapGain::new(derive_seed(seed, 2), params.spread_hz, fs),
            ],
            delay,
            line: vec![Complex::ZERO; delay + 1],
            pos: 0,
        })
    }

    /// Second-path delay, in samples.
    #[must_use]
    pub fn delay_samples(&self) -> usize {
        self.delay
    }

    /// Pass one analytic sample through the channel.
    pub fn process(&mut self, input: Complex) -> Complex {
        let len = self.line.len();
        self.line[self.pos] = input;
        let delayed = self.line[(self.pos + 1) % len];
        self.pos = (self.pos + 1) % len;
        let first = self.paths[0].next_sample() * input;
        let second = self.paths[1].next_sample() * delayed;
        (first + second).scale(std::f64::consts::FRAC_1_SQRT_2)
    }
}

#[cfg(test)]
mod tests {
    use super::{FadingParams, Profile, TapGain, WattersonChannel};
    use crate::complex::Complex;
    use crate::error::SimError;
    use std::f64::consts::PI;

    /// Mean power and measured spread of a tap-gain sequence at the tap
    /// rate. The spread estimate uses `E|g[k+1] - g[k]|^2 = (2 pi sigma_f / r)^2`
    /// for a Gaussian Doppler spectrum sampled well above its width.
    fn tap_statistics(spread_hz: f64, count: usize) -> (f64, f64) {
        let tap_rate = (20.0 * spread_hz).max(100.0);
        let mut tap = TapGain::new(0x2468_ACE1, spread_hz, 8000.0);
        let mut previous = tap.next_tap();
        let mut power = 0.0;
        let mut diff = 0.0;
        for _ in 0..count {
            let g = tap.next_tap();
            power += g.norm_sqr();
            diff += (g - previous).norm_sqr();
            previous = g;
        }
        power /= count as f64;
        diff /= count as f64;
        let sigma_f = (diff / power).sqrt() * tap_rate / (2.0 * PI);
        (power, 2.0 * sigma_f)
    }

    #[test]
    fn tap_gain_has_unit_power_and_the_requested_spread() {
        for spread in [0.5, 1.0, 2.0] {
            let (power, measured) = tap_statistics(spread, 60_000);
            assert!((power - 1.0).abs() < 0.15, "spread {spread}: power {power}");
            let error = (measured - spread).abs() / spread;
            assert!(error < 0.1, "spread {spread}: measured {measured}");
        }
    }

    #[test]
    fn second_path_arrives_after_the_delay() {
        let params = FadingParams {
            delay_s: 0.001,
            spread_hz: 1.0,
        };
        let mut channel = WattersonChannel::new(params, 8000, 3).expect("channel");
        assert_eq!(channel.delay_samples(), 8);
        let mut output = Vec::new();
        for n in 0..40 {
            let input = if n == 10 {
                Complex::new(1.0, 0.0)
            } else {
                Complex::ZERO
            };
            output.push(channel.process(input));
        }
        for (n, z) in output.iter().enumerate() {
            let nonzero = z.norm_sqr() > 0.0;
            assert_eq!(nonzero, n == 10 || n == 18, "sample {n}");
        }
    }

    #[test]
    fn the_same_seed_repeats_the_fading() {
        let params = Profile::Poor.params();
        let mut a = WattersonChannel::new(params, 8000, 9).expect("channel");
        let mut b = WattersonChannel::new(params, 8000, 9).expect("channel");
        let mut c = WattersonChannel::new(params, 8000, 10).expect("channel");
        let one = Complex::new(1.0, 0.0);
        let mut differs = false;
        for _ in 0..1000 {
            let (x, y, z) = (a.process(one), b.process(one), c.process(one));
            assert_eq!(x, y);
            differs |= x != z;
        }
        assert!(differs);
    }

    #[test]
    fn profiles_match_the_standard_conditions() {
        assert_eq!(Profile::Good.params().delay_s, 0.0005);
        assert_eq!(Profile::Moderate.params().spread_hz, 0.5);
        assert_eq!(Profile::Poor.params().delay_s, 0.002);
        assert_eq!(Profile::Poor.params().spread_hz, 1.0);
    }

    #[test]
    fn rejects_bad_parameters() {
        let bad_delay = FadingParams {
            delay_s: 0.05,
            spread_hz: 1.0,
        };
        let bad_spread = FadingParams {
            delay_s: 0.001,
            spread_hz: 0.0,
        };
        assert_eq!(
            WattersonChannel::new(bad_delay, 8000, 1).err(),
            Some(SimError::BadDelay)
        );
        assert_eq!(
            WattersonChannel::new(bad_spread, 8000, 1).err(),
            Some(SimError::BadSpread)
        );
        assert_eq!(
            WattersonChannel::new(Profile::Good.params(), 8000, 0).err(),
            Some(SimError::BadSeed)
        );
    }
}
