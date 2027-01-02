// SPDX-License-Identifier: GPL-2.0-or-later

//! Frequency offset and linear drift.
//!
//! The shift multiplies an analytic signal by a phasor whose frequency
//! starts at `offset_hz` and changes by `drift_hz_per_s` every second.
//! This models a receiver tuned off frequency and an oscillator that
//! drifts while warming up.

use std::f64::consts::TAU;

use crate::complex::Complex;
use crate::error::SimError;

/// Streaming frequency shifter for analytic samples.
#[derive(Clone, Debug)]
pub struct FrequencyShift {
    /// Phase in cycles, kept in [0, 1).
    phase: f64,
    /// Current shift in cycles per sample.
    freq: f64,
    /// Change of `freq` per sample.
    drift: f64,
}

impl FrequencyShift {
    /// Build a shifter. Both values must be finite.
    pub fn new(offset_hz: f64, drift_hz_per_s: f64, sample_rate: u32) -> Result<Self, SimError> {
        if !offset_hz.is_finite() || !drift_hz_per_s.is_finite() {
            return Err(SimError::BadOffset);
        }
        let fs = f64::from(sample_rate);
        Ok(Self {
            phase: 0.0,
            freq: offset_hz / fs,
            drift: drift_hz_per_s / (fs * fs),
        })
    }

    /// Current shift, in hertz, for a given sample rate.
    #[must_use]
    pub fn current_hz(&self, sample_rate: u32) -> f64 {
        self.freq * f64::from(sample_rate)
    }

    /// Shift one analytic sample.
    pub fn process(&mut self, input: Complex) -> Complex {
        let output = input * Complex::from_angle(TAU * self.phase);
        self.phase += self.freq;
        self.phase -= self.phase.floor();
        self.freq += self.drift;
        output
    }
}

#[cfg(test)]
mod tests {
    use super::FrequencyShift;
    use crate::complex::Complex;
    use crate::error::SimError;
    use std::f64::consts::TAU;

    #[test]
    fn moves_a_tone_by_the_offset() {
        let fs = 8000;
        let mut shift = FrequencyShift::new(50.0, 0.0, fs).expect("shift");
        let tone = 1000.0;
        let mut on_target = Complex::ZERO;
        let mut on_source = Complex::ZERO;
        for n in 0..8000 {
            let angle = TAU * tone * n as f64 / f64::from(fs);
            let z = shift.process(Complex::from_angle(angle));
            let target = TAU * 1050.0 * n as f64 / f64::from(fs);
            on_target += z * Complex::from_angle(-target);
            on_source += z * Complex::from_angle(-angle);
        }
        assert!((on_target.norm_sqr().sqrt() / 8000.0 - 1.0).abs() < 1e-6);
        assert!(on_source.norm_sqr().sqrt() / 8000.0 < 1e-3);
    }

    #[test]
    fn drift_changes_the_shift_linearly() {
        let fs = 8000;
        let mut shift = FrequencyShift::new(-10.0, 2.0, fs).expect("shift");
        for _ in 0..(5 * fs) {
            shift.process(Complex::new(1.0, 0.0));
        }
        assert!((shift.current_hz(fs) - 0.0).abs() < 1e-6);
    }

    #[test]
    fn rejects_non_finite_values() {
        assert_eq!(
            FrequencyShift::new(f64::NAN, 0.0, 8000).err(),
            Some(SimError::BadOffset)
        );
        assert_eq!(
            FrequencyShift::new(0.0, f64::INFINITY, 8000).err(),
            Some(SimError::BadOffset)
        );
    }
}
