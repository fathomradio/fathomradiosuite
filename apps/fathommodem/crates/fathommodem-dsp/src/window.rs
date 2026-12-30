// SPDX-License-Identifier: GPL-2.0-or-later

//! Window functions for filter design and spectral analysis.
//!
//! Symmetric windows suit FIR design: the first and last samples are
//! mirror images, so a windowed linear-phase filter stays linear-phase.
//! Periodic windows suit FFT analysis: they are one period of an
//! `N`-periodic sequence, which overlaps and adds cleanly.

use core::f64::consts::TAU;

/// Window shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Window {
    /// All ones.
    Rectangular,
    /// Raised cosine reaching zero at both ends.
    Hann,
    /// Raised cosine on a pedestal, first sidelobe about 43 dB down.
    Hamming,
    /// Three-term cosine sum, sidelobes about 58 dB down.
    Blackman,
    /// Kaiser window with shape parameter `beta`. See [`kaiser_beta`].
    Kaiser {
        /// Shape parameter. Larger values trade main-lobe width for
        /// lower sidelobes.
        beta: f32,
    },
}

impl Window {
    /// Fill `out` with the symmetric form of the window.
    pub fn symmetric(self, out: &mut [f32]) {
        let n = out.len();
        self.fill(out, n.saturating_sub(1));
    }

    /// Fill `out` with the periodic form of the window.
    pub fn periodic(self, out: &mut [f32]) {
        let n = out.len();
        self.fill(out, n);
    }

    fn fill(self, out: &mut [f32], span: usize) {
        if span == 0 {
            out.fill(1.0);
            return;
        }
        let span = span as f64;
        let i0_beta = match self {
            Self::Kaiser { beta } => bessel_i0(f64::from(beta)),
            _ => 1.0,
        };
        for (i, w) in out.iter_mut().enumerate() {
            let x = i as f64 / span;
            let phase = TAU * x;
            let value = match self {
                Self::Rectangular => 1.0,
                Self::Hann => 0.5 - 0.5 * libm::cos(phase),
                Self::Hamming => 0.54 - 0.46 * libm::cos(phase),
                Self::Blackman => 0.42 - 0.5 * libm::cos(phase) + 0.08 * libm::cos(2.0 * phase),
                Self::Kaiser { beta } => {
                    let r = 2.0 * x - 1.0;
                    let arg = f64::from(beta) * libm::sqrt((1.0 - r * r).max(0.0));
                    bessel_i0(arg) / i0_beta
                }
            };
            *w = value as f32;
        }
    }
}

/// Zeroth-order modified Bessel function of the first kind.
fn bessel_i0(x: f64) -> f64 {
    let quarter_sq = x * x / 4.0;
    let mut term = 1.0;
    let mut sum = 1.0;
    let mut k = 1.0;
    while term > sum * 1e-12 {
        term *= quarter_sq / (k * k);
        sum += term;
        k += 1.0;
    }
    sum
}

/// Kaiser `beta` for a stopband attenuation of `atten_db` decibels.
#[must_use]
pub fn kaiser_beta(atten_db: f32) -> f32 {
    let a = atten_db;
    if a > 50.0 {
        0.1102 * (a - 8.7)
    } else if a >= 21.0 {
        0.5842 * libm::powf(a - 21.0, 0.4) + 0.07886 * (a - 21.0)
    } else {
        0.0
    }
}

/// Odd number of Kaiser-windowed FIR taps for a stopband attenuation of
/// `atten_db` and a transition width of `transition` cycles per sample.
///
/// # Panics
///
/// Panics if `transition` is not positive.
#[must_use]
pub fn kaiser_len(atten_db: f32, transition: f32) -> usize {
    assert!(transition > 0.0, "transition width must be positive");
    let order = (atten_db - 7.95) / (14.36 * transition);
    let taps = libm::ceilf(order.max(0.0)) as usize + 1;
    taps | 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symmetric_windows_are_symmetric() {
        for w in [
            Window::Hann,
            Window::Hamming,
            Window::Blackman,
            Window::Kaiser { beta: 8.0 },
        ] {
            let mut v = vec![0.0; 33];
            w.symmetric(&mut v);
            for i in 0..v.len() {
                assert!((v[i] - v[v.len() - 1 - i]).abs() < 1e-6, "{w:?}");
            }
            assert!((v[16] - 1.0).abs() < 1e-6, "{w:?} peaks at 1");
        }
    }

    #[test]
    fn hann_end_points() {
        let mut v = vec![0.0; 8];
        Window::Hann.symmetric(&mut v);
        assert!(v[0].abs() < 1e-7 && v[7].abs() < 1e-7);
        Window::Hann.periodic(&mut v);
        assert!(v[0].abs() < 1e-7);
        assert!((v[4] - 1.0).abs() < 1e-7);
        // A periodic Hann window overlap-adds to a constant at 50 % hop.
        for i in 0..4 {
            assert!((v[i] + v[i + 4] - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn kaiser_zero_beta_is_rectangular() {
        let mut v = vec![0.0; 9];
        Window::Kaiser { beta: 0.0 }.symmetric(&mut v);
        assert!(v.iter().all(|&x| (x - 1.0).abs() < 1e-7));
    }

    #[test]
    fn bessel_i0_known_values() {
        assert!((bessel_i0(0.0) - 1.0).abs() < 1e-12);
        assert!((bessel_i0(1.0) - 1.266_065_877_752_008_4).abs() < 1e-10);
        assert!((bessel_i0(5.0) - 27.239_871_823_604_45).abs() < 1e-8);
    }

    #[test]
    fn design_formulas() {
        assert!((kaiser_beta(80.0) - 7.857).abs() < 1e-3);
        assert_eq!(kaiser_beta(10.0), 0.0);
        let n = kaiser_len(80.0, 0.05);
        assert_eq!(n % 2, 1);
        assert!((100..=103).contains(&n));
        let mut one = [0.0];
        Window::Blackman.symmetric(&mut one);
        assert_eq!(one, [1.0]);
    }
}
