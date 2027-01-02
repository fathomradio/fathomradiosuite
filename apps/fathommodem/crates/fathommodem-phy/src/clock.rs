// SPDX-License-Identifier: GPL-2.0-or-later

//! Following the sample clock offset between two sound cards.
//!
//! Sound cards that claim the same rate run tens, sometimes hundreds,
//! of parts per million apart. Against the receiver's clock the symbols
//! of a frame then come a little early or late, by the same amount
//! every symbol: at 100 ppm a 13 s frame ends 1.3 ms, five baseband
//! samples, away from where its start puts it, which is outside the
//! cyclic prefix.
//!
//! The receiver measures the delay of every symbol from its pilots and
//! fits a straight line through the delays, symbol by symbol, with
//! [`DriftFit`]. Its slope is the drift per symbol; the receiver moves
//! each symbol's FFT window by the whole samples of the predicted drift
//! and turns each carrier back by the fraction left, which resamples
//! the frame to the sender's clock. The slope learned from each frame
//! starts the fit of the next.
//!
//! The delay of one symbol comes from the phase step between
//! neighbouring pilots. A delay of `d` samples turns carrier `k` by
//! `-2 pi k d / N`, so the products of neighbouring pilots, one
//! conjugated, add up to a phase of `-2 pi spacing d / N`, where `d` is
//! the power-weighted mean delay of the paths. On a fading channel the
//! mean delay wanders as the paths fade in turn; the fit averages that
//! out, and weights each symbol by the strength of its pilots.

use core::f64::consts::TAU;

use fathommodem_dsp::Complex32;

/// Weight of the slope carried over from earlier frames, in symbols'
/// worth of measurements.
const PRIOR_SYMBOLS: f64 = 48.0;
/// Weight keeping the slope near zero before any frame has been
/// measured, in symbols' worth of measurements.
const START_SYMBOLS: f64 = 12.0;
/// Share of each frame's measured offset taken into the estimate
/// carried to the next frame.
const LEARN: f64 = 0.5;

/// Weighted straight-line fit of symbol delay against symbol index,
/// with a prior on the slope.
#[derive(Clone, Debug)]
pub(crate) struct DriftFit {
    prior_slope: f64,
    prior_weight: f64,
    sw: f64,
    ss: f64,
    sss: f64,
    sm: f64,
    ssm: f64,
}

impl DriftFit {
    /// A fit whose slope, in samples per symbol, starts at `prior` with
    /// the weight of `symbols` evenly weighted measurements.
    pub(crate) fn new(prior: f64, symbols: f64) -> Self {
        Self {
            prior_slope: prior,
            // The slope's information from `n` unit-weight points spaced
            // one apart is n^3 / 12.
            prior_weight: symbols * symbols * symbols / 12.0,
            sw: 0.0,
            ss: 0.0,
            sss: 0.0,
            sm: 0.0,
            ssm: 0.0,
        }
    }

    /// Add the delay `delay` of symbol `s` with weight `weight`.
    pub(crate) fn add(&mut self, s: f64, delay: f64, weight: f64) {
        self.sw += weight;
        self.ss += weight * s;
        self.sss += weight * s * s;
        self.sm += weight * delay;
        self.ssm += weight * s * delay;
    }

    /// The delay the fit gives symbol `s`, or `None` before any
    /// measurement.
    pub(crate) fn predict(&self, s: f64) -> Option<f64> {
        if self.sw <= 0.0 {
            return None;
        }
        let slope = self.slope();
        Some((self.sm - slope * self.ss) / self.sw + slope * s)
    }

    /// The slope, in samples per symbol.
    pub(crate) fn slope(&self) -> f64 {
        if self.sw <= 0.0 {
            return self.prior_slope;
        }
        let sxx = self.sss - self.ss * self.ss / self.sw;
        let sxy = self.ssm - self.ss * self.sm / self.sw;
        (sxy + self.prior_weight * self.prior_slope) / (sxx + self.prior_weight)
    }
}

/// The clock offset a receiver carries from frame to frame.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ClockEstimate {
    ppm: Option<f64>,
}

impl ClockEstimate {
    /// The offset learned so far, in parts per million.
    pub(crate) fn ppm(self) -> Option<f64> {
        self.ppm
    }

    /// A fit for a frame with symbols `symbol_len` samples long.
    pub(crate) fn fit(self, symbol_len: usize) -> DriftFit {
        match self.ppm {
            Some(ppm) => DriftFit::new(ppm * 1e-6 * symbol_len as f64, PRIOR_SYMBOLS),
            None => DriftFit::new(0.0, START_SYMBOLS),
        }
    }

    /// Take in the offset measured on one frame.
    pub(crate) fn learn(&mut self, ppm: f64) {
        self.ppm = Some(match self.ppm {
            Some(old) => old + LEARN * (ppm - old),
            None => ppm,
        });
    }
}

/// Power-weighted mean delay of the paths, in samples, from the
/// least-squares channel `ls` at pilots on carriers `positions` of an
/// `n`-point transform, and its weight: how well the pilot products
/// agree. Pilots not marked `usable` are left out. The phase only gives
/// the delay modulo `n / spacing` samples; the value returned is the one
/// nearest `expected`. Returns `None` when no neighbouring pair of
/// pilots is usable.
pub(crate) fn mean_delay(
    ls: &[Complex32],
    positions: &[usize],
    usable: &[bool],
    spacing: usize,
    n: usize,
    expected: f64,
) -> Option<(f64, f64)> {
    let mut acc = Complex32::ZERO;
    let mut power = 0.0f32;
    for q in 1..ls.len() {
        if usable[q] && usable[q - 1] && positions[q] - positions[q - 1] == spacing {
            acc += ls[q] * ls[q - 1].conj();
            power += libm::sqrtf(ls[q].norm_sqr() * ls[q - 1].norm_sqr());
        }
    }
    if power <= 0.0 || acc.norm_sqr() == 0.0 {
        return None;
    }
    let span = n as f64 / spacing as f64;
    let delay = -f64::from(acc.arg()) * span / TAU;
    let delay = delay + span * libm::round((expected - delay) / span);
    Some((delay, f64::from(libm::sqrtf(acc.norm_sqr()) / power)))
}

#[cfg(test)]
mod tests {
    use super::{mean_delay, ClockEstimate, DriftFit};
    use alloc::vec;
    use alloc::vec::Vec;
    use core::f64::consts::TAU;
    use fathommodem_dsp::Complex32;

    #[test]
    fn fit_finds_the_slope_of_a_line() {
        let mut fit = DriftFit::new(0.0, 0.0);
        assert_eq!(fit.predict(3.0), None);
        for s in 0..50 {
            fit.add(f64::from(s), 3.0 + 0.04 * f64::from(s), 1.0);
        }
        assert!((fit.slope() - 0.04).abs() < 1e-12);
        assert!((fit.predict(100.0).unwrap() - 7.0).abs() < 1e-9);
    }

    #[test]
    fn prior_holds_the_slope_until_measurements_outweigh_it() {
        let mut fit = DriftFit::new(0.1, 10.0);
        assert_eq!(fit.slope(), 0.1);
        fit.add(0.0, 0.0, 1.0);
        fit.add(1.0, 0.0, 1.0);
        assert!(fit.slope() > 0.09);
        for s in 2..400 {
            fit.add(f64::from(s), 0.0, 1.0);
        }
        assert!(fit.slope().abs() < 1e-4);
        assert!(fit.predict(1000.0).unwrap().abs() < 0.1);
    }

    #[test]
    fn estimate_moves_halfway_to_each_frame() {
        let mut clock = ClockEstimate::default();
        assert_eq!(clock.ppm(), None);
        clock.learn(100.0);
        assert_eq!(clock.ppm(), Some(100.0));
        clock.learn(0.0);
        assert_eq!(clock.ppm(), Some(50.0));
    }

    #[test]
    fn mean_delay_reads_a_phase_slope() {
        let n = 128;
        let positions: Vec<usize> = (0..19).map(|q| 4 * q).collect();
        let usable = vec![true; positions.len()];
        for d in [-6.0, 0.0, 2.5, 11.0] {
            let ls: Vec<Complex32> = positions
                .iter()
                .map(|&k| {
                    let turn = -TAU * (k as f64 - 36.0) * d / n as f64;
                    Complex32::new(turn.cos() as f32, turn.sin() as f32)
                })
                .collect();
            let (delay, weight) = mean_delay(&ls, &positions, &usable, 4, n, 0.0).unwrap();
            assert!((delay - d).abs() < 1e-4, "{delay} {d}");
            assert!((weight - 1.0).abs() < 1e-5);
            // The same phase slope, 32 samples on.
            let (later, _) = mean_delay(&ls, &positions, &usable, 4, n, d + 30.0).unwrap();
            assert!((later - d - 32.0).abs() < 1e-4, "{later} {d}");
        }
        let zero = [Complex32::ZERO; 3];
        assert!(mean_delay(&zero, &[0, 4, 8], &[true; 3], 4, n, 0.0).is_none());
    }
}
