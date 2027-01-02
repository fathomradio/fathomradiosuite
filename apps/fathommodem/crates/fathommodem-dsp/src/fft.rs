// SPDX-License-Identifier: GPL-2.0-or-later

//! Power-of-two FFTs for complex and real signals, and spectrum helpers.
//!
//! The forward transform is unscaled, `X[k] = sum x[n] exp(-j 2 pi k n / N)`.
//! The inverse transform divides by `N`, so a forward then inverse
//! transform returns the input. Twiddle factors and the bit-reversal
//! permutation are computed once when a plan is built; transforms do not
//! allocate.

use alloc::vec::Vec;
use core::f64::consts::TAU;

use crate::complex::Complex32;
use crate::error::DspError;

/// Largest supported transform length, 2^20 points.
pub const MAX_LEN: usize = 1 << 20;

fn twiddle(k: usize, n: usize) -> Complex32 {
    let (sin, cos) = libm::sincos(-TAU * k as f64 / n as f64);
    Complex32::new(cos as f32, sin as f32)
}

fn check_len(n: usize, min: usize) -> Result<(), DspError> {
    if n < min || n > MAX_LEN || !n.is_power_of_two() {
        Err(DspError::InvalidLength(n))
    } else {
        Ok(())
    }
}

/// In-place radix-2 complex FFT plan for one transform length.
#[derive(Clone, Debug)]
pub struct Fft {
    len: usize,
    /// Twiddles for each stage after the first, stored contiguously so the
    /// butterfly loop reads them in order. The stage with half-size `h`
    /// starts at `h - 2` and holds `exp(-j pi k / h)` for `k` in `0..h`.
    twiddles: Vec<Complex32>,
    /// Pairs `(i, j)` with `i < j` that the bit-reversal permutation swaps.
    swaps: Vec<(u32, u32)>,
}

impl Fft {
    /// Build a plan for `len` points.
    ///
    /// # Errors
    ///
    /// Returns [`DspError::InvalidLength`] unless `len` is a power of two
    /// from 1 to [`MAX_LEN`].
    pub fn new(len: usize) -> Result<Self, DspError> {
        check_len(len, 1)?;
        let mut twiddles = Vec::with_capacity(len.saturating_sub(2));
        let mut half = 2;
        while half < len {
            twiddles.extend((0..half).map(|k| twiddle(k, 2 * half)));
            half *= 2;
        }
        let bits = len.trailing_zeros();
        let mut swaps = Vec::new();
        if bits > 0 {
            for i in 0..len {
                let j = i.reverse_bits() >> (usize::BITS - bits);
                if i < j {
                    swaps.push((i as u32, j as u32));
                }
            }
        }
        Ok(Self {
            len,
            twiddles,
            swaps,
        })
    }

    /// Transform length.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Always false; a plan has at least one point.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Forward transform in place, unscaled.
    ///
    /// # Panics
    ///
    /// Panics if `buf.len()` differs from the plan length.
    pub fn forward(&self, buf: &mut [Complex32]) {
        assert_eq!(buf.len(), self.len, "buffer length must match the plan");
        self.transform(buf);
    }

    /// Inverse transform in place, scaled by `1 / N`.
    ///
    /// # Panics
    ///
    /// Panics if `buf.len()` differs from the plan length.
    pub fn inverse(&self, buf: &mut [Complex32]) {
        assert_eq!(buf.len(), self.len, "buffer length must match the plan");
        // inverse(x) = conj(forward(conj(x))) / N
        for x in buf.iter_mut() {
            x.im = -x.im;
        }
        self.transform(buf);
        let scale = 1.0 / self.len as f32;
        for x in buf.iter_mut() {
            *x = Complex32::new(x.re * scale, -x.im * scale);
        }
    }

    fn transform(&self, buf: &mut [Complex32]) {
        for &(i, j) in &self.swaps {
            buf.swap(i as usize, j as usize);
        }
        // First stage: butterflies on adjacent pairs need no twiddle.
        for pair in buf.as_chunks_mut::<2>().0 {
            let (a, b) = (pair[0], pair[1]);
            pair[0] = a + b;
            pair[1] = a - b;
        }
        let mut half = 2;
        while half < self.len {
            let stage = &self.twiddles[half - 2..2 * half - 2];
            for block in buf.chunks_exact_mut(2 * half) {
                let (lo, hi) = block.split_at_mut(half);
                for ((a, b), &w) in lo.iter_mut().zip(hi.iter_mut()).zip(stage) {
                    let t = *b * w;
                    *b = *a - t;
                    *a += t;
                }
            }
            half *= 2;
        }
    }
}

/// FFT plan for real input of even power-of-two length `N`.
///
/// The real signal is packed into an `N / 2` point complex transform, so
/// the cost is a little over half that of a complex transform of the same
/// length. The spectrum holds the `N / 2 + 1` non-negative frequency bins;
/// the rest follow from conjugate symmetry.
#[derive(Clone, Debug)]
pub struct RealFft {
    len: usize,
    half: Fft,
    /// `exp(-j 2 pi k / N)` for `k` in `0..N/2`.
    twiddles: Vec<Complex32>,
}

impl RealFft {
    /// Build a plan for `len` real samples.
    ///
    /// # Errors
    ///
    /// Returns [`DspError::InvalidLength`] unless `len` is a power of two
    /// from 2 to [`MAX_LEN`].
    pub fn new(len: usize) -> Result<Self, DspError> {
        check_len(len, 2)?;
        Ok(Self {
            len,
            half: Fft::new(len / 2)?,
            twiddles: (0..len / 2).map(|k| twiddle(k, len)).collect(),
        })
    }

    /// Number of real samples per transform.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Always false; a real transform has at least two samples.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Number of bins in the spectrum, `N / 2 + 1`.
    #[must_use]
    pub fn spectrum_len(&self) -> usize {
        self.len / 2 + 1
    }

    /// Forward transform of `input` into `spectrum`, unscaled.
    ///
    /// # Panics
    ///
    /// Panics if `input.len()` is not `N` or `spectrum.len()` is not
    /// `N / 2 + 1`.
    pub fn forward(&self, input: &[f32], spectrum: &mut [Complex32]) {
        let h = self.len / 2;
        assert_eq!(input.len(), self.len, "input length must match the plan");
        assert_eq!(spectrum.len(), h + 1, "spectrum length must be N/2 + 1");
        for (z, pair) in spectrum.iter_mut().zip(input.as_chunks::<2>().0) {
            *z = Complex32::new(pair[0], pair[1]);
        }
        self.half.forward(&mut spectrum[..h]);

        let z0 = spectrum[0];
        spectrum[0] = Complex32::new(z0.re + z0.im, 0.0);
        spectrum[h] = Complex32::new(z0.re - z0.im, 0.0);
        // Bins k and h - k are built from the same two half-length bins.
        for k in 1..=h / 2 {
            let m = h - k;
            let zk = spectrum[k];
            let zm = spectrum[m];
            let even = (zk + zm.conj()).scale(0.5);
            // odd = -j/2 (Z[k] - conj(Z[m]))
            let diff = (zk - zm.conj()).scale(0.5);
            let odd = Complex32::new(diff.im, -diff.re);
            spectrum[k] = even + self.twiddles[k] * odd;
            if m != k {
                spectrum[m] = even.conj() + self.twiddles[m] * odd.conj();
            }
        }
    }

    /// Inverse transform of `spectrum` into `output`, scaled by `1 / N`.
    ///
    /// The imaginary parts of bins 0 and `N / 2` are ignored. `scratch`
    /// holds the packed half-length transform.
    ///
    /// # Panics
    ///
    /// Panics if `spectrum.len()` is not `N / 2 + 1`, `scratch.len()` is
    /// not `N / 2`, or `output.len()` is not `N`.
    pub fn inverse(&self, spectrum: &[Complex32], scratch: &mut [Complex32], output: &mut [f32]) {
        let h = self.len / 2;
        assert_eq!(spectrum.len(), h + 1, "spectrum length must be N/2 + 1");
        assert_eq!(scratch.len(), h, "scratch length must be N/2");
        assert_eq!(output.len(), self.len, "output length must match the plan");
        let x0 = Complex32::new(spectrum[0].re, 0.0);
        let xh = Complex32::new(spectrum[h].re, 0.0);
        for (k, z) in scratch.iter_mut().enumerate() {
            let xk = if k == 0 { x0 } else { spectrum[k] };
            let xm = if k == 0 { xh } else { spectrum[h - k] };
            let even = (xk + xm.conj()).scale(0.5);
            let odd = (xk - xm.conj()).scale(0.5) * self.twiddles[k].conj();
            *z = even + odd.mul_j();
        }
        self.half.inverse(scratch);
        for (pair, z) in output.as_chunks_mut::<2>().0.iter_mut().zip(scratch.iter()) {
            pair[0] = z.re;
            pair[1] = z.im;
        }
    }
}

/// Write `|X[k]|^2` for each bin into `power`.
///
/// # Panics
///
/// Panics if the slices have different lengths.
pub fn power_spectrum(spectrum: &[Complex32], power: &mut [f32]) {
    assert_eq!(spectrum.len(), power.len());
    for (p, x) in power.iter_mut().zip(spectrum) {
        *p = x.norm_sqr();
    }
}

/// Convert power values to decibels in place, flooring at `floor_db`.
pub fn power_to_db(power: &mut [f32], floor_db: f32) {
    for p in power.iter_mut() {
        *p = (10.0 * libm::log10f(*p)).max(floor_db);
    }
}

/// Frequency in Hz of bin `k` of an `n`-point complex transform.
///
/// Bins from `n / 2` up hold negative frequencies.
#[must_use]
pub fn bin_frequency(k: usize, n: usize, sample_rate: f32) -> f32 {
    let k = k % n;
    let signed = if k >= n.div_ceil(2) {
        k as f32 - n as f32
    } else {
        k as f32
    };
    signed * sample_rate / n as f32
}

/// Nearest bin of an `n`-point complex transform for `freq_hz`.
///
/// Negative frequencies map to the upper half of the bins.
#[must_use]
pub fn frequency_bin(freq_hz: f32, n: usize, sample_rate: f32) -> usize {
    let k = libm::roundf(freq_hz * n as f32 / sample_rate) as i64;
    k.rem_euclid(n as i64) as usize
}

/// Rotate a spectrum so the zero-frequency bin sits in the middle.
///
/// After the shift, index 0 holds the most negative frequency. Useful
/// for display.
pub fn fft_shift<T>(spectrum: &mut [T]) {
    let n = spectrum.len();
    spectrum.rotate_right(n / 2);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn naive_dft(x: &[Complex32]) -> Vec<Complex32> {
        let n = x.len();
        (0..n)
            .map(|k| {
                let mut acc = (0.0f64, 0.0f64);
                for (i, v) in x.iter().enumerate() {
                    let (s, c) = (-TAU * (k * i % n) as f64 / n as f64).sin_cos();
                    acc.0 += f64::from(v.re) * c - f64::from(v.im) * s;
                    acc.1 += f64::from(v.re) * s + f64::from(v.im) * c;
                }
                Complex32::new(acc.0 as f32, acc.1 as f32)
            })
            .collect()
    }

    fn test_signal(n: usize) -> Vec<Complex32> {
        (0..n)
            .map(|i| {
                let t = i as f32;
                Complex32::new(
                    (t * 0.37).sin() + 0.25 * (t * 1.9).cos(),
                    (t * 0.11).cos() - 0.5,
                )
            })
            .collect()
    }

    fn max_err(a: &[Complex32], b: &[Complex32]) -> f32 {
        a.iter()
            .zip(b)
            .map(|(x, y)| (*x - *y).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn rejects_bad_lengths() {
        for n in [0, 3, 6, 100, MAX_LEN * 2] {
            assert_eq!(Fft::new(n).unwrap_err(), DspError::InvalidLength(n));
        }
        assert!(RealFft::new(1).is_err());
    }

    #[test]
    fn forward_matches_naive_dft() {
        for n in [1, 2, 4, 8, 16, 64, 256, 1024] {
            let x = test_signal(n);
            let mut y = x.clone();
            Fft::new(n).unwrap().forward(&mut y);
            let expected = naive_dft(&x);
            let peak = expected.iter().map(|v| v.abs()).fold(1.0, f32::max);
            assert!(max_err(&y, &expected) < 2e-5 * peak, "n = {n}");
        }
    }

    #[test]
    fn inverse_undoes_forward() {
        for n in [2, 32, 512, 4096] {
            let fft = Fft::new(n).unwrap();
            let x = test_signal(n);
            let mut y = x.clone();
            fft.forward(&mut y);
            fft.inverse(&mut y);
            assert!(max_err(&x, &y) < 1e-5, "n = {n}");
        }
    }

    #[test]
    fn tone_lands_in_its_bin() {
        let n = 256;
        let fs = 8000.0;
        let freq = bin_frequency(40, n, fs);
        assert_eq!(freq, 1250.0);
        let mut x: Vec<Complex32> = (0..n)
            .map(|i| Complex32::from_angle(core::f32::consts::TAU * freq * i as f32 / fs))
            .collect();
        Fft::new(n).unwrap().forward(&mut x);
        assert!((x[40].abs() - n as f32).abs() < 1e-2);
        let leak: f32 = x
            .iter()
            .enumerate()
            .filter(|(k, _)| *k != 40)
            .map(|(_, v)| v.abs())
            .fold(0.0, f32::max);
        assert!(leak < 1e-2);
    }

    #[test]
    fn parseval_holds() {
        let n = 1024;
        let x = test_signal(n);
        let mut y = x.clone();
        Fft::new(n).unwrap().forward(&mut y);
        let time: f32 = x.iter().map(|v| v.norm_sqr()).sum();
        let freq: f32 = y.iter().map(|v| v.norm_sqr()).sum::<f32>() / n as f32;
        assert!((time - freq).abs() / time < 1e-5);
    }

    #[test]
    fn real_fft_matches_complex_fft() {
        for n in [2, 4, 8, 64, 1024] {
            let real: Vec<f32> = test_signal(n).iter().map(|v| v.re).collect();
            let mut full: Vec<Complex32> = real.iter().map(|&r| Complex32::new(r, 0.0)).collect();
            Fft::new(n).unwrap().forward(&mut full);
            let plan = RealFft::new(n).unwrap();
            let mut spectrum = vec![Complex32::ZERO; plan.spectrum_len()];
            plan.forward(&real, &mut spectrum);
            let peak = full.iter().map(|v| v.abs()).fold(1.0, f32::max);
            assert!(max_err(&spectrum, &full[..=n / 2]) < 2e-5 * peak, "n = {n}");
        }
    }

    #[test]
    fn real_inverse_undoes_forward() {
        for n in [2, 4, 16, 2048] {
            let plan = RealFft::new(n).unwrap();
            let real: Vec<f32> = test_signal(n).iter().map(|v| v.im).collect();
            let mut spectrum = vec![Complex32::ZERO; plan.spectrum_len()];
            let mut scratch = vec![Complex32::ZERO; n / 2];
            let mut back = vec![0.0; n];
            plan.forward(&real, &mut spectrum);
            plan.inverse(&spectrum, &mut scratch, &mut back);
            let err = real
                .iter()
                .zip(&back)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(err < 1e-5, "n = {n}, err = {err}");
        }
    }

    #[test]
    fn bin_helpers_round_trip() {
        let n = 512;
        let fs = 8000.0;
        for k in 0..n {
            let f = bin_frequency(k, n, fs);
            assert_eq!(frequency_bin(f, n, fs), k);
        }
        assert_eq!(bin_frequency(n - 1, n, fs), -fs / n as f32);
        assert_eq!(frequency_bin(-fs / n as f32, n, fs), n - 1);
    }

    #[test]
    fn shift_centres_dc() {
        let mut v: Vec<i32> = (0..8).collect();
        fft_shift(&mut v);
        assert_eq!(v, [4, 5, 6, 7, 0, 1, 2, 3]);
        let mut db = vec![1.0, 100.0, 0.0];
        power_to_db(&mut db, -120.0);
        assert_eq!(db, [0.0, 20.0, -120.0]);
    }
}
