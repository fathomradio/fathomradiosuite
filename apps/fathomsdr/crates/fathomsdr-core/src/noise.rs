//! Optional noise treatment for listening: an impulse blanker for the
//! capture and a noise reducer for the audio.
//!
//! Both change what a decoder would see, so nothing here runs unless asked.

use std::collections::VecDeque;

use fathom_dsp::{Complex32, Fft, Window};

use crate::Iq;

/// The blanker follows the ordinary level over about this long.
const TRACK_S: f64 = 0.02;
/// Silence before and after an impulse.
const GUARD_S: f64 = 20e-6;
/// A burst longer than this is a signal, so it is let through.
const MAX_BURST_S: f64 = 0.0005;
/// An error this many times the average starts an impulse, 14 dB. Gaussian
/// noise passes it about 3 times in 10⁹ samples.
const IMPULSE_RATIO: f32 = 5.0;
/// Samples between updates of the predictor.
const PREDICT_EVERY: u32 = 32;

type C = [f64; 2];

fn mul(a: C, b: C) -> C {
    [a[0] * b[0] - a[1] * b[1], a[0] * b[1] + a[1] * b[0]]
}

/// `a` times the conjugate of `b`.
fn mul_conj(a: C, b: C) -> C {
    [a[0] * b[0] + a[1] * b[1], a[1] * b[0] - a[0] * b[1]]
}

fn sub(a: C, b: C) -> C {
    [a[0] - b[0], a[1] - b[1]]
}

/// Silences impulses in a capture before the receiver filters, which would
/// otherwise stretch each one into a ringing click.
///
/// Level alone cannot tell an impulse from a voice peak. Each sample is
/// predicted from the two before it, which works for the narrow signals in
/// a capture and fails for an impulse, and the error is what is tested.
///
/// Output has the length of the input and lags it by [`delay`](Self::delay)
/// samples, so the start of an impulse can be silenced too.
#[derive(Debug, Clone)]
pub struct NoiseBlanker {
    alpha: f64,
    guard: usize,
    max_burst: usize,
    /// Average prediction error.
    average: f32,
    seen: u64,
    burst: usize,
    hang: usize,
    held: VecDeque<Iq>,
    last: [C; 2],
    /// Average of each sample times the conjugate of the one 0, 1 and 2 back.
    lags: [C; 3],
    taps: [C; 2],
    until_update: u32,
    blanked: u64,
}

impl NoiseBlanker {
    pub fn new(sample_rate: f64) -> Self {
        let samples = |s: f64| (s * sample_rate).ceil().max(3.0) as usize;
        let guard = samples(GUARD_S);
        Self {
            alpha: 1.0 - (-1.0 / (TRACK_S * sample_rate)).exp(),
            guard,
            max_burst: samples(MAX_BURST_S),
            average: 0.0,
            seen: 0,
            burst: 0,
            hang: 0,
            held: vec![[0.0; 2]; guard].into(),
            last: [[0.0; 2]; 2],
            lags: [[0.0; 2]; 3],
            taps: [[0.0; 2]; 2],
            until_update: PREDICT_EVERY,
            blanked: 0,
        }
    }

    pub fn delay(&self) -> usize {
        self.guard
    }

    /// Samples silenced so far.
    pub fn blanked(&self) -> u64 {
        self.blanked
    }

    /// Forget the signal, as after a gap.
    pub fn reset(&mut self) {
        self.held.iter_mut().for_each(|s| *s = [0.0; 2]);
        self.average = 0.0;
        self.seen = 0;
        self.burst = 0;
        self.hang = 0;
        self.last = [[0.0; 2]; 2];
        self.lags = [[0.0; 2]; 3];
        self.taps = [[0.0; 2]; 2];
        self.until_update = PREDICT_EVERY;
    }

    pub fn process(&mut self, samples: &mut [Iq]) {
        for s in samples {
            let x = [f64::from(s[0]), f64::from(s[1])];
            let error = sub(
                sub(x, mul(self.taps[0], self.last[0])),
                mul(self.taps[1], self.last[1]),
            );
            let level = (error[0] * error[0] + error[1] * error[1]).sqrt() as f32;
            self.seen += 1;
            // A plain mean until the average has something to stand on.
            let alpha = self.alpha.max(1.0 / self.seen as f64);
            let learned = alpha <= self.alpha;
            if learned && level > IMPULSE_RATIO * self.average {
                self.burst += 1;
                if self.burst > self.max_burst {
                    // Too long for an impulse: follow the new signal.
                    self.average = level;
                    self.burst = 0;
                } else {
                    self.hang = 2 * self.guard + 1;
                }
            } else {
                if self.hang == 0 {
                    self.burst = 0;
                    self.learn(x, alpha);
                }
                self.average += alpha as f32 * (level - self.average);
            }
            self.last = [x, self.last[0]];
            self.held.push_back(*s);
            *s = self.held.pop_front().expect("holds the guard");
            if self.hang > 0 {
                self.hang -= 1;
                self.blanked += 1;
                *s = [0.0; 2];
            }
        }
    }

    /// Follow the lags, and now and then solve for the best two taps.
    fn learn(&mut self, x: C, alpha: f64) {
        for (lag, y) in self.lags.iter_mut().zip([x, self.last[0], self.last[1]]) {
            let p = mul_conj(x, y);
            lag[0] += alpha * (p[0] - lag[0]);
            lag[1] += alpha * (p[1] - lag[1]);
        }
        self.until_update -= 1;
        if self.until_update > 0 {
            return;
        }
        self.until_update = PREDICT_EVERY;
        // A little white noise keeps the solution stable on a pure tone.
        let r0 = self.lags[0][0] * (1.0 + 1e-3);
        let [_, r1, r2] = self.lags;
        let det = r0 * r0 - (r1[0] * r1[0] + r1[1] * r1[1]);
        if det <= 0.0 {
            self.taps = [[0.0; 2]; 2];
            return;
        }
        let a = sub([r1[0] * r0, r1[1] * r0], mul_conj(r2, r1));
        let b = sub([r2[0] * r0, r2[1] * r0], mul(r1, r1));
        self.taps = [[a[0] / det, a[1] / det], [b[0] / det, b[1] / det]];
    }
}

/// Frame length, s. Rounded up to a power of two samples.
const FRAME_S: f64 = 0.03;
/// Frames advance by a quarter of their length.
const OVERLAP: usize = 4;
/// The noise in each bin is its lowest smoothed power over this long.
const MINIMUM_S: f64 = 1.6;
const MINIMUM_PARTS: usize = 8;
/// Smoothing of each bin's power from frame to frame. Slower smoothing hides
/// the gaps in Morse, and the tone is then taken for noise.
const SMOOTH: f32 = 0.6;
/// Noise is taken as this many times the lowest smoothed power. The true
/// ratio for white noise is about 6.6; less is kinder to weak signals.
const MINIMUM_BIAS: f32 = 4.0;
/// Weight of the previous frame in the signal estimate. High values avoid
/// the warbling that independent frames leave behind.
const DECISION: f32 = 0.96;

/// Lowers steady noise in audio, one frequency bin at a time.
///
/// Each bin's noise is its lowest recent power, so speech and keying stand
/// out and hiss does not. An unbroken tone also looks like noise and is
/// lowered after about 1.6 s.
#[derive(Debug)]
pub struct NoiseReducer {
    fft: Fft,
    window: Vec<f32>,
    floor: f32,
    input: VecDeque<f32>,
    since: usize,
    overlap: Vec<f32>,
    /// Outputs still to drop, so output `n` is input `n`.
    skip: usize,
    bins: Vec<Bin>,
    part_len: usize,
    part_left: usize,
    frames: u64,
}

#[derive(Debug, Clone)]
struct Bin {
    smooth: f32,
    current: f32,
    parts: [f32; MINIMUM_PARTS],
    /// Signal power estimated from the last frame.
    signal: f32,
}

const EMPTY: Bin = Bin {
    smooth: 0.0,
    current: f32::INFINITY,
    parts: [f32::INFINITY; MINIMUM_PARTS],
    signal: 0.0,
};

impl NoiseReducer {
    /// Reduce noise by at most `depth_db`.
    pub fn new(audio_rate: f64, depth_db: f64) -> Self {
        let n = ((FRAME_S * audio_rate).ceil().max(16.0) as usize).next_power_of_two();
        let mut window = vec![0.0; n];
        Window::Hann.periodic(&mut window);
        // Applied before and after, so the overlapped squares add to 1.
        let scale = 2.0 / OVERLAP as f32;
        window.iter_mut().for_each(|w| *w = (*w * scale).sqrt());
        let hop = n / OVERLAP;
        let part_len = (MINIMUM_S * audio_rate / hop as f64 / MINIMUM_PARTS as f64).ceil() as usize;
        Self {
            fft: Fft::new(n).expect("a power of two"),
            window,
            floor: 10f64.powf(-depth_db.max(0.0) / 20.0) as f32,
            input: vec![0.0; n].into(),
            since: 0,
            overlap: vec![0.0; n],
            skip: n - hop,
            bins: vec![EMPTY; n / 2 + 1],
            part_len: part_len.max(1),
            part_left: part_len.max(1),
            frames: 0,
        }
    }

    /// Audio samples taken in before the first comes out.
    pub fn delay(&self) -> usize {
        self.window.len()
    }

    /// Forget the signal, as after a gap.
    pub fn reset(&mut self) {
        self.input.iter_mut().for_each(|x| *x = 0.0);
        self.since = 0;
        self.overlap.fill(0.0);
        self.skip = self.window.len() - self.window.len() / OVERLAP;
        self.bins.fill(EMPTY);
        self.part_left = self.part_len;
        self.frames = 0;
    }

    /// Take audio in and append what is finished to `out`. Counted from the
    /// last reset, output `n` is input `n`, and at most
    /// [`delay`](Self::delay) samples are still held.
    pub fn process(&mut self, audio: &[f32], out: &mut Vec<f32>) {
        let hop = self.window.len() / OVERLAP;
        for &x in audio {
            self.input.pop_front();
            self.input.push_back(if x.is_finite() { x } else { 0.0 });
            self.since += 1;
            if self.since < hop {
                continue;
            }
            self.since = 0;
            self.frame();
            if self.skip > 0 {
                self.skip -= hop;
            } else {
                out.extend_from_slice(&self.overlap[..hop]);
            }
            self.overlap.copy_within(hop.., 0);
            let end = self.overlap.len() - hop;
            self.overlap[end..].fill(0.0);
        }
    }

    fn frame(&mut self) {
        let n = self.window.len();
        let mut data: Vec<Complex32> = self
            .input
            .iter()
            .zip(&self.window)
            .map(|(x, w)| Complex32::new(x * w, 0.0))
            .collect();
        self.fft.forward(&mut data);
        self.part_left -= 1;
        let turn = self.part_left == 0;
        if turn {
            self.part_left = self.part_len;
        }
        // The first frames hold zeros from before the audio, which would
        // pass for a very low noise level.
        self.frames += 1;
        let full = self.frames >= OVERLAP as u64;
        let first = self.frames == OVERLAP as u64;
        for k in 0..=n / 2 {
            let power = data[k].norm_sqr();
            let bin = &mut self.bins[k];
            if full {
                bin.smooth = if first {
                    power
                } else {
                    SMOOTH * bin.smooth + (1.0 - SMOOTH) * power
                };
                bin.current = bin.current.min(bin.smooth);
            }
            let lowest = bin.parts.iter().fold(bin.current, |a, &b| a.min(b));
            if turn {
                bin.parts.rotate_right(1);
                bin.parts[0] = std::mem::replace(&mut bin.current, f32::INFINITY);
            }
            let gain = if full && lowest > 0.0 {
                let noise = lowest * MINIMUM_BIAS;
                let signal = DECISION * bin.signal + (1.0 - DECISION) * (power - noise).max(0.0);
                let gain = signal / (signal + noise);
                bin.signal = gain * gain * power;
                gain.max(self.floor)
            } else {
                1.0
            };
            data[k] = Complex32::new(data[k].re * gain, data[k].im * gain);
            if k > 0 && k < n / 2 {
                data[n - k] = Complex32::new(data[k].re, -data[k].im);
            }
        }
        self.fft.inverse(&mut data);
        for ((o, x), w) in self.overlap.iter_mut().zip(&data).zip(&self.window) {
            *o += x.re * w;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TAU: f64 = std::f64::consts::TAU;

    fn noise(seed: u64) -> impl FnMut() -> f64 {
        let mut x = seed;
        move || {
            // The sum of 12 uniform values is close to Gaussian.
            (0..12)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    (x >> 11) as f64 / (1u64 << 53) as f64
                })
                .sum::<f64>()
                - 6.0
        }
    }

    fn power(audio: &[f32]) -> f64 {
        audio.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() / audio.len() as f64
    }

    #[test]
    fn blanker_silences_impulses_and_nothing_else() {
        const RATE: f64 = 192_000.0;
        let mut n = noise(1);
        let clean: Vec<Iq> = (0..192_000)
            .map(|i| {
                let p = TAU * 30_000.0 * f64::from(i) / RATE;
                [(p.cos() + 0.01 * n()) as f32, (p.sin() + 0.01 * n()) as f32]
            })
            .collect();
        let mut hit = clean.clone();
        let hits: Vec<usize> = (0..50).map(|k| 60_000 + k * 2_000).collect();
        for &at in &hits {
            // Below the carrier, so level alone would not show it.
            hit[at][0] += 0.5;
        }
        let run = |mut iq: Vec<Iq>| {
            let mut blanker = NoiseBlanker::new(RATE);
            // Uneven blocks: nothing may depend on where they end.
            let mut rest = &mut iq[..];
            while !rest.is_empty() {
                let (a, b) = rest.split_at_mut(rest.len().min(777));
                blanker.process(a);
                rest = b;
            }
            (iq, blanker)
        };
        let (same, blanker) = run(clean.clone());
        assert_eq!(blanker.blanked(), 0);
        let d = blanker.delay();
        assert_eq!(same[d..], clean[..clean.len() - d]);
        let (out, blanker) = run(hit.clone());
        for (i, s) in out.iter().enumerate().skip(d) {
            let at = i - d;
            let near = hits.iter().any(|&h| at + d >= h && at <= h + d + 2);
            if hits.contains(&at) {
                assert_eq!(*s, [0.0; 2], "{at}");
            } else if !near {
                assert_eq!(*s, hit[at], "{at}");
            }
        }
        assert!(blanker.blanked() <= 50 * (2 * d as u64 + 3));
    }

    #[test]
    fn blanker_lets_a_new_signal_through() {
        const RATE: f64 = 48_000.0;
        let mut n = noise(2);
        let mut iq: Vec<Iq> = (0..48_000)
            .map(|i| {
                let on = if i < 24_000 { 0.0 } else { 1.0 };
                let p = TAU * 5_000.0 * f64::from(i) / RATE;
                [
                    (on * p.cos() + 0.001 * n()) as f32,
                    (on * p.sin() + 0.001 * n()) as f32,
                ]
            })
            .collect();
        let mut blanker = NoiseBlanker::new(RATE);
        blanker.process(&mut iq);
        // A keyed carrier 60 dB up loses at most a millisecond.
        assert!(blanker.blanked() <= 48, "{}", blanker.blanked());
        blanker.reset();
        let mut quiet = vec![[0.0f32; 2]; 100];
        blanker.process(&mut quiet);
        assert!(quiet.iter().all(|s| *s == [0.0; 2]));
    }

    #[test]
    fn reducer_at_zero_depth_returns_the_audio_in_place() {
        let mut n = noise(3);
        let audio: Vec<f32> = (0..8_000).map(|_| (0.1 * n()) as f32).collect();
        let mut nr = NoiseReducer::new(8_000.0, 0.0);
        for _ in 0..2 {
            let mut out = Vec::new();
            audio.chunks(171).for_each(|c| nr.process(c, &mut out));
            assert!(audio.len() - out.len() <= nr.delay(), "{}", out.len());
            // The first frame fades in from nothing before the audio.
            for (i, (a, b)) in audio.iter().zip(&out).enumerate() {
                assert!((a - b).abs() < 1e-5, "{i}: {a} {b}");
            }
            nr.reset();
        }
    }

    #[test]
    fn reducer_lowers_hiss_and_keeps_keying() {
        const RATE: f64 = 8_000.0;
        let mut n = noise(4);
        let keyed = |i: usize| (i / 800) % 4 < 2;
        let audio: Vec<f32> = (0..48_000)
            .map(|i| {
                let tone = if keyed(i) { 0.2 } else { 0.0 };
                (tone * (TAU * 600.0 * i as f64 / RATE).sin() + 0.02 * n()) as f32
            })
            .collect();
        let mut nr = NoiseReducer::new(RATE, 12.0);
        let mut out = Vec::new();
        nr.process(&audio, &mut out);
        // The middle of each on and off period, after 2 s to learn.
        let part = |x: &[f32], on: bool| -> Vec<f32> {
            (16_000..x.len())
                .filter(|&i| keyed(i) == on && (400..1_200).contains(&(i % 1_600)))
                .map(|i| x[i])
                .collect()
        };
        let db = |on| 10.0 * (power(&part(&out, on)) / power(&part(&audio, on))).log10();
        assert!(db(true).abs() < 0.5, "{}", db(true));
        assert!((-12.5..-9.0).contains(&db(false)), "{}", db(false));
    }
}
