// SPDX-License-Identifier: GPL-2.0-or-later

//! Notices that somebody else is on the frequency.
//!
//! The receivers only notice this modem's own frames. [`Activity`] looks
//! at the spectrum of the audio instead: Morse, voice, a carrier and the
//! tones of other modes stand out of what is beside them, and band noise
//! does not. A signal as wide and even as this modem's own looks like
//! noise here and is missed.

use fathommodem_dsp::{Complex32, Fft, Window};
use fathommodem_phy::AUDIO_RATE;

/// Samples per spectrum: 15.6 Hz per bin.
const LEN: usize = 512;
/// Samples from one spectrum to the next.
const HOP: usize = LEN / 2;
/// Spectra averaged for one look, half a second's worth.
const SPECTRA: u32 = 16;
/// Edges of the part looked at, in hertz. A radio's filter falls off
/// outside it.
const BAND_HZ: [usize; 2] = [300, 2_700];
/// Bins on each side that a bin is compared with, 500 Hz.
const BESIDE: usize = 32;
/// Power over the median beside it that is a signal: 8 dB. Steady noise
/// reaches 3.5 dB, and noise on recorded shortwave bands 7 dB.
const STANDS_OUT: f32 = 6.3;
/// Looks with a signal before it counts, so that one crash of static
/// does not, even across two looks.
const LOOKS: u32 = 3;
/// Looks without a signal until the frequency is free again, over the
/// pauses of Morse and voice.
const PAUSE: u32 = 5;

/// Watches received audio for signals of any kind.
#[derive(Clone, Debug)]
pub struct Activity {
    fft: Fft,
    window: Vec<f32>,
    /// The last samples, at most [`LEN`].
    held: Vec<f32>,
    buf: Vec<Complex32>,
    /// Sum of the power spectra of this look, over the band.
    power: Vec<f32>,
    spectra: u32,
    beside: Vec<f32>,
    /// Looks in a row with a signal, and without one.
    with: u32,
    without: u32,
    active: bool,
}

impl Default for Activity {
    fn default() -> Self {
        Self::new()
    }
}

impl Activity {
    /// A watch on audio at [`AUDIO_RATE`].
    ///
    /// # Panics
    ///
    /// Never: the length of the transform is a power of two.
    #[must_use]
    pub fn new() -> Self {
        let mut window = vec![0.0; LEN];
        Window::Hann.periodic(&mut window);
        let [low, high] = Self::bins();
        Self {
            fft: Fft::new(LEN).expect("power of two"),
            window,
            held: Vec::with_capacity(LEN),
            buf: vec![Complex32::ZERO; LEN],
            power: vec![0.0; high - low],
            spectra: 0,
            beside: Vec::with_capacity(2 * BESIDE + 1),
            with: 0,
            without: 0,
            active: false,
        }
    }

    fn bins() -> [usize; 2] {
        BAND_HZ.map(|hz| hz * LEN / AUDIO_RATE as usize)
    }

    /// Whether somebody is on the frequency.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Follow the received audio. Silence, as while this station sends,
    /// is passed over and changes nothing.
    pub fn push(&mut self, audio: &[f32]) {
        for &x in audio {
            self.held.push(x);
            if self.held.len() == LEN {
                self.spectrum();
                self.held.drain(..HOP);
            }
        }
    }

    fn spectrum(&mut self) {
        if self.held.iter().filter(|x| **x == 0.0).count() > LEN / 4 {
            return;
        }
        for ((b, x), w) in self.buf.iter_mut().zip(&self.held).zip(&self.window) {
            *b = Complex32::new(x * w, 0.0);
        }
        self.fft.forward(&mut self.buf);
        let low = Self::bins()[0];
        for (sum, b) in self.power.iter_mut().zip(&self.buf[low..]) {
            *sum += b.norm_sqr();
        }
        self.spectra += 1;
        if self.spectra == SPECTRA {
            self.look();
            self.power.fill(0.0);
            self.spectra = 0;
        }
    }

    fn look(&mut self) {
        let mut signal = false;
        for (k, &here) in self.power.iter().enumerate() {
            let from = k.saturating_sub(BESIDE);
            let to = (k + BESIDE + 1).min(self.power.len());
            self.beside.clear();
            self.beside.extend_from_slice(&self.power[from..to]);
            let middle = self.beside.len() / 2;
            let (_, median, _) = self.beside.select_nth_unstable_by(middle, f32::total_cmp);
            if here > STANDS_OUT * *median {
                signal = true;
                break;
            }
        }
        if signal {
            self.with += 1;
            self.without = 0;
            self.active |= self.with >= LOOKS;
        } else {
            self.without += 1;
            // One look between two elements of slow Morse ends nothing.
            if self.without >= 2 {
                self.with = 0;
            }
            self.active &= self.without < PAUSE;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: usize = AUDIO_RATE as usize;

    /// Noise of standard deviation 0.1, through a 2400 Hz filter's worth
    /// of slope: the upper end is weaker.
    fn noise(seconds: usize, seed: u64) -> Vec<f32> {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        // Twelve even draws add up to very nearly normal ones.
        let mut draw = move || {
            (0..12).fold(-6.0, |sum, _| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                sum + (state >> 40) as f32 / (1u64 << 24) as f32
            })
        };
        let mut last = 0.0;
        (0..seconds * RATE)
            .map(|_| {
                let x = 0.1 * draw();
                last = 0.6 * x + 0.4 * last;
                last
            })
            .collect()
    }

    /// Adds dits of 60 ms at `hz`, or a whole carrier, from `from` to `to` s.
    fn add(audio: &mut [f32], hz: f32, height: f32, keyed: bool, from: usize, to: usize) {
        for (n, x) in audio[from * RATE..to * RATE].iter_mut().enumerate() {
            if !keyed || (n / (RATE * 6 / 100)).is_multiple_of(2) {
                let turns = (hz * n as f32 / RATE as f32).fract();
                *x += height * (core::f32::consts::TAU * turns).sin();
            }
        }
    }

    /// Whether it was active at the end of each second.
    fn seconds(audio: &[f32]) -> Vec<bool> {
        let mut activity = Activity::new();
        let mut out = Vec::new();
        for second in audio.chunks(RATE) {
            for block in second.chunks(160) {
                activity.push(block);
            }
            out.push(activity.is_active());
        }
        out
    }

    #[test]
    fn noise_and_silence_are_a_free_frequency() {
        for seed in 1..=10 {
            assert!(!seconds(&noise(60, seed)).contains(&true), "seed {seed}");
        }
        assert!(!seconds(&vec![0.0; 10 * RATE]).contains(&true));
    }

    #[test]
    fn morse_and_a_carrier_are_noticed_and_end() {
        for (hz, keyed) in [(600.0, true), (1_500.0, false), (2_400.0, true)] {
            let mut audio = noise(20, 3);
            // About 0 dB in 2500 Hz while the key is down.
            add(&mut audio, hz, 0.1, keyed, 5, 12);
            let heard = seconds(&audio);
            assert!(!heard[..5].contains(&true), "{hz}: {heard:?}");
            assert!(heard[6..12].iter().all(|h| *h), "{hz}: {heard:?}");
            assert!(!heard[15..].contains(&true), "{hz}: {heard:?}");
        }
    }

    #[test]
    fn one_crash_is_not_a_signal() {
        let mut audio = noise(10, 4);
        let crash = 5 * RATE..5 * RATE + RATE / 5;
        let clean = audio.clone();
        add(&mut audio, 1_000.0, 0.8, false, 5, 6);
        audio[crash.end..].copy_from_slice(&clean[crash.end..]);
        assert!(!seconds(&audio).contains(&true));
    }
}
