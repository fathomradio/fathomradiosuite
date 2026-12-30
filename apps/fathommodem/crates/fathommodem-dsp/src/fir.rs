// SPDX-License-Identifier: GPL-2.0-or-later

//! Linear-phase FIR filter design and a streaming FIR filter.
//!
//! Frequencies are in cycles per sample, from 0 to 0.5 (Nyquist). Divide
//! a frequency in Hz by the sample rate to get this form.

use alloc::vec;
use alloc::vec::Vec;
use core::f64::consts::{PI, TAU};

use crate::complex::Complex32;
use crate::error::DspError;
use crate::sample::{dot, Sample};
use crate::window::Window;

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        libm::sin(PI * x) / (PI * x)
    }
}

fn check_band(f: f32) -> Result<(), DspError> {
    if f > 0.0 && f < 0.5 {
        Ok(())
    } else {
        Err(DspError::InvalidFrequency)
    }
}

/// Fill `taps` with a windowed-sinc lowpass filter.
///
/// `cutoff` is the -6 dB point in cycles per sample. The taps are scaled
/// for unity gain at DC.
///
/// # Errors
///
/// Returns [`DspError::InvalidFrequency`] unless `0 < cutoff < 0.5`, and
/// [`DspError::InvalidLength`] if `taps` is empty.
pub fn lowpass(cutoff: f32, window: Window, taps: &mut [f32]) -> Result<(), DspError> {
    check_band(cutoff)?;
    if taps.is_empty() {
        return Err(DspError::InvalidLength(0));
    }
    window.symmetric(taps);
    let centre = (taps.len() - 1) as f64 / 2.0;
    let fc = f64::from(cutoff);
    for (i, t) in taps.iter_mut().enumerate() {
        let x = i as f64 - centre;
        *t = (f64::from(*t) * 2.0 * fc * sinc(2.0 * fc * x)) as f32;
    }
    let sum: f32 = taps.iter().sum();
    for t in taps.iter_mut() {
        *t /= sum;
    }
    Ok(())
}

/// Fill `taps` with a windowed-sinc bandpass filter from `low` to `high`.
///
/// The band edges are -6 dB points in cycles per sample. The taps are
/// scaled for unity gain at the band centre.
///
/// # Errors
///
/// Returns [`DspError::InvalidFrequency`] unless `0 < low < high < 0.5`,
/// and [`DspError::InvalidLength`] if `taps` is empty.
pub fn bandpass(low: f32, high: f32, window: Window, taps: &mut [f32]) -> Result<(), DspError> {
    check_band(low)?;
    check_band(high)?;
    if low >= high {
        return Err(DspError::InvalidFrequency);
    }
    if taps.is_empty() {
        return Err(DspError::InvalidLength(0));
    }
    // A lowpass of half the bandwidth, shifted up to the band centre.
    let half_width = f64::from(high - low) / 2.0;
    let centre_freq = f64::from(low + high) / 2.0;
    window.symmetric(taps);
    let centre = (taps.len() - 1) as f64 / 2.0;
    for (i, t) in taps.iter_mut().enumerate() {
        let x = i as f64 - centre;
        let proto = 2.0 * half_width * sinc(2.0 * half_width * x);
        *t = (f64::from(*t) * 2.0 * proto * libm::cos(TAU * centre_freq * x)) as f32;
    }
    let gain = frequency_response(taps, centre_freq as f32).abs();
    for t in taps.iter_mut() {
        *t /= gain;
    }
    Ok(())
}

/// Complex gain of `taps` at `freq` cycles per sample.
#[must_use]
pub fn frequency_response(taps: &[f32], freq: f32) -> Complex32 {
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, &t) in taps.iter().enumerate() {
        let (s, c) = libm::sincos(-TAU * f64::from(freq) * i as f64);
        re += f64::from(t) * c;
        im += f64::from(t) * s;
    }
    Complex32::new(re as f32, im as f32)
}

/// Streaming FIR filter with real taps, for real or complex samples.
///
/// The input history is stored twice, back to back, so the samples under
/// the taps are always one contiguous slice and each output is a single
/// dot product.
#[derive(Clone, Debug)]
pub struct Fir<T: Sample> {
    /// Taps in reverse order, so `reversed[i]` multiplies `history[pos + i]`.
    reversed: Vec<f32>,
    history: Vec<T>,
    pos: usize,
}

impl<T: Sample> Fir<T> {
    /// Build a filter from its impulse response.
    ///
    /// # Errors
    ///
    /// Returns [`DspError::InvalidLength`] if `taps` is empty.
    pub fn new(taps: &[f32]) -> Result<Self, DspError> {
        if taps.is_empty() {
            return Err(DspError::InvalidLength(0));
        }
        let mut reversed = taps.to_vec();
        reversed.reverse();
        Ok(Self {
            history: vec![T::default(); 2 * taps.len()],
            reversed,
            pos: 0,
        })
    }

    /// Number of taps.
    #[must_use]
    pub fn len(&self) -> usize {
        self.reversed.len()
    }

    /// Always false; a filter has at least one tap.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.reversed.is_empty()
    }

    /// Delay in samples of a linear-phase filter, `(taps - 1) / 2`.
    #[must_use]
    pub fn group_delay(&self) -> f32 {
        (self.len() - 1) as f32 / 2.0
    }

    /// Clear the input history.
    pub fn reset(&mut self) {
        self.history.fill(T::default());
        self.pos = 0;
    }

    /// Filter one sample.
    #[inline]
    pub fn process_sample(&mut self, x: T) -> T {
        let n = self.reversed.len();
        self.history[self.pos] = x;
        self.history[self.pos + n] = x;
        self.pos += 1;
        if self.pos == n {
            self.pos = 0;
        }
        dot(&self.reversed, &self.history[self.pos..self.pos + n])
    }

    /// Filter `input` into `output`.
    ///
    /// # Panics
    ///
    /// Panics if the slices have different lengths.
    pub fn process(&mut self, input: &[T], output: &mut [T]) {
        assert_eq!(input.len(), output.len());
        for (y, &x) in output.iter_mut().zip(input) {
            *y = self.process_sample(x);
        }
    }

    /// Filter `buf` in place.
    pub fn process_in_place(&mut self, buf: &mut [T]) {
        for x in buf.iter_mut() {
            *x = self.process_sample(*x);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::{kaiser_beta, kaiser_len};

    fn db(x: f32) -> f32 {
        20.0 * x.log10()
    }

    #[test]
    fn lowpass_meets_kaiser_spec() {
        // 1000 Hz cutoff at 8000 Hz, 200 Hz transition, 60 dB stopband.
        let transition = 200.0 / 8000.0;
        let mut taps = vec![0.0; kaiser_len(60.0, transition)];
        let beta = kaiser_beta(60.0);
        lowpass(1000.0 / 8000.0, Window::Kaiser { beta }, &mut taps).unwrap();
        for f in (0..=900).step_by(50) {
            let g = frequency_response(&taps, f as f32 / 8000.0).abs();
            assert!(db(g).abs() < 0.02, "passband ripple at {f} Hz: {}", db(g));
        }
        for f in (1100..=4000).step_by(25) {
            let g = frequency_response(&taps, f as f32 / 8000.0).abs();
            assert!(db(g) < -59.0, "stopband at {f} Hz: {}", db(g));
        }
        let at_cutoff = frequency_response(&taps, 1000.0 / 8000.0).abs();
        assert!((db(at_cutoff) + 6.02).abs() < 0.1);
    }

    #[test]
    fn bandpass_passes_its_band() {
        // Audio passband filter for a 2.8 kHz modem profile at 8000 Hz.
        let mut taps = vec![0.0; 255];
        bandpass(
            200.0 / 8000.0,
            3000.0 / 8000.0,
            Window::Kaiser {
                beta: kaiser_beta(70.0),
            },
            &mut taps,
        )
        .unwrap();
        for f in (400..=2800).step_by(100) {
            let g = frequency_response(&taps, f as f32 / 8000.0).abs();
            assert!(db(g).abs() < 0.05, "passband at {f} Hz: {}", db(g));
        }
        for f in [0, 50, 3200, 3500, 4000] {
            let g = frequency_response(&taps, f as f32 / 8000.0).abs();
            assert!(db(g) < -60.0, "stopband at {f} Hz: {}", db(g));
        }
    }

    #[test]
    fn rejects_bad_parameters() {
        let mut taps = [0.0; 5];
        assert!(lowpass(0.0, Window::Hann, &mut taps).is_err());
        assert!(lowpass(0.5, Window::Hann, &mut taps).is_err());
        assert!(bandpass(0.3, 0.2, Window::Hann, &mut taps).is_err());
        assert!(lowpass(0.2, Window::Hann, &mut []).is_err());
        assert!(Fir::<f32>::new(&[]).is_err());
    }

    #[test]
    fn streaming_matches_direct_convolution() {
        let taps: Vec<f32> = (0..13).map(|i| (i as f32 * 0.7).sin()).collect();
        let input: Vec<f32> = (0..100).map(|i| (i as f32 * 0.3).cos()).collect();
        let mut fir = Fir::new(&taps).unwrap();
        let mut out = vec![0.0; input.len()];
        // Split into uneven blocks to exercise the ring buffer.
        let (a, b) = input.split_at(37);
        let (oa, ob) = out.split_at_mut(37);
        fir.process(a, oa);
        fir.process(b, ob);
        for n in 0..input.len() {
            let direct: f32 = (0..taps.len())
                .filter(|&k| k <= n)
                .map(|k| taps[k] * input[n - k])
                .sum();
            assert!((out[n] - direct).abs() < 1e-5, "n = {n}");
        }
    }

    #[test]
    fn complex_samples_filter_each_part() {
        let taps = [0.25, 0.5, 0.25];
        let mut fir = Fir::<Complex32>::new(&taps).unwrap();
        let mut buf = [
            Complex32::new(1.0, -1.0),
            Complex32::ZERO,
            Complex32::ZERO,
            Complex32::ZERO,
        ];
        fir.process_in_place(&mut buf);
        assert_eq!(buf[0], Complex32::new(0.25, -0.25));
        assert_eq!(buf[1], Complex32::new(0.5, -0.5));
        assert_eq!(buf[2], Complex32::new(0.25, -0.25));
        assert_eq!(buf[3], Complex32::ZERO);
        assert_eq!(fir.group_delay(), 1.0);
        fir.reset();
        assert_eq!(fir.process_sample(Complex32::ZERO), Complex32::ZERO);
    }
}
