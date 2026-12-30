// SPDX-License-Identifier: GPL-2.0-or-later

//! Rational polyphase resampler for converting between audio rates.
//!
//! The resampler raises the rate by `up`, lowpass filters, and lowers it
//! by `down`, where `up / down` is the reduced ratio of the output and
//! input rates. The zero-stuffed and discarded samples are never
//! computed: each output is one dot product over the input history with
//! one phase of the filter.

use alloc::vec;
use alloc::vec::Vec;

use crate::error::DspError;
use crate::fir::lowpass;
use crate::sample::{dot, Sample};
use crate::window::{kaiser_beta, kaiser_len, Window};

/// Filter quality for [`Resampler`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quality {
    /// Passband edge as a fraction of the lower Nyquist frequency. Gain is
    /// flat to this point.
    pub passband: f32,
    /// Stopband attenuation in dB. Images and aliases are at least this
    /// far down.
    pub atten_db: f32,
}

impl Default for Quality {
    /// Flat to 80 % of the lower Nyquist frequency with 80 dB of alias
    /// rejection: flat to 4.8 kHz when converting to or from 12 kHz.
    fn default() -> Self {
        Self {
            passband: 0.8,
            atten_db: 80.0,
        }
    }
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// Streaming rational resampler for real or complex samples.
#[derive(Clone, Debug)]
pub struct Resampler<T: Sample> {
    up: usize,
    down: usize,
    /// Taps per phase.
    width: usize,
    /// Phase `p` occupies `bank[p * width..(p + 1) * width]`, reversed so
    /// it lines up with the history slice oldest first.
    bank: Vec<f32>,
    /// Two copies of the last `width` inputs.
    history: Vec<T>,
    pos: usize,
    /// Position of the next output within the current input, in units of
    /// `1 / up` input samples.
    phase: usize,
    delay: f64,
}

impl<T: Sample> Resampler<T> {
    /// Build a resampler from `input_rate` to `output_rate` with the
    /// default [`Quality`].
    ///
    /// # Errors
    ///
    /// See [`Resampler::with_quality`].
    pub fn new(input_rate: u32, output_rate: u32) -> Result<Self, DspError> {
        Self::with_quality(input_rate, output_rate, Quality::default())
    }

    /// Build a resampler from `input_rate` to `output_rate`.
    ///
    /// # Errors
    ///
    /// Returns [`DspError::InvalidRate`] if either rate is zero or the
    /// reduced ratio needs more than 1024 filter phases, and
    /// [`DspError::InvalidFrequency`] if `quality.passband` is not
    /// between 0 and 1.
    pub fn with_quality(
        input_rate: u32,
        output_rate: u32,
        quality: Quality,
    ) -> Result<Self, DspError> {
        if input_rate == 0 || output_rate == 0 {
            return Err(DspError::InvalidRate);
        }
        if !(quality.passband > 0.0 && quality.passband < 1.0) {
            return Err(DspError::InvalidFrequency);
        }
        let g = gcd(input_rate, output_rate);
        let up = (output_rate / g) as usize;
        let down = (input_rate / g) as usize;
        if up > 1024 {
            return Err(DspError::InvalidRate);
        }

        // Design at the upsampled rate. The lower Nyquist frequency there
        // is 0.5 / max(up, down) cycles per sample.
        let nyquist = 0.5 / up.max(down) as f32;
        let pass = quality.passband * nyquist;
        let transition = nyquist - pass;
        let cutoff = pass + transition / 2.0;
        let mut width = kaiser_len(quality.atten_db, transition).div_ceil(up);
        width = width.max(2);
        let mut proto = vec![0.0f32; width * up];
        // An odd-length prototype keeps the design linear-phase; the last
        // slot of the bank stays zero.
        let used = proto.len() - 1 + (proto.len() % 2);
        let window = Window::Kaiser {
            beta: kaiser_beta(quality.atten_db),
        };
        lowpass(cutoff, window, &mut proto[..used])?;

        let mut bank = vec![0.0f32; width * up];
        for p in 0..up {
            for j in 0..width {
                // Tap j of phase p multiplies the input j samples back.
                bank[p * width + (width - 1 - j)] = proto[p + j * up] * up as f32;
            }
        }
        let delay = (used - 1) as f64 / 2.0 / down as f64;
        Ok(Self {
            up,
            down,
            width,
            bank,
            history: vec![T::default(); 2 * width],
            pos: 0,
            phase: 0,
            delay,
        })
    }

    /// Interpolation and decimation factors of the reduced ratio.
    #[must_use]
    pub fn ratio(&self) -> (usize, usize) {
        (self.up, self.down)
    }

    /// Filter delay in output samples.
    #[must_use]
    pub fn delay(&self) -> f64 {
        self.delay
    }

    /// Largest number of outputs that `input_len` inputs can produce.
    #[must_use]
    pub fn max_output_len(&self, input_len: usize) -> usize {
        (input_len * self.up).div_ceil(self.down) + 1
    }

    /// Clear the history and phase.
    pub fn reset(&mut self) {
        self.history.fill(T::default());
        self.pos = 0;
        self.phase = 0;
    }

    /// Resample as much of `input` as fits in `output`.
    ///
    /// Returns `(consumed, produced)`. Every input is consumed when
    /// `output` holds at least [`Resampler::max_output_len`] samples.
    pub fn process(&mut self, input: &[T], output: &mut [T]) -> (usize, usize) {
        let mut produced = 0;
        let mut consumed = 0;
        for &x in input {
            let pending = (self.up.saturating_sub(self.phase)).div_ceil(self.down);
            if produced + pending > output.len() {
                break;
            }
            self.push(x);
            consumed += 1;
            while self.phase < self.up {
                let taps = &self.bank[self.phase * self.width..(self.phase + 1) * self.width];
                output[produced] = dot(taps, &self.history[self.pos..self.pos + self.width]);
                produced += 1;
                self.phase += self.down;
            }
            self.phase -= self.up;
        }
        (consumed, produced)
    }

    fn push(&mut self, x: T) {
        self.history[self.pos] = x;
        self.history[self.pos + self.width] = x;
        self.pos += 1;
        if self.pos == self.width {
            self.pos = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::complex::Complex32;
    use core::f64::consts::TAU;

    fn tone(freq: f64, rate: u32, len: usize) -> Vec<f32> {
        (0..len)
            .map(|n| (TAU * freq * n as f64 / f64::from(rate)).sin() as f32)
            .collect()
    }

    fn run(r: &mut Resampler<f32>, input: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0; r.max_output_len(input.len())];
        let (consumed, produced) = r.process(input, &mut out);
        assert_eq!(consumed, input.len());
        out.truncate(produced);
        out
    }

    /// Amplitude of `freq` in `x`, by correlation.
    fn amplitude(x: &[f32], freq: f64, rate: u32) -> f64 {
        let (mut s, mut c) = (0.0, 0.0);
        for (n, &v) in x.iter().enumerate() {
            let w = TAU * freq * n as f64 / f64::from(rate);
            s += f64::from(v) * w.sin();
            c += f64::from(v) * w.cos();
        }
        2.0 * (s * s + c * c).sqrt() / x.len() as f64
    }

    #[test]
    fn reduces_ratio() {
        let r = Resampler::<f32>::new(48000, 12000).unwrap();
        assert_eq!(r.ratio(), (1, 4));
        let r = Resampler::<f32>::new(44100, 12000).unwrap();
        assert_eq!(r.ratio(), (40, 147));
        assert!(Resampler::<f32>::new(0, 8000).is_err());
        assert!(Resampler::<f32>::new(44101, 48000).is_err());
        let bad = Quality {
            passband: 1.0,
            ..Quality::default()
        };
        assert!(Resampler::<f32>::with_quality(48000, 8000, bad).is_err());
    }

    #[test]
    fn output_count_follows_ratio() {
        for (fin, fout) in [
            (48000, 12000),
            (12000, 48000),
            (44100, 12000),
            (8000, 48000),
        ] {
            let mut r = Resampler::<f32>::new(fin, fout).unwrap();
            let mut total = 0;
            // Feed one second in uneven blocks.
            let input = vec![0.0f32; fin as usize];
            for block in input.chunks(997) {
                total += run(&mut r, block).len();
            }
            assert_eq!(total, fout as usize, "{fin} -> {fout}");
        }
    }

    #[test]
    fn passband_tones_keep_frequency_and_level() {
        for (fin, fout) in [
            (48000, 12000),
            (12000, 48000),
            (44100, 12000),
            (12000, 44100),
        ] {
            let mut r = Resampler::<f32>::new(fin, fout).unwrap();
            for freq in [300.0, 1500.0, 2800.0, 4500.0] {
                r.reset();
                let out = run(&mut r, &tone(freq, fin, fin as usize));
                let settle = r.delay() as usize + 10;
                let a = amplitude(&out[settle..], freq, fout);
                assert!((a - 1.0).abs() < 1e-3, "{fin} -> {fout} at {freq} Hz: {a}");
            }
        }
    }

    #[test]
    fn rejects_aliases() {
        // 7 kHz at 48 kHz would alias to 5 kHz at 12 kHz.
        let mut r = Resampler::<f32>::new(48000, 12000).unwrap();
        let out = run(&mut r, &tone(7000.0, 48000, 48000));
        let settle = r.delay() as usize + 10;
        let a = amplitude(&out[settle..], 5000.0, 12000);
        assert!(20.0 * a.log10() < -75.0, "alias at {} dB", 20.0 * a.log10());
        // Upsampling images of 2 kHz sit at 10 and 14 kHz.
        let mut r = Resampler::<f32>::new(12000, 48000).unwrap();
        let out = run(&mut r, &tone(2000.0, 12000, 12000));
        let settle = r.delay() as usize + 10;
        for image in [10000.0, 14000.0] {
            let a = amplitude(&out[settle..], image, 48000);
            assert!(20.0 * a.log10() < -75.0, "image at {image} Hz");
        }
    }

    #[test]
    fn stops_when_output_is_full() {
        let mut r = Resampler::<f32>::new(12000, 48000).unwrap();
        let input = tone(1000.0, 12000, 100);
        let mut out = [0.0f32; 10];
        let (consumed, produced) = r.process(&input, &mut out);
        assert_eq!((consumed, produced), (2, 8));
        // Continuing gives the same result as one call.
        let mut rest = vec![0.0; r.max_output_len(input.len())];
        let (c2, p2) = r.process(&input[consumed..], &mut rest);
        let mut joined = out[..produced].to_vec();
        joined.extend_from_slice(&rest[..p2]);
        assert_eq!(c2 + consumed, input.len());
        let mut fresh = Resampler::<f32>::new(12000, 48000).unwrap();
        assert_eq!(run(&mut fresh, &input), joined);
    }

    #[test]
    fn complex_samples_resample() {
        let mut r = Resampler::<Complex32>::new(48000, 12000).unwrap();
        let input: Vec<Complex32> = (0..4800)
            .map(|n| Complex32::from_angle((TAU * -1000.0 * n as f64 / 48000.0) as f32))
            .collect();
        let mut out = vec![Complex32::ZERO; r.max_output_len(input.len())];
        let (_, produced) = r.process(&input, &mut out);
        assert_eq!(produced, 1200);
        // The filter spans twice its delay; skip that start-up transient.
        let settle = 2 * r.delay() as usize + 2;
        for (n, y) in out[settle..produced].iter().enumerate() {
            assert!((y.abs() - 1.0).abs() < 1e-3, "sample {n}");
        }
    }
}
