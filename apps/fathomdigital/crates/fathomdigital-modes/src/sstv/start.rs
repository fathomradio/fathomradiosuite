//! Finds the start of a FAX480 picture, which has no code: a tone that takes
//! turns between white and black for five seconds, and then the phasing lines.

use std::collections::VecDeque;

use fathomdigital_dsp::Spectrum;

use super::header::OFF_HZ;
use super::{send, tone_power, SstvMode, BLACK_HZ, SYNC_HZ, WHITE_HZ};

/// Time between looks at the spectrum.
const HOP_S: f64 = 0.05;
/// How well a look fits, 1 being the tone and nothing else.
const FITS: f32 = 0.42;
/// The tone is there when this many of the last looks fit at one place.
const ENOUGH: usize = 20;
const LAST: usize = 30;
/// Lines that show where the first one starts.
const LINES: usize = 8;
/// Lines of the spectrum on either side of the middle.
const SIDES: i64 = 3;

/// The start of the first phasing line, and how much too high the tones are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Started {
    pub at: f64,
    pub off_hz: f64,
}

pub(super) struct StartFinder {
    rate: f64,
    spectrum: Spectrum,
    power: Vec<f32>,
    audio: VecDeque<f32>,
    /// The number of the first sample of `audio`.
    first: u64,
    until: usize,
    /// The strength of each line of the tone's spectrum, from the lowest.
    shape: Vec<f32>,
    /// The place of each of the last looks that fits, in bins.
    looks: VecDeque<Option<i64>>,
    /// The tone was heard: its place, and the end of the last look at it.
    heard: Option<(i64, f64)>,
}

impl StartFinder {
    pub fn new(rate: f64) -> Self {
        let len = ((rate * 0.09) as usize).next_power_of_two();
        // The tone's lines are as far apart as it repeats. Their strengths are
        // those of a tone that jumps by so many times that.
        let beta = (WHITE_HZ - BLACK_HZ) / 2.0 / send::START_HZ;
        let shape = (-SIDES..=SIDES)
            .map(|n| {
                let sinc = |x: f64| {
                    let x = std::f64::consts::FRAC_PI_2 * x;
                    if x.abs() < 1.0e-9 {
                        1.0
                    } else {
                        x.sin() / x
                    }
                };
                let sign = if n % 2 == 0 { 1.0 } else { -1.0 };
                let n = n as f64;
                (0.5 * (sinc(beta - n) + sign * sinc(beta + n))).abs() as f32
            })
            .collect();
        Self {
            rate,
            spectrum: Spectrum::new(len).expect("a power of two over 16"),
            power: vec![0.0; len / 2],
            audio: VecDeque::new(),
            first: 0,
            until: len,
            shape,
            looks: VecDeque::new(),
            heard: None,
        }
    }

    /// The tone was heard, and what follows it is not known yet.
    pub fn is_waiting(&self) -> bool {
        self.heard.is_some()
    }

    pub fn push(&mut self, sample: f32) -> Option<Started> {
        self.audio.push_back(sample);
        self.until -= 1;
        if self.until > 0 {
            return None;
        }
        self.until = (self.rate * HOP_S) as usize;
        let line = SstvMode::Fax480.line_ms() / 1_000.0 * self.rate;
        let len = 2 * self.power.len();
        let keep = ((LINES as f64 + 2.0) * line) as usize + len;
        while self.audio.len() > keep {
            self.audio.pop_front();
            self.first += 1;
        }
        let now = (self.first + self.audio.len() as u64) as f64;
        let look = self.look(len);
        self.looks.push_back(look);
        if self.looks.len() > LAST {
            self.looks.pop_front();
        }
        if let Some(place) = look {
            let same = |other: &&Option<i64>| other.is_some_and(|o| (o - place).abs() <= 1);
            if self.looks.iter().filter(same).count() >= ENOUGH {
                self.heard = Some((place, now));
            }
        }
        let (place, last) = self.heard?;
        if now < last + (LINES as f64 + 1.0) * line {
            return None;
        }
        self.heard = None;
        self.looks.clear();
        self.first_line(place as f64 * self.rate / len as f64, last, line)
    }

    /// Where the newest audio fits the tone, in bins off its place.
    fn look(&mut self, len: usize) -> Option<i64> {
        let from = self.audio.len() - len;
        let audio: Vec<f32> = self.audio.range(from..).copied().collect();
        self.spectrum.power(&audio, &mut self.power).ok()?;
        let bin = |hz: f64| hz * len as f64 / self.rate;
        let top = (bin(3_600.0) as usize).min(self.power.len());
        let all: f32 = self.power[..top].iter().sum::<f32>().max(1.0e-12);
        let near = |middle: f64| -> f32 {
            let middle = middle.round() as i64;
            (middle - 1..=middle + 1)
                .filter_map(|n| self.power[..top].get(usize::try_from(n).ok()?))
                .sum()
        };
        let reach = bin(OFF_HZ) as i64;
        let middle = bin((BLACK_HZ + WHITE_HZ) / 2.0);
        (-reach..=reach)
            .map(|off| {
                let lines = (-SIDES..=SIDES).zip(&self.shape);
                let fit: f32 = lines
                    .map(|(n, strength)| {
                        let at = middle + off as f64 + bin(n as f64 * send::START_HZ);
                        // One strong line alone is a carrier, or a white wall.
                        strength * (near(at) / all).sqrt().min(1.3 * strength)
                    })
                    .sum();
                (fit, off)
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .filter(|(fit, _)| *fit > FITS)
            .map(|(_, off)| off)
    }

    /// The first pulse after the tone, by all pulses that are there.
    fn first_line(&self, off_hz: f64, last: f64, line: f64) -> Option<Started> {
        let audio: Vec<f32> = self.audio.iter().copied().collect();
        let long = SstvMode::Fax480.sync().1 / 1_000.0 * self.rate;
        // The share of the power of each pulse that is its tone.
        let fit = |at: f64, off_hz: f64| -> f64 {
            let shares = (0..LINES).map(|n| {
                let from = (at + n as f64 * line - self.first as f64).round();
                let from = from.max(0.0) as usize;
                let Some(part) = audio.get(from..from + long as usize) else {
                    return 0.0;
                };
                let all: f64 = part.iter().map(|s| f64::from(*s).powi(2)).sum();
                let tone = tone_power(part, self.rate, SYNC_HZ + off_hz);
                2.0 * tone / (all * part.len() as f64).max(1.0e-12)
            });
            shares.sum::<f64>() / LINES as f64
        };
        let best = |tries: Vec<(f64, f64)>| {
            tries
                .into_iter()
                .map(|(at, off)| (fit(at, off), at, off))
                .max_by(|a, b| a.0.total_cmp(&b.0))
        };
        // The last look that fits may still have some of the first line, or
        // miss the end of the tone by a few looks in noise.
        let step = self.rate / 2_000.0;
        let from = last - 0.08 * self.rate;
        let count = (0.2 * self.rate / step) as usize;
        let places = (0..count).map(|n| (from + n as f64 * step, off_hz));
        let (_, at, _) = best(places.collect())?;
        let tones = (-10..=10).map(|n| (at, off_hz + 2.0 * f64::from(n)));
        let (share, at, off_hz) = best(tones.collect())?;
        (share > 0.4).then_some(Started { at, off_hz })
    }
}
