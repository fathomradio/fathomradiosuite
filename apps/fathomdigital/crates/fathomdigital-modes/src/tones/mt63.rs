//! MT63: 64 carriers side by side, each turned over or not once a symbol.
//!
//! The waveform and its tables are those of the program "MT63" by the author
//! of the mode, as gMFSK has it: `mt63.cc`, `symbol.dat` and `mt63intl.dat`.
//! Copyright (C) 1999-2004 Pawel Jalocha, SP9VRC, under the GNU General Public
//! License, version 2 or later. The transmitter follows that program, written
//! again in Rust in December 2026. The receiver is written for this project.
//!
//! A character is one of 64 Walsh functions, upright or upside down, one sign
//! to a carrier. The carriers send theirs one after another over the next 32
//! or 64 symbols. Every symbol completes one character. The receiver tries
//! every place a symbol may end and every tuning nearby, and shows what fits
//! better than noise does.

use std::f64::consts::TAU;

use fathomdigital_core::SampleRate;
use fathomdigital_dsp::Complex32;

use super::letters::{seven, Lines};
use super::spectra::Spectra;
use super::walsh::{negative, walsh, BLOCK};
use super::{TonesConfig, AMPLITUDE};

const CARRIERS: usize = BLOCK;
/// Samples in the shape of a symbol, from one symbol to the next, and in both
/// between two carriers, at twice the width of the signal.
const SHAPE: usize = 512;
const APART: usize = 200;
/// From one symbol to the next in steps of the receiver, whose carriers at odd
/// places are half a symbol later.
const STEPS: usize = 8;
/// Points of the transform, and from one carrier to the next.
const POINTS: usize = 2 * SHAPE;
const FINE: usize = 8;
/// Points that the tuning may be off, either way: four carriers.
const ASIDE: usize = 4 * FINE;
const TUNINGS: usize = 2 * ASIDE + 1;
/// The middle and the number of the points that are looked at. The lowest
/// carrier is half the width below the middle.
const LOW: usize = FINE * CARRIERS / 2 + ASIDE;
const RANGE: usize = FINE * (CARRIERS - 1) + TUNINGS;
/// How well noise fits on average.
const NOISE: f32 = 2.75;
/// So many characters in a row have to fit this much better than noise.
const OPENS: [(usize, f32); 3] = [(4, 1.25), (12, 0.6), (32, 0.3)];
/// Characters that are kept.
const KEPT: usize = 40;
/// Fit of a character to go on. One below it is shown if a better one follows.
const HOLDS: f32 = 0.8;
/// So many of those in a row are the end.
const MISSES: usize = 12;
/// Characters over which places are compared, and how much better another has
/// to be.
const COMPARE: usize = 16;
const BETTER: f32 = 1.03;
/// Symbols over which it is judged how clear the carriers are, and the part of
/// the fit that follows from it that characters need.
const CLEAR: f32 = 12.0;
const PART: f32 = 0.5;
/// The delays of the short spread are the same so many carriers on, but for
/// some symbols. There most of a character fits, and earlier.
const AGAIN: usize = 4 * FINE;
/// Symbols over which such places are compared.
const PLACE: f32 = 24.0;

/// The first half of the shape of a symbol, in 1/100000. The other half is the
/// same backwards.
const HALF: [i32; SHAPE / 2 + 1] = [
    0, 1, 3, 6, 11, 17, 24, 32, 42, 53, 65, 79, 93, 109, 125, 143, 161, 180, 199, 219, 239, 258,
    278, 298, 316, 334, 351, 367, 381, 392, 402, 409, 414, 415, 413, 407, 398, 384, 366, 343, 315,
    283, 245, 202, 153, 100, 40, -24, -94, -170, -250, -336, -427, -523, -623, -728, -836, -949,
    -1065, -1184, -1306, -1431, -1558, -1687, -1817, -1949, -2081, -2214, -2347, -2480, -2612,
    -2743, -2872, -3001, -3127, -3250, -3371, -3489, -3604, -3715, -3822, -3924, -4022, -4115,
    -4202, -4283, -4357, -4425, -4485, -4538, -4582, -4617, -4642, -4658, -4663, -4656, -4638,
    -4606, -4562, -4503, -4430, -4341, -4235, -4113, -3974, -3816, -3639, -3443, -3227, -2990,
    -2732, -2453, -2152, -1829, -1483, -1115, -725, -311, 124, 582, 1062, 1564, 2086, 2630, 3193,
    3775, 4376, 4994, 5629, 6279, 6943, 7621, 8310, 9010, 9719, 10436, 11159, 11887, 12619, 13352,
    14087, 14821, 15552, 16280, 17004, 17721, 18432, 19134, 19826, 20509, 21180, 21840, 22487,
    23121, 23741, 24348, 24941, 25519, 26084, 26634, 27171, 27695, 28206, 28705, 29193, 29670,
    30138, 30597, 31049, 31496, 31937, 32376, 32812, 33249, 33687, 34128, 34574, 35026, 35486,
    35955, 36437, 36931, 37440, 37965, 38508, 39071, 39654, 40259, 40887, 41539, 42217, 42921,
    43653, 44411, 45198, 46014, 46858, 47731, 48633, 49563, 50521, 51507, 52520, 53558, 54622,
    55710, 56820, 57951, 59103, 60272, 61457, 62658, 63870, 65093, 66325, 67563, 68805, 70049,
    71292, 72533, 73768, 74997, 76216, 77423, 78616, 79793, 80952, 82090, 83206, 84298, 85364,
    86403, 87411, 88389, 89335, 90246, 91123, 91963, 92765, 93529, 94254, 94938, 95581, 96183,
    96742, 97258, 97730, 98159, 98544, 98884, 99179, 99429, 99634, 99794, 99908, 99976, 99999,
];

/// How many symbols later a carrier sends its part of a character.
fn delays(long: bool) -> [usize; CARRIERS] {
    let depth = depth(long);
    let mut place = 0;
    std::array::from_fn(|n| {
        let delay = (depth - place) % depth;
        place = (place + if long { n + 1 } else { 4 + n % 4 }) % depth;
        delay
    })
}

/// Symbols over which a character is spread.
fn depth(long: bool) -> usize {
    if long {
        64
    } else {
        32
    }
}

fn shape(at: f64) -> f64 {
    let at = at.min(SHAPE as f64 - at).max(0.0);
    let (n, part) = (at as usize, at.fract());
    let of = |n: usize| f64::from(HALF[n.min(SHAPE / 2)]) / 1e5;
    of(n) + (of(n + 1) - of(n)) * part
}

/// Whether each carrier turns over, by symbol.
fn turns(text: &str, long: bool) -> Option<Vec<[bool; CARRIERS]>> {
    let mut letters = seven(text)?;
    let depth = depth(long);
    // Nothing, as the character 0, until the last carrier has the last letter.
    letters.resize(letters.len() + depth, 0);
    let mut chance = 0x9E37_79B9_7F4A_7C15_u64;
    let delays = delays(long);
    Some(
        (0..letters.len())
            .map(|n| {
                std::array::from_fn(|carrier| match n.checked_sub(delays[carrier]) {
                    Some(n) => !(negative(letters[n], carrier) ^ (letters[n] >= CARRIERS)),
                    // By chance before the first letter, so that they do not add up.
                    None => {
                        chance ^= chance << 13;
                        chance ^= chance >> 7;
                        chance ^= chance << 17;
                        chance >> 40 & 1 == 1
                    }
                })
            })
            .collect(),
    )
}

pub(super) fn encode(
    config: &TonesConfig,
    text: &str,
    long: bool,
    rate: SampleRate,
    out: &mut Vec<f32>,
) -> Option<()> {
    let turns = turns(text, long)?;
    let hz = f64::from(rate.hz());
    let width = config.mode.width_hz();
    // Samples of the output to one of the shape.
    let each = hz / (2.0 * width);
    let from = out.len();
    let symbols = turns.len() + SHAPE.div_ceil(APART) + 1;
    out.resize(
        from + ((symbols * APART) as f64 * each).ceil() as usize,
        0.0,
    );
    let side = if config.reverse { -1.0 } else { 1.0 };
    let mut step = 0;
    let mut place = 0;
    for carrier in 0..CARRIERS {
        let off = (carrier as f64 / CARRIERS as f64 - 0.5) * width;
        let turn = TAU * (config.centre_hz + side * off) / hz;
        let turning = (turn.cos(), turn.sin());
        // The author's phases to begin with.
        let mut phase = TAU * f64::from(place) / SHAPE as f64;
        step += 1;
        place = (place + step) % SHAPE as u32;
        let late = if carrier % 2 == 1 { APART / 2 } else { 0 };
        for (n, turns) in turns.iter().enumerate() {
            if turns[carrier] {
                phase += TAU / 2.0;
            }
            let start = (n * APART + late) as f64 * each;
            let first = start.ceil() as usize;
            let end = (start + SHAPE as f64 * each).ceil() as usize;
            let angle = (phase + turn * first as f64) % TAU;
            let mut now = (angle.cos(), angle.sin());
            for (at, sample) in (first..end).zip(&mut out[from + first..]) {
                *sample += (now.0 * shape((at as f64 - start) / each)) as f32;
                now = (
                    now.0 * turning.0 - now.1 * turning.1,
                    now.0 * turning.1 + now.1 * turning.0,
                );
            }
        }
    }
    // The carriers add up by chance, so the level follows the highest peak.
    let peak = out[from..]
        .iter()
        .fold(f32::MIN_POSITIVE, |peak, s| peak.max(s.abs()));
    let scale = AMPLITUDE as f32 / peak;
    out[from..].iter_mut().for_each(|sample| *sample *= scale);
    Some(())
}

/// The character that ends at some step.
#[derive(Clone, Copy, Default)]
struct Letter {
    letter: u8,
    /// How much better it fits than noise.
    fit: f32,
    /// How much of the signal is in it.
    power: f32,
}

struct Track {
    /// Where the next character ends.
    next: usize,
    tuning: usize,
    held: String,
    misses: usize,
}

/// Reads one signal from spectra around a place.
struct Reader {
    delays: [usize; CARRIERS],
    depth: usize,
    step: usize,
    /// The newest spectra, by step.
    spectra: Vec<[Complex32; RANGE]>,
    /// Power by point, over so many steps.
    power: Vec<f32>,
    counted: usize,
    /// The step where the signal became so much stronger.
    began: usize,
    /// What a point turns by from one symbol to the next.
    turn: Vec<Complex32>,
    /// Twice the angle that is left, by step in a symbol and place between two
    /// carriers.
    left: [[Complex32; FINE]; STEPS],
    /// What a carrier did as it may, and all that it did, by the same.
    clear: [[(f32, f32); FINE]; STEPS],
    /// How much there is at the place of the carriers, by step in a symbol and
    /// tuning.
    there: [[f32; TUNINGS]; STEPS],
    /// How much a point turned over or did not, by step.
    soft: Vec<Vec<f32>>,
    letters: Vec<[Letter; TUNINGS]>,
    /// The step where a signal was found.
    found: Option<usize>,
    track: Option<Track>,
    shown: usize,
}

impl Reader {
    fn new(long: bool) -> Self {
        let depth = depth(long);
        let turn = |n: usize| {
            let point = n as f64 - LOW as f64;
            let angle = -TAU * point * APART as f64 / POINTS as f64;
            Complex32::new(angle.cos() as f32, angle.sin() as f32)
        };
        Self {
            delays: delays(long),
            depth,
            // Every step before the first one is quiet.
            step: (KEPT + 2 * CARRIERS) * STEPS,
            spectra: vec![[Complex32::default(); RANGE]; 2 * STEPS],
            power: vec![0.0; RANGE],
            counted: 0,
            began: 0,
            turn: (0..RANGE).map(turn).collect(),
            left: Default::default(),
            clear: Default::default(),
            there: [[0.0; TUNINGS]; STEPS],
            soft: vec![vec![0.0; RANGE]; depth * STEPS],
            letters: vec![[Letter::default(); TUNINGS]; KEPT * STEPS],
            found: None,
            track: None,
            shown: 0,
        }
    }

    fn letter(&self, end: usize, tuning: usize) -> Letter {
        self.letters[end % self.letters.len()][tuning]
    }

    fn step(&mut self, points: &[Complex32]) -> Option<String> {
        self.step += 1;
        let place = self.step % self.spectra.len();
        self.spectra[place].copy_from_slice(points);
        self.listen();
        for tuning in 0..TUNINGS {
            let place = self.step % self.letters.len();
            self.letters[place][tuning] = self.read(tuning);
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

    /// Compare each point with itself a symbol ago.
    fn listen(&mut self) {
        let size = self.spectra.len();
        let (new, old) = (
            &self.spectra[self.step % size],
            &self.spectra[(self.step - STEPS) % size],
        );
        // Start over with a signal that is much stronger than what was before in
        // most of the band. Other programs begin with two steady tones, and
        // what was learned from those would garble the first letters.
        let risen = |(new, power): &(&Complex32, &f32)| new.norm_sqr() > 8.0 * **power;
        if new.iter().zip(&self.power).filter(risen).count() > RANGE / 2 {
            self.counted = 0;
            self.left = Default::default();
            self.clear = Default::default();
            self.there = [[0.0; TUNINGS]; STEPS];
            self.began = self.step;
        }
        self.counted = (self.counted + 1).min(20 * STEPS);
        for (power, point) in self.power.iter_mut().zip(new) {
            *power += (point.norm_sqr() - *power) / self.counted as f32;
        }
        // The power around a carrier, so that another signal in the band counts
        // no more than any carrier.
        let all = self.power.iter().sum::<f32>() / RANGE as f32;
        let all = all.max(f32::MIN_POSITIVE);
        let level: [f32; RANGE] = std::array::from_fn(|n| {
            let around = &self.power[n.saturating_sub(FINE / 2)..(n + FINE / 2).min(RANGE)];
            (around.iter().sum::<f32>() / around.len() as f32).max(all / 1e3)
        });
        let turned: [Complex32; RANGE] =
            std::array::from_fn(|n| new[n] * old[n].conj() * self.turn[n] / level[n]);
        let left = &mut self.left[self.step % STEPS];
        for (fine, left) in left.iter_mut().enumerate() {
            let points = turned[fine..].iter().step_by(FINE);
            let sum: Complex32 = points.map(|x| x * x / (1.0 + x.norm_sqr())).sum();
            *left += (sum - *left) / 12.0;
        }
        let back = left.map(|left| Complex32::from_polar(1.0, -left.arg() / 2.0));
        let mut there = [0.0; RANGE];
        let size = self.soft.len();
        for (n, soft) in self.soft[self.step % size].iter_mut().enumerate() {
            // One symbol says no more than that it did or did not.
            let x = turned[n] * back[n % FINE];
            let (right, sum) = &mut self.clear[self.step % STEPS][n % FINE];
            let weight = 1.0 / (1.0 + x.norm_sqr());
            *right += (x * x).re * weight;
            *sum += x.norm_sqr() * weight;
            *soft = x.re.clamp(-3.0, 3.0);
            // Beside the carriers it is clear as well, but weak.
            let x = x * (level[n] / all);
            there[n] = (x * x).re / (1.0 + x.norm_sqr());
        }
        // Carriers at odd places end now, those at even ones did half a symbol
        // ago.
        for tuning in 0..TUNINGS {
            let sum = |first: usize| -> f32 {
                let carriers = there[tuning + first * FINE..].iter().step_by(2 * FINE);
                carriers.take(CARRIERS / 2).sum()
            };
            let even = &mut self.there[(self.step + STEPS / 2) % STEPS][tuning];
            *even += sum(0);
            let odd = &mut self.there[self.step % STEPS][tuning];
            *odd = (*odd + sum(1)) * (1.0 - 1.0 / PLACE);
        }
        for (right, all) in &mut self.clear[self.step % STEPS] {
            *right *= 1.0 - 1.0 / CLEAR;
            *all *= 1.0 - 1.0 / CLEAR;
        }
    }

    /// The character that the last carrier completes now.
    fn read(&self, tuning: usize) -> Letter {
        let mut values: [f32; CARRIERS] = std::array::from_fn(|carrier| {
            let symbols = self.depth - 1 - self.delays[carrier];
            let early = if carrier % 2 == 0 { STEPS / 2 } else { 0 };
            let step = self.step - symbols * STEPS - early;
            -self.soft[step % self.soft.len()][tuning + FINE * carrier]
        });
        // While a signal begins, some parts are from before it. Those that are
        // there would fit by chance.
        let newest = (0..CARRIERS).map(|carrier| {
            let early = if carrier % 2 == 0 { STEPS / 2 } else { 0 };
            let step = self.step - early;
            self.soft[step % self.soft.len()][tuning + FINE * carrier].powi(2)
        });
        let power = values.iter().map(|value| value * value).sum::<f32>();
        let power = power.max(0.7 * newest.sum::<f32>());
        walsh(&mut values);
        let (letter, value) = (values.iter().enumerate())
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .unwrap_or((0, &0.0));
        Letter {
            letter: (letter + if *value < 0.0 { CARRIERS } else { 0 }) as u8,
            fit: value.abs() / power.sqrt().max(1e-6) - NOISE,
            power: value.abs(),
        }
    }

    /// The signal over the last characters at a place.
    fn power(&self, end: usize, tuning: usize) -> f32 {
        (0..COMPARE)
            .map(|n| self.letter(end - n * STEPS, tuning).power)
            .sum()
    }

    /// Whether the last characters at a place are more than chance.
    fn fits(&self, end: usize, tuning: usize) -> bool {
        // A wrong place, such as a carrier and half a symbol off, has a part of
        // each character. It fits a little, and less than so clear a signal
        // would.
        let (right, all) = self.clear[end % STEPS][tuning % FINE];
        let clear = (right / all.max(f32::MIN_POSITIVE)).clamp(0.0, 1.0);
        let least = (CARRIERS as f32 * 2.0 * clear / (1.0 + clear)).sqrt() - NOISE;
        let there = &self.there[end % STEPS];
        let again = [tuning.checked_sub(AGAIN), Some(tuning + AGAIN)];
        let again = again
            .into_iter()
            .flatten()
            .filter_map(|other| there.get(other));
        if again.into_iter().any(|other| *other > there[tuning]) {
            return false;
        }
        OPENS.iter().any(|(count, opens)| {
            let ends = (0..*count).map(|n| end - n * STEPS);
            let sum: f32 = ends.map(|end| self.letter(end, tuning).fit).sum();
            sum > opens.max(PART * least) * *count as f32
        })
    }

    /// Read on where the next character should end.
    fn follow(&mut self) -> Option<String> {
        let track = self.track.as_ref()?;
        let (next, old) = (track.next, track.tuning);
        if self.step <= next {
            return None;
        }
        let (mut end, mut tuning) = (next, old);
        let mut best = self.power(end, tuning) * BETTER;
        for (other, aside) in [
            (next - 1, old),
            (next + 1, old),
            (next, old.max(1) - 1),
            (next, (old + 1).min(TUNINGS - 1)),
        ] {
            let power = self.power(other, aside);
            if power > best {
                (end, tuning, best) = (other, aside, power);
            }
        }
        let letter = self.letter(end, tuning);
        let track = self.track.as_mut()?;
        track.next = end + STEPS;
        track.tuning = tuning;
        if let Some(ch) = shown(letter.letter) {
            track.held.push(ch);
        }
        if letter.fit > HOLDS {
            track.misses = 0;
            self.shown = end;
            return Some(std::mem::take(&mut track.held)).filter(|text| !text.is_empty());
        }
        track.misses += 1;
        if track.misses == MISSES {
            self.track = None;
        }
        None
    }

    /// Look for a signal that is not read yet.
    fn look(&mut self) -> Option<String> {
        // No character is whole yet, so any that fits is at a wrong place.
        if self.step < self.began + self.depth * STEPS {
            return None;
        }
        if self.found.is_none() && (0..TUNINGS).any(|tuning| self.fits(self.step, tuning)) {
            self.found = Some(self.step);
        }
        // Two symbols more, and every place that fits has shown it.
        if self.step < self.found? + 2 * STEPS {
            return None;
        }
        self.found = None;
        let (end, tuning, power) = (self.step + 1 - STEPS..=self.step)
            .flat_map(|end| (0..TUNINGS).map(move |tuning| (end, tuning)))
            .filter(|(end, tuning)| self.fits(*end, *tuning))
            .map(|(end, tuning)| (end, tuning, self.power(end, tuning)))
            .max_by(|a, b| a.2.total_cmp(&b.2))?;
        // One that is only partly there has less power.
        let least = power / COMPARE as f32 / 2.0;
        let mut first = end;
        for n in 0..KEPT - 3 {
            let at = end - n * STEPS;
            let letter = self.letter(at, tuning);
            let fit = letter.fit + self.letter(at - STEPS, tuning).fit;
            let there = fit > HOLDS && letter.power > least;
            if at <= self.shown + STEPS / 2 || !there {
                break;
            }
            first = at;
        }
        self.shown = end;
        self.track = Some(Track {
            next: end + STEPS,
            tuning,
            held: String::new(),
            misses: 0,
        });
        let text: String = (first..=end)
            .step_by(STEPS)
            .filter_map(|at| shown(self.letter(at, tuning).letter))
            .collect();
        (!text.is_empty()).then_some(text)
    }
}

fn shown(letter: u8) -> Option<char> {
    matches!(letter, b'\r' | b'\n' | b' '..=b'~').then_some(char::from(letter))
}

pub(super) struct Receiver {
    config: TonesConfig,
    spectra: Spectra,
    reader: Reader,
    lines: Lines,
}

impl Receiver {
    pub(super) fn new(config: &TonesConfig, long: bool, rate: SampleRate) -> Self {
        let width = config.mode.width_hz();
        let window = (0..SHAPE).map(|n| shape(n as f64) as f32).collect();
        let edge = 0.58 * width;
        Self {
            config: *config,
            spectra: Spectra::new(
                config,
                rate,
                2.0 * width,
                edge,
                window,
                APART / STEPS,
                POINTS,
            ),
            reader: Reader::new(long),
            lines: Lines::default(),
        }
    }

    pub(super) fn push(&mut self, sample: f32) -> Option<String> {
        if !self.spectra.push(sample) {
            return None;
        }
        let mut points = [Complex32::default(); RANGE];
        for (n, point) in points.iter_mut().enumerate() {
            *point = self.spectra.at(n as isize - LOW as isize);
        }
        let text = self.reader.step(&points)?;
        self.lines.push(&text)
    }

    /// The middle of the signal that is read.
    pub(super) fn centre_hz(&self) -> Option<f64> {
        let tuning = self.reader.track.as_ref()?.tuning;
        let off =
            (tuning as f64 - ASIDE as f64) * 2.0 * self.config.mode.width_hz() / POINTS as f64;
        let side = if self.config.reverse { -1.0 } else { 1.0 };
        Some(self.config.centre_hz + side * off)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parts_of_a_character_come_in_the_authors_order() {
        // The sums of the author's patterns, as symbols before the last.
        assert_eq!(delays(false)[..6], [0, 28, 23, 17, 10, 6]);
        assert_eq!(delays(true)[..6], [0, 63, 61, 58, 54, 49]);
    }

    #[test]
    fn a_character_turns_the_carriers_of_its_walsh_function() {
        let turns = turns("A", false).unwrap();
        assert_eq!(turns.len(), 33);
        let mut values: [f32; BLOCK] = std::array::from_fn(|carrier| {
            if turns[delays(false)[carrier]][carrier] {
                1.0
            } else {
                -1.0
            }
        });
        walsh(&mut values);
        assert_eq!(values[1], -64.0);
    }

    #[test]
    fn the_shape_is_highest_in_the_middle() {
        assert!(shape(0.0) < 1e-9 && (shape(256.0) - 1.0).abs() < 1e-4);
        assert!((shape(100.0) - shape(412.0)).abs() < 1e-9);
    }
}
