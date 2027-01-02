// SPDX-License-Identifier: GPL-2.0-or-later

//! Notices that somebody else is on the frequency.
//!
//! The receivers only notice this modem's own frames. [`Activity`] looks
//! at the spectrum of the audio instead: Morse, voice, a carrier and the
//! tones of other modes stand out of what is beside them, and band noise
//! does not. Wide signals that are as even as noise are found by what they
//! repeat: a digital broadcast sends the end of each symbol twice, and many
//! data modems send the same training pattern again and again. See [`Wide`].

use std::collections::VecDeque;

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
/// Looks that are averaged for a weak signal, three seconds' worth.
const WEAK_LOOKS: usize = 6;
/// Average power over the median beside it that is a weak signal: 5.4 dB. No
/// look counts for more than [`STANDS_OUT`], so that a crash of static alone
/// does not reach it.
const WEAK_STANDS_OUT: f32 = 3.5;
/// Of those, the last ones that must still have half of it, so that a signal
/// is not heard long after its end.
const WEAK_STILL: usize = 2;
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
    /// Power over the median beside it, for each bin of the last looks.
    ratios: VecDeque<Vec<f32>>,
    wide: Wide,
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
            ratios: VecDeque::with_capacity(WEAK_LOOKS),
            wide: Wide::new(),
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
        self.active || self.wide.active
    }

    /// Follow the received audio. Silence, as while this station sends,
    /// is passed over and changes nothing.
    pub fn push(&mut self, audio: &[f32]) {
        self.wide.push(audio);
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
        let mut ratios = if self.ratios.len() == WEAK_LOOKS {
            self.ratios.pop_front().unwrap_or_default()
        } else {
            Vec::with_capacity(self.power.len())
        };
        ratios.clear();
        for (k, &here) in self.power.iter().enumerate() {
            let from = k.saturating_sub(BESIDE);
            let to = (k + BESIDE + 1).min(self.power.len());
            self.beside.clear();
            self.beside.extend_from_slice(&self.power[from..to]);
            let middle = self.beside.len() / 2;
            let (_, median, _) = self.beside.select_nth_unstable_by(middle, f32::total_cmp);
            ratios.push((here / median.max(f32::MIN_POSITIVE)).min(STANDS_OUT));
        }
        let strong = ratios.iter().any(|r| *r >= STANDS_OUT);
        self.ratios.push_back(ratios);
        let weak = self.ratios.len() == WEAK_LOOKS
            && (0..self.power.len()).any(|k| {
                let sum = |looks: usize| -> f32 {
                    let last = self.ratios.iter().rev().take(looks);
                    last.map(|look| look[k]).sum()
                };
                sum(WEAK_LOOKS) > WEAK_STANDS_OUT * WEAK_LOOKS as f32
                    && sum(WEAK_STILL) > WEAK_STANDS_OUT / 2.0 * WEAK_STILL as f32
            });
        let signal = strong || weak;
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

/// Samples in one look for a wide signal, two seconds' worth.
const WIDE_LEN: usize = 2 * AUDIO_RATE as usize;
/// Samples from one such look to the next.
const WIDE_HOP: usize = WIDE_LEN / 2;
/// Transform for it. Twice the audio's length, so that nothing wraps round.
const WIDE_FFT: usize = 32_768;
/// Delays at which a signal may repeat itself, in samples: 20 to 130 ms.
const DELAYS: [usize; 2] = [160, 1_040];
/// Samples are limited to this many times the median one. Ocean radars and
/// pulses of interference also repeat, and are silent most of the time.
const LIMIT: f32 = 1.5;
/// Half the width, in hertz, of the average that a bin is compared with.
const EVEN_HZ: usize = 40;
/// Highest repetition over the average of all delays that is a signal. Noise
/// reaches 4.4.
const REPEATS: f32 = 4.5;
/// Looks with a repetition before it counts, and without one until it ends.
const WIDE_LOOKS: u32 = 2;
/// Periods of 50 and 60 Hz mains, two pulses to a cycle, in milliseconds, and
/// how close to a multiple of them a delay is left out.
const MAINS_MS: [f32; 2] = [10.0, 25.0 / 3.0];
const MAINS_NEAR_MS: f32 = 0.3;

/// Finds signals that fill the band as evenly as noise, by how much the audio
/// is like itself a little later.
///
/// Each bin of the spectrum is divided by the average around it, so the shape
/// of the radio's filter and single carriers have little effect. The transform
/// of that is the likeness at every delay at once.
#[derive(Clone, Debug)]
struct Wide {
    fft: Fft,
    held: Vec<f32>,
    buf: Vec<Complex32>,
    /// Scratch for the median sample, and the likeness at each delay used.
    sizes: Vec<f32>,
    /// Sum of the power up to each bin.
    sums: Vec<f64>,
    with: u32,
    without: u32,
    active: bool,
}

impl Wide {
    fn new() -> Self {
        Self {
            fft: Fft::new(WIDE_FFT).expect("power of two"),
            held: Vec::with_capacity(WIDE_LEN),
            buf: vec![Complex32::ZERO; WIDE_FFT],
            sizes: Vec::with_capacity(WIDE_LEN),
            sums: Vec::new(),
            with: 0,
            without: 0,
            active: false,
        }
    }

    fn push(&mut self, audio: &[f32]) {
        for &x in audio {
            self.held.push(x);
            if self.held.len() == WIDE_LEN {
                self.look();
                self.held.drain(..WIDE_HOP);
            }
        }
    }

    fn look(&mut self) {
        if self.held.iter().filter(|x| **x == 0.0).count() > WIDE_LEN / 4 {
            return;
        }
        if self.repeats() > REPEATS {
            self.with += 1;
            self.without = 0;
            self.active |= self.with >= WIDE_LOOKS;
        } else {
            self.without += 1;
            self.with = 0;
            self.active &= self.without < WIDE_LOOKS;
        }
    }

    /// The highest likeness at any delay, over the average of them all.
    fn repeats(&mut self) -> f32 {
        self.sizes.clear();
        self.sizes.extend(self.held.iter().map(|x| x.abs()));
        let (_, median, _) = self
            .sizes
            .select_nth_unstable_by(WIDE_LEN / 2, f32::total_cmp);
        let limit = (LIMIT * *median).max(f32::MIN_POSITIVE);
        self.buf.fill(Complex32::ZERO);
        for (b, x) in self.buf.iter_mut().zip(&self.held) {
            *b = Complex32::new(x.clamp(-limit, limit) / limit, 0.0);
        }
        self.fft.forward(&mut self.buf);
        let bin = |hz: usize| hz * WIDE_FFT / AUDIO_RATE as usize;
        let [low, high] = BAND_HZ.map(bin);
        let even = bin(EVEN_HZ);
        self.sums.clear();
        self.sums.push(0.0);
        let mut sum = 0.0;
        for b in &self.buf[low..high] {
            sum += f64::from(b.norm_sqr());
            self.sums.push(sum);
        }
        let bins = high - low;
        for k in 0..bins {
            let (from, to) = (k.saturating_sub(even), (k + even).min(bins));
            let average = (self.sums[to] - self.sums[from]) / (to - from) as f64;
            let here = self.sums[k + 1] - self.sums[k];
            let ratio = (here / average.max(f64::MIN_POSITIVE)).min(f64::from(STANDS_OUT));
            self.buf[k] = Complex32::new(ratio as f32 - 1.0, 0.0);
        }
        self.buf[bins..].fill(Complex32::ZERO);
        self.fft.forward(&mut self.buf);
        self.sizes.clear();
        for (delay, b) in (DELAYS[0]..DELAYS[1]).zip(&self.buf[DELAYS[0]..]) {
            let ms = delay as f32 * 1_000.0 / AUDIO_RATE as f32;
            let mains = MAINS_MS
                .iter()
                .any(|p| (ms - (ms / p).round() * p).abs() <= MAINS_NEAR_MS);
            if !mains {
                self.sizes.push(b.norm_sqr());
            }
        }
        let most = self.sizes.iter().copied().fold(0.0, f32::max);
        let average = self.sizes.iter().sum::<f32>() / self.sizes.len() as f32;
        (most / average.max(f32::MIN_POSITIVE)).sqrt()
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

    impl Activity {
        /// Whether a wide signal was found at any time.
        fn heard_wide(audio: &[f32]) -> bool {
            let mut wide = Wide::new();
            audio.chunks(160).any(|block| {
                wide.push(block);
                wide.active
            })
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
    fn weak_morse_is_noticed() {
        for hz in [600.0, 1_500.0, 2_400.0] {
            let mut audio = noise(25, 5);
            // About -12 dB in 2500 Hz while the key is down.
            add(&mut audio, hz, 0.025, true, 5, 18);
            let heard = seconds(&audio);
            assert!(!heard[..5].contains(&true), "{hz}: {heard:?}");
            assert!(heard[10..18].iter().all(|h| *h), "{hz}: {heard:?}");
            assert!(!heard[22..].contains(&true), "{hz}: {heard:?}");
        }
    }

    /// Blocks of random audio as wide as the noise, each of which starts with
    /// its own last quarter, the way a digital broadcast is built.
    #[test]
    fn a_wide_even_signal_is_noticed_and_ends() {
        let fresh = noise(15, 6);
        let mut broadcast = Vec::new();
        for body in fresh.chunks(171) {
            broadcast.extend_from_slice(&body[body.len() - 43..]);
            broadcast.extend_from_slice(body);
        }
        let mut audio = noise(20, 7);
        for (x, s) in audio[5 * RATE..13 * RATE].iter_mut().zip(&broadcast) {
            *x += *s;
        }
        let heard = seconds(&audio);
        assert!(!heard[..5].contains(&true), "{heard:?}");
        assert!(heard[9..13].iter().all(|h| *h), "{heard:?}");
        assert!(!heard[17..].contains(&true), "{heard:?}");
    }

    #[test]
    fn pulses_of_the_mains_are_not_a_signal() {
        for cycle in [RATE / 50, RATE / 60 + 1] {
            let mut audio = noise(20, 8);
            for (n, x) in audio.iter_mut().enumerate() {
                if n % cycle < 2 {
                    *x += 1.0;
                }
            }
            assert!(!Activity::heard_wide(&audio), "{cycle}");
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
