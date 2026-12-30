// SPDX-License-Identifier: GPL-2.0-or-later

//! Receive front end: audio to complex baseband.
//!
//! The audio is multiplied by a carrier at the profile's centre
//! frequency, which moves the signal to 0 Hz, then lowpass filtered and
//! decimated. The filter passes the occupied band plus the largest
//! frequency offset the receiver acquires. It removes the image of the
//! signal at twice the centre frequency and whatever would alias into
//! the band after decimation, and, for narrow profiles, other signals
//! more than half the occupied bandwidth beyond the band edge.

use alloc::vec;
use alloc::vec::Vec;
use core::f64::consts::TAU;

use fathommodem_dsp::fir::lowpass;
use fathommodem_dsp::sample::dot;
use fathommodem_dsp::window::kaiser_beta;
use fathommodem_dsp::{Complex32, Window};

use crate::profile::{Profile, AUDIO_RATE};

/// Least number of taps of the decimating lowpass filter.
const MIN_TAPS: usize = 57;
/// Stopband attenuation of the filter, in dB.
const ATTENUATION_DB: f32 = 50.0;

/// Mixer, lowpass filter and decimator.
#[derive(Clone, Debug)]
pub(crate) struct Downconverter {
    mix: Vec<Complex32>,
    t: usize,
    taps: Vec<f32>,
    /// Mixed samples not yet consumed. The first `taps.len() - 1` are
    /// history.
    pending: Vec<Complex32>,
    /// Index in `pending` where the next output's window starts.
    next: usize,
    decimation: usize,
}

impl Downconverter {
    pub fn new(profile: &Profile) -> Self {
        let n = profile.audio_fft_len();
        let bin = profile.center_bin();
        let mix = (0..n)
            .map(|t| {
                let angle = -TAU * ((bin * t) % n) as f64 / n as f64;
                Complex32::new(libm::cos(angle) as f32, libm::sin(angle) as f32)
            })
            .collect();
        let half_band = profile.occupied_bandwidth_hz() / 2.0;
        let pass = half_band + profile.max_offset_hz();
        let image = 2.0 * profile.center_hz as f32 - pass;
        let alias = profile.baseband_rate() as f32 - pass;
        let stop = image.min(alias).min(pass + half_band);
        let cutoff = (pass + stop) / 2.0 / AUDIO_RATE as f32;
        let len = filter_len(stop - pass);
        let mut taps = vec![0.0; len];
        lowpass(
            cutoff,
            Window::Kaiser {
                beta: kaiser_beta(ATTENUATION_DB),
            },
            &mut taps,
        )
        .expect("filter design");
        Self {
            mix,
            t: 0,
            pending: vec![Complex32::ZERO; len - 1],
            taps,
            next: 0,
            decimation: profile.decimation,
        }
    }

    /// Delay of the filter, in audio samples.
    pub fn delay(&self) -> usize {
        (self.taps.len() - 1) / 2
    }

    /// Mix, filter and decimate `input`, appending baseband samples to
    /// `out`.
    pub fn push(&mut self, input: &[f32], out: &mut Vec<Complex32>) {
        let n = self.mix.len();
        self.pending.reserve(input.len());
        for &x in input {
            self.pending.push(self.mix[self.t].scale(x));
            self.t = (self.t + 1) % n;
        }
        let taps = self.taps.len();
        let mut j = self.next;
        while j + taps <= self.pending.len() {
            out.push(dot(&self.taps, &self.pending[j..j + taps]));
            j += self.decimation;
        }
        let consumed = j.min(self.pending.len());
        self.pending.drain(..consumed);
        self.next = j - consumed;
    }
}

/// Odd number of taps for a Kaiser-window lowpass filter with a
/// transition band of `transition_hz` and [`ATTENUATION_DB`] in the
/// stopband, and at least [`MIN_TAPS`].
fn filter_len(transition_hz: f32) -> usize {
    let width = core::f32::consts::TAU * transition_hz / AUDIO_RATE as f32;
    let order = libm::ceilf((ATTENUATION_DB - 7.95) / (2.285 * width)) as usize;
    (order + 1).max(MIN_TAPS) | 1
}

#[cfg(test)]
mod tests {
    use super::Downconverter;
    use crate::profile::{Profile, AUDIO_RATE};
    use fathommodem_dsp::Complex32;
    use std::f64::consts::TAU;

    fn tone(freq: f64, len: usize) -> Vec<f32> {
        (0..len)
            .map(|n| (TAU * freq * n as f64 / f64::from(AUDIO_RATE)).cos() as f32)
            .collect()
    }

    fn level(freq: f64) -> f32 {
        level_for(&Profile::WIDE_2300, freq)
    }

    fn level_for(profile: &Profile, freq: f64) -> f32 {
        let mut dc = Downconverter::new(profile);
        let mut out = Vec::new();
        dc.push(&tone(freq, 8000), &mut out);
        let tail = &out[200..];
        (tail.iter().map(|z| z.norm_sqr()).sum::<f32>() / tail.len() as f32).sqrt()
    }

    #[test]
    fn passes_the_band_and_removes_the_image() {
        // A cosine of amplitude 1 gives 0.5 at baseband.
        for f in [400.0, 1500.0, 2600.0] {
            assert!((level(f) - 0.5).abs() < 0.01, "{f} {}", level(f));
        }
        // The image of the band edge lands near -3000 Hz baseband, and
        // audio near 3500 Hz would alias into the band after decimation.
        for f in [3400.0, 3700.0] {
            assert!(level(f) < 0.5 * 0.004, "{f} {}", level(f));
        }
    }

    #[test]
    fn narrow_and_2800_filters_pass_their_bands() {
        let narrow = Profile::NARROW_500;
        for f in [1280.0, 1500.0, 1720.0] {
            assert!((level_for(&narrow, f) - 0.5).abs() < 0.01, "{f}");
        }
        // Neighbouring signals, and audio that would alias into the band
        // after decimation by 4.
        for f in [800.0, 2200.0, 3200.0, 3700.0] {
            assert!(level_for(&narrow, f) < 0.5 * 0.004, "{f}");
        }
        let wide = Profile::WIDE_2800;
        for f in [280.0, 1625.0, 2970.0] {
            assert!((level_for(&wide, f) - 0.5).abs() < 0.01, "{f}");
        }
        for f in [3450.0, 3700.0] {
            assert!(level_for(&wide, f) < 0.5 * 0.004, "{f}");
        }
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let audio = tone(1234.0, 3001);
        let mut whole = Vec::new();
        Downconverter::new(&Profile::WIDE_2300).push(&audio, &mut whole);
        let mut parts = Vec::new();
        let mut dc = Downconverter::new(&Profile::WIDE_2300);
        for chunk in audio.chunks(7) {
            dc.push(chunk, &mut parts);
        }
        assert_eq!(whole.len(), parts.len());
        assert!(whole.iter().zip(&parts).all(|(a, b)| a == b));
        let _ = Complex32::ZERO;
    }
}
