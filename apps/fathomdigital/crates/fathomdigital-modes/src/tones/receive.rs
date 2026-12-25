//! The receiver of DominoEX, THOR and MFSK.
//!
//! Audio is mixed to zero and brought to the same number of samples a symbol
//! at every speed. Sixteen times a symbol the last symbol's length becomes a
//! spectrum. Symbols are read where one tone stands out most. No other sign of
//! a symbol's start is sent.

use std::f64::consts::TAU;
use std::sync::Arc;

use fathomdigital_core::{DecodeEvent, ModeDecoder, ModeError, ModeInfo, SampleRate};
use fathomdigital_dsp::{lowpass_taps, Complex32, Transform, Transforms};

use super::code::{Decoder, Spread};
use super::letters::{BinaryReader, DominoReader};
use super::{gray, Kind, TonesConfig};

/// Samples in a symbol after mixing.
const EACH: usize = 128;
/// Spectra in a symbol.
const STEPS: usize = 16;
/// Points of a transform, and of them per symbol rate.
const POINTS: usize = 512;
const FINE: usize = POINTS / EACH;
/// How far a signal may be from the chosen place, Hz, and as symbol rates.
const ASIDE_HZ: f64 = 60.0;
const ASIDE: usize = 14;
/// Tones that MFSK may be off, either way.
const SHIFTS: usize = 2;
/// Symbols over which the place of the tones is averaged.
const PLACE: f32 = 1.0 / 10.0;
/// How well bits have to fit for text to be shown, and to go on. Noise fits by
/// 0.87 on average, and by 0.92 once in a hundred symbols.
const OPENS: f32 = 0.95;
const HOLDS: f32 = 0.90;
/// How much better the best of several ways to read has to fit at first.
const CLEAR: f32 = 0.03;
/// Letters of the second text in a row before they are shown. Fewer are errors.
const SECOND: usize = 4;

/// Turns audio into spectra.
struct Front {
    rate: SampleRate,
    taps: Arc<[f32]>,
    history: Vec<Complex32>,
    at: usize,
    turn: Complex32,
    turning: Complex32,
    /// Input samples to a sample of the output, and until the next one.
    tick: f64,
    wait: f64,
    symbol: Vec<Complex32>,
    place: usize,
    transform: Transform,
    points: Vec<Complex32>,
    /// Level by frequency, lowest first, the chosen place in the middle.
    levels: Vec<f32>,
}

impl Front {
    fn new(config: &TonesConfig, rate: SampleRate, reach: usize) -> Self {
        let hz = f64::from(rate.hz());
        let tick = hz / (config.mode.baud * EACH as f64);
        // Flat over the tones, and gone where the lower rate would fold.
        let edge = reach as f64 / FINE as f64 + 1.0;
        let stop = EACH as f64 - edge;
        let cutoff = (edge + stop) / 2.0 * config.mode.baud / hz;
        let length = (3.3 * hz / ((stop - edge) * config.mode.baud)).ceil() as usize | 1;
        let taps = lowpass_taps(cutoff.min(0.49) as f32, length.max(3))
            .unwrap_or_else(|_| vec![1.0])
            .into();
        let angle = -TAU * config.centre_hz / hz;
        Self {
            rate,
            history: vec![Complex32::default(); 2 * length.max(3)],
            taps,
            at: 0,
            turn: Complex32::new(1.0, 0.0),
            turning: Complex32::new(angle.cos() as f32, angle.sin() as f32),
            tick,
            wait: 0.0,
            symbol: vec![Complex32::default(); EACH],
            place: 0,
            transform: Transforms::default().plan(POINTS, false),
            points: vec![Complex32::default(); POINTS],
            levels: vec![0.0; 2 * reach + 1],
        }
    }

    /// Whether `levels` are new.
    fn push(&mut self, sample: f32, reverse: bool) -> bool {
        let sample = if sample.is_finite() { sample } else { 0.0 };
        let length = self.taps.len();
        let mixed = self.turn * sample;
        self.turn *= self.turning;
        self.history[self.at] = mixed;
        self.history[self.at + length] = mixed;
        self.at = (self.at + 1) % length;
        if self.at == 0 {
            self.turn /= self.turn.norm();
        }
        self.wait -= 1.0;
        if self.wait > 0.0 {
            return false;
        }
        self.wait += self.tick;
        let run = &self.history[self.at..self.at + length];
        let value = run.iter().zip(&*self.taps).map(|(x, tap)| x * tap).sum();
        self.symbol[self.place] = value;
        self.place = (self.place + 1) % EACH;
        if !self.place.is_multiple_of(EACH / STEPS) {
            return false;
        }
        self.points.fill(Complex32::default());
        let (new, old) = self.symbol.split_at(self.place);
        self.points[..old.len()].copy_from_slice(old);
        self.points[old.len()..EACH].copy_from_slice(new);
        self.transform.run(&mut self.points);
        let reach = self.levels.len() / 2;
        for (n, level) in self.levels.iter_mut().enumerate() {
            let point = if reverse { 2 * reach - n } else { n };
            *level = self.points[(POINTS + point - reach) % POINTS].norm();
        }
        true
    }
}

/// Says when a symbol is whole.
#[derive(Clone, Debug)]
struct Clock {
    /// How much one tone stands out, by place in the symbol.
    peaks: [f32; STEPS],
    steps: u64,
    next: f64,
}

impl Clock {
    fn push(&mut self, peak: f32) -> bool {
        self.steps += 1;
        let place = &mut self.peaks[self.steps as usize % STEPS];
        *place += (peak - *place) / 20.0;
        if (self.steps as f64) < self.next {
            return false;
        }
        self.next += STEPS as f64 + 0.2 * self.late();
        true
    }

    /// Steps from where symbols are read to where they should be.
    fn late(&self) -> f64 {
        let (mut x, mut y, mut all) = (0.0, 0.0, 0.0);
        for (place, peak) in self.peaks.iter().enumerate() {
            let angle = TAU * place as f64 / STEPS as f64;
            x += f64::from(*peak) * angle.cos();
            y += f64::from(*peak) * angle.sin();
            all += f64::from(*peak);
        }
        // One tone all the time says nothing about where symbols are.
        if x.hypot(y) < 0.01 * all {
            return 0.0;
        }
        let steps = STEPS as f64;
        let off = y.atan2(x) / TAU * steps - self.next;
        off - (off / steps).round() * steps
    }
}

/// One way to read the bits of THOR or MFSK.
struct Guess {
    /// Tones above the chosen place.
    shift: i32,
    decoder: Decoder,
    reader: BinaryReader,
    held: String,
}

enum Reader {
    Domino {
        reader: DominoReader,
        /// Letters of the second text so far.
        second: String,
        shown: bool,
        /// Share of steps that DominoEX can make.
        right: f32,
        /// Whether a tone stood out, newest lowest.
        stood: u8,
        held: String,
    },
    Coded {
        /// By shift.
        spreads: Vec<Spread<f32>>,
        guesses: Vec<Guess>,
        best: usize,
    },
}

/// Decoder for the rows in [`Tones::ALL`](super::Tones::ALL). Any sample rate
/// that holds the signal works. A change of rate starts over.
pub struct TonesDecoder {
    config: TonesConfig,
    front: Option<Front>,
    clock: Clock,
    reader: Reader,
    /// Level of the best tone by place between two tones.
    comb: Vec<f32>,
    /// The lowest of the range that tones are looked for in, in points.
    low: usize,
    /// Tones in that range.
    range: usize,
    /// How often each tone of the range was the strongest.
    used: Vec<f32>,
    before: Vec<f32>,
    now: Vec<f32>,
    tone: usize,
    quality: f32,
    open: bool,
}

impl TonesDecoder {
    #[must_use]
    pub fn new(config: TonesConfig) -> Self {
        let mode = &config.mode;
        let apart = mode.spacing * FINE;
        let aside = match mode.kind {
            Kind::Mfsk(_) => SHIFTS,
            _ => {
                let aside = (ASIDE_HZ / mode.baud).min(ASIDE as f64);
                (aside / mode.spacing as f64).ceil() as usize
            }
        };
        let range = mode.count() + 2 * aside;
        let reader = match mode.kind {
            Kind::Domino => Reader::Domino {
                reader: DominoReader::default(),
                second: String::new(),
                shown: false,
                right: 0.0,
                stood: 0,
                held: String::new(),
            },
            kind => {
                let shifts = if kind == Kind::Thor { 0 } else { SHIFTS as i32 };
                let guess = |shift| {
                    [false, true].map(|late| Guess {
                        shift,
                        decoder: Decoder::new(late),
                        reader: BinaryReader::default(),
                        held: String::new(),
                    })
                };
                Reader::Coded {
                    spreads: vec![Spread::new(kind.bits(), false); 2 * shifts as usize + 1],
                    guesses: (-shifts..=shifts).flat_map(guess).collect(),
                    best: 0,
                }
            }
        };
        Self {
            config,
            front: None,
            clock: Clock {
                peaks: [0.0; STEPS],
                steps: 0,
                next: STEPS as f64,
            },
            reader,
            comb: vec![0.0; apart],
            low: apart,
            range,
            used: vec![0.0; range],
            before: vec![0.0; range],
            now: vec![0.0; range],
            tone: 0,
            quality: 0.0,
            open: false,
        }
    }

    /// The middle of the signal, once one has been found.
    #[must_use]
    pub fn centre_hz(&self) -> Option<f64> {
        if !self.open {
            return None;
        }
        let count = self.config.mode.count();
        let first = match &self.reader {
            Reader::Coded { guesses, best, .. } if self.range > count && guesses.len() > 2 => {
                (SHIFTS as i32 + guesses[*best].shift) as usize
            }
            _ => self.window(),
        };
        let apart = self.comb.len() as f64;
        let middle = self.low as f64 + apart * (first as f64 + (count - 1) as f64 / 2.0);
        let off = (middle - self.reach() as f64) / FINE as f64 * self.config.mode.baud;
        let side = if self.config.reverse { -1.0 } else { 1.0 };
        Some(self.config.centre_hz + side * off)
    }

    /// Points on either side of the chosen place: the range, and a tone more.
    fn reach(&self) -> usize {
        self.comb.len() * (self.range + 1) / 2 + self.comb.len() / 2
    }

    /// Where in the range the tones in use begin.
    fn window(&self) -> usize {
        let count = self.config.mode.count();
        let sum = |first: usize| self.used[first..first + count].iter().sum::<f32>();
        (0..=self.range - count)
            .max_by(|a, b| sum(*a).total_cmp(&sum(*b)))
            .unwrap_or(0)
    }

    /// A symbol has ended and `levels` are its spectrum.
    fn symbol(&mut self, levels: &[f32]) -> Option<String> {
        self.follow(levels);
        let apart = self.comb.len();
        std::mem::swap(&mut self.before, &mut self.now);
        for (n, level) in self.now.iter_mut().enumerate() {
            *level = levels[self.low + n * apart];
        }
        let (tone, peak) = strongest(&self.now);
        for (n, used) in self.used.iter_mut().enumerate() {
            *used += (f32::from(u8::from(n == tone)) - *used) / 40.0;
        }
        let from = std::mem::replace(&mut self.tone, tone);
        if matches!(self.reader, Reader::Domino { .. }) {
            self.domino(from, peak)
        } else {
            self.coded()
        }
    }

    /// Move the range so that tones are in the middle of their points.
    fn follow(&mut self, levels: &[f32]) {
        let apart = self.comb.len();
        let all: f32 = levels.iter().map(|level| level * level).sum();
        if all <= 0.0 {
            return;
        }
        for (place, comb) in self.comb.iter_mut().enumerate() {
            let peak = levels[place..]
                .iter()
                .step_by(apart)
                .fold(0.0, |a: f32, b| a.max(*b));
            *comb += (peak * peak / all - *comb) * PLACE;
        }
        let (place, _) = strongest(&self.comb);
        // The nearest range that begins at such a point.
        let half = apart as i32 / 2;
        let off = (place as i32 - (self.low % apart) as i32 + half).rem_euclid(apart as i32) - half;
        let low = self.low as i32 + off.signum();
        let last = levels.len() - 1 - (self.range - 1) * apart;
        let usual = self.reach() - (self.range - 1) * apart / 2;
        self.low = if self.open {
            low.clamp(0, last as i32) as usize
        } else {
            // Without a signal, no more than half a tone from the chosen place.
            let jump = self.low as i32 + off - usual as i32 + half;
            (usual as i32 + jump.rem_euclid(apart as i32) - half).clamp(0, last as i32) as usize
        };
    }

    /// The level of each number of four bits, by the best pair of tones for it.
    fn steps(&self) -> [f32; 16] {
        let (from, to) = if self.open {
            let first = self.window();
            (first, first + 18)
        } else {
            (0, self.range)
        };
        let mut best = [0.0_f32; 16];
        for (before, old) in self.before.iter().enumerate().take(to).skip(from) {
            for (now, new) in self.now.iter().enumerate().take(to).skip(from) {
                let off = now as i32 - before as i32;
                let number = if off < 0 { off + 16 } else { off - 2 };
                if (0..16).contains(&number) {
                    let level = &mut best[number as usize];
                    *level = level.max(old + new);
                }
            }
        }
        best
    }

    /// Whether many tones are in use. THOR uses nine of them even without text.
    /// Signals of a few tones, such as RTTY, may fit its code by chance.
    fn varied(&self) -> bool {
        let mut used = self.used.clone();
        used.sort_by(|a, b| b.total_cmp(a));
        used[..4].iter().sum::<f32>() < 0.65 * used.iter().sum::<f32>()
    }

    fn domino(&mut self, from: usize, peak: f32) -> Option<String> {
        let rest: f32 = self.now.iter().map(|level| level * level).sum::<f32>() - peak * peak;
        let rest = rest / (self.range - 1) as f32;
        let stands = if peak > 0.0 {
            (peak * peak / rest.max(peak * peak / 40.0)).min(40.0)
        } else {
            0.0
        };
        self.quality += (stands - self.quality) / 20.0;
        let (number, _) = strongest(&self.steps());
        let off = self.tone as i32 - from as i32;
        let Reader::Domino {
            reader,
            second,
            shown,
            right,
            stood,
            held,
        } = &mut self.reader
        else {
            return None;
        };
        let (letter, fits) = reader.push(number as u8);
        let fits = fits && ![0, 1].contains(&off);
        *right += (f32::from(u8::from(fits)) - *right) / 24.0;
        *stood = *stood << 1 | u8::from(stands > 6.0);
        let holds = self.quality > 6.0 && *right > 0.7;
        self.open = holds && (self.open || self.quality > 7.0 && *right > 0.8);
        if !(self.quality > 5.0 && *right > 0.5) {
            held.clear();
            second.clear();
            *shown = false;
        }
        match letter {
            Some(letter) if letter.second => {
                second.push(letter.ch);
                if !*shown && second.trim().chars().count() >= SECOND {
                    *shown = true;
                    held.push_str("\n[");
                    held.push_str(second.trim_start());
                } else if *shown {
                    held.push(letter.ch);
                }
            }
            Some(letter) => {
                if std::mem::take(shown) {
                    held.push_str("]\n");
                }
                second.clear();
                held.push(letter.ch);
            }
            None => {}
        }
        // When a strong signal has just ended the averages do not know yet.
        let there = (*stood & 0b1111).count_ones() >= 2;
        (self.open && there && !held.is_empty()).then(|| std::mem::take(held))
    }

    fn coded(&mut self) -> Option<String> {
        let kind = self.config.mode.kind;
        let size = kind.bits();
        let steps = (kind == Kind::Thor).then(|| self.steps());
        let varied = kind != Kind::Thor || self.varied();
        let Reader::Coded {
            spreads,
            guesses,
            best,
        } = &mut self.reader
        else {
            return None;
        };
        let all = self.now.iter().sum::<f32>().max(f32::MIN_POSITIVE);
        for (n, spread) in spreads.iter_mut().enumerate() {
            let level = |number: usize| match &steps {
                Some(steps) => steps[number],
                None => self.now[n + number],
            };
            // The best tone with a 1 there against the best one with a 0.
            let mut ways = vec![[0.0_f32; 2]; size];
            for tone in 0..1 << size {
                let number = if steps.is_some() { tone } else { gray(tone) };
                for (bit, way) in ways.iter_mut().enumerate() {
                    let way = &mut way[number >> (size - 1 - bit) & 1];
                    *way = way.max(level(tone));
                }
            }
            let mut soft: Vec<f32> = ways.iter().map(|way| (way[1] - way[0]) / all).collect();
            spread.push(&mut soft);
            for guess in &mut guesses[2 * n..2 * n + 2] {
                for value in &soft {
                    let bit = guess.decoder.push(*value);
                    guess
                        .held
                        .extend(bit.and_then(|bit| guess.reader.push(bit)));
                }
            }
        }
        let (first, quality) = guesses
            .iter()
            .enumerate()
            .map(|(n, guess)| (n, guess.decoder.quality()))
            .max_by(|a, b| a.1.total_cmp(&b.1))?;
        // Another way to read has to be clearly better.
        if !self.open || quality > guesses[*best].decoder.quality() + 0.05 {
            *best = first;
        }
        self.quality = guesses[*best].decoder.quality();
        // One tone all the time fits several ways, so the others must not.
        let clear = (guesses.iter().enumerate())
            .all(|(n, guess)| n == *best || guess.decoder.quality() < self.quality - CLEAR);
        self.open = if self.open {
            self.quality > HOLDS
        } else {
            clear && varied && self.quality > OPENS
        };
        for guess in guesses.iter_mut() {
            if guess.decoder.quality() < HOLDS {
                guess.held.clear();
            }
        }
        let held = &mut guesses[*best].held;
        (self.open && !held.is_empty()).then(|| std::mem::take(held))
    }
}

fn strongest(levels: &[f32]) -> (usize, f32) {
    let best = levels.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1));
    best.map_or((0, 0.0), |(n, level)| (n, *level))
}

impl ModeDecoder for TonesDecoder {
    fn info(&self) -> ModeInfo {
        self.config.mode.info()
    }

    fn reset(&mut self) {
        *self = Self::new(self.config);
    }

    fn push_samples(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<DecodeEvent>,
    ) -> Result<(), ModeError> {
        let mut front = match self.front.take() {
            Some(front) if front.rate == rate => front,
            _ => {
                self.config.check(rate)?;
                self.reset();
                self.low = self.reach() - (self.range - 1) * self.comb.len() / 2;
                Front::new(&self.config, rate, self.reach())
            }
        };
        for &sample in samples {
            if !front.push(sample, self.config.reverse) {
                continue;
            }
            let all: f32 = front.levels.iter().map(|level| level * level).sum();
            let (_, peak) = strongest(&front.levels);
            let peak = if all > 0.0 { peak * peak / all } else { 0.0 };
            if !self.clock.push(peak) {
                continue;
            }
            if let Some(text) = self.symbol(&front.levels) {
                out.push(DecodeEvent {
                    mode_id: self.config.mode.id.to_string(),
                    text,
                    snr_db: None,
                    offset_hz: self.centre_hz().map(|hz| hz as f32),
                });
            }
        }
        self.front = Some(front);
        Ok(())
    }
}
