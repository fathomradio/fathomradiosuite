//! Pictures out of audio, line by line.

use std::collections::VecDeque;
use std::f64::consts::TAU;

use fathomdigital_core::{ModeError, SampleRate};
use fathomdigital_dsp::{lowpass_taps, Complex32};

use super::header::HeaderFinder;
use super::pulses::{Found, PulseFinder};
use super::start::StartFinder;
use super::{
    joined, tone_power, Paint, Part, Picture, SstvMode, BLACK_HZ, PHASING, SYNC_HZ, WHITE_HZ,
};

/// Everything is worked out at about this rate.
const WORK_HZ: u32 = 11_000;
/// Audio that is kept in case a picture turns out to have started.
const KEPT_S: f64 = 11.0;
/// The middle of all tones, and how far they reach.
const MIDDLE_HZ: f64 = 1_850.0;
const REACH_HZ: f64 = 650.0;
/// A pulse is there when this share of its power is one tone.
const PULSE: f64 = 0.35;
/// A picture is over when so much time has no pulses.
const GONE_S: f64 = 8.0;
/// A phasing line is white when its scan is as much one tone as this share of
/// its pulse.
const WHITE: f64 = 0.6;
/// A clock may be off by this much.
const DRIFT: f64 = 0.002;

/// What happens to a picture. `id` names it.
#[derive(Clone, Debug, PartialEq)]
pub enum PictureEvent {
    Started {
        id: u32,
        mode: SstvMode,
        /// It began with a header. Otherwise its top is missing.
        header: bool,
        /// How much too high its tones are.
        off_hz: f64,
        /// The time since its first line.
        ago_s: f64,
    },
    /// Rows from `first` on, as red, green and blue.
    Rows { id: u32, first: usize, rgb: Vec<u8> },
    /// All of it once more, now that its slant is known.
    Done {
        id: u32,
        picture: Picture,
        /// Rows that came.
        rows: usize,
        /// How far the sender's clock is off, in parts per million.
        clock_ppm: f64,
        off_hz: f64,
    },
    /// It was no picture.
    Dropped { id: u32 },
}

/// Lowers the rate of audio.
struct Slower {
    taps: Vec<f32>,
    history: VecDeque<f32>,
    every: usize,
    phase: usize,
}

impl Slower {
    fn new(rate: u32, every: usize) -> Result<Self, ModeError> {
        let out = f64::from(rate) / every as f64;
        let edge = 3_500.0f64.min(out * 0.42);
        let taps = if every == 1 {
            vec![1.0]
        } else {
            let wide = (out - edge - edge).max(500.0);
            let len = (3.3 * f64::from(rate) / wide).ceil() as usize | 1;
            taps((edge + wide / 2.0) / f64::from(rate), len)?
        };
        Ok(Self {
            history: VecDeque::from(vec![0.0; taps.len()]),
            taps,
            every,
            phase: 0,
        })
    }

    fn push(&mut self, sample: f32) -> Option<f32> {
        self.history.pop_front();
        self.history.push_back(sample);
        self.phase += 1;
        if self.phase < self.every {
            return None;
        }
        self.phase = 0;
        Some(
            self.taps
                .iter()
                .zip(&self.history)
                .map(|(t, s)| t * s)
                .sum(),
        )
    }
}

fn taps(cutoff: f64, len: usize) -> Result<Vec<f32>, ModeError> {
    lowpass_taps(cutoff as f32, len).map_err(|e| ModeError::Message(e.to_string()))
}

/// Finds and paints pictures.
pub struct SstvReceiver {
    input: Option<u32>,
    rate: f64,
    slower: Option<Slower>,
    /// The newest audio, and the number of its first sample.
    audio: VecDeque<f32>,
    first: u64,
    headers: Option<HeaderFinder>,
    starts: Option<StartFinder>,
    pulses: Option<PulseFinder>,
    drawing: Option<Drawing>,
    id: u32,
}

impl Default for SstvReceiver {
    fn default() -> Self {
        Self::new()
    }
}

impl SstvReceiver {
    #[must_use]
    pub fn new() -> Self {
        Self {
            input: None,
            rate: 0.0,
            slower: None,
            audio: VecDeque::new(),
            first: 0,
            headers: None,
            starts: None,
            pulses: None,
            drawing: None,
            id: 0,
        }
    }

    /// Forget the audio, as after a retune. A picture under way ends here.
    pub fn reset(&mut self, out: &mut Vec<PictureEvent>) {
        if let Some(drawing) = self.drawing.take() {
            drawing.finish(out);
        }
        self.input = None;
    }

    /// A picture is being painted.
    #[must_use]
    pub fn is_painting(&self) -> bool {
        self.drawing.is_some()
    }

    fn begin(&mut self, rate: SampleRate) -> Result<(), ModeError> {
        if rate.hz() < 8_000 {
            return Err(ModeError::SampleRate {
                expected: 8_000,
                got: rate.hz(),
            });
        }
        let every = (rate.hz() / WORK_HZ).max(1) as usize;
        self.rate = f64::from(rate.hz()) / every as f64;
        self.slower = Some(Slower::new(rate.hz(), every)?);
        self.audio.clear();
        self.first = 0;
        self.headers = Some(HeaderFinder::new(self.rate));
        self.starts = Some(StartFinder::new(self.rate));
        self.pulses = Some(PulseFinder::new(self.rate));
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
        out: &mut Vec<PictureEvent>,
    ) -> Result<(), ModeError> {
        if self.input != Some(rate.hz()) {
            self.reset(out);
            self.begin(rate)?;
        }
        for &sample in samples {
            let slow = self.slower.as_mut().and_then(|slower| slower.push(sample));
            if let Some(sample) = slow {
                self.take(sample, out)?;
            }
        }
        Ok(())
    }

    fn take(&mut self, sample: f32, out: &mut Vec<PictureEvent>) -> Result<(), ModeError> {
        self.audio.push_back(sample);
        if self.audio.len() as f64 > KEPT_S * self.rate {
            self.audio.pop_front();
            self.first += 1;
        }
        let now = self.first + self.audio.len() as u64;
        if let Some(found) = self.starts.as_mut().and_then(|s| s.push(sample)) {
            if let Some(drawing) = self.drawing.take() {
                drawing.finish(out);
            }
            return self.draw(SstvMode::Fax480, found.at, found.off_hz, true, out);
        }
        if let Some(found) = self.headers.as_mut().and_then(|h| h.push(sample)) {
            let mode = SstvMode::ALL
                .into_iter()
                .find(|m| m.code() == Some(found.code));
            if let Some(mode) = mode {
                if let Some(drawing) = self.drawing.take() {
                    drawing.finish(out);
                }
                let start = found.end + mode.first_ms() / 1_000.0 * self.rate;
                self.draw(mode, start, found.off_hz, true, out)?;
                return Ok(());
            }
        }
        if let Some(drawing) = &mut self.drawing {
            if drawing.push(sample, out) {
                if let Some(drawing) = self.drawing.take() {
                    drawing.finish(out);
                }
                if let Some(pulses) = &mut self.pulses {
                    pulses.reset(now);
                }
            }
            return Ok(());
        }
        let waiting = self.starts.as_ref().is_some_and(StartFinder::is_waiting);
        let found = self.pulses.as_mut().and_then(|p| p.push(sample));
        if let Some(mut found) = found.filter(|_| !waiting) {
            found.off_hz = self.sharpened(&found);
            let line = found.mode.line_ms() / 1_000.0 * self.rate;
            let (sync_ms, _) = found.mode.sync();
            let mut start = found.sync - sync_ms / 1_000.0 * self.rate;
            while start < self.first as f64 {
                start += line;
            }
            if found.mode == SstvMode::Robot36 && self.starts_odd(start, line, found.off_hz) {
                start += line;
            }
            self.draw(found.mode, start, found.off_hz, false, out)?;
        }
        Ok(())
    }

    /// How far the tones are off, by the power of the pulses so far.
    fn sharpened(&self, found: &Found) -> f64 {
        let audio: Vec<f32> = self.audio.iter().copied().collect();
        let line = found.mode.line_ms() / 1_000.0 * self.rate;
        let long = found.mode.sync().1 / 1_000.0 * self.rate;
        let power = |off_hz: f64| -> f64 {
            let starts = (0..).map(|n| found.sync + f64::from(n) * line - self.first as f64);
            starts
                .take_while(|at| at + long < audio.len() as f64)
                .filter(|at| *at >= 0.0)
                .map(|at| &audio[at as usize..(at + long) as usize])
                .map(|pulse| tone_power(pulse, self.rate, SYNC_HZ + off_hz))
                .sum()
        };
        let tries = (-60..=60).map(|n| found.off_hz + 5.0 * f64::from(n));
        tries
            .map(|off| (power(off), off))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(found.off_hz, |(_, off)| off)
    }

    /// Whether the line at `start` is one of the lines with blue. Those have
    /// a white pulse between their scans, and the others a black one.
    fn starts_odd(&self, start: f64, line: f64, off_hz: f64) -> bool {
        let audio: Vec<f32> = self.audio.iter().copied().collect();
        let ms = self.rate / 1_000.0;
        let mut odd = 0.0;
        for n in 0.. {
            let from = start + n as f64 * line + 100.5 * ms - self.first as f64;
            let range = from.max(0.0) as usize..(from + 3.5 * ms).max(0.0) as usize;
            let Some(part) = audio.get(range) else {
                break;
            };
            let more = tone_power(part, self.rate, WHITE_HZ + off_hz)
                - tone_power(part, self.rate, BLACK_HZ + off_hz);
            odd += if n % 2 == 0 { more } else { -more };
        }
        odd > 0.0
    }

    /// Paint a picture whose first line starts at `start`.
    fn draw(
        &mut self,
        mode: SstvMode,
        start: f64,
        off_hz: f64,
        header: bool,
        out: &mut Vec<PictureEvent>,
    ) -> Result<(), ModeError> {
        self.id += 1;
        let now = self.first + self.audio.len() as u64;
        out.push(PictureEvent::Started {
            id: self.id,
            mode,
            header,
            off_hz,
            ago_s: (now as f64 - start) / self.rate,
        });
        let mut drawing = Drawing::new(self.id, mode, self.rate, off_hz)?;
        drawing.phasing = mode == SstvMode::Fax480;
        drawing.header = header;
        // From a little before, for the filter and a clock that is off.
        let from = ((start - 0.05 * self.rate) as u64).max(self.first);
        drawing.start = start - from as f64;
        let mut over = false;
        for n in from..now {
            let sample = self.audio[(n - self.first) as usize];
            over = over || drawing.push(sample, out);
        }
        self.drawing = Some(drawing);
        Ok(())
    }
}

/// A picture under way.
struct Drawing {
    id: u32,
    mode: SstvMode,
    rate: f64,
    off_hz: f64,
    mixer: (f64, f64),
    taps: Vec<f32>,
    history: VecDeque<Complex32>,
    /// The audio with [`MIDDLE_HZ`] at zero, late by half the filter.
    signal: Vec<Complex32>,
    /// Where the first line starts, in samples of `signal`, and how long one
    /// is.
    start: f64,
    line: f64,
    /// Where each line's pulse was, less where it is in the line, how clear
    /// it was, and its tone.
    pulses: Vec<(f64, f64, f64)>,
    painted: usize,
    /// The first lines may be phasing lines. Nothing is painted before that
    /// is known.
    phasing: bool,
    /// It was heard from its beginning.
    header: bool,
}

impl Drawing {
    fn new(id: u32, mode: SstvMode, rate: f64, off_hz: f64) -> Result<Self, ModeError> {
        let len = (3.3 * rate / 400.0) as usize | 1;
        let taps = taps(((REACH_HZ + 200.0) / rate).min(0.45), len)?;
        Ok(Self {
            id,
            mode,
            rate,
            off_hz,
            mixer: (1.0, 0.0),
            history: VecDeque::from(vec![Complex32::default(); taps.len()]),
            taps,
            signal: Vec::new(),
            start: 0.0,
            line: mode.line_ms() / 1_000.0 * rate,
            pulses: Vec::new(),
            painted: 0,
            phasing: false,
            header: false,
        })
    }

    /// True when the picture is over.
    fn push(&mut self, sample: f32, out: &mut Vec<PictureEvent>) -> bool {
        let (sin, cos) = (TAU * (MIDDLE_HZ + self.off_hz) / self.rate).sin_cos();
        let (re, im) = self.mixer;
        self.mixer = (re * cos + im * sin, im * cos - re * sin);
        self.history.pop_front();
        self.history
            .push_back(Complex32::new(sample * re as f32, sample * im as f32));
        let mut sum = Complex32::default();
        for (tap, s) in self.taps.iter().zip(&self.history) {
            sum += s * tap;
        }
        self.signal.push(sum);
        let lines = self.pulses.len();
        // A line, the search for its pulse, and the filter's delay.
        let need = self.place(lines as f64 + 1.0) + 0.012 * self.rate + self.delay();
        if (self.signal.len() as f64) < need {
            return false;
        }
        self.measure(lines);
        self.fit();
        if self.phasing {
            let white = self.is_white(lines);
            if white && lines + 1 < PHASING {
                return false;
            }
            self.phasing = false;
            // Some programs send the picture itself in the place of the
            // phasing lines, so after a start all of them must be white.
            let count = lines + usize::from(white);
            if count == PHASING || !self.header {
                self.pulses.drain(..count);
                self.start = self.place(count as f64);
            }
        }
        self.paint(out);
        let (rate, line) = (self.rate, self.line);
        self.pulses.len() >= self.mode.lines() || {
            let last = (GONE_S * rate / line).ceil().max(4.0) as usize;
            let quiet = self.pulses.iter().rev().take(last);
            self.pulses.len() >= last && quiet.filter(|p| p.1 > PULSE).count() * 6 < last
        }
    }

    fn delay(&self) -> f64 {
        (self.taps.len() / 2) as f64
    }

    /// Where line `n` starts.
    fn place(&self, n: f64) -> f64 {
        self.start + n * self.line
    }

    /// Find the pulse of line `n`.
    fn measure(&mut self, n: usize) {
        let ms = self.rate / 1_000.0;
        let (at_ms, long_ms) = self.mode.sync();
        let expected = self.place(n as f64) + at_ms * ms + self.delay();
        // At first neither the place nor the clock is known well.
        let reach = if n < 4 { 8.0 } else { 3.0 } * ms;
        let long = (long_ms * ms) as usize;
        let from = (expected - reach).max(0.0) as usize;
        let to = ((expected + reach) as usize + long + 2).min(self.signal.len());
        let part = self.signal.get(from..to).unwrap_or_default();
        if part.len() <= long + 2 {
            self.pulses.push((0.0, 0.0, 0.0));
            return;
        }
        let step = TAU * (SYNC_HZ - MIDDLE_HZ) / self.rate;
        let turned: Vec<(f64, f64, f64)> = part
            .iter()
            .enumerate()
            .map(|(k, s)| {
                let (sin, cos) = (step * k as f64).sin_cos();
                let (re, im) = (f64::from(s.re), f64::from(s.im));
                (re * cos + im * sin, im * cos - re * sin, re * re + im * im)
            })
            .collect();
        let mut sum = turned[..long]
            .iter()
            .fold((0.0, 0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1, a.2 + b.2));
        let mut scores = Vec::with_capacity(turned.len() - long);
        for k in 0..turned.len() - long {
            scores.push((sum.0 * sum.0 + sum.1 * sum.1, sum.2));
            let (new, old) = (turned[k + long], turned[k]);
            sum = (
                sum.0 + new.0 - old.0,
                sum.1 + new.1 - old.1,
                sum.2 + new.2 - old.2,
            );
        }
        let best = (0..scores.len())
            .max_by(|&a, &b| scores[a].0.total_cmp(&scores[b].0))
            .unwrap_or(0);
        let (height, power) = scores[best];
        let clear = height / (power * long as f64).max(1.0e-20);
        // Between two samples, by a parabola through three.
        let mut place = best as f64;
        if best > 0 && best + 1 < scores.len() {
            let (a, c) = (scores[best - 1].0, scores[best + 1].0);
            let bend = a - 2.0 * height + c;
            if bend < 0.0 {
                place += (0.5 * (a - c) / bend).clamp(-0.5, 0.5);
            }
        }
        // Its tone, away from its edges.
        let edge = long / 5;
        let inside = &part[best + edge..best + long - edge];
        let turn = turn(inside.windows(2).map(|w| (w[1] * w[0].conj(), 1.0)));
        let off = turn * self.rate + MIDDLE_HZ - SYNC_HZ;
        let line_at = from as f64 + place - at_ms * ms - self.delay();
        self.pulses.push((line_at, clear, off));
    }

    /// Whether line `n` is white and nothing else.
    fn is_white(&self, n: usize) -> bool {
        let ms = self.rate / 1_000.0;
        let (sync_ms, long_ms) = self.mode.sync();
        let from = self.place(n as f64) + (sync_ms + long_ms) * ms + self.delay();
        let to = self.place(n as f64 + 1.0) + self.delay();
        let step = TAU * (WHITE_HZ - MIDDLE_HZ) / self.rate;
        let part = self.signal.get(from as usize..to as usize);
        let mut sum = (0.0, 0.0);
        for piece in part.unwrap_or_default().chunks((long_ms * ms) as usize) {
            let (tone, all) = share(piece, step);
            sum = (sum.0 + tone / piece.len() as f64, sum.1 + all);
        }
        sum.0 > WHITE * self.pulses[n].1 * sum.1
    }

    /// The straight line through all pulses: where the first line starts, and
    /// the length of one.
    fn fit(&mut self) {
        let usual = self.mode.line_ms() / 1_000.0 * self.rate;
        let mut good: Vec<(f64, f64, f64)> = self
            .pulses
            .iter()
            .enumerate()
            .filter(|(_, pulse)| pulse.1 > PULSE)
            .map(|(n, pulse)| (n as f64, pulse.0, pulse.1))
            .collect();
        if good.is_empty() {
            return;
        }
        for round in 0..4 {
            let total: f64 = good.iter().map(|g| g.2).sum();
            let x = good.iter().map(|g| g.0 * g.2).sum::<f64>() / total;
            let y = good.iter().map(|g| g.1 * g.2).sum::<f64>() / total;
            let spread: f64 = good.iter().map(|g| g.2 * (g.0 - x).powi(2)).sum();
            let along: f64 = good.iter().map(|g| g.2 * (g.0 - x) * (g.1 - y)).sum();
            // A few lines say little about the clock.
            let line = if good.len() < 8 || spread <= 0.0 {
                usual
            } else {
                (along / spread).clamp(usual * (1.0 - DRIFT), usual * (1.0 + DRIFT))
            };
            (self.start, self.line) = (y - x * line, line);
            let miss = |g: &(f64, f64, f64)| (g.1 - self.start - g.0 * self.line).abs();
            let mut misses: Vec<f64> = good.iter().map(miss).collect();
            misses.sort_by(f64::total_cmp);
            let limit = (4.0 * misses[misses.len() / 2]).max(0.000_3 * self.rate);
            if round == 3 || misses[misses.len() - 1] <= limit {
                break;
            }
            let kept: Vec<_> = good.iter().copied().filter(|g| miss(g) <= limit).collect();
            good = kept;
        }
    }

    /// How far the tones are off, by the pulses' own.
    fn fine_off(&self) -> f64 {
        let mut offs: Vec<f64> = self
            .pulses
            .iter()
            .filter(|p| p.1 > 0.6)
            .map(|p| p.2)
            .collect();
        if offs.len() < 4 {
            return 0.0;
        }
        offs.sort_by(f64::total_cmp);
        offs[offs.len() / 2].clamp(-60.0, 60.0)
    }

    /// Give out the lines that are new.
    fn paint(&mut self, out: &mut Vec<PictureEvent>) {
        // In Robot 36 two lines share their colors.
        let together = if self.mode == SstvMode::Robot36 { 2 } else { 1 };
        let ready = self.pulses.len() / together * together;
        if ready == self.painted {
            return;
        }
        let first = self.painted * self.mode.rows();
        let rgb = self.rows(self.painted, ready);
        self.painted = ready;
        out.push(PictureEvent::Rows {
            id: self.id,
            first,
            rgb,
        });
    }

    fn rows(&self, from: usize, to: usize) -> Vec<u8> {
        let width = self.mode.size().0;
        let (rows, off) = (self.mode.rows(), self.fine_off());
        // Black, for lines without color yet.
        let mut values = vec![[0.0f32, 128.0, 128.0]; (to - from) * rows * width];
        let mut rgb = false;
        let gray = self.mode == SstvMode::Fax480;
        for line in from..to {
            let mut at = 0.0;
            for part in self.mode.parts(line) {
                if let Part::Scan(ms, paint) = part {
                    let scan = self.scan(line, at, ms, width, off);
                    let (channel, covers) = match paint {
                        Paint::Red | Paint::Gray | Paint::Bright(0) => (0, 0..1),
                        Paint::Green => (1, 0..1),
                        Paint::Blue => (2, 0..1),
                        Paint::Bright(row) => (0, row..row + 1),
                        Paint::RedDiff => (1, 0..rows),
                        Paint::BlueDiff => (2, 0..rows),
                    };
                    rgb |= matches!(paint, Paint::Red);
                    let mut lines = line..line + 1;
                    if self.mode == SstvMode::Robot36 && channel > 0 {
                        lines = line & !1..(line | 1) + 1;
                    }
                    for line in lines.filter(|n| (from..to).contains(n)) {
                        for row in covers.clone() {
                            let first = ((line - from) * rows + row) * width;
                            for (x, value) in scan.iter().enumerate() {
                                values[first + x][channel] = *value;
                            }
                        }
                    }
                }
                at += part.ms();
            }
        }
        values
            .iter()
            .flat_map(|value| {
                if gray {
                    [value[0].round().clamp(0.0, 255.0) as u8; 3]
                } else if rgb {
                    value.map(|v| v.round().clamp(0.0, 255.0) as u8)
                } else {
                    joined(*value)
                }
            })
            .collect()
    }

    /// The values of one scan that starts `at` milliseconds into `line`.
    fn scan(&self, line: usize, at: f64, ms: f64, width: usize, off: f64) -> Vec<f32> {
        // A clock that is off stretches everything alike.
        let scale = self.line / self.mode.line_ms();
        let start = self.place(line as f64) + at * scale + self.delay();
        let pixel = ms * scale / width as f64;
        (0..width)
            .map(|x| {
                let from = start + x as f64 * pixel;
                let hz = self.tone(from, from + pixel) + MIDDLE_HZ - off;
                ((hz - BLACK_HZ) / (WHITE_HZ - BLACK_HZ) * 255.0) as f32
            })
            .collect()
    }

    /// The mean tone from one time to another, in samples.
    fn tone(&self, from: f64, to: f64) -> f64 {
        // The turn into sample n lies between n - 1 and n.
        let (first, last) = (from.max(0.0) as usize, to.max(0.0) as usize);
        let turns = (first..=last).filter_map(|n| {
            let share = (to.min(n as f64 + 1.0) - from.max(n as f64)).max(0.0);
            let (a, b) = (self.signal.get(n)?, self.signal.get(n + 1)?);
            Some((b * a.conj(), share as f32))
        });
        turn(turns) * self.rate
    }

    fn finish(self, out: &mut Vec<PictureEvent>) {
        // Noise makes a pulse now and then, but not three in five lines.
        let last = (0..self.pulses.len()).rev().find(|&n| {
            let near = &self.pulses[n.saturating_sub(4)..=n];
            self.pulses[n].1 > PULSE && near.iter().filter(|p| p.1 > PULSE).count() >= 3
        });
        let clear = self.pulses.iter().filter(|p| p.1 > PULSE).count();
        let mut lines = last.map_or(0, |n| n + 1);
        if lines + 4 >= self.mode.lines() {
            lines = self.pulses.len();
        }
        if self.mode == SstvMode::Robot36 {
            lines &= !1;
        }
        // A few chance pulses are no picture.
        if self.phasing || clear < 6 || clear * 5 < lines {
            out.push(PictureEvent::Dropped { id: self.id });
            return;
        }
        let (width, height) = self.mode.size();
        let mut picture = Picture::new(width, height);
        let rgb = self.rows(0, lines);
        picture.rgb[..rgb.len()].copy_from_slice(&rgb);
        let usual = self.mode.line_ms() / 1_000.0 * self.rate;
        out.push(PictureEvent::Done {
            id: self.id,
            picture,
            rows: lines * self.mode.rows(),
            clock_ppm: (self.line / usual - 1.0) * 1.0e6,
            off_hz: self.off_hz + self.fine_off(),
        });
    }
}

/// The power of the tone that turns by `step` a sample, and the sum of the
/// power of all samples.
fn share(part: &[Complex32], step: f64) -> (f64, f64) {
    let (mut sum, mut all) = ((0.0, 0.0), 0.0);
    for (k, s) in part.iter().enumerate() {
        let (sin, cos) = (step * k as f64).sin_cos();
        let (re, im) = (f64::from(s.re), f64::from(s.im));
        sum = (sum.0 + re * cos + im * sin, sum.1 + im * cos - re * sin);
        all += re * re + im * im;
    }
    (sum.0 * sum.0 + sum.1 * sum.1, all)
}

/// The mean of some turns between samples, stronger ones first, in cycles.
fn turn(turns: impl Iterator<Item = (Complex32, f32)>) -> f64 {
    let sum = turns.fold(Complex32::default(), |sum, (turn, share)| {
        sum + turn * share
    });
    f64::from(sum.im).atan2(f64::from(sum.re)) / TAU
}
