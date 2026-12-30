// SPDX-License-Identifier: GPL-2.0-or-later

//! Sample clock offset between the transmitting and the receiving
//! sound card.
//!
//! Two sound cards that both claim the same rate run a few to a few
//! hundred parts per million apart. [`SampleClock`] models the
//! receiving card's clock running `ppm` parts per million fast against
//! the transmitting card's: for every second of transmitted audio it
//! delivers `rate * (1 + ppm / 1e6)` samples. A tone moves up or down
//! by the same proportion, and frame timing stretches with it.
//!
//! The input is interpolated with a Kaiser-windowed sinc of
//! `2 * HALF` taps, read from a table of [`PHASES`] fractional delays
//! with linear interpolation between them. Up to 0.4 of the sample rate
//! the interpolation error is more than 90 dB below the signal, far
//! below anything a modem can see. Output is delayed by `HALF` input
//! samples.

use std::f64::consts::PI;

use crate::error::SimError;

/// Taps on each side of the interpolation point.
const HALF: usize = 32;
/// Fractional delays in the interpolation table.
const PHASES: usize = 1024;
/// Kaiser window shape parameter.
const BETA: f64 = 10.0;
/// Passband edge of the interpolation filter, as a fraction of the
/// sample rate.
const CUTOFF: f64 = 0.45;
/// Largest offset accepted, in parts per million.
pub const MAX_CLOCK_PPM: f64 = 2000.0;

/// Streaming sample clock offset for real samples.
#[derive(Clone, Debug)]
pub struct SampleClock {
    /// Input samples per output sample.
    step: f64,
    /// Filter taps for each of `PHASES + 1` fractional delays, in rows
    /// of `2 * HALF`.
    table: Vec<f64>,
    /// Input samples not yet passed, starting `HALF - 1` samples before
    /// the integer part of the next output time. It starts with
    /// `2 * HALF - 1` zeros, which delay the output by `HALF` samples.
    history: Vec<f64>,
    /// Fractional part of the next output time, in [0, 1).
    frac: f64,
}

impl SampleClock {
    /// A receiving clock `ppm` parts per million fast. The value must be
    /// finite and at most [`MAX_CLOCK_PPM`] in size.
    pub fn new(ppm: f64) -> Result<Self, SimError> {
        if !ppm.is_finite() || ppm.abs() > MAX_CLOCK_PPM {
            return Err(SimError::BadClock);
        }
        let taps = 2 * HALF;
        let mut table = vec![0.0; (PHASES + 1) * taps];
        let norm = bessel_i0(BETA);
        for phase in 0..=PHASES {
            let mu = phase as f64 / PHASES as f64;
            let row = &mut table[phase * taps..(phase + 1) * taps];
            for (k, tap) in row.iter_mut().enumerate() {
                // Distance from the interpolation point to input sample k
                // of the window, which runs from HALF - 1 before to HALF
                // after the point's integer part.
                let x = k as f64 - (HALF as f64 - 1.0) - mu;
                let r = x / HALF as f64;
                let window = if r.abs() < 1.0 {
                    bessel_i0(BETA * (1.0 - r * r).sqrt()) / norm
                } else {
                    0.0
                };
                *tap = 2.0 * CUTOFF * sinc(2.0 * CUTOFF * x) * window;
            }
            let gain: f64 = row.iter().sum();
            for tap in row.iter_mut() {
                *tap /= gain;
            }
        }
        Ok(Self {
            step: 1.0 / (1.0 + ppm * 1e-6),
            table,
            history: vec![0.0; 2 * HALF - 1],
            frac: 0.0,
        })
    }

    /// Delay from input to output, in input samples.
    #[must_use]
    pub fn latency(&self) -> usize {
        HALF
    }

    /// Push a block of input and append every output sample it
    /// completes to `output`. The number of output samples differs from
    /// the number of input samples by the clock offset.
    pub fn process(&mut self, input: &[f64], output: &mut Vec<f64>) {
        self.history.extend_from_slice(input);
        let taps = 2 * HALF;
        let mut start = 0usize;
        while start + taps <= self.history.len() {
            let pos = self.frac * PHASES as f64;
            let phase = (pos as usize).min(PHASES - 1);
            let blend = pos - phase as f64;
            let a = &self.table[phase * taps..(phase + 1) * taps];
            let b = &self.table[(phase + 1) * taps..(phase + 2) * taps];
            let window = &self.history[start..start + taps];
            let mut lo = 0.0;
            let mut hi = 0.0;
            for ((x, ta), tb) in window.iter().zip(a).zip(b) {
                lo += x * ta;
                hi += x * tb;
            }
            output.push(lo + blend * (hi - lo));
            self.frac += self.step;
            let whole = self.frac.floor();
            self.frac -= whole;
            start += whole as usize;
        }
        self.history.drain(..start.min(self.history.len()));
    }
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else {
        (PI * x).sin() / (PI * x)
    }
}

/// Modified Bessel function of the first kind, order zero.
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let half = x / 2.0;
    for k in 1..64 {
        term *= half / k as f64;
        let add = term * term;
        sum += add;
        if add < sum * 1e-17 {
            break;
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::{SampleClock, HALF};
    use crate::error::SimError;
    use std::f64::consts::TAU;

    fn tone(freq: f64, fs: f64, n: usize) -> Vec<f64> {
        (0..n).map(|i| (TAU * freq * i as f64 / fs).sin()).collect()
    }

    #[test]
    fn zero_offset_delays_by_the_latency() {
        let input = tone(1234.0, 8000.0, 4000);
        let mut clock = SampleClock::new(0.0).unwrap();
        let mut out = Vec::new();
        clock.process(&input, &mut out);
        assert_eq!(out.len(), input.len());
        for (n, y) in out.iter().enumerate().skip(3 * HALF) {
            assert!((y - input[n - HALF]).abs() < 1e-5, "sample {n}");
        }
    }

    #[test]
    fn a_fast_clock_stretches_a_tone() {
        let ppm = 300.0;
        let fs = 8000.0;
        let n = 80_000;
        let input = tone(2000.0, fs, n);
        let mut clock = SampleClock::new(ppm).unwrap();
        let mut out = Vec::new();
        for chunk in input.chunks(317) {
            clock.process(chunk, &mut out);
        }
        let expected = n as f64 * (1.0 + ppm * 1e-6);
        assert!((out.len() as f64 - expected).abs() < 2.0, "{}", out.len());
        // Output sample m is the input at time m / (1 + ppm), delayed.
        let mut worst = 0.0f64;
        for (m, y) in out.iter().enumerate().skip(2 * HALF).take(70_000) {
            let t = m as f64 / (1.0 + ppm * 1e-6) - HALF as f64;
            let want = (TAU * 2000.0 * t / fs).sin();
            worst = worst.max((y - want).abs());
        }
        // Better than 90 dB below the tone.
        assert!(worst < 3e-5, "{worst}");
    }

    #[test]
    fn rejects_bad_offsets() {
        assert_eq!(SampleClock::new(f64::NAN).err(), Some(SimError::BadClock));
        assert_eq!(SampleClock::new(5000.0).err(), Some(SimError::BadClock));
    }
}
