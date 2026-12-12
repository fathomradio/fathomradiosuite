// SPDX-License-Identifier: GPL-2.0-or-later

//! Additive white Gaussian noise for real samples.
//!
//! The signal-to-noise ratio is
//! `10 * log10(signal_power / noise_variance)`, in decibels. `signal_power`
//! is the mean square of the clean samples. The generator is for the
//! simulator only.

use std::f64::consts::TAU;

/// Why an AWGN channel could not be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelError {
    /// The seed was zero. The generator needs a non-zero seed.
    BadSeed,
    /// The SNR was not a finite number of decibels, or the implied noise
    /// scale was not finite.
    BadSnr,
    /// Signal power must be finite and greater than zero.
    BadSignalPower,
}

/// Real AWGN channel with a fixed noise variance.
#[derive(Debug)]
#[must_use]
pub struct AwgnChannel {
    state: u64,
    sigma: f64,
}

impl AwgnChannel {
    /// Build a channel whose noise variance is `signal_power` divided by
    /// the linear SNR corresponding to `snr_db`.
    ///
    /// `seed` selects the noise sequence. The same seed and the same
    /// samples produce the same output.
    pub fn new(seed: u64, snr_db: f64, signal_power: f64) -> Result<Self, ChannelError> {
        if seed == 0 {
            return Err(ChannelError::BadSeed);
        }
        if !snr_db.is_finite() {
            return Err(ChannelError::BadSnr);
        }
        if !signal_power.is_finite() || signal_power <= 0.0 {
            return Err(ChannelError::BadSignalPower);
        }
        let snr_linear = 10.0_f64.powf(snr_db / 10.0);
        let sigma = (signal_power / snr_linear).sqrt();
        if !sigma.is_finite() {
            return Err(ChannelError::BadSnr);
        }
        Ok(Self { state: seed, sigma })
    }

    /// Standard deviation of the noise added to each sample.
    #[must_use]
    pub fn sigma(&self) -> f64 {
        self.sigma
    }

    /// Add noise to `samples` in place.
    ///
    /// The noise variance is the one chosen in [`AwgnChannel::new`],
    /// relative to the signal power given there. It is not recomputed
    /// from `samples`.
    pub fn apply(&mut self, samples: &mut [f64]) {
        for sample in samples.iter_mut() {
            *sample += self.sigma * self.next_standard_normal();
        }
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    /// Uniform draw on (0, 1].
    fn next_unit_open(&mut self) -> f64 {
        let bits = self.next_u64() >> 11;
        (bits as f64 + 1.0) / ((1u64 << 53) as f64)
    }

    fn next_standard_normal(&mut self) -> f64 {
        let u1 = self.next_unit_open();
        let u2 = self.next_unit_open();
        let magnitude = (-2.0 * u1.ln()).sqrt();
        magnitude * (u2 * TAU).cos()
    }
}

#[cfg(test)]
mod tests {
    use super::{AwgnChannel, ChannelError};

    const SEED: u64 = 0xA7B3_19D5;
    const SAMPLE_COUNT: usize = 100_000;
    const TOLERANCE_DB: f64 = 0.5;

    fn sine(n: usize) -> Vec<f64> {
        (0..n)
            .map(|i| (std::f64::consts::TAU * i as f64 / 32.0).sin())
            .collect()
    }

    fn mean_square(samples: &[f64]) -> f64 {
        samples.iter().map(|sample| sample * sample).sum::<f64>() / samples.len() as f64
    }

    fn measured_snr_db(target_db: f64) -> f64 {
        let clean = sine(SAMPLE_COUNT);
        let signal_power = mean_square(&clean);
        let mut noisy = clean.clone();
        let mut channel = AwgnChannel::new(SEED, target_db, signal_power).expect("channel");
        assert!(channel.sigma().is_finite() && channel.sigma() > 0.0);
        channel.apply(&mut noisy);
        let noise_power = clean
            .iter()
            .zip(noisy.iter())
            .map(|(clean_sample, noisy_sample)| {
                let error = noisy_sample - clean_sample;
                error * error
            })
            .sum::<f64>()
            / clean.len() as f64;
        10.0 * (signal_power / noise_power).log10()
    }

    #[test]
    fn measured_snr_is_within_tolerance() {
        for target_db in [6.0, 18.0] {
            let measured = measured_snr_db(target_db);
            let error = (measured - target_db).abs();
            assert!(
                error < TOLERANCE_DB,
                "target {target_db} dB, measured {measured:.3} dB, error {error:.3} dB"
            );
        }
    }

    #[test]
    fn the_same_seed_repeats_the_noise() {
        let mut first = AwgnChannel::new(SEED, 10.0, 1.0).expect("channel");
        let mut second = AwgnChannel::new(SEED, 10.0, 1.0).expect("channel");
        let mut left = vec![0.25; 64];
        let mut right = left.clone();
        first.apply(&mut left);
        second.apply(&mut right);
        for (left_sample, right_sample) in left.iter().zip(right.iter()) {
            assert_eq!(left_sample.to_bits(), right_sample.to_bits());
        }
    }

    #[test]
    fn rejects_a_bad_seed_snr_or_signal_power() {
        assert!(matches!(
            AwgnChannel::new(0, 10.0, 1.0),
            Err(ChannelError::BadSeed)
        ));
        assert!(matches!(
            AwgnChannel::new(SEED, f64::NAN, 1.0),
            Err(ChannelError::BadSnr)
        ));
        assert!(matches!(
            AwgnChannel::new(SEED, 10.0, 0.0),
            Err(ChannelError::BadSignalPower)
        ));
        assert!(matches!(
            AwgnChannel::new(SEED, 10.0, f64::INFINITY),
            Err(ChannelError::BadSignalPower)
        ));
    }
}
