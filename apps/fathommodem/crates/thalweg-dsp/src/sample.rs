// SPDX-License-Identifier: GPL-2.0-or-later

//! Sample types that the filters and resampler accept.

use core::ops::{Add, Mul};

use crate::complex::Complex32;

/// A real or complex sample that can be scaled by a real filter tap.
pub trait Sample: Copy + Default + Add<Output = Self> + Mul<f32, Output = Self> {
    /// Dot product of real taps with samples, `sum(taps[i] * samples[i])`.
    ///
    /// The caller guarantees equal lengths; extra elements of the longer
    /// slice are ignored.
    fn dot(taps: &[f32], samples: &[Self]) -> Self;
}

/// Independent partial sums per call. Eight lanes fill two 128-bit or
/// one 256-bit vector register, and keep several adds in flight.
const LANES: usize = 8;

// The dot products are kept out of line so each is compiled once, as a
// standalone loop the vectoriser handles well, rather than reshaped by
// the surrounding filter code. The call costs little next to the taps.
impl Sample for f32 {
    #[inline(never)]
    fn dot(taps: &[f32], samples: &[f32]) -> f32 {
        let mut acc = [0.0f32; LANES];
        let tap_chunks = taps.chunks_exact(LANES);
        let sample_chunks = samples.chunks_exact(LANES);
        let tail: f32 = tap_chunks
            .remainder()
            .iter()
            .zip(sample_chunks.remainder())
            .map(|(t, s)| t * s)
            .sum();
        for (t, s) in tap_chunks.zip(sample_chunks) {
            for i in 0..LANES {
                acc[i] += t[i] * s[i];
            }
        }
        sum_lanes(acc) + tail
    }
}

impl Sample for Complex32 {
    #[inline(never)]
    fn dot(taps: &[f32], samples: &[Complex32]) -> Complex32 {
        let mut re = [0.0f32; LANES];
        let mut im = [0.0f32; LANES];
        let tap_chunks = taps.chunks_exact(LANES);
        let sample_chunks = samples.chunks_exact(LANES);
        let mut tail = Complex32::ZERO;
        for (&t, &s) in tap_chunks.remainder().iter().zip(sample_chunks.remainder()) {
            tail += s.scale(t);
        }
        for (t, s) in tap_chunks.zip(sample_chunks) {
            for i in 0..LANES {
                re[i] += t[i] * s[i].re;
                im[i] += t[i] * s[i].im;
            }
        }
        Complex32::new(sum_lanes(re), sum_lanes(im)) + tail
    }
}

// A plain left-to-right sum. A pairwise tree here stops the compiler from
// keeping the lanes in vector registers inside the loop.
#[inline]
fn sum_lanes(acc: [f32; LANES]) -> f32 {
    acc.iter().sum()
}

/// Dot product of real taps with samples, `sum(taps[i] * samples[i])`.
///
/// # Panics
///
/// Panics if the slices have different lengths.
#[inline]
#[must_use]
pub fn dot<T: Sample>(taps: &[f32], samples: &[T]) -> T {
    assert_eq!(taps.len(), samples.len());
    T::dot(taps, samples)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dot_matches_naive_sum() {
        for len in 0..21 {
            let taps: Vec<f32> = (0..len).map(|i| i as f32 * 0.5 - 1.0).collect();
            let xs: Vec<f32> = (0..len).map(|i| (i * i) as f32 * 0.25).collect();
            let naive: f32 = taps.iter().zip(&xs).map(|(a, b)| a * b).sum();
            assert!((dot(&taps, &xs) - naive).abs() < 1e-4);
            let cs: Vec<Complex32> = xs.iter().map(|&x| Complex32::new(x, -2.0 * x)).collect();
            let c = dot(&taps, &cs);
            assert!((c.re - naive).abs() < 1e-4 && (c.im + 2.0 * naive).abs() < 1e-4);
        }
    }
}
