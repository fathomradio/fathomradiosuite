// SPDX-License-Identifier: GPL-2.0-or-later

//! Real-to-analytic conversion with a windowed FIR Hilbert transformer.
//!
//! The analytic signal `x + j * H{x}` carries only positive frequencies,
//! so a complex gain or a frequency shift applied to it acts on the
//! passband signal without creating an image. The filter has `2 * M + 1`
//! taps, and only the odd taps are non-zero. `M` grows with the sample
//! rate so the useful band starts near the same audio frequency at every
//! rate. Output is delayed by `M` samples.

use std::f64::consts::PI;

use crate::complex::Complex;

/// Streaming real-to-analytic converter.
#[derive(Clone, Debug)]
pub struct AnalyticSignal {
    half: usize,
    /// Coefficient for odd offsets 1, 3, 5, ..., `half`.
    coeffs: Vec<f64>,
    /// Two copies of the last `2 * half + 1` inputs, so the window is one
    /// contiguous slice.
    buffer: Vec<f64>,
    pos: usize,
}

impl AnalyticSignal {
    /// Build a converter for `sample_rate` samples per second.
    #[must_use]
    pub fn new(sample_rate: u32) -> Self {
        // A half-length of one tap per 100 Hz of sample rate keeps the
        // negative image more than 70 dB down, and the gain within
        // 0.01 dB, from 200 Hz up to 200 Hz below Nyquist.
        let mut half = ((f64::from(sample_rate) / 100.0).round() as usize).max(15);
        if half.is_multiple_of(2) {
            half += 1;
        }
        let span = (half + 1) as f64;
        let coeffs = (1..=half)
            .step_by(2)
            .map(|n| {
                let n = n as f64;
                let window =
                    0.42 + 0.5 * (PI * n / span).cos() + 0.08 * (2.0 * PI * n / span).cos();
                2.0 / (PI * n) * window
            })
            .collect();
        let len = 2 * half + 1;
        Self {
            half,
            coeffs,
            buffer: vec![0.0; 2 * len],
            pos: 0,
        }
    }

    /// Delay from input to output, in samples.
    #[must_use]
    pub fn latency(&self) -> usize {
        self.half
    }

    /// Push one real sample and return the analytic sample from
    /// [`AnalyticSignal::latency`] samples earlier.
    pub fn process(&mut self, sample: f64) -> Complex {
        let len = 2 * self.half + 1;
        self.buffer[self.pos] = sample;
        self.buffer[self.pos + len] = sample;
        self.pos += 1;
        if self.pos == len {
            self.pos = 0;
        }
        // Oldest sample first; the centre is `half` samples old.
        let window = &self.buffer[self.pos..self.pos + len];
        let centre = self.half;
        let mut quadrature = 0.0;
        for (k, coeff) in self.coeffs.iter().enumerate() {
            let offset = 2 * k + 1;
            quadrature += coeff * (window[centre - offset] - window[centre + offset]);
        }
        Complex::new(window[centre], quadrature)
    }
}

#[cfg(test)]
mod tests {
    use super::AnalyticSignal;
    use std::f64::consts::TAU;

    /// Ratio of negative-frequency to positive-frequency power for a
    /// cosine at `freq`, in dB.
    fn image_rejection_db(sample_rate: u32, freq: f64) -> f64 {
        let mut analytic = AnalyticSignal::new(sample_rate);
        let fs = f64::from(sample_rate);
        let total = sample_rate as usize;
        let skip = 4 * analytic.latency();
        let mut positive = super::Complex::ZERO;
        let mut negative = super::Complex::ZERO;
        for n in 0..total + skip {
            let x = (TAU * freq * n as f64 / fs).cos();
            let z = analytic.process(x);
            if n >= skip {
                let angle = TAU * freq * n as f64 / fs;
                positive += z * super::Complex::from_angle(-angle);
                negative += z * super::Complex::from_angle(angle);
            }
        }
        10.0 * (negative.norm_sqr() / positive.norm_sqr()).log10()
    }

    #[test]
    fn rejects_the_negative_image_across_the_audio_band() {
        for rate in [8000, 12000, 48000] {
            for freq in [200.0, 300.0, 1500.0, 3000.0, f64::from(rate) / 2.0 - 200.0] {
                let rejection = image_rejection_db(rate, freq);
                assert!(
                    rejection < -60.0,
                    "{rate} Hz rate, {freq} Hz tone: image {rejection:.1} dB"
                );
            }
        }
    }

    #[test]
    fn output_is_the_input_delayed() {
        let mut analytic = AnalyticSignal::new(8000);
        let latency = analytic.latency();
        let input: Vec<f64> = (0..500).map(|n| (n as f64 * 0.37).sin()).collect();
        let output: Vec<_> = input.iter().map(|&x| analytic.process(x)).collect();
        for n in latency..input.len() {
            assert_eq!(output[n].re.to_bits(), input[n - latency].to_bits());
        }
    }
}
