// SPDX-License-Identifier: GPL-2.0-or-later

//! Channel estimation from the pilots of a whole frame.
//!
//! Each pilot gives a least-squares estimate of the channel on its
//! carrier. The estimates on each pilot carrier are smoothed across
//! neighbouring symbols with a short triangular filter, which cuts the
//! noise to about a quarter while following fades of a few hertz. The
//! channel on the carriers between pilots is interpolated linearly
//! after removing the common phase slope across the band, so that a
//! timing offset inside the cyclic prefix does not bend the estimate.

use alloc::vec::Vec;

use fathommodem_dsp::Complex32;

/// Smoothing weights across symbols, centred on the symbol estimated.
const WEIGHTS: [f32; 5] = [1.0, 2.0, 3.0, 2.0, 1.0];
const HALF: usize = WEIGHTS.len() / 2;

/// Smooth least-squares pilot estimates `ls` (`symbols` rows of
/// `pilots`) across symbols into `out`. Returns the noise variance per
/// pilot, estimated from what the smoothing removed on the pilots marked
/// `usable`.
pub(crate) fn smooth(
    ls: &[Complex32],
    pilots: usize,
    usable: &[bool],
    out: &mut Vec<Complex32>,
) -> f32 {
    let symbols = ls.len() / pilots;
    out.clear();
    out.resize(ls.len(), Complex32::ZERO);
    let mut residual = 0.0f64;
    let mut factor = 0.0f64;
    for s in 0..symbols {
        let lo = s.saturating_sub(HALF);
        let hi = (s + HALF).min(symbols - 1);
        let total: f32 = (lo..=hi).map(|r| WEIGHTS[r + HALF - s]).sum();
        let row = &mut out[s * pilots..(s + 1) * pilots];
        for r in lo..=hi {
            let w = WEIGHTS[r + HALF - s] / total;
            for (o, &x) in row.iter_mut().zip(&ls[r * pilots..(r + 1) * pilots]) {
                *o += x.scale(w);
            }
        }
        // The residual of a noise-only input has variance
        // (1 - w0)^2 + sum of the other w^2, times the noise variance.
        let mut f = 0.0f32;
        for r in lo..=hi {
            let w = WEIGHTS[r + HALF - s] / total;
            f += if r == s { (1.0 - w) * (1.0 - w) } else { w * w };
        }
        if symbols > 1 {
            let raw = &ls[s * pilots..(s + 1) * pilots];
            for ((a, b), &ok) in raw.iter().zip(row.iter()).zip(usable) {
                if ok {
                    residual += f64::from((*a - *b).norm_sqr());
                    factor += f64::from(f);
                }
            }
        }
    }
    if factor > 0.0 {
        (residual / factor) as f32
    } else {
        0.0
    }
}

/// Mark pilots whose mean squared residual after smoothing is more
/// than `limit` times the median over all pilots as not usable. Pilots
/// already marked stay marked.
pub(crate) fn flag_outliers(
    ls: &[Complex32],
    smoothed: &[Complex32],
    pilots: usize,
    limit: f32,
    usable: &mut [bool],
) {
    let mut residual = [0.0f32; MAX_PILOTS];
    for (row, srow) in ls.chunks_exact(pilots).zip(smoothed.chunks_exact(pilots)) {
        for ((r, a), b) in residual.iter_mut().zip(row).zip(srow) {
            *r += (*a - *b).norm_sqr();
        }
    }
    let residual = &residual[..pilots];
    let mut sorted = [0.0f32; MAX_PILOTS];
    sorted[..pilots].copy_from_slice(residual);
    sorted[..pilots].sort_by(f32::total_cmp);
    let typical = sorted[pilots / 2];
    for (ok, &r) in usable.iter_mut().zip(residual) {
        if r > limit * typical {
            *ok = false;
        }
    }
}

/// Mean of the squared smoothing weights, which scales the noise left in
/// a smoothed estimate.
pub(crate) fn smoothing_gain() -> f32 {
    let total: f32 = WEIGHTS.iter().sum();
    WEIGHTS.iter().map(|w| (w / total) * (w / total)).sum()
}

/// Interpolate pilot estimates `pilots`, on carriers `positions`, to all
/// carriers in `out`. Pilots whose `usable` entry is false, such as ones
/// under a strong interfering carrier, are skipped and bridged from
/// their neighbours.
pub(crate) fn interpolate(
    pilots: &[Complex32],
    positions: &[usize],
    usable: &[bool],
    out: &mut [Complex32],
) {
    let mut kept: [usize; MAX_PILOTS] = [0; MAX_PILOTS];
    let mut count = 0;
    for (q, &ok) in usable.iter().enumerate().take(pilots.len()) {
        if ok {
            kept[count] = q;
            count += 1;
        }
    }
    if count < 2 {
        count = pilots.len().min(MAX_PILOTS);
        for (q, k) in kept.iter_mut().enumerate().take(count) {
            *k = q;
        }
    }
    let kept = &kept[..count];
    // Common phase step per carrier, from neighbouring pilots at the
    // base spacing.
    let spacing = positions[1] - positions[0];
    let mut acc = Complex32::ZERO;
    for pair in kept.windows(2) {
        if positions[pair[1]] - positions[pair[0]] == spacing {
            acc += pilots[pair[1]] * pilots[pair[0]].conj();
        }
    }
    let slope = if acc.norm_sqr() > 0.0 {
        acc.arg() / spacing as f32
    } else {
        0.0
    };
    let flat = |q: usize| pilots[q] * Complex32::from_angle(-slope * positions[q] as f32);
    let turn = |i: usize| Complex32::from_angle(slope * i as f32);
    let (first, last) = (kept[0], kept[count - 1]);
    for (i, o) in out.iter_mut().enumerate().take(positions[first]) {
        *o = flat(first) * turn(i);
    }
    for pair in kept.windows(2) {
        let (a, b) = (flat(pair[0]), flat(pair[1]));
        let (p0, p1) = (positions[pair[0]], positions[pair[1]]);
        let span = (p1 - p0) as f32;
        for (i, o) in out.iter_mut().enumerate().take(p1 + 1).skip(p0) {
            let t = (i - p0) as f32 / span;
            *o = (a.scale(1.0 - t) + b.scale(t)) * turn(i);
        }
    }
    for (i, o) in out.iter_mut().enumerate().skip(positions[last] + 1) {
        *o = flat(last) * turn(i);
    }
}

/// Most pilots in one symbol of any profile.
pub(crate) const MAX_PILOTS: usize = 64;

#[cfg(test)]
mod tests {
    use super::{interpolate, smooth};
    use fathommodem_dsp::Complex32;

    #[test]
    fn interpolation_follows_a_delay() {
        let positions: Vec<usize> = (0..19).map(|q| q * 4).collect();
        // A channel with a pure delay: a phase slope of 0.3 rad per carrier.
        let h = |i: usize| Complex32::from_angle(0.3 * i as f32).scale(0.7);
        let pilots: Vec<Complex32> = positions.iter().map(|&i| h(i)).collect();
        let mut out = vec![Complex32::ZERO; 73];
        interpolate(&pilots, &positions, &[true; 19], &mut out);
        for (i, &o) in out.iter().enumerate() {
            assert!((o - h(i)).abs() < 1e-3, "{i}");
        }
        // A pilot spoiled by interference and marked unusable is bridged.
        let mut spoiled = pilots.clone();
        spoiled[9] = Complex32::new(25.0, -3.0);
        let mut usable = [true; 19];
        usable[9] = false;
        interpolate(&spoiled, &positions, &usable, &mut out);
        for (i, &o) in out.iter().enumerate() {
            assert!((o - h(i)).abs() < 0.05, "{i}");
        }
    }

    #[test]
    fn smoothing_measures_the_noise() {
        let mut state = 7u64;
        let mut gauss = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let u1 = ((state >> 11) as f64 + 1.0) / (1u64 << 53) as f64;
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let u2 = (state >> 11) as f64 / (1u64 << 53) as f64;
            let r = (-2.0 * u1.ln()).sqrt();
            let a = std::f64::consts::TAU * u2;
            Complex32::new((r * a.cos()) as f32, (r * a.sin()) as f32)
        };
        let pilots = 19;
        let ls: Vec<Complex32> = (0..40 * pilots)
            .map(|_| Complex32::ONE + gauss().scale(0.1))
            .collect();
        let mut out = Vec::new();
        let var = smooth(&ls, pilots, &[true; 19], &mut out);
        // Each complex sample has variance 2 * 0.01.
        assert!((var - 0.02).abs() < 0.003, "{var}");
        let err: f32 = out
            .iter()
            .map(|o| (*o - Complex32::ONE).norm_sqr())
            .sum::<f32>()
            / out.len() as f32;
        assert!(err < 0.02 * 0.3, "{err}");
    }
}
