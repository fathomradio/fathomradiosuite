// SPDX-License-Identifier: GPL-2.0-or-later

//! Windowed-sinc lowpass design and a streaming direct-form FIR.

use crate::{DspError, Window};

/// Taps of a unity-DC-gain lowpass. `cutoff_cycles` is the cutoff in
/// cycles per sample (0, 0.5). `taps` is the filter length.
///
/// # Errors
///
/// [`DspError::Range`] when the cutoff or the length is unusable.
pub fn lowpass_taps(cutoff_cycles: f32, taps: usize) -> Result<Vec<f32>, DspError> {
    if taps < 3 || !(0.0 < cutoff_cycles && cutoff_cycles < 0.5) {
        return Err(DspError::Range);
    }
    let mut window = vec![0.0; taps];
    Window::Hamming.symmetric(&mut window);
    let mid = (taps - 1) as f32 / 2.0;
    let mut coeffs = vec![0.0; taps];
    for (n, coeff) in coeffs.iter_mut().enumerate() {
        let x = n as f32 - mid;
        let sinc = if x.abs() < 1e-6 {
            2.0 * cutoff_cycles
        } else {
            (std::f32::consts::TAU * cutoff_cycles * x).sin() / (std::f32::consts::PI * x)
        };
        *coeff = sinc * window[n];
    }
    let sum: f32 = coeffs.iter().sum();
    if sum.abs() < 1e-12 {
        return Err(DspError::Range);
    }
    for coeff in &mut coeffs {
        *coeff /= sum;
    }
    Ok(coeffs)
}

/// A streaming FIR. State is the previous `taps - 1` samples.
pub struct Fir {
    taps: Vec<f32>,
    state: Vec<f32>,
}

impl Fir {
    /// A filter with the given taps. The newest sample is multiplied by `taps[0]`.
    ///
    /// # Errors
    ///
    /// [`DspError::Range`] when `taps` is empty.
    pub fn new(taps: Vec<f32>) -> Result<Self, DspError> {
        if taps.is_empty() {
            return Err(DspError::Range);
        }
        let state = vec![0.0; taps.len() - 1];
        Ok(Self { taps, state })
    }

    /// A Hamming-windowed lowpass.
    ///
    /// # Errors
    ///
    /// See [`lowpass_taps`].
    pub fn lowpass(cutoff_cycles: f32, taps: usize) -> Result<Self, DspError> {
        Self::new(lowpass_taps(cutoff_cycles, taps)?)
    }

    /// Filter one sample.
    pub fn process_sample(&mut self, sample: f32) -> f32 {
        let mut acc = self.taps[0] * sample;
        for (tap, delayed) in self.taps[1..].iter().zip(self.state.iter()) {
            acc += tap * delayed;
        }
        if !self.state.is_empty() {
            self.state.rotate_right(1);
            self.state[0] = sample;
        }
        acc
    }

    /// Filter `input` into `output`. The slices must be the same length.
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) {
        assert_eq!(input.len(), output.len());
        for (sample, slot) in input.iter().zip(output.iter_mut()) {
            *slot = self.process_sample(*sample);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dc_passes_and_a_tone_near_nyquist_does_not() {
        let mut fir = Fir::lowpass(0.05, 63).unwrap();
        let mut dc = [0.0; 256];
        fir.process(&[1.0; 256], &mut dc);
        let settled = dc[200];
        assert!((settled - 1.0).abs() < 0.02, "{settled}");

        let mut fir = Fir::lowpass(0.05, 63).unwrap();
        let mut high_in = [0.0; 256];
        for (i, sample) in high_in.iter_mut().enumerate() {
            *sample = (std::f32::consts::TAU * 0.4 * i as f32).sin();
        }
        let mut high = [0.0; 256];
        fir.process(&high_in, &mut high);
        let peak = high[128..].iter().fold(0.0_f32, |acc, s| acc.max(s.abs()));
        assert!(peak < 0.05, "{peak}");
    }

    #[test]
    fn bad_design_is_rejected() {
        assert!(lowpass_taps(0.0, 15).is_err());
        assert!(lowpass_taps(0.2, 1).is_err());
        assert!(Fir::new(vec![]).is_err());
    }
}
