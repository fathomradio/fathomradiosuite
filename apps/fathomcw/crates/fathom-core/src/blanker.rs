//! Impulse noise blanker for the receiver audio.
//!
//! Static crashes, ignition and power-line pops are a millisecond or two of
//! broadband energy. In the audio they stand many times above everything else
//! for a moment, then vanish. The blanker follows the ordinary level of the
//! audio and silences any burst that jumps far above it, plus a short guard
//! either side. A CW carrier keys up over a few milliseconds and then stays
//! level, so the follower catches up with it and it is left alone.
//!
//! The decoder also smooths short spikes out of each station's envelope. That
//! works on one carrier at a time; this works on the whole passband before
//! the stations are separated, which is where a real blanker sits.

use std::collections::VecDeque;

/// How hard the blanker works. `Off` passes the audio through unchanged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
pub enum BlankerLevel {
    #[default]
    Off,
    Low,
    Medium,
    High,
}

impl BlankerLevel {
    /// `off`, `low`, `medium` (or `med`), `high`, or 0 to 3.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "off" | "0" | "" => Some(Self::Off),
            "low" | "1" => Some(Self::Low),
            "medium" | "med" | "2" => Some(Self::Medium),
            "high" | "3" => Some(Self::High),
            _ => None,
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    /// A burst this many times the running average of the peak level is
    /// blanked. Noise alone stays within about twice that average, so even
    /// `High` leaves the noise floor alone.
    fn ratio(self) -> f32 {
        match self {
            Self::Off => f32::INFINITY,
            Self::Low => 6.0,
            Self::Medium => 4.5,
            Self::High => 3.5,
        }
    }
}

/// Peak follower release. Bridges the zero crossings of a carrier so a loud
/// tone reads as one steady level, not as a string of bursts.
const PEAK_SEC: f32 = 0.0015;
/// Follower time constant. Long against a crash, short against a CW key-up.
const TRACK_SEC: f32 = 0.010;
/// Silence kept either side of a burst, for its rise and ring.
const GUARD_SEC: f32 = 0.0002;
/// A burst longer than this is a signal, not a crash. The follower is moved
/// to it so a loud station keying up is not silenced.
const MAX_BLANK_SEC: f32 = 0.006;

/// Streaming blanker. Real audio uses `process_real`, I/Q uses `process_iq`.
/// Output is delayed by the guard (well under a millisecond).
#[derive(Clone, Debug)]
pub struct NoiseBlanker {
    level: BlankerLevel,
    alpha: f32,
    peak_decay: f32,
    peak: f32,
    guard: usize,
    max_blank: usize,
    average: f32,
    /// Delayed samples, waiting in case a burst starts just after them.
    delay_i: VecDeque<f32>,
    delay_q: VecDeque<f32>,
    /// Samples still to silence on the way out.
    hang: usize,
    run: usize,
    blanked: u64,
}

impl NoiseBlanker {
    #[must_use]
    pub fn new(sample_rate: u32, level: BlankerLevel) -> Self {
        let rate = sample_rate.max(1) as f32;
        Self {
            level,
            alpha: 1.0 - (-1.0 / (TRACK_SEC * rate)).exp(),
            peak_decay: (-1.0 / (PEAK_SEC * rate)).exp(),
            peak: 0.0,
            guard: ((GUARD_SEC * rate).round() as usize).max(1),
            max_blank: ((MAX_BLANK_SEC * rate).round() as usize).max(4),
            average: 0.0,
            delay_i: VecDeque::new(),
            delay_q: VecDeque::new(),
            hang: 0,
            run: 0,
            blanked: 0,
        }
    }

    #[must_use]
    pub fn level(&self) -> BlankerLevel {
        self.level
    }

    /// Change the level. Turning it off flushes nothing: the next block simply
    /// passes through.
    pub fn set_level(&mut self, level: BlankerLevel) {
        self.level = level;
    }

    /// Samples silenced so far.
    #[must_use]
    pub fn blanked(&self) -> u64 {
        self.blanked
    }

    /// Blank real audio in place.
    pub fn process_real(&mut self, samples: &mut [f32]) {
        if self.level == BlankerLevel::Off {
            self.drain_off();
            return;
        }
        for sample in samples.iter_mut() {
            let x = *sample;
            *sample = self.step(x, 0.0, x.abs()).0;
        }
    }

    /// Blank I/Q in place, both channels together.
    pub fn process_iq(&mut self, i: &mut [f32], q: &mut [f32]) {
        if self.level == BlankerLevel::Off {
            self.drain_off();
            return;
        }
        for (a, b) in i.iter_mut().zip(q.iter_mut()) {
            let magnitude = (*a * *a + *b * *b).sqrt();
            let (x, y) = self.step(*a, *b, magnitude);
            *a = x;
            *b = y;
        }
    }

    /// With the blanker off nothing is delayed, so anything held is dropped.
    fn drain_off(&mut self) {
        self.delay_i.clear();
        self.delay_q.clear();
        self.hang = 0;
        self.run = 0;
    }

    fn step(&mut self, i: f32, q: f32, magnitude: f32) -> (f32, f32) {
        self.peak = magnitude.max(self.peak * self.peak_decay);
        let magnitude = self.peak;
        let gate = self.average * self.level.ratio();
        let burst = self.average > 0.0 && magnitude > gate;
        if burst {
            self.run += 1;
            if self.run > self.max_blank {
                // Too long for a crash: this is a station. Follow it.
                self.average = magnitude;
                self.run = 0;
            } else {
                // Silence the guard already waiting in the delay, and the
                // guard after the burst ends.
                for value in self.delay_i.iter_mut().chain(self.delay_q.iter_mut()) {
                    *value = 0.0;
                }
                self.hang = self.hang.max(self.guard + 1);
            }
        } else {
            self.run = 0;
        }
        // The follower learns from clean audio only, so a crash cannot lift it.
        if !burst {
            self.average += self.alpha * (magnitude - self.average);
        }
        self.delay_i.push_back(i);
        self.delay_q.push_back(q);
        if self.delay_i.len() <= self.guard {
            return (0.0, 0.0);
        }
        let out_i = self.delay_i.pop_front().unwrap_or(0.0);
        let out_q = self.delay_q.pop_front().unwrap_or(0.0);
        if self.hang > 0 {
            self.hang -= 1;
            self.blanked += 1;
            return (0.0, 0.0);
        }
        (out_i, out_q)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::{add_qrn, render_audio, Station};

    fn energy(x: &[f32]) -> f32 {
        x.iter().map(|v| v * v).sum::<f32>()
    }

    #[test]
    fn off_changes_nothing() {
        let mut audio = render_audio(
            &[Station::new("CQ DE W1AMXY", 700.0, 22.0, 15.0)],
            8_000,
            3.0,
            0.02,
            1,
        );
        add_qrn(&mut audio, 8_000, 8.0, 7);
        let before = audio.clone();
        let mut nb = NoiseBlanker::new(8_000, BlankerLevel::Off);
        nb.process_real(&mut audio);
        assert_eq!(audio, before);
        assert_eq!(nb.blanked(), 0);
    }

    #[test]
    fn crashes_are_removed_and_the_signal_is_kept() {
        let rate = 8_000;
        let station = [Station::new("CQ CQ DE W1AMXY W1AMXY K", 700.0, 22.0, 0.0)];
        // Static on a quiet band: the crashes go, the hiss stays.
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut uniform = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            ((seed >> 40) as f32 + 0.5) / (1u64 << 24) as f32
        };
        let hiss: Vec<f32> = (0..rate * 6)
            .map(|_| {
                let (a, b) = (uniform(), uniform());
                0.05 * (-2.0 * a.ln()).sqrt() * (std::f32::consts::TAU * b).cos()
            })
            .collect();
        let mut noisy = hiss.clone();
        add_qrn(&mut noisy, rate, 8.0, 7);
        // A station and no static: next to nothing is touched.
        let keyed = render_audio(&station, rate, 6.0, 0.02, 1);
        for level in [BlankerLevel::Low, BlankerLevel::Medium, BlankerLevel::High] {
            let mut out = noisy.clone();
            let mut nb = NoiseBlanker::new(rate, level);
            nb.process_real(&mut out);
            let guard = nb.guard;
            let mut crash = 0.0f32;
            let mut left = 0.0f32;
            for n in guard..out.len() {
                crash += (noisy[n - guard] - hiss[n - guard]).powi(2);
                left += (out[n] - hiss[n - guard]).powi(2);
            }
            assert!(
                left < crash * 0.15,
                "{level:?}: crash energy {crash} -> {left}"
            );
            let share = nb.blanked() as f32 / out.len() as f32;
            assert!(share < 0.03, "{level:?} blanked {share}");

            let mut clean = keyed.clone();
            let mut nb = NoiseBlanker::new(rate, level);
            nb.process_real(&mut clean);
            let share = nb.blanked() as f32 / clean.len() as f32;
            assert!(
                share < 0.002,
                "{level:?} blanked {share} of a clean station"
            );
            assert!(energy(&clean) > energy(&keyed) * 0.98);
        }
    }

    #[test]
    fn a_loud_station_keying_up_is_not_silenced() {
        // Hard keying, 40 dB over the noise, from silence.
        let rate = 8_000;
        let mut audio = render_audio(
            &[Station::new("TTTT", 700.0, 18.0, 40.0)],
            rate,
            4.0,
            0.002,
            3,
        );
        let before = energy(&audio);
        let mut nb = NoiseBlanker::new(rate, BlankerLevel::High);
        nb.process_real(&mut audio);
        assert!(
            energy(&audio) > before * 0.95,
            "{} of {before}",
            energy(&audio)
        );
    }

    #[test]
    fn iq_bursts_are_blanked_on_both_channels() {
        let rate = 8_000;
        let mut i = vec![0.01f32; 4_000];
        let mut q = vec![-0.01f32; 4_000];
        for n in 2_000..2_008 {
            i[n] = 0.9;
            q[n] = -0.9;
        }
        let mut nb = NoiseBlanker::new(rate, BlankerLevel::Medium);
        nb.process_iq(&mut i, &mut q);
        assert!(i.iter().chain(q.iter()).all(|v| v.abs() < 0.02));
        assert!(nb.blanked() >= 8);
    }

    #[test]
    fn levels_parse() {
        assert_eq!(BlankerLevel::parse("Med"), Some(BlankerLevel::Medium));
        assert_eq!(BlankerLevel::parse("3"), Some(BlankerLevel::High));
        assert_eq!(BlankerLevel::parse("loud"), None);
        assert_eq!(BlankerLevel::default(), BlankerLevel::Off);
    }
}

/// Copy accuracy with and without the blanker across SNR and crash rates.
/// `cargo test --release -p fathom-core blanker_sweep -- --ignored --nocapture`
#[cfg(test)]
mod experiment {
    use super::*;
    use crate::analyze::{analyze_audio, AnalyzeOptions};
    use crate::decode::char_accuracy;
    use crate::generate::{add_qrn, render_audio, Station};

    #[test]
    #[ignore]
    fn blanker_sweep() {
        let rate = 8_000;
        let text = "CQ CQ DE W8IXAA W8IXAA K";
        for snr in [-8.0f32, -6.0, -3.0] {
            for crashes in [8.0f32, 25.0, 60.0] {
                let mut line = format!("snr {snr:5} crashes {crashes:3}:");
                for level in [
                    BlankerLevel::Off,
                    BlankerLevel::Low,
                    BlankerLevel::Medium,
                    BlankerLevel::High,
                ] {
                    let mut acc = 0.0;
                    for seed in 0..12u64 {
                        let mut st = Station::new(text, 1000.0, 22.0, snr);
                        st.seed = seed;
                        let mut audio = render_audio(&[st], rate, 15.0, 0.02, 99 + seed);
                        add_qrn(&mut audio, rate, crashes, 77 + seed);
                        let mut nb = NoiseBlanker::new(rate, level);
                        nb.process_real(&mut audio);
                        let opts = AnalyzeOptions {
                            time_utc: Some("1200".into()),
                            ..AnalyzeOptions::default()
                        };
                        let a = analyze_audio(&audio, rate, &opts);
                        let best = a
                            .channels
                            .iter()
                            .map(|c| char_accuracy(&c.text, text))
                            .fold(0.0f32, f32::max);
                        acc += best / 12.0;
                    }
                    line += &format!(" {:?}={acc:.2}", level);
                }
                eprintln!("{line}");
            }
        }
    }
}
