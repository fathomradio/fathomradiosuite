// SPDX-License-Identifier: GPL-2.0-or-later

//! Linear resampler between two positive sample rates.

use crate::DspError;

/// Converts a stream from `from_hz` to `to_hz` by linear interpolation.
///
/// One sample of history is kept so the next chunk continues the same curve.
pub struct Resampler {
    /// Input samples between output samples.
    step: f64,
    /// Position of the next output inside the current input interval, in input samples.
    pos: f64,
    prev: f32,
    primed: bool,
}

impl Resampler {
    /// A resampler. Rates are in hertz and must be non-zero.
    ///
    /// # Errors
    ///
    /// [`DspError::Range`] when either rate is zero.
    pub fn new(from_hz: u32, to_hz: u32) -> Result<Self, DspError> {
        if from_hz == 0 || to_hz == 0 {
            return Err(DspError::Range);
        }
        Ok(Self {
            step: f64::from(from_hz) / f64::from(to_hz),
            pos: 0.0,
            prev: 0.0,
            primed: false,
        })
    }

    /// Append resampled samples of `input` to `output`.
    pub fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        for &sample in input {
            if !self.primed {
                self.prev = sample;
                self.primed = true;
                output.push(sample);
                self.pos = self.step;
                continue;
            }
            while self.pos <= 1.0 {
                let mix = self.pos as f32;
                output.push(self.prev + (sample - self.prev) * mix);
                self.pos += self.step;
            }
            self.pos -= 1.0;
            self.prev = sample;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_constant_stays_a_constant() {
        let mut resampler = Resampler::new(48_000, 16_000).unwrap();
        let mut out = Vec::new();
        resampler.process(&[0.5; 48], &mut out);
        assert!(!out.is_empty());
        assert!(out.iter().all(|sample| (*sample - 0.5).abs() < 1e-5));
        assert!((out.len() as i32 - 16).abs() <= 1, "{}", out.len());
    }

    #[test]
    fn identity_rate_keeps_the_samples() {
        let mut resampler = Resampler::new(8_000, 8_000).unwrap();
        let input: Vec<f32> = (0..32).map(|i| i as f32).collect();
        let mut out = Vec::new();
        resampler.process(&input, &mut out);
        assert_eq!(out.len(), input.len());
        for (got, want) in out.iter().zip(&input) {
            assert!((got - want).abs() < 1e-4, "{got} {want}");
        }
    }

    #[test]
    fn a_zero_rate_is_rejected() {
        assert!(Resampler::new(0, 8_000).is_err());
    }
}
