// SPDX-License-Identifier: GPL-2.0-or-later

//! Numerically controlled oscillator for mixing and frequency correction.
//!
//! The oscillator is a unit phasor advanced by a fixed rotation each
//! sample. The state is kept in double precision and renormalised every
//! few hundred samples, so the amplitude stays at 1 and the frequency
//! stays exact over hours of operation.

use core::f64::consts::TAU;

use crate::complex::Complex32;
use crate::error::DspError;

const RENORM_INTERVAL: u32 = 256;

/// Complex oscillator `exp(j 2 pi f n / fs)`.
#[derive(Clone, Debug)]
pub struct Nco {
    sample_rate: f64,
    freq_hz: f64,
    re: f64,
    im: f64,
    step_re: f64,
    step_im: f64,
    count: u32,
}

impl Nco {
    /// Build an oscillator at `freq_hz` for `sample_rate`, with phase 0.
    ///
    /// Negative frequencies rotate clockwise.
    ///
    /// # Errors
    ///
    /// Returns [`DspError::InvalidRate`] if `sample_rate` is not positive.
    pub fn new(freq_hz: f64, sample_rate: f64) -> Result<Self, DspError> {
        if sample_rate.is_nan() || sample_rate <= 0.0 {
            return Err(DspError::InvalidRate);
        }
        let mut nco = Self {
            sample_rate,
            freq_hz: 0.0,
            re: 1.0,
            im: 0.0,
            step_re: 1.0,
            step_im: 0.0,
            count: 0,
        };
        nco.set_frequency(freq_hz);
        Ok(nco)
    }

    /// Current frequency in Hz.
    #[must_use]
    pub fn frequency(&self) -> f64 {
        self.freq_hz
    }

    /// Change frequency without a phase jump.
    pub fn set_frequency(&mut self, freq_hz: f64) {
        self.freq_hz = freq_hz;
        let (s, c) = libm::sincos(TAU * freq_hz / self.sample_rate);
        self.step_re = c;
        self.step_im = s;
    }

    /// Current phase in radians, in `-pi..=pi`.
    #[must_use]
    pub fn phase(&self) -> f64 {
        libm::atan2(self.im, self.re)
    }

    /// Rotate the phase by `radians`.
    pub fn adjust_phase(&mut self, radians: f64) {
        let (s, c) = libm::sincos(radians);
        let re = self.re * c - self.im * s;
        self.im = self.re * s + self.im * c;
        self.re = re;
    }

    /// Return the current phasor and advance one sample.
    #[inline]
    pub fn next_phasor(&mut self) -> Complex32 {
        let out = Complex32::new(self.re as f32, self.im as f32);
        let re = self.re * self.step_re - self.im * self.step_im;
        self.im = self.re * self.step_im + self.im * self.step_re;
        self.re = re;
        self.count += 1;
        if self.count == RENORM_INTERVAL {
            self.count = 0;
            // One Newton step towards unit magnitude.
            let g = 1.5 - 0.5 * (self.re * self.re + self.im * self.im);
            self.re *= g;
            self.im *= g;
        }
        out
    }

    /// Multiply `buf` by the oscillator, shifting it up by the oscillator
    /// frequency.
    pub fn shift(&mut self, buf: &mut [Complex32]) {
        for x in buf.iter_mut() {
            *x *= self.next_phasor();
        }
    }

    /// Multiply real `input` by the oscillator into `output`.
    ///
    /// With a negative frequency this moves a passband signal at that
    /// frequency down to 0 Hz.
    ///
    /// # Panics
    ///
    /// Panics if the slices have different lengths.
    pub fn mix_real(&mut self, input: &[f32], output: &mut [Complex32]) {
        assert_eq!(input.len(), output.len());
        for (y, &x) in output.iter_mut().zip(input) {
            *y = self.next_phasor().scale(x);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_on_frequency_and_amplitude() {
        let fs = 8000.0;
        let f = 1234.5;
        let mut nco = Nco::new(f, fs).unwrap();
        // One hour of samples.
        let n: u64 = 3600 * 8000;
        let mut last = Complex32::ZERO;
        for _ in 0..n {
            last = nco.next_phasor();
        }
        assert!((last.abs() - 1.0).abs() < 1e-6);
        let expected = (TAU * f * (n - 1) as f64 / fs).rem_euclid(TAU);
        let got = f64::from(last.arg()).rem_euclid(TAU);
        let err = (expected - got).abs().min(TAU - (expected - got).abs());
        assert!(err < 1e-3, "phase error {err} rad after one hour");
    }

    #[test]
    fn frequency_change_is_phase_continuous() {
        let mut nco = Nco::new(500.0, 8000.0).unwrap();
        for _ in 0..10 {
            nco.next_phasor();
        }
        let before = nco.phase();
        nco.set_frequency(-700.0);
        assert_eq!(nco.frequency(), -700.0);
        assert!((nco.phase() - before).abs() < 1e-12);
        nco.adjust_phase(0.5);
        assert!((nco.phase() - before - 0.5).abs() < 1e-9);
    }

    #[test]
    fn mix_down_moves_tone_to_dc() {
        let fs = 8000.0;
        let input: Vec<f32> = (0..800)
            .map(|n| (TAU * 1500.0 * n as f64 / fs).cos() as f32)
            .collect();
        let mut out = vec![Complex32::ZERO; input.len()];
        Nco::new(-1500.0, fs).unwrap().mix_real(&input, &mut out);
        // cos * exp(-j w n) = 0.5 + 0.5 exp(-j 2 w n); the mean is 0.5.
        let mean = out
            .iter()
            .fold(Complex32::ZERO, |a, &b| a + b)
            .scale(1.0 / out.len() as f32);
        assert!((mean.re - 0.5).abs() < 1e-3 && mean.im.abs() < 1e-3);
        let mut tone = vec![Complex32::ONE; 4];
        Nco::new(2000.0, fs).unwrap().shift(&mut tone);
        assert!((tone[1] - Complex32::J).abs() < 1e-6);
        assert!(Nco::new(0.0, 0.0).is_err());
    }
}
