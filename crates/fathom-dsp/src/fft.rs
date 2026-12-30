// SPDX-License-Identifier: GPL-2.0-or-later

//! Power-of-two complex FFT and a real magnitude spectrum.

use crate::{DspError, Window};

/// A complex sample, real part then imaginary part.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Complex32 {
    /// Real part.
    pub re: f32,
    /// Imaginary part.
    pub im: f32,
}

impl Complex32 {
    /// A complex value.
    #[must_use]
    pub const fn new(re: f32, im: f32) -> Self {
        Self { re, im }
    }

    /// Magnitude squared.
    #[must_use]
    pub fn norm_sqr(self) -> f32 {
        self.re * self.re + self.im * self.im
    }

    fn mul(self, other: Self) -> Self {
        Self {
            re: self.re * other.re - self.im * other.im,
            im: self.re * other.im + self.im * other.re,
        }
    }

    fn scale(self, gain: f32) -> Self {
        Self {
            re: self.re * gain,
            im: self.im * gain,
        }
    }

    fn conj(self) -> Self {
        Self {
            re: self.re,
            im: -self.im,
        }
    }
}

/// In-place radix-2 FFT. The forward transform is unscaled. The inverse
/// divides by the length.
#[derive(Debug)]
pub struct Fft {
    n: usize,
    twiddles: Vec<Complex32>,
    /// Bit-reversed index of each position, worked out once per plan.
    reversed: Vec<u32>,
}

impl Fft {
    /// A plan for `n` samples. `n` is a power of two and at least 2.
    ///
    /// # Errors
    ///
    /// [`DspError::Length`] when `n` is not a usable power of two.
    pub fn new(n: usize) -> Result<Self, DspError> {
        if n < 2 || !n.is_power_of_two() {
            return Err(DspError::Length);
        }
        if u32::try_from(n).is_err() {
            return Err(DspError::Length);
        }
        // Twiddles are worked out in f64 and rounded once, so a long plan
        // carries no accumulated phase error.
        let twiddles = (0..n / 2)
            .map(|k| {
                let angle = -std::f64::consts::TAU * k as f64 / n as f64;
                Complex32::new(angle.cos() as f32, angle.sin() as f32)
            })
            .collect();
        let bits = n.trailing_zeros();
        let reversed = (0..n as u32)
            .map(|i| i.reverse_bits() >> (u32::BITS - bits))
            .collect();
        Ok(Self {
            n,
            twiddles,
            reversed,
        })
    }

    /// Plan length. A plan is never empty.
    #[must_use]
    pub fn len(&self) -> usize {
        self.n
    }

    /// Always false. A plan has at least two samples.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        false
    }

    /// Forward transform.
    pub fn forward(&self, data: &mut [Complex32]) {
        assert_eq!(data.len(), self.n);
        self.radix2(data, false);
    }

    /// Inverse transform, scaled by `1/n`.
    pub fn inverse(&self, data: &mut [Complex32]) {
        assert_eq!(data.len(), self.n);
        self.radix2(data, true);
        let scale = 1.0 / self.n as f32;
        for sample in data {
            *sample = sample.scale(scale);
        }
    }

    fn radix2(&self, data: &mut [Complex32], inverse: bool) {
        let n = self.n;
        for (i, &j) in self.reversed.iter().enumerate() {
            let j = j as usize;
            if i < j {
                data.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= n {
            let half = len / 2;
            let step = n / len;
            for start in (0..n).step_by(len) {
                for k in 0..half {
                    let mut twiddle = self.twiddles[k * step];
                    if inverse {
                        twiddle = twiddle.conj();
                    }
                    let even = data[start + k];
                    let odd = data[start + k + half].mul(twiddle);
                    data[start + k] = Complex32::new(even.re + odd.re, even.im + odd.im);
                    data[start + k + half] = Complex32::new(even.re - odd.re, even.im - odd.im);
                }
            }
            len *= 2;
        }
    }
}

/// Power spectrum in decibels of a real frame, bins `0..=n/2`.
///
/// The frame length is a power of two. A periodic `window` is applied
/// first. Values are `10 log10` of magnitude squared, floored so a bin
/// of silence stays finite.
///
/// # Errors
///
/// [`DspError::Length`] when `frame` is empty or not a power of two.
pub fn spectrum_db(frame: &[f32], window: Window) -> Result<Vec<f32>, DspError> {
    if frame.len() < 2 || !frame.len().is_power_of_two() {
        return Err(DspError::Length);
    }
    let mut weights = vec![0.0; frame.len()];
    window.periodic(&mut weights);
    let mut data: Vec<Complex32> = frame
        .iter()
        .zip(weights)
        .map(|(&sample, weight)| Complex32::new(sample * weight, 0.0))
        .collect();
    let plan = Fft::new(frame.len())?;
    plan.forward(&mut data);
    let floor = 1e-20_f32;
    Ok(data
        .iter()
        .take(frame.len() / 2 + 1)
        .map(|bin| 10.0 * bin.norm_sqr().max(floor).log10())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forward_and_inverse_round_trip() {
        let plan = Fft::new(16).unwrap();
        let mut data: Vec<Complex32> = (0..16)
            .map(|i| Complex32::new((i as f32).sin(), (i as f32 * 0.3).cos()))
            .collect();
        let original = data.clone();
        plan.forward(&mut data);
        plan.inverse(&mut data);
        for (got, want) in data.iter().zip(&original) {
            assert!((got.re - want.re).abs() < 1e-4);
            assert!((got.im - want.im).abs() < 1e-4);
        }
    }

    #[test]
    fn a_constant_lands_in_the_dc_bin() {
        let plan = Fft::new(8).unwrap();
        let mut data = vec![Complex32::new(1.0, 0.0); 8];
        plan.forward(&mut data);
        assert!((data[0].re - 8.0).abs() < 1e-4);
        assert!(data[1..].iter().all(|bin| bin.norm_sqr() < 1e-8));
    }

    #[test]
    fn a_tone_peaks_in_its_bin() {
        let n = 64;
        let bin = 4;
        let frame: Vec<f32> = (0..n)
            .map(|i| (std::f32::consts::TAU * bin as f32 * i as f32 / n as f32).sin())
            .collect();
        let db = spectrum_db(&frame, Window::Hann).unwrap();
        let peak = db
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .unwrap()
            .0;
        assert_eq!(peak, bin);
    }

    /// The plain sum the transform stands for, in f64.
    fn dft(input: &[Complex32]) -> Vec<(f64, f64)> {
        let n = input.len();
        (0..n)
            .map(|k| {
                input
                    .iter()
                    .enumerate()
                    .fold((0.0, 0.0), |(re, im), (t, x)| {
                        let a = -std::f64::consts::TAU * (k * t % n) as f64 / n as f64;
                        let (s, c) = a.sin_cos();
                        let (xr, xi) = (f64::from(x.re), f64::from(x.im));
                        (re + xr * c - xi * s, im + xr * s + xi * c)
                    })
            })
            .collect()
    }

    #[test]
    fn matches_the_plain_sum_at_every_size() {
        for bits in 1..=11 {
            let n = 1 << bits;
            let input: Vec<Complex32> = (0..n)
                .map(|i| Complex32::new((i as f32 * 0.37).sin(), (i as f32 * 0.11).cos() * 0.5))
                .collect();
            let want = dft(&input);
            let mut got = input.clone();
            Fft::new(n).unwrap().forward(&mut got);
            let scale = (n as f64).sqrt();
            for (k, (g, w)) in got.iter().zip(&want).enumerate() {
                let err = (f64::from(g.re) - w.0).hypot(f64::from(g.im) - w.1);
                assert!(
                    err < 2e-5 * scale * f64::from(bits),
                    "n {n} bin {k} error {err}"
                );
            }
        }
    }

    #[test]
    fn a_bad_length_is_rejected() {
        assert_eq!(Fft::new(3).unwrap_err(), DspError::Length);
        assert_eq!(
            spectrum_db(&[1.0, 2.0, 3.0], Window::Rectangular).unwrap_err(),
            DspError::Length
        );
    }
}
