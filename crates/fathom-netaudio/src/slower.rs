// SPDX-License-Identifier: GPL-2.0-or-later

//! A stream at a lower rate, for G.711, which has 8000 samples a second.
//!
//! What the lower rate cannot hold is filtered out first. Samples keep their
//! numbers: number `m` of the result is at the time `m / to`, so a gap in the
//! stream is a gap of the same length in the result.

use std::f64::consts::PI;

/// Zeros of the filter on each side.
const LOBES: u64 = 32;
/// The edge of the filter, as a part of half the lower rate.
const EDGE: f64 = 0.9;

pub(crate) struct Slower {
    /// `from / to` in lowest terms.
    over: u64,
    under: u64,
    /// The filter for each place between two samples.
    filters: Vec<Vec<f32>>,
    /// Samples on each side of the place.
    half: usize,
    held: Vec<f32>,
    /// The number of the sample after the last held, with its epoch.
    end: Option<(u64, u64)>,
    next: u64,
}

impl Slower {
    pub(crate) fn new(from: u32, to: u32) -> Self {
        let (mut a, mut b) = (u64::from(from), u64::from(to));
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let (over, under) = (u64::from(from) / a, u64::from(to) / a);
        let half = (LOBES * over).div_ceil(under) as usize;
        let edge = EDGE * under as f64 / over as f64;
        let filters = (0..under)
            .map(|part| {
                let mut taps: Vec<f64> = (0..2 * half)
                    .map(|i| {
                        let x = i as f64 + 1.0 - half as f64 - part as f64 / under as f64;
                        let turn = PI * x / half as f64;
                        // A Blackman window.
                        let window = 0.42 + 0.5 * turn.cos() + 0.08 * (2.0 * turn).cos();
                        let wave = PI * edge * x;
                        window * if wave == 0.0 { 1.0 } else { wave.sin() / wave }
                    })
                    .collect();
                let sum: f64 = taps.iter().sum();
                taps.iter_mut().for_each(|tap| *tap /= sum);
                taps.into_iter().map(|tap| tap as f32).collect()
            })
            .collect();
        Self {
            over,
            under,
            filters,
            half,
            held: Vec::new(),
            end: None,
            next: 0,
        }
    }

    /// The number of the first result and the results that `values` complete.
    pub(crate) fn take(&mut self, epoch: u64, start: u64, values: &[f32]) -> (u64, Vec<f32>) {
        if self.end != Some((epoch, start)) {
            self.held.clear();
            self.held.resize(self.half, 0.0);
            self.next = (start * self.under).div_ceil(self.over);
        }
        self.held.extend(values);
        let end = start + values.len() as u64;
        self.end = Some((epoch, end));
        let first = self.next;
        let mut out = Vec::new();
        loop {
            let place = self.next * self.over;
            // Samples from the one before the place to the end of what is held.
            let left = end as i64 - (place / self.under) as i64;
            if left <= self.half as i64 {
                let spare = self.held.len() as i64 - left - self.half as i64;
                self.held.drain(..spare.max(0) as usize);
                return (first, out);
            }
            let at = self.held.len() - left as usize + 1 - self.half;
            let filter = &self.filters[(place % self.under) as usize];
            out.push(
                filter
                    .iter()
                    .zip(&self.held[at..])
                    .map(|(tap, value)| tap * value)
                    .sum(),
            );
            self.next += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f64, rate: u32, at: u64) -> f32 {
        (2.0 * PI * hz * at as f64 / f64::from(rate)).sin() as f32
    }

    #[test]
    fn low_tones_keep_their_time_and_high_ones_are_gone() {
        for rate in [8_001, 12_000, 44_100, 48_000, 192_000] {
            for (hz, stays) in [(300.0, true), (3_000.0, true), (4_100.0, false)] {
                if hz * 2.0 > f64::from(rate) {
                    continue;
                }
                let input: Vec<f32> = (0..u64::from(rate) / 4)
                    .map(|i| tone(hz, rate, 5_000 + i))
                    .collect();
                let mut slower = Slower::new(rate, 8_000);
                let mut start = 5_000;
                let mut next = None;
                let mut worst = 0.0_f32;
                for part in input.chunks(777) {
                    let (first, out) = slower.take(1, start, part);
                    start += part.len() as u64;
                    assert!(next.is_none_or(|next| next == first));
                    next = Some(first + out.len() as u64);
                    for (m, value) in (first..).zip(out) {
                        // The filter fills up first.
                        if m > 5_000 * 8_000 / u64::from(rate) + 80 {
                            let wanted = if stays { tone(hz, 8_000, m) } else { 0.0 };
                            worst = worst.max((value - wanted).abs());
                        }
                    }
                }
                assert!(next.unwrap() > 1_500);
                assert!(worst < 0.01, "{hz} Hz of {rate}: {worst}");
            }
        }
    }

    #[test]
    fn a_gap_keeps_its_length() {
        let mut slower = Slower::new(48_000, 8_000);
        let (first, out) = slower.take(1, 0, &[0.5; 4_800]);
        assert_eq!(first, 0);
        assert!((out[400] - 0.5).abs() < 1e-4);
        assert!(out.len() <= 800);
        assert_eq!(slower.take(1, 9_600, &[0.5; 4_800]).0, 1_600);
        assert_eq!(slower.take(2, 14_401, &[0.5; 4_800]).0, 2_401);
    }
}
