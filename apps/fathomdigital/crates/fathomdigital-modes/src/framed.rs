//! Finds frames in the audio of an FM receiver: a sync word in frequency shift
//! keying, and the bits after it. [`crate::ax100`] and [`crate::hades`] say
//! what the bits mean.

use std::collections::VecDeque;
use std::f64::consts::PI;

/// Values for each bit after the filter.
const STEPS: usize = 8;
/// Bits that the filter spans, and where it cuts off in bit rates.
const SPAN: f64 = 6.0;
const CUTOFF: f64 = 0.5;
/// Places between two samples that the filter is worked out for.
const PLACES: usize = 32;

/// What marks a frame, and how much comes after it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Layout {
    /// First bit highest, in the lowest `sync_bits`.
    pub sync: u32,
    pub sync_bits: usize,
    /// How well the sync word has to agree, up to 1.
    pub least: f32,
    /// Bits after it that say how long the frame is.
    pub header: usize,
    /// Bits after it in the longest frame.
    pub most: usize,
}

/// What a reader makes of the bits after a sync word.
pub(crate) enum Next {
    /// So many bits after the sync word are needed.
    Need(usize),
    /// It has the frame, or there is none.
    Done,
}

/// Whole bytes, first bit highest.
pub(crate) fn bytes_of(bits: &[bool]) -> Vec<u8> {
    bits.chunks_exact(8)
        .map(|byte| byte.iter().fold(0, |all, &bit| all << 1 | u8::from(bit)))
        .collect()
}

/// Where a sync word was heard.
#[derive(Clone, Copy, Debug)]
struct Start {
    /// The value at the middle of its last bit, counted from the first ever.
    at: u64,
    fit: f32,
    /// The level between a 1 and a 0, and how far a 1 is above it.
    middle: f32,
    height: f32,
    /// Bits after the sync word that are waited for.
    need: usize,
}

/// Listens at one speed.
#[derive(Clone, Debug)]
pub(crate) struct Ear {
    pub baud: u32,
    layout: Layout,
    /// Each bit of the sync word, less their mean, and what they add up to.
    pattern: Vec<f32>,
    power: f32,
    /// The filter at each of [`PLACES`] places between two samples.
    taps: Vec<Vec<f32>>,
    recent: VecDeque<f32>,
    /// Samples from one filtered value to the next, and to the coming one.
    step: f64,
    until: f64,
    values: VecDeque<f32>,
    /// Values so far.
    count: u64,
    best: Option<Start>,
    waiting: Vec<Start>,
}

impl Ear {
    pub fn new(baud: u32, rate: f64, layout: Layout) -> Self {
        let bit_of = |n: usize| layout.sync >> (layout.sync_bits - 1 - n) & 1 == 1;
        let signs = (0..layout.sync_bits).map(|n| if bit_of(n) { 1.0 } else { -1.0 });
        let mean = signs.clone().sum::<f32>() / layout.sync_bits as f32;
        let pattern: Vec<f32> = signs.map(|sign| sign - mean).collect();
        let kept = (layout.sync_bits + layout.most + 8) * STEPS;
        let bit = rate / f64::from(baud);
        let half = SPAN / 2.0 * bit;
        let count = (2.0 * half).ceil() as usize + 1;
        let taps = (0..=PLACES)
            .map(|place| {
                let mut taps: Vec<f64> = (0..count)
                    .map(|n| {
                        let t = n as f64 - place as f64 / PLACES as f64 - half;
                        if t.abs() >= half {
                            return 0.0;
                        }
                        let x = 2.0 * CUTOFF * t / bit;
                        let sinc = if x.abs() < 1.0e-9 {
                            1.0
                        } else {
                            (PI * x).sin() / (PI * x)
                        };
                        sinc * (0.54 + 0.46 * (PI * t / half).cos())
                    })
                    .collect();
                let sum: f64 = taps.iter().sum();
                taps.iter_mut().for_each(|tap| *tap /= sum);
                taps.into_iter().map(|tap| tap as f32).collect()
            })
            .collect();
        Self {
            baud,
            layout,
            power: pattern.iter().map(|x| x * x).sum(),
            pattern,
            taps,
            recent: vec![0.0; count].into(),
            step: bit / STEPS as f64,
            until: 0.0,
            values: vec![0.0; kept].into(),
            count: 0,
            best: None,
            waiting: Vec::new(),
        }
    }

    /// Take one sample. `read` gets the speed and the bits after a sync word.
    pub fn push(&mut self, sample: f32, read: &mut impl FnMut(u32, &[bool]) -> Next) {
        self.recent.pop_front();
        self.recent.push_back(sample);
        self.until -= 1.0;
        while self.until < 0.0 {
            // The value lies this far before the newest sample.
            let place = (-self.until * PLACES as f64).round() as usize;
            let taps = &self.taps[place.min(PLACES)];
            let (front, back) = self.recent.as_slices();
            let newest_first = back.iter().rev().chain(front.iter().rev());
            let value = newest_first.zip(taps).map(|(x, tap)| x * tap).sum();
            self.until += self.step;
            self.values.pop_front();
            self.values.push_back(value);
            self.count += 1;
            self.look();
            self.read(read);
        }
    }

    /// See whether a sync word ends at the newest value.
    fn look(&mut self) {
        let bits = self.layout.sync_bits;
        let end = self.values.len() - 1;
        let level = |bit: usize| self.values[end - (bits - 1 - bit) * STEPS];
        let (mut sum, mut squares, mut fit) = (0.0f32, 0.0f32, 0.0f32);
        for (bit, sign) in self.pattern.iter().enumerate() {
            let value = level(bit);
            sum += value;
            squares += value * value;
            fit += sign * value;
        }
        let bits = bits as f32;
        let mean = sum / bits;
        let height = fit / self.power;
        // A sync word with more ones than zeros is not around the middle.
        let ones = 1.0 - self.pattern.iter().fold(0.0f32, |all, x| all.max(*x));
        let middle = mean - height * ones;
        let spread = (squares - bits * mean * mean).max(1.0e-20).sqrt();
        let agree = fit.abs() / (spread * self.power.sqrt());
        let new = Start {
            at: self.count,
            fit: agree,
            middle,
            height,
            need: self.layout.header,
        };
        // The best place within a bit.
        if self.best.is_none_or(|best| new.fit > best.fit) && new.fit > self.layout.least {
            self.best = Some(new);
        } else if let Some(best) = self.best {
            if new.at - best.at >= STEPS as u64 {
                self.waiting.push(best);
                self.best = None;
            }
        }
    }

    /// Read the frames whose last bit has come.
    fn read(&mut self, read: &mut impl FnMut(u32, &[bool]) -> Next) {
        let mut n = 0;
        while let Some(&start) = self.waiting.get(n) {
            // Bits of what is after the sync word, with room for the clock.
            if self.count - start.at < ((start.need + 1) * STEPS) as u64 {
                n += 1;
                continue;
            }
            match read(self.baud, &self.bits(&start, start.need)) {
                Next::Need(bits) if bits > start.need && bits <= self.layout.most => {
                    self.waiting[n].need = bits;
                }
                _ => {
                    self.waiting.remove(n);
                }
            }
        }
    }

    /// The bits after a sync word, with the clock and the middle followed.
    fn bits(&self, start: &Start, count: usize) -> Vec<bool> {
        let last = self.values.len() - 1;
        let first = last as f32 - (self.count - start.at) as f32;
        let value = |at: f32| {
            let whole = (at as usize).min(last - 1);
            let part = (at - whole as f32).min(1.0);
            self.values[whole] * (1.0 - part) + self.values[whole + 1] * part
        };
        let steps = STEPS as f32;
        let (mut at, mut middle) = (first, start.middle);
        // One is above the middle, or below when the signal is upside down.
        let up = start.height.signum();
        let height = start.height.abs().max(1.0e-20);
        let mut before = value(at) - middle;
        (0..count)
            .map(|_| {
                at += steps;
                let now = value(at) - middle;
                if (now > 0.0) != (before > 0.0) {
                    // Halfway between them the level is in the middle.
                    let half = value(at - steps / 2.0) - middle;
                    let late = (half * now.signum() / height).clamp(-1.0, 1.0);
                    at -= 0.04 * steps * late;
                }
                let off = now - height * now.signum();
                middle += 0.02 * off.clamp(-height, height);
                before = now;
                now * up > 0.0
            })
            .collect()
    }
}
