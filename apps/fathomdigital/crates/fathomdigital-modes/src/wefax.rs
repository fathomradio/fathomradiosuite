//! Weather fax: charts as shades of gray, line by line.
//!
//! Written from the Manual on the Global Telecommunication System, WMO-No. 386,
//! volume I (2009), part III, section 5: the index of cooperation, the line
//! rates, the selection tone, the phasing signal, the stop signal and the tones
//! of frequency modulation: 400 Hz to each side on short wave, and 150 Hz on long
//! wave.
//!
//! A chart begins with 300 or 675 Hz of black and white, which says how dense
//! its lines are. Then for 30 s each line is black with a white pulse at its
//! start. That gives the line rate, the left edge, how far the two clocks are
//! apart, and which tones are black and white. It ends with 450 Hz.

use std::collections::VecDeque;
use std::f64::consts::{PI, TAU};

use fathomdigital_core::{ModeError, SampleRate};
use fathomdigital_dsp::{lowpass_taps, Complex32};

pub const BLACK_HZ: f64 = 1_500.0;
pub const WHITE_HZ: f64 = 2_300.0;
const MIDDLE_HZ: f64 = 1_900.0;
const SWING_HZ: f64 = 400.0;
/// On long wave black and white are only this far from the middle.
const NARROW_HZ: f64 = 150.0;
/// The side tones of the 675 Hz signal still have to come through.
const REACH_HZ: f64 = 850.0;
/// Everything is worked out at about this rate.
const WORK_HZ: u32 = 4_000;
/// A control tone is looked for in blocks of this length.
const BLOCK_S: f64 = 0.1;
/// It is there when most of so many blocks have it.
const BLOCKS: usize = 20;
const MOST: usize = 14;
/// Share of the changes that are one tone. A square wave has 0.81.
const TONE: f64 = 0.4;
/// Phasing is looked for in so much audio at once.
const PHASING_S: f64 = 5.0;
/// No chart has more rows for its width.
const LONGEST: usize = 4;

/// How dense the lines of a chart are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Density {
    /// Index of cooperation 576.
    Ioc576,
    /// Index of cooperation 288.
    Ioc288,
}

impl Density {
    #[must_use]
    pub fn ioc(self) -> u32 {
        match self {
            Self::Ioc576 => 576,
            Self::Ioc288 => 288,
        }
    }

    #[must_use]
    pub fn of(ioc: u32) -> Option<Self> {
        [Self::Ioc576, Self::Ioc288]
            .into_iter()
            .find(|d| d.ioc() == ioc)
    }

    /// Points in a line, so that they are as wide as the lines are apart.
    #[must_use]
    pub fn width(self) -> usize {
        (PI * f64::from(self.ioc())).round() as usize
    }

    fn tone_hz(self) -> f64 {
        match self {
            Self::Ioc576 => 300.0,
            Self::Ioc288 => 675.0,
        }
    }
}

const STOP_HZ: f64 = 450.0;

/// Lines a minute.
pub const RATES: [u32; 4] = [240, 120, 90, 60];

/// Why a chart ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Its stop tone came.
    Stop,
    /// Another chart began.
    Next,
    /// The operator ended it, or the audio did.
    Asked,
    /// It was longer than any chart is.
    TooLong,
}

/// What happens to a chart. `id` names it.
#[derive(Clone, Debug, PartialEq)]
pub enum FaxEvent {
    /// A control tone or phasing is heard, and a chart may follow.
    Waiting,
    Started {
        id: u32,
        density: Density,
        lpm: u32,
        /// It began with its phasing. Otherwise its left edge is not known.
        phased: bool,
        /// How far the sender's clock is off, in parts per million.
        clock_ppm: f64,
        /// How much too high its tones are.
        off_hz: f64,
        /// The time since its first line.
        ago_s: f64,
    },
    /// Rows from `first` on, from 0 for black to 255 for white.
    Rows {
        id: u32,
        first: usize,
        gray: Vec<u8>,
    },
    /// It has `rows` rows. More that were painted belong to the stop tone.
    Done { id: u32, rows: usize, end: End },
}

/// A tone found in black and white, by share of the changes.
#[derive(Default)]
struct Tones {
    blocks: VecDeque<[bool; 3]>,
}

/// The phasing signal while it lasts.
struct Phasing {
    lpm: u32,
    /// Share of the line that is white.
    white: f64,
    /// Start of the first line, and samples in one.
    start: f64,
    line: f64,
    /// The next line to look at, and how many before it did not match.
    next: usize,
    missed: usize,
    /// Number and measured start of each line.
    edges: Vec<(f64, f64)>,
    /// Turns while black and while white.
    black: Complex64,
    white_turn: Complex64,
}

type Complex64 = [f64; 2];

struct Drawing {
    id: u32,
    start: f64,
    line: f64,
    width: usize,
    rows: usize,
    black_hz: f64,
    white_hz: f64,
}

/// Finds and paints charts.
pub struct FaxReceiver {
    input: Option<u32>,
    /// Of the values below, a second.
    rate: f64,
    every: usize,
    taps: Vec<f32>,
    turn: f64,
    history: VecDeque<Complex32>,
    count: usize,
    last: Complex32,
    /// How each value turned from the one before it: its angle is the tone,
    /// and its size the power. With the number of the first.
    turns: VecDeque<Complex32>,
    first: u64,
    tones: Tones,
    density: Option<Density>,
    /// The phasing seen a second ago: rate, start of a line, times seen.
    seen: Option<(u32, f64, u32)>,
    phasing: Option<Phasing>,
    drawing: Option<Drawing>,
    id: u32,
}

impl Default for FaxReceiver {
    fn default() -> Self {
        Self::new()
    }
}

impl FaxReceiver {
    #[must_use]
    pub fn new() -> Self {
        Self {
            input: None,
            rate: 0.0,
            every: 1,
            taps: Vec::new(),
            turn: 0.0,
            history: VecDeque::new(),
            count: 0,
            last: Complex32::default(),
            turns: VecDeque::new(),
            first: 0,
            tones: Tones::default(),
            density: None,
            seen: None,
            phasing: None,
            drawing: None,
            id: 0,
        }
    }

    /// Forget the audio, as after a retune. A chart under way ends here.
    pub fn reset(&mut self, out: &mut Vec<FaxEvent>) {
        self.stop(out);
        self.input = None;
    }

    /// Start painting now, in the middle of a chart. The left edge is wherever
    /// the line is.
    pub fn start(&mut self, density: Density, lpm: u32, out: &mut Vec<FaxEvent>) -> bool {
        if self.input.is_none() || !RATES.contains(&lpm) {
            return false;
        }
        self.stop(out);
        let line = 60.0 * self.rate / f64::from(lpm);
        let hz = (BLACK_HZ, WHITE_HZ);
        self.draw(density, lpm, self.end() as f64, line, hz, false, out);
        true
    }

    /// End the chart under way.
    pub fn stop(&mut self, out: &mut Vec<FaxEvent>) {
        self.finish(End::Asked, None, out);
        self.phasing = None;
        self.density = None;
        self.seen = None;
    }

    #[must_use]
    pub fn is_painting(&self) -> bool {
        self.drawing.is_some()
    }

    fn end(&self) -> u64 {
        self.first + self.turns.len() as u64
    }

    fn begin(&mut self, rate: SampleRate) -> Result<(), ModeError> {
        if rate.hz() < 6_000 {
            return Err(ModeError::SampleRate {
                expected: 6_000,
                got: rate.hz(),
            });
        }
        let hz = f64::from(rate.hz());
        self.every = (rate.hz() / WORK_HZ).max(1) as usize;
        self.rate = hz / self.every as f64;
        let edge = (REACH_HZ + 250.0) / hz;
        let len = (3.3 * hz / 600.0).ceil() as usize | 1;
        self.taps =
            lowpass_taps(edge as f32, len).map_err(|e| ModeError::Message(e.to_string()))?;
        self.history = VecDeque::from(vec![Complex32::default(); len]);
        self.turns.clear();
        self.first = 0;
        self.count = 0;
        self.tones = Tones::default();
        self.input = Some(rate.hz());
        Ok(())
    }

    /// Read `samples`.
    ///
    /// # Errors
    ///
    /// The rate is too low.
    pub fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<FaxEvent>,
    ) -> Result<(), ModeError> {
        if self.input != Some(rate.hz()) {
            self.reset(out);
            self.begin(rate)?;
        }
        let step = TAU * MIDDLE_HZ / f64::from(rate.hz());
        for &sample in samples {
            let (sin, cos) = self.turn.sin_cos();
            self.turn = (self.turn + step) % TAU;
            self.history.pop_front();
            self.history
                .push_back(Complex32::new(sample * cos as f32, -sample * sin as f32));
            self.count += 1;
            if self.count < self.every {
                continue;
            }
            self.count = 0;
            let now = self
                .taps
                .iter()
                .zip(&self.history)
                .fold(Complex32::default(), |sum, (t, z)| sum + z * t);
            self.turns.push_back(now * self.last.conj());
            self.last = now;
            self.look(out);
        }
        Ok(())
    }

    /// One more value is there.
    fn look(&mut self, out: &mut Vec<FaxEvent>) {
        let block = (BLOCK_S * self.rate) as u64;
        if self.end().is_multiple_of(block) && self.turns.len() as u64 >= block {
            self.control(block as usize, out);
        }
        if self.phasing.is_some() {
            self.follow(out);
        } else if self.drawing.is_none() && self.end().is_multiple_of(self.rate as u64) {
            self.find(out);
        }
        self.paint(out);
        // The phasing is looked at once more from its start.
        let kept = (8.0 * self.rate) as usize;
        while self.turns.len() > kept {
            self.turns.pop_front();
            self.first += 1;
        }
    }

    /// The tone of a value: -1 is black, 1 is white.
    fn level(&self, turn: Complex32) -> f64 {
        let hz = f64::from(turn.arg()) * self.rate / TAU;
        (hz / SWING_HZ).clamp(-1.5, 1.5)
    }

    /// Look for the control tones in the newest block.
    fn control(&mut self, block: usize, out: &mut Vec<FaxEvent>) {
        let levels: Vec<f64> = self
            .turns
            .range(self.turns.len() - block..)
            .map(|t| self.level(*t))
            .collect();
        let mean = levels.iter().sum::<f64>() / block as f64;
        let power = levels.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / block as f64;
        let share = |hz: f64| -> f64 {
            // They may be off by 1 percent.
            [0.993, 1.0, 1.007]
                .map(|part| {
                    let step = TAU * hz * part / self.rate;
                    let sum = levels.iter().enumerate().fold([0.0; 2], |s, (n, v)| {
                        let (sin, cos) = (step * n as f64).sin_cos();
                        [s[0] + (v - mean) * cos, s[1] + (v - mean) * sin]
                    });
                    2.0 * (sum[0].powi(2) + sum[1].powi(2)) / (block as f64).powi(2)
                })
                .into_iter()
                .fold(0.0, f64::max)
                / power.max(1e-9)
        };
        // Noise has as much power as a clear signal, but no tone.
        let there = [
            Density::Ioc576.tone_hz(),
            Density::Ioc288.tone_hz(),
            STOP_HZ,
        ]
        .map(|hz| power > 0.1 && share(hz) > TONE);
        let blocks = &mut self.tones.blocks;
        blocks.push_back(there);
        if blocks.len() > BLOCKS {
            blocks.pop_front();
        }
        let found = (0..3).find(|n| blocks.iter().filter(|b| b[*n]).count() >= MOST);
        let Some(tone) = found else {
            return;
        };
        let since = blocks.iter().position(|b| b[tone]).unwrap_or_default();
        let ago = (blocks.len() - since) * block;
        blocks.clear();
        // The filter is late by half its length.
        let from = self.end() as f64 - ago as f64;
        if tone == 2 {
            self.finish(End::Stop, Some(from), out);
            self.density = None;
        } else {
            self.finish(End::Next, Some(from), out);
            if self.density.is_none() {
                out.push(FaxEvent::Waiting);
            }
            self.density = Some([Density::Ioc576, Density::Ioc288][tone]);
        }
        self.phasing = None;
        self.seen = None;
    }

    /// Look for lines that are all the same: black with a white start.
    fn find(&mut self, out: &mut Vec<FaxEvent>) {
        let size = (PHASING_S * self.rate) as usize;
        if self.turns.len() < size {
            return;
        }
        let from = self.turns.len() - size;
        let levels: Vec<f64> = self
            .turns
            .range(from..)
            .map(|t| self.level(*t).clamp(-1.0, 1.0))
            .collect();
        let mean = levels.iter().sum::<f64>() / size as f64;
        let power = levels.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / size as f64;
        const BINS: usize = 200;
        let folded = RATES.map(|lpm| {
            let line = 60.0 * self.rate / f64::from(lpm);
            let mut bins = [(0.0, 0.0); BINS];
            for (n, v) in levels.iter().enumerate() {
                let bin = &mut bins[(n as f64 / line).fract().mul_add(BINS as f64, 0.0) as usize];
                bin.0 += v;
                bin.1 += 1.0;
            }
            let bins = bins.map(|(sum, count)| sum / f64::max(count, 1.0));
            let spread = bins.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / BINS as f64;
            (lpm, line, bins, spread / power.max(1e-9))
        });
        let most = folded.iter().map(|f| f.3).fold(0.0, f64::max);
        let clear = folded.iter().find(|f| f.3 > 0.9 * most);
        let phasing = clear.filter(|f| f.3 > 0.4 && power > 0.02).and_then(|f| {
            let (lpm, line, bins, _) = f;
            // One run of white, and all else black.
            let top = bins.iter().copied().fold(f64::MIN, f64::max);
            let low = bins.iter().copied().fold(f64::MAX, f64::min);
            let middle = f64::midpoint(top, low);
            let white = |n: usize| bins[n % BINS] > middle;
            let starts: Vec<usize> = (0..BINS)
                .filter(|n| !white(n + BINS - 1) && white(*n))
                .collect();
            let count = (0..BINS).filter(|n| white(*n)).count();
            // Edges are blurred. All else is close to one of two levels.
            let near = |v: &&f64| (*v - top).abs().min((*v - low).abs()) < 0.2 * (top - low);
            let flat = bins.iter().filter(near).count();
            let good = starts.len() == 1
                && (BINS / 40..=BINS * 3 / 5).contains(&count)
                && flat > BINS * 9 / 10
                && top - low > if self.density.is_some() { 0.5 } else { 0.8 };
            good.then(|| {
                let at = self.first as f64 + from as f64;
                let start = at + starts[0] as f64 / BINS as f64 * line;
                (*lpm, *line, start, count as f64 / BINS as f64)
            })
        });
        let Some((lpm, line, start, white)) = phasing else {
            self.seen = None;
            return;
        };
        let times = match self.seen {
            Some((old, before, times)) if old == lpm => {
                let off = ((start - before) / line).fract();
                let off = off.min(1.0 - off);
                if off < 0.02 {
                    times + 1
                } else {
                    1
                }
            }
            _ => 1,
        };
        self.seen = Some((lpm, start, times));
        if times < 3 {
            return;
        }
        if self.density.is_none() {
            out.push(FaxEvent::Waiting);
        }
        self.phasing = Some(Phasing {
            lpm,
            white,
            start,
            line,
            next: 0,
            missed: 0,
            edges: Vec::new(),
            black: [0.0; 2],
            white_turn: [0.0; 2],
        });
    }

    fn sum(&self, from: f64, to: f64, mut take: impl FnMut(Complex32)) {
        let from = (from - self.first as f64).max(0.0) as usize;
        let to = ((to - self.first as f64).max(0.0) as usize).min(self.turns.len());
        if from < to {
            self.turns.range(from..to).for_each(|t| take(*t));
        }
    }

    /// Go along with the phasing until the chart begins.
    fn follow(&mut self, out: &mut Vec<FaxEvent>) {
        let Some(mut p) = self.phasing.take() else {
            return;
        };
        let at = p.start + p.next as f64 * p.line;
        let around = 0.4 * p.white.min(0.2) * p.line;
        if (self.end() as f64) < at + p.line {
            self.phasing = Some(p);
            return;
        }
        let edge = p.white * p.line;
        let (mut sum, mut count) = (0.0, 0.0);
        let mut like = |white: bool, from: f64, to: f64| {
            self.sum(at + from, at + to, |t| {
                let level = self.level(t).clamp(-1.0, 1.0);
                sum += if white { level } else { -level };
                count += 1.0;
            });
        };
        // Each half says as much as the other, however short the pulse is.
        like(true, 0.2 * edge, 0.8 * edge);
        let of_white = sum / f64::max(count, 1.0);
        (sum, count) = (0.0, 0.0);
        let mut like = |from: f64, to: f64| {
            self.sum(at + from, at + to, |t| {
                sum -= self.level(t).clamp(-1.0, 1.0);
                count += 1.0;
            });
        };
        like(edge + 0.02 * p.line, 0.98 * p.line);
        let of_black = sum / f64::max(count, 1.0);
        if of_white > 0.2 && of_black > 0.3 {
            // The time that is white around the edge says where it is.
            let (mut white, mut all) = (0.0, 0.0);
            self.sum(at - around, at + around, |t| {
                white += (self.level(t).clamp(-1.0, 1.0) + of_black) / (of_white + of_black);
                all += 1.0;
            });
            let off = around - 2.0 * around * white / f64::max(all, 1.0);
            p.edges.push((p.next as f64, at + off));
            let add = |to: &mut Complex64, from: f64, till: f64| {
                self.sum(at + from, at + till, |t| {
                    to[0] += f64::from(t.re);
                    to[1] += f64::from(t.im);
                });
            };
            add(&mut p.white_turn, 0.2 * edge, 0.8 * edge);
            add(&mut p.black, edge + 0.02 * p.line, 0.98 * p.line);
            // The next lines are looked for where this one was, more or less.
            p.start += off / 2.0;
            p.missed = 0;
            p.next += 1;
            self.phasing = Some(p);
            return;
        }
        p.missed += 1;
        p.next += 1;
        if p.missed < 3 {
            self.phasing = Some(p);
            return;
        }
        // The chart began with the first line that was no phasing.
        self.seen = None;
        if p.edges.len() < 3 {
            return;
        }
        let first = (p.next - p.missed) as f64;
        let (start, line) = straight(&p.edges, p.line, self.rate);
        let hz = |turn: Complex64| turn[1].atan2(turn[0]) * self.rate / TAU;
        let (mut black, mut white) = (hz(p.black), hz(p.white_turn));
        let swing = (white - black) / 2.0;
        let narrow = (NARROW_HZ - 50.0..=NARROW_HZ + 50.0).contains(&swing)
            && (f64::midpoint(black, white)).abs() < 100.0;
        let wide = (black + SWING_HZ).abs() <= 200.0 && (white - SWING_HZ).abs() <= 200.0;
        if !(narrow || wide) {
            (black, white) = (-SWING_HZ, SWING_HZ);
        }
        let density = self.density.take().unwrap_or(Density::Ioc576);
        self.draw(
            density,
            p.lpm,
            start + first * line,
            line,
            (MIDDLE_HZ + black, MIDDLE_HZ + white),
            true,
            out,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        density: Density,
        lpm: u32,
        start: f64,
        line: f64,
        (black_hz, white_hz): (f64, f64),
        phased: bool,
        out: &mut Vec<FaxEvent>,
    ) {
        self.id += 1;
        self.phasing = None;
        self.seen = None;
        self.density = None;
        let nominal = 60.0 * self.rate / f64::from(lpm);
        out.push(FaxEvent::Started {
            id: self.id,
            density,
            lpm,
            phased,
            clock_ppm: 1e6 * (nominal / line - 1.0),
            off_hz: f64::midpoint(black_hz, white_hz) - MIDDLE_HZ,
            ago_s: (self.end() as f64 - start) / self.rate,
        });
        self.drawing = Some(Drawing {
            id: self.id,
            start,
            line,
            width: density.width(),
            rows: 0,
            black_hz,
            white_hz,
        });
    }

    /// Paint the lines that are whole now.
    fn paint(&mut self, out: &mut Vec<FaxEvent>) {
        while let Some(d) = &self.drawing {
            let from = d.start + d.rows as f64 * d.line - self.first as f64;
            if (self.turns.len() as f64) < from + d.line + 1.0 {
                return;
            }
            let wide = d.line / d.width as f64;
            let gray = (0..d.width)
                .map(|x| {
                    // The mean over the point, or between two values.
                    let middle = from + (x as f64 + 0.5) * wide - 0.5;
                    let half = (wide / 2.0).max(0.5);
                    let (a, b) = (middle - half + 0.5, middle + half + 0.5);
                    let mut sum = [0.0; 2];
                    let mut n = a.floor();
                    while n < b {
                        let share = (n + 1.0).min(b) - n.max(a);
                        if let Some(t) = (n >= 0.0).then(|| self.turns.get(n as usize)).flatten() {
                            sum[0] += share * f64::from(t.re);
                            sum[1] += share * f64::from(t.im);
                        }
                        n += 1.0;
                    }
                    let hz = MIDDLE_HZ + sum[1].atan2(sum[0]) * self.rate / TAU;
                    let light = (hz - d.black_hz) / (d.white_hz - d.black_hz);
                    (255.0 * light).round().clamp(0.0, 255.0) as u8
                })
                .collect();
            let (id, first) = (d.id, d.rows);
            let too_long = d.rows + 1 >= LONGEST * d.width;
            if let Some(d) = &mut self.drawing {
                d.rows += 1;
            }
            out.push(FaxEvent::Rows { id, first, gray });
            if too_long {
                self.finish(End::TooLong, None, out);
            }
        }
    }

    /// The chart is over. Rows after `from` are none of it.
    fn finish(&mut self, end: End, from: Option<f64>, out: &mut Vec<FaxEvent>) {
        if let Some(d) = self.drawing.take() {
            let rows = from.map_or(d.rows, |from| {
                (((from - d.start) / d.line).max(0.0).floor() as usize).min(d.rows)
            });
            out.push(FaxEvent::Done {
                id: d.id,
                rows,
                end,
            });
        }
    }
}

/// The start of line 0 and the length of a line, by the measured starts.
fn straight(edges: &[(f64, f64)], line: f64, rate: f64) -> (f64, f64) {
    // Noise moves some of them far off, and the first may be cut. The usual
    // length of a line is tried first, then ones that are more and more off.
    let mut best: Vec<(f64, f64)> = Vec::new();
    for off in [0.0, -0.5, 0.5, -1.0, 1.0, -1.5, 1.5, -2.0, 2.0, -2.5, 2.5] {
        let line = line * (1.0 + off / 1e3);
        let mut places: Vec<f64> = edges.iter().map(|e| e.1 - e.0 * line).collect();
        places.sort_unstable_by(f64::total_cmp);
        let usual = places[places.len() / 2];
        let near = |e: &&(f64, f64)| (e.1 - e.0 * line - usual).abs() < 0.015 * line;
        let fits: Vec<_> = edges.iter().filter(near).copied().collect();
        // Others have to fit clearly better.
        if fits.len() * 10 > best.len() * 13 {
            best = fits;
        }
    }
    let edges = best;
    let count = edges.len() as f64;
    let mean = |of: &dyn Fn(&(f64, f64)) -> f64| edges.iter().map(of).sum::<f64>() / count;
    let (n, at) = (mean(&|e| e.0), mean(&|e| e.1));
    let along = mean(&|e| (e.0 - n) * (e.1 - at));
    let across = mean(&|e| (e.0 - n).powi(2));
    let long = edges.last().map_or(0.0, |e| e.0) - edges[0].0;
    let measured = along / across.max(1e-9);
    // A few lines do not say it well, and no clock is off by so much.
    let sure = long * line > 8.0 * rate && (measured / line - 1.0).abs() < 0.003;
    let line = if sure { measured } else { line };
    (at - n * line, line)
}

/// A chart in shades of gray.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chart {
    pub width: usize,
    pub gray: Vec<u8>,
}

/// How a test signal is sent.
#[derive(Clone, Copy, Debug)]
pub struct Sending {
    pub density: Density,
    pub lpm: u32,
    /// The phasing is white for half of each line, not for 5 percent.
    pub half: bool,
    /// Black and white are as close as on long wave.
    pub narrow: bool,
}

/// Make audio of a chart, with all control signals. Only for tests and test
/// signals.
pub fn simulate(chart: &Chart, sending: Sending, rate: SampleRate, pcm: &mut Vec<f32>) {
    let hz = f64::from(rate.hz());
    let swing = if sending.narrow { NARROW_HZ } else { SWING_HZ };
    let mut phase = 0.0f64;
    let mut play = |seconds: f64, level: &dyn Fn(f64) -> f64| {
        for n in 0..(seconds * hz).round() as usize {
            let tone = MIDDLE_HZ + swing * (2.0 * level(n as f64 / hz) - 1.0);
            phase = (phase + TAU * tone / hz) % TAU;
            pcm.push((0.8 * phase.sin()) as f32);
        }
    };
    let square = |hz: f64| move |t: f64| if (t * hz).fract() < 0.5 { 1.0 } else { 0.0 };
    let line = 60.0 / f64::from(sending.lpm);
    let white = if sending.half { 0.5 } else { 0.05 };
    play(5.0, &square(sending.density.tone_hz()));
    play(30.0, &|t| {
        if (t / line).fract() < white {
            1.0
        } else {
            0.0
        }
    });
    for row in chart.gray.chunks(chart.width) {
        play(line, &|t| {
            let x = ((t / line * row.len() as f64) as usize).min(row.len() - 1);
            f64::from(row[x]) / 255.0
        });
    }
    play(5.0, &square(STOP_HZ));
    play(10.0, &|_| 0.0);
}

/// A made-up chart: a frame, a slope of gray, circles like isobars, and a
/// diagonal that shows any slant.
#[must_use]
pub fn test_chart(density: Density, rows: usize) -> Chart {
    let width = density.width();
    let mut gray = vec![255; width * rows];
    let dead = width * 9 / 200;
    for y in 0..rows {
        for x in dead..width {
            let (across, down) = (x as f64 / width as f64, y as f64 / width as f64);
            let far = ((across - 0.55).powi(2) + (down - 0.12).powi(2)).sqrt();
            let line = 2.5 / 576.0;
            // Not in the first rows, where black lines look like phasing.
            let border = y >= 6 && (x < dead + 6 || x + 6 > width || y < 10 || y + 4 > rows);
            let slope = (12..40).contains(&y);
            gray[y * width + x] = if border {
                0
            } else if slope {
                (255.0 * across) as u8
            } else if (far % 0.05) < line || (across - down - 0.1).abs() < line {
                0
            } else {
                255
            };
        }
    }
    Chart { width, gray }
}

#[cfg(test)]
mod tests;
