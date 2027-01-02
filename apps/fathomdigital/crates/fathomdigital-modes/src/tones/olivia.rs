//! Olivia: blocks of 64 symbols, one character to each bit of a symbol. And
//! Contestia, which has blocks of 32 and fewer characters.
//!
//! Written from "Olivia Digital Mode" (the draft specification that the ARRL
//! publishes). The order of the bits and the sign of the code are not in it.
//! Those facts are from the program of the mode's author, Pawel Jalocha, as
//! gMFSK has it. No code of that program is here.
//!
//! Contestia is written from "Contestia et RTTYM" (F1ULT, after Patrick
//! Lindecker), which has the length of its blocks, its scrambling and its
//! alphabet, and says that the rest is as in Olivia.
//!
//! A character is one of 64 Walsh functions, upright or upside down. Its 64
//! signs are scrambled and go out one with each symbol, moving to the next bit
//! every time. So a block shows by itself how well it fits. The receiver tries
//! every place a block may end and every tuning nearby, and shows what fits
//! better than noise does.

use std::f64::consts::TAU;

use super::letters::{of_six, seven, six, Lines};
use super::spectra::Spectra;
use super::walsh::{negative, walsh, BLOCK};
use super::{gray, Kind, TonesConfig, AMPLITUDE};
use fathomdigital_core::SampleRate;

/// What Olivia and Contestia do not have in common.
#[derive(Debug)]
struct Family {
    /// Symbols in a block.
    block: usize,
    scramble: u64,
    /// How far the scrambling moves from one character to the next.
    shift: usize,
    numbers: fn(&str) -> Option<Vec<usize>>,
    letter: fn(u8) -> Option<char>,
    /// How well a block of noise fits on average.
    noise: f32,
}

const OLIVIA: Family = Family {
    block: BLOCK,
    scramble: 0xE257_E6D0_2915_74EC,
    shift: 13,
    numbers: seven,
    letter: |number| match number {
        b'\r' | b'\n' | b' '..=b'~' => Some(char::from(number)),
        _ => None,
    },
    noise: 2.75,
};

const CONTESTIA: Family = Family {
    block: 32,
    scramble: 0xEDB8_8320,
    shift: 5,
    numbers: six,
    letter: of_six,
    noise: 2.47,
};

/// Any number that is not 0 starts the row of quarter turns.
const CHANCE: u64 = OLIVIA.scramble;

/// Spectra in a symbol.
const STEPS: usize = 8;
/// Points of a spectrum to a tone.
const FINE: usize = 4;
/// Samples in a symbol after mixing, for each tone.
const EACH: usize = 4;
/// Points that the tuning may be off, either way: two tones.
const ASIDE: usize = 2 * FINE;
const TUNINGS: usize = 2 * ASIDE + 1;
/// Blocks that are looked at together.
const DEEP: usize = 4;
/// How much better than noise so many blocks have to fit for text to be shown,
/// times the root of the characters in a block.
const OPENS: [f32; DEEP] = [2.9, 1.8, 1.4, 1.2];
/// The same for one block more. A block below it is shown if a better one
/// follows.
const HOLDS: f32 = 1.0;
/// So many of those in a row are the end.
const MISSES: usize = 3;
/// A block that fits this well is shown at once.
const SURE: f32 = 3.5;
/// Steps that a block may come early or late.
const SLACK: usize = 2;

impl Family {
    fn of(kind: Kind) -> &'static Self {
        if matches!(kind, Kind::Contestia(_)) {
            &CONTESTIA
        } else {
            &OLIVIA
        }
    }

    /// Whether the scrambling turns symbol `time` of the character at `place`.
    fn turned(&self, time: usize, place: usize) -> bool {
        self.scramble >> ((time + self.shift * place) % self.block) & 1 == 1
    }
}

/// The tones of `text`, `bits` characters to a block.
fn tones(family: &Family, text: &str, bits: usize) -> Option<Vec<usize>> {
    let mut out = Vec::new();
    for block in (family.numbers)(text)?.chunks(bits) {
        out.extend((0..family.block).map(|time| {
            let number = (0..bits).fold(0, |number, place| {
                // Nothing is sent as the character 0.
                let letter = block.get(place).copied().unwrap_or(0);
                let one = negative(letter % family.block, time)
                    ^ (letter >= family.block)
                    ^ family.turned(time, place);
                number | usize::from(one) << ((place + time) % bits)
            });
            gray(number)
        }));
    }
    Some(out)
}

/// Each tone rises and falls over two symbols, so half of it is under the next.
pub(super) fn encode(
    config: &TonesConfig,
    text: &str,
    rate: SampleRate,
    out: &mut Vec<f32>,
) -> Option<()> {
    let mode = &config.mode;
    let tones = tones(Family::of(mode.kind), text, mode.kind.bits())?;
    let hz = f64::from(rate.hz());
    let symbol = hz / mode.baud;
    let middle = (mode.count() - 1) as f64 / 2.0;
    let side = if config.reverse { -1.0 } else { 1.0 };
    let from = out.len();
    // The end is quiet, so that a receiver has all of the last block.
    out.resize(
        from + ((tones.len() + 2) as f64 * symbol).round() as usize,
        0.0,
    );
    let mut phase = 0.0;
    let mut chance = CHANCE;
    for (n, tone) in tones.iter().enumerate() {
        let off = (*tone as f64 - middle) * mode.baud;
        let turn = TAU * (config.centre_hz + side * off) / hz;
        let start = n as f64 * symbol;
        let first = start.ceil() as usize;
        for at in first..(start + 2.0 * symbol).ceil() as usize {
            let into = at as f64 - start;
            let level = AMPLITUDE * (into / symbol * TAU / 4.0).sin().powi(2);
            if let Some(sample) = out.get_mut(from + at) {
                *sample += (level * (phase + turn * into).sin()) as f32;
            }
        }
        // A quarter of a turn to either side by chance, so that a tone that
        // comes again and again makes no line.
        chance ^= chance << 13;
        chance ^= chance >> 7;
        chance ^= chance << 17;
        let quarter = if chance >> 40 & 1 == 1 { 0.25 } else { -0.25 };
        phase = (phase + turn * symbol + TAU * quarter) % TAU;
    }
    Some(())
}

/// What a block that ends at some step would be.
#[derive(Clone, Copy, Default)]
struct Block {
    letters: [u8; 5],
    /// How much better it fits than noise.
    fit: f32,
}

/// A signal that may be one.
#[derive(Clone, Copy)]
struct Found {
    end: usize,
    tuning: usize,
    strength: f32,
}

/// The signal that is read.
struct Track {
    /// Where the next block ends.
    next: usize,
    tuning: usize,
    /// Characters of blocks that did not fit well, and how many those were.
    held: String,
    misses: usize,
}

/// Reads one signal from spectra around a place.
struct Reader {
    family: &'static Family,
    /// Steps in a block.
    round: usize,
    bits: usize,
    step: usize,
    /// How much more each bit is a 0 than a 1, by step, tuning and bit.
    soft: Vec<[[f32; 5]; TUNINGS]>,
    /// The sum over the last block.
    sums: [[f32; 5]; TUNINGS],
    /// By step and tuning.
    blocks: Vec<[Block; TUNINGS]>,
    found: Option<Found>,
    track: Option<Track>,
    /// Where the last block that was shown ended.
    shown: usize,
}

impl Reader {
    fn new(family: &'static Family, bits: usize) -> Self {
        let round = family.block * STEPS;
        Self {
            family,
            round,
            bits,
            // The first block has no others before it.
            step: DEEP * round,
            soft: vec![Default::default(); round],
            sums: Default::default(),
            blocks: vec![Default::default(); DEEP * round],
            found: None,
            track: None,
            shown: 0,
        }
    }

    fn block(&self, end: usize, tuning: usize) -> Block {
        self.blocks[end % self.blocks.len()][tuning]
    }

    fn step(&mut self, levels: &[f32]) -> Option<String> {
        self.step += 1;
        for tuning in 0..TUNINGS {
            let soft = self.listen(levels, tuning);
            let old = &mut self.soft[self.step % self.round][tuning];
            for ((sum, old), new) in self.sums[tuning].iter_mut().zip(old).zip(soft) {
                *sum += new - *old;
                *old = new;
            }
        }
        if self.step.is_multiple_of(self.round) {
            // What rounding left.
            for tuning in 0..TUNINGS {
                self.sums[tuning] =
                    std::array::from_fn(|bit| self.soft.iter().map(|all| all[tuning][bit]).sum());
            }
        }
        for tuning in 0..TUNINGS {
            let place = self.step % self.blocks.len();
            self.blocks[place][tuning] = self.read(tuning);
        }
        let more = self.follow();
        if self.track.as_ref().is_some_and(|track| track.misses == 0) {
            self.found = None;
            return more;
        }
        let start = self.look();
        match (more, start) {
            (Some(more), Some(start)) => Some(more + &start),
            (more, start) => more.or(start),
        }
    }

    /// The bits of a symbol that ends now.
    fn listen(&self, levels: &[f32], tuning: usize) -> [f32; 5] {
        let mut ways = [[0.0_f32; 2]; 5];
        let mut all = f32::MIN_POSITIVE;
        for number in 0..1 << self.bits {
            let level = levels[tuning + FINE * gray(number)];
            all += level;
            for (bit, way) in ways[..self.bits].iter_mut().enumerate() {
                let way = &mut way[number >> bit & 1];
                *way = way.max(level);
            }
        }
        ways.map(|way| (way[0] - way[1]) / all)
    }

    /// The block that ends now.
    fn read(&self, tuning: usize) -> Block {
        let family = self.family;
        let mut block = Block::default();
        for place in 0..self.bits {
            let mut values = [0.0; BLOCK];
            let values = &mut values[..family.block];
            for (time, value) in values.iter_mut().enumerate() {
                let step = self.step - (family.block - 1 - time) * STEPS;
                let bit = (place + time) % self.bits;
                // Without what is the same all the time, which is no signal.
                let soft = self.soft[step % self.round][tuning][bit]
                    - self.sums[tuning][bit] / self.round as f32;
                *value = if family.turned(time, place) {
                    -soft
                } else {
                    soft
                };
            }
            let power = values.iter().map(|value| value * value).sum::<f32>();
            walsh(values);
            let (letter, value) = (values.iter().enumerate())
                .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
                .unwrap_or((0, &0.0));
            block.letters[place] = (letter + if *value < 0.0 { family.block } else { 0 }) as u8;
            block.fit += value.abs() / power.sqrt().max(1e-6) - family.noise;
        }
        block.fit /= self.bits as f32;
        block
    }

    fn text(&self, block: Block) -> String {
        (block.letters[..self.bits].iter())
            .filter_map(|letter| (self.family.letter)(*letter))
            .collect()
    }

    /// Read on where the next block should end.
    fn follow(&mut self) -> Option<String> {
        let track = self.track.as_ref()?;
        if self.step < track.next + SLACK {
            return None;
        }
        // The best place over this block and the one before.
        let (low, high) = (track.tuning.max(1) - 1, (track.tuning + 1).min(TUNINGS - 1));
        let (end, tuning, _) = (track.next - SLACK..=self.step)
            .flat_map(|end| (low..=high).map(move |tuning| (end, tuning)))
            .map(|(end, tuning)| {
                let fit = self.block(end, tuning).fit + self.block(end - self.round, tuning).fit;
                (end, tuning, fit)
            })
            .max_by(|a, b| a.2.total_cmp(&b.2))?;
        let block = self.block(end, tuning);
        let text = self.text(block);
        let good = block.fit * (self.bits as f32).sqrt() > HOLDS;
        let track = self.track.as_mut()?;
        track.held += &text;
        if good {
            track.misses = 0;
            track.next = end + self.round;
            track.tuning = tuning;
            self.shown = end;
            return Some(std::mem::take(&mut track.held)).filter(|text| !text.is_empty());
        }
        track.next += self.round;
        track.misses += 1;
        if track.misses == MISSES {
            self.track = None;
        }
        None
    }

    /// Look for a signal that is not read yet.
    fn look(&mut self) -> Option<String> {
        let root = (self.bits as f32).sqrt();
        for tuning in 0..TUNINGS {
            let mut sum = 0.0;
            let mut strength = 0.0_f32;
            for (n, opens) in OPENS.iter().enumerate() {
                let end = self.step - n * self.round;
                // What was shown says nothing about what comes after it.
                if end < self.shown + self.round / 2 {
                    break;
                }
                sum += self.block(end, tuning).fit;
                strength = strength.max(sum / (n + 1) as f32 * root / opens);
            }
            if strength > self.found.map_or(1.0, |found| found.strength) {
                self.found = Some(Found {
                    end: self.step,
                    tuning,
                    strength,
                });
            }
        }
        let found = self.found?;
        let sure = self.block(found.end, found.tuning).fit > SURE;
        if self.step < found.end + if sure { SLACK } else { self.round / 2 } {
            return None;
        }
        self.found = None;
        // The blocks before it that fit too, and that were not shown.
        let mut ends = vec![found.end];
        while ends.len() < DEEP {
            let end = found.end - ends.len() * self.round;
            if end < self.shown + self.round / 2 || self.block(end, found.tuning).fit * root < HOLDS
            {
                break;
            }
            ends.push(end);
        }
        self.shown = found.end;
        self.track = Some(Track {
            next: found.end + self.round,
            tuning: found.tuning,
            held: String::new(),
            misses: 0,
        });
        let blocks = ends.iter().rev().map(|end| self.block(*end, found.tuning));
        let text: String = blocks.map(|block| self.text(block)).collect();
        (!text.is_empty()).then_some(text)
    }
}

pub(super) struct Receiver {
    config: TonesConfig,
    spectra: Spectra,
    /// Level by frequency, lowest first, from the lowest tone of the lowest
    /// tuning.
    levels: Vec<f32>,
    reader: Reader,
    lines: Lines,
}

impl Receiver {
    pub(super) fn new(config: &TonesConfig, rate: SampleRate) -> Self {
        let (baud, count) = (config.mode.baud, config.mode.count());
        let each = EACH * count;
        let window = (0..2 * each).map(|n| {
            let turn = (n as f64 + 0.5) / (2 * each) as f64;
            (turn * TAU / 2.0).sin().powi(2) as f32
        });
        let edge = (count as f64 / 2.0 + 3.0) * baud;
        Self {
            config: *config,
            spectra: Spectra::new(
                config,
                rate,
                each as f64 * baud,
                edge,
                window.collect(),
                each / STEPS,
                FINE * each,
            ),
            levels: vec![0.0; FINE * (count - 1) + TUNINGS],
            reader: Reader::new(Family::of(config.mode.kind), config.mode.kind.bits()),
            lines: Lines::default(),
        }
    }

    pub(super) fn push(&mut self, sample: f32) -> Option<String> {
        if !self.spectra.push(sample) {
            return None;
        }
        // The middle is between two tones.
        let below = (self.levels.len() / 2) as isize;
        for (n, level) in self.levels.iter_mut().enumerate() {
            *level = self.spectra.at(n as isize - below).norm();
        }
        let text = self.reader.step(&self.levels)?;
        self.lines.push(&text)
    }

    /// The middle of the signal that is read.
    pub(super) fn centre_hz(&self) -> Option<f64> {
        let tuning = self.reader.track.as_ref()?.tuning;
        let off = (tuning as f64 - ASIDE as f64) / FINE as f64 * self.config.mode.baud;
        let side = if self.config.reverse { -1.0 } else { 1.0 };
        Some(self.config.centre_hz + side * off)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_has_a_character_for_each_bit_and_zeros_after_the_text() {
        assert_eq!(tones(&OLIVIA, "CQ de", 5).unwrap().len(), 64);
        assert_eq!(tones(&OLIVIA, "CQ de N", 3).unwrap().len(), 192);
        // The character 0 is positive all the time, so only the scrambling and
        // the order of the bits are left.
        let empty = tones(&OLIVIA, "\n", 2).unwrap();
        for (time, tone) in empty.iter().enumerate() {
            let number = (0..4).find(|number| gray(*number) == *tone).unwrap();
            assert_eq!(number >> ((1 + time) % 2) & 1 == 1, OLIVIA.turned(time, 1));
        }
        assert_eq!(tones(&OLIVIA, "\u{e9}", 5), None);
        assert_eq!(tones(&CONTESTIA, "CQ de N", 3).unwrap().len(), 96);
        assert_eq!(tones(&CONTESTIA, "~", 3), None);
    }
}
