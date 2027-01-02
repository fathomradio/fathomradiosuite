//! Every JT65, JT9 or JT4 signal in one period.
//!
//! Some of what is sent is known, so signals are found by how much stronger
//! the known tones are where they belong than elsewhere. Each candidate is
//! lined up in time, frequency and drift. What each tone may have been is then
//! weighed against the noise beside the signal, and the code finds the message
//! that fits. What was read is taken out of the audio, and a second look finds
//! what it covered.
//!
//! JT65 is read by leaving out doubtful symbols, a little at random, and
//! correcting the rest, many times over. That is the idea of "Open Source
//! Soft-Decision Decoder for the JT65 (63,12) Reed-Solomon Code" by Franke and
//! Taylor (QEX, May/June 2016). JT9 and JT4 are read like WSPR.
//!
//! None of them has a check sum. A message is only believed when it explains
//! what was heard better than chance would for any of the 2⁷² there are.

use std::f64::consts::TAU;

use fathomdigital_core::SampleRate;
use fathomdigital_dsp::{map_parallel, Complex32, Transform, Transforms};

use super::message::{unpack, MESSAGE_BITS};
use super::{
    known65, known9, place65, reed, ungray, Family, Jt, OOO, PERIOD_MS, SHORT, SHORT_RUN, START_S,
    SYNC4,
};
use crate::weak;

/// Where signals are looked for, in audio hertz.
const LOWEST_HZ: f64 = 100.0;
const HIGHEST_HZ: f64 = 5_000.0;
/// The latest start that is looked for, in seconds from the start of a period.
const LATEST_S: f64 = 4.5;
/// How far a transmission may drift from its start to its end, to each side.
const DRIFT_HZ: f64 = 4.0;
/// Columns of the first search in each tone. Their rows are half a tone apart.
const HOPS: usize = 4;

const LOOKS: usize = 6;
/// What is left of a signal that was taken out, as a share of its power. It
/// counts as noise from then on.
const REST: f32 = 1.0e-3;
/// How often something else than the signal and even noise decides a tone,
/// such as another signal.
const UPSET: f32 = 0.05;
/// What a signal that is this much stronger leaves beside its tones can look
/// like another signal. Nothing under it is read until it is taken out.
const COVERS_DB: f32 = 5.0;
/// How much weaker than its signal an image of it is, at least.
const IMAGE_DB: f32 = 25.0;
const CANDIDATES: usize = 120;
/// Steps through the tree of messages before a candidate is given up.
const LIMIT: usize = 300_000;
/// Times a JT65 candidate is tried with other symbols left out.
const TRIES: usize = 30_000;
/// How much better than chance a message has to explain what was heard, as a
/// logarithm. For all 2⁷² messages together, 49.9 would be reached by chance.
const LEAST_GAIN: f32 = 62.0;

/// One message that was read.
#[derive(Clone, Debug, PartialEq)]
pub struct Decode {
    pub text: String,
    /// The 72 bits it came as.
    pub bits: u128,
    /// Signal to noise in 2500 Hz.
    pub snr_db: f32,
    /// How much later than usual it started, in seconds.
    pub dt_s: f32,
    /// Its lowest tone, in audio hertz, in the middle of the transmission.
    pub freq_hz: f64,
    /// How much its frequency rose from start to end, in hertz.
    pub drift_hz: f32,
    /// How well it agrees with what was heard, up to 1.
    pub quality: f32,
}

/// Where a signal may be.
#[derive(Clone, Copy, Debug)]
struct Place {
    start: i64,
    hz: f64,
    drift_hz: f64,
    score: f32,
    /// How strong the known tones are.
    level: f32,
    swapped: bool,
}

/// The powers of the tones of each symbol, by the measure of the noise.
type Heard = Vec<Vec<f32>>;

impl Place {
    /// The noise of a row, for a signal here.
    ///
    /// Beside a strong signal the noise is mostly what the signal itself
    /// leaves there, less and less the further away. Without a least value its
    /// own far tones would look much stronger than the known one, as if they
    /// belonged to another signal.
    fn noise(&self, noise: &[f32], row: usize) -> f32 {
        noise[row.min(noise.len() - 1)].max(REST * self.level * self.level)
    }

    /// Lined up on the same signal, with the same audio under it.
    fn is_like(&self, other: &Place, shape: &Shape) -> bool {
        (self.score - other.score).abs() < 2.0e-3
            && (self.level / other.level.max(1.0e-20) - 1.0).abs() < 0.02
            && (self.hz - other.hz).abs() < 0.05 * shape.baud()
            && (self.drift_hz - other.drift_hz).abs() < 0.1 * shape.baud()
            && (self.start - other.start).unsigned_abs() as usize <= shape.symbol / 32
            && self.swapped == other.swapped
    }
}

#[derive(Clone, Debug)]
struct Read {
    message: u128,
    tones: Vec<u8>,
    place: Place,
    quality: f32,
    snr_db: f32,
    /// The power of a tone, by the measure of the noise.
    power: f32,
}

/// Where a tone is expected.
#[derive(Clone, Copy)]
struct Mark {
    symbol: usize,
    /// Least spacings above the lowest tone.
    step: usize,
    /// Whether a tone there speaks for a signal, or against it.
    on: bool,
}

/// How much the known tones have to stand out, before a place is lined up and
/// after. Noise has a few places above it, and no signal that can be read is
/// below.
fn least(family: Family) -> [f32; 2] {
    match family {
        Family::Jt65 => [0.22, 0.27],
        Family::Jt9 => [0.26, 0.30],
        Family::Jt4 => [0.085, 0.12],
    }
}

/// How strong the known tones have to be over the noise.
fn least_strength(family: Family) -> f32 {
    match family {
        Family::Jt65 => 1.0,
        Family::Jt9 => 1.4,
        Family::Jt4 => 0.5,
    }
}

/// The same for every signal of a mode.
struct Shape {
    mode: Jt,
    /// Samples of a tone, at half the rate they are counted at, since only
    /// the positive frequencies are kept.
    symbol: usize,
    rate: f64,
    marks: Vec<Mark>,
    ons: usize,
}

impl Shape {
    fn new(mode: Jt) -> Self {
        let (symbol, rate) = mode.grid();
        let mark = |symbol: usize, tone: u8, on: bool| Mark {
            symbol,
            step: mode.step(tone),
            on,
        };
        let marks: Vec<Mark> = (0..mode.symbols())
            .flat_map(|n| match mode.family {
                Family::Jt65 => vec![mark(n, 0, known65(n))],
                Family::Jt9 => vec![mark(n, 0, known9(n))],
                Family::Jt4 => (0..4)
                    .map(|tone| mark(n, tone, tone % 2 == SYNC4[n]))
                    .collect(),
            })
            .collect();
        Self {
            mode,
            symbol: symbol / 2,
            rate: rate as f64 / 2.0,
            ons: marks.iter().filter(|mark| mark.on).count(),
            marks,
        }
    }

    /// Samples of a period.
    fn len(&self) -> usize {
        (f64::from(PERIOD_MS) / 1_000.0 * self.rate) as usize
    }

    fn baud(&self) -> f64 {
        self.rate / self.symbol as f64
    }

    /// Where a tone is in the transmission, from -0.5 to 0.5.
    fn along(&self, symbol: usize) -> f64 {
        (symbol as f64 + 0.5) / self.mode.symbols() as f64 - 0.5
    }

    /// How much stronger the expected tones are than the others, up to 1. In
    /// JT65 it is below 0 where the known tones changed places.
    fn score(&self, strength: impl Fn(&Mark) -> f32) -> f32 {
        let (mut on, mut off) = (0.0, 0.0);
        for mark in &self.marks {
            let strength = strength(mark);
            if mark.on {
                on += strength;
            } else {
                off += strength;
            }
        }
        on /= self.ons as f32;
        off /= (self.marks.len() - self.ons) as f32;
        (on - off) / (on + off + 1.0e-30)
    }
}

/// Reads whole periods.
pub struct PeriodDecoder {
    shape: Shape,
    plans: Transforms,
}

impl PeriodDecoder {
    #[must_use]
    pub fn new(mode: Jt) -> Self {
        Self {
            shape: Shape::new(mode),
            plans: Transforms::default(),
        }
    }

    /// Read the messages in `audio`, whose first sample is the start of a
    /// period. It may be shorter than one.
    pub fn decode(&mut self, audio: &[f32], rate: SampleRate) -> Vec<Decode> {
        let shape = &self.shape;
        let mut left = prepare(shape, &mut self.plans, audio, rate);
        let rows = self.plans.plan(2 * shape.symbol, false);
        let tones = self.plans.plan(shape.symbol, false);
        let top = HIGHEST_HZ.min(f64::from(rate.hz()) / 2.0);
        // A little is left beside the tones on both sides, too.
        let reach = shape.mode.width_hz() + 30.0 * shape.baud();
        let mut noise = Vec::new();
        let mut tried: Vec<f64> = Vec::new();
        let mut failed: Vec<Place> = Vec::new();
        let mut found: Vec<Decode> = Vec::new();
        for look in 0..LOOKS {
            let columns = columns(shape, &left, &rows);
            if look == 0 {
                noise = background(shape, &columns);
            }
            let mut places = search(shape, &columns, top);
            let louder = 10f32.powf(COVERS_DB / 20.0);
            // The strongest of a place was tried before and nothing was read.
            let heads: Vec<(f64, f32)> = places
                .iter()
                .filter(|p| !tried.iter().any(|hz| (p.hz - hz).abs() < shape.baud()))
                .map(|p| (p.hz, p.level))
                .collect();
            let all = places.len();
            places.retain(|p| {
                !heads
                    .iter()
                    .any(|&(hz, level)| (hz - p.hz).abs() < reach && level > louder * p.level)
            });
            let waiting = places.len() < all;
            tried.extend(places.iter().map(|p| p.hz));
            let ready = map_parallel(&mut places, |place| {
                line_up(shape, &left, &noise, &tones, *place)
            });
            // Many places lead to the same one, and some to one where nothing
            // was read before.
            let mut fresh: Vec<(Place, Heard)> = Vec::new();
            for (place, heard) in ready.into_iter().flatten() {
                let known = |old: &Place| old.is_like(&place, shape);
                if !failed.iter().any(known) && !fresh.iter().any(|(old, _)| known(old)) {
                    fresh.push((place, heard));
                }
            }
            let mut reads = Vec::new();
            let read = map_parallel(&mut fresh, |(place, heard)| {
                read(shape, &noise, *place, heard)
            });
            for (read, (place, _)) in read.into_iter().zip(&fresh) {
                match read {
                    Some(read) => reads.push(read),
                    None => failed.push(*place),
                }
            }
            // A signal is often read from several places near it.
            reads.sort_by(|a, b| b.quality.total_cmp(&a.quality));
            let before = found.len();
            for read in reads {
                let hz = read.place.hz;
                let same = |old: &Decode| {
                    old.bits == read.message && (old.freq_hz - hz).abs() < 3.0 * shape.baud()
                };
                if found.iter().any(same) {
                    continue;
                }
                let Some(mut text) = unpack(read.message) else {
                    continue;
                };
                if read.place.swapped {
                    text += OOO;
                }
                let wave = wave(shape, &left, &read);
                weak::subtract(&mut left, &wave, read.place.start, shape.symbol / 4);
                let step = shape.baud() / 2.0;
                let low = ((hz - reach + shape.mode.width_hz()) / step).max(0.0) as usize;
                let high = (((hz + reach) / step) as usize).min(noise.len());
                let rest = REST * read.power;
                for noise in &mut noise[low.min(high)..high] {
                    *noise = noise.max(rest);
                }
                found.push(Decode {
                    text,
                    bits: read.message,
                    snr_db: read.snr_db,
                    dt_s: (read.place.start as f64 / shape.rate - START_S) as f32,
                    freq_hz: hz,
                    drift_hz: read.place.drift_hz as f32,
                    quality: read.quality,
                });
            }
            if found.len() == before && !waiting {
                break;
            }
        }
        // The same message far weaker elsewhere is an image of the strong one.
        let real: Vec<(u128, f32)> = found.iter().map(|d| (d.bits, d.snr_db)).collect();
        found.retain(|d| {
            !real
                .iter()
                .any(|&(bits, snr_db)| bits == d.bits && snr_db > d.snr_db + IMAGE_DB)
        });
        if shape.mode.family == Family::Jt65 {
            // What a strong signal leaves 16 or 32 tones away looks like its
            // message with every symbol changed alike.
            let real = found.clone();
            found.retain(|ghost| {
                !real.iter().any(|of| {
                    of.quality > ghost.quality
                        && of.bits != ghost.bits
                        && alike(of.bits ^ ghost.bits)
                })
            });
        }
        if shape.mode.family == Family::Jt65 {
            found.extend(shorthand(shape, &columns(shape, &left, &rows), top));
        }
        found.sort_by(|a, b| a.freq_hz.total_cmp(&b.freq_hz));
        found
    }
}

/// How clearly the two tones of a shorthand message have to take turns.
///
/// The measure is a sum of differences over the root of the sum of their
/// squares. Without a signal each difference is as likely above zero as below,
/// and then it exceeds `t` with a chance below e^(-t²/2). That is 3 in 10
/// thousand million here, and about 250,000 places are tried in a minute.
const LEAST_TURNS: f32 = 6.6;

/// What a strong message leaves beside itself is this much weaker.
const LEAVES: f32 = 1.0e-3;

/// Two tones that take turns, or what looks like it.
#[derive(Clone, Copy, Debug, Default)]
struct Turns {
    row: usize,
    /// Which of [`SHORT`].
    kind: usize,
    /// The first of its columns.
    start: usize,
    /// How clearly they take turns, up to the root of the number of tones.
    clear: f32,
    /// Power while a tone is on, less that while it is not.
    more: f32,
    /// Power while a tone is not on.
    rest: f32,
}

impl Turns {
    fn measure(shape: &Shape, columns: &[Vec<f32>], place: [usize; 3]) -> Self {
        let [row, kind, start] = place;
        let above = row + 20 * usize::from(SHORT[kind].1) * usize::from(shape.mode.spread);
        let [mut low, mut high, mut rest, mut squares] = [0.0f32; 4];
        for n in 0..shape.mode.symbols() {
            let column = &columns[start + n * HOPS];
            let [a, b] = [column[row], column[above]].map(|level| level * level);
            let first = (n / SHORT_RUN).is_multiple_of(2);
            let turn = if first { 1.0 } else { -1.0 };
            low += turn * a;
            high -= turn * b;
            rest += if first { b } else { a };
            squares += (a - b).powi(2);
        }
        let more = low + high;
        // One tone that comes and goes is something else.
        let both = squares > 0.0 && low.min(high) >= 0.25 * more;
        Self {
            row,
            kind,
            start,
            clear: if both { more / squares.sqrt() } else { 0.0 },
            more,
            rest,
        }
    }
}

/// Look for two tones that take turns, in what is left without the other
/// messages. `columns` has [`HOPS`] for each tone and two rows for each
/// spacing.
fn shorthand(shape: &Shape, columns: &[Vec<f32>], top: f64) -> Vec<Decode> {
    let row_hz = shape.baud() / 2.0;
    let latest = ((START_S + LATEST_S) / shape.mode.symbol_s() * HOPS as f64) as usize;
    let latest = latest.min(columns.len() - 1 - (shape.mode.symbols() - 1) * HOPS);
    let widest = 20 * 4 * usize::from(shape.mode.spread);
    let lowest = (LOWEST_HZ / row_hz) as usize;
    let highest = (top / row_hz) as usize - widest;
    let mut rows: Vec<usize> = (lowest..highest).collect();
    let mut seen = map_parallel(&mut rows, |&mut row| {
        (0..SHORT.len())
            .flat_map(|kind| {
                (0..=latest)
                    .step_by(HOPS / 2)
                    .map(move |at| [row, kind, at])
            })
            .map(|place| Turns::measure(shape, columns, place))
            .max_by(|a, b| a.clear.total_cmp(&b.clear))
            .unwrap_or_default()
    });
    seen.retain(|turns| turns.clear > LEAST_TURNS);
    seen.sort_by(|a, b| b.more.total_cmp(&a.more));
    let least = seen.first().map_or(0.0, |turns| LEAVES * turns.more);
    let mut out: Vec<Decode> = Vec::new();
    for turns in seen.into_iter().filter(|turns| turns.more >= least) {
        // The columns between the others say better when it began.
        let from = turns.start.saturating_sub(1);
        let best = (from..=(turns.start + 1).min(latest))
            .map(|start| Turns::measure(shape, columns, [turns.row, turns.kind, start]))
            .max_by(|a, b| a.more.total_cmp(&b.more))
            .unwrap_or(turns);
        let freq_hz = best.row as f64 * row_hz;
        let near = (widest + 10) as f64 * row_hz;
        if out.iter().any(|old| (old.freq_hz - freq_hz).abs() < near) {
            continue;
        }
        let strength = (best.more / best.rest.max(f32::MIN_POSITIVE)).max(1.0e-3);
        let (word, tens) = SHORT[best.kind];
        out.push(Decode {
            text: word.into(),
            bits: tens.into(),
            snr_db: 10.0 * (strength * shape.baud() as f32 / 2_500.0).log10(),
            dt_s: (best.start as f64 / HOPS as f64 * shape.mode.symbol_s() - START_S) as f32,
            freq_hz,
            drift_hz: 0.0,
            quality: (turns.clear / (shape.mode.symbols() as f32).sqrt()).min(1.0),
        });
    }
    out
}

/// Whether the twelve symbols of a JT65 message are equal. Then all 63 are.
fn alike(bits: u128) -> bool {
    (0..12).all(|n| bits >> (6 * n) & 63 == bits & 63)
}

/// The positive frequencies of a whole period, at the rate of the shape.
fn prepare(
    shape: &Shape,
    plans: &mut Transforms,
    audio: &[f32],
    rate: SampleRate,
) -> Vec<Complex32> {
    let from = PERIOD_MS as usize / 1_000 * rate.hz() as usize;
    let mut samples = vec![Complex32::default(); from];
    for (slot, &sample) in samples.iter_mut().zip(audio) {
        slot.re = if sample.is_finite() { sample } else { 0.0 };
    }
    plans.plan(from, false).run(&mut samples);
    let mut out = vec![Complex32::default(); shape.len()];
    // Both hold a period, so their points are at the same frequencies.
    for (slot, point) in out.iter_mut().zip(&samples[..from / 2]) {
        *slot = point * (2.0 / from as f32);
    }
    plans.plan(shape.len(), true).run(&mut out);
    out
}

/// The strength of each row, column after column.
fn columns(shape: &Shape, audio: &[Complex32], plan: &Transform) -> Vec<Vec<f32>> {
    let mut starts: Vec<usize> = (0..=audio.len() - shape.symbol)
        .step_by(shape.symbol / HOPS)
        .collect();
    map_parallel(&mut starts, |start| {
        let mut points = vec![Complex32::default(); 2 * shape.symbol];
        points[..shape.symbol].copy_from_slice(&audio[*start..*start + shape.symbol]);
        plan.run(&mut points);
        points.iter().map(|point| point.norm()).collect()
    })
}

/// The noise power of a tone, for each row. Most rows hold no signal most of
/// the time, and noise alone has its median at 0.69 of the mean.
fn background(shape: &Shape, columns: &[Vec<f32>]) -> Vec<f32> {
    // The last seconds of a period may not have been listened to.
    let used =
        ((shape.mode.length_s() * shape.rate) as usize / shape.symbol * HOPS).min(columns.len());
    let mut rows: Vec<usize> = (0..2 * shape.symbol).collect();
    let middles = map_parallel(&mut rows, |row| {
        let mut all: Vec<f32> = columns[..used]
            .iter()
            .map(|column| column[*row].powi(2))
            .collect();
        let middle = all.len() / 2;
        *all.select_nth_unstable_by(middle, f32::total_cmp).1 / std::f32::consts::LN_2
    });
    // The noise is not the same everywhere, but it changes slowly.
    let reach = (200.0 / shape.baud()) as usize;
    map_parallel(&mut rows, |row| {
        let low = row.saturating_sub(reach);
        let mut near = middles[low..(*row + reach).min(middles.len())].to_vec();
        let at = near.len() * 2 / 5;
        near.select_nth_unstable_by(at, f32::total_cmp)
            .1
            .max(1.0e-20)
    })
}

/// Places where a signal may be, the clearest first.
fn search(shape: &Shape, columns: &[Vec<f32>], top: f64) -> Vec<Place> {
    let step = shape.baud() / 2.0;
    let highest = (top / step) as usize;
    let last = (highest + 2).saturating_sub(2 * shape.mode.highest());
    let most = (DRIFT_HZ / step) as i64;
    let mut rows: Vec<usize> = ((LOWEST_HZ / step) as usize..last).collect();
    let mut places: Vec<Place> = map_parallel(&mut rows, |row| {
        let mut best = Place {
            start: 0,
            hz: *row as f64 * step,
            drift_hz: 0.0,
            score: 0.0,
            level: 0.0,
            swapped: false,
        };
        for drift in -most..=most {
            let drifted: Vec<usize> = shape
                .marks
                .iter()
                .map(|mark| {
                    let off = drift as f64 * shape.along(mark.symbol);
                    ((*row + 2 * mark.step) as f64 + off).round() as usize
                })
                .collect();
            for first in 0..=(LATEST_S / shape.mode.symbol_s() * HOPS as f64) as usize {
                let (mut on, mut off) = (0.0, 0.0);
                for (mark, &row) in shape.marks.iter().zip(&drifted) {
                    let strength = columns
                        .get(first + mark.symbol * HOPS)
                        .map_or(0.0, |column| column[row]);
                    if mark.on {
                        on += strength;
                    } else {
                        off += strength;
                    }
                }
                on /= shape.ons as f32;
                off /= (shape.marks.len() - shape.ons) as f32;
                let mut score = (on - off) / (on + off + 1.0e-30);
                let swapped = shape.mode.family == Family::Jt65 && score < 0.0;
                if swapped {
                    score = -score;
                }
                if score > best.score {
                    best = Place {
                        start: (first * shape.symbol / HOPS) as i64,
                        drift_hz: drift as f64 * step,
                        score,
                        level: if swapped { off } else { on },
                        swapped,
                        ..best
                    };
                }
            }
        }
        best
    });
    places.retain(|place| place.score > least(shape.mode.family)[0]);
    places.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut out: Vec<Place> = Vec::new();
    for place in places {
        let beside = |old: &Place| (old.hz - place.hz).abs() < 1.5 * step;
        if !out.iter().any(beside) {
            out.push(place);
        }
        if out.len() == CANDIDATES {
            break;
        }
    }
    out
}

/// How well a place agrees with the known tones.
fn judge(shape: &Shape, audio: &[Complex32], place: &Place) -> f32 {
    let score = shape.score(|mark| {
        let hz =
            place.hz + place.drift_hz * shape.along(mark.symbol) + mark.step as f64 * shape.baud();
        let start = place.start + (mark.symbol * shape.symbol) as i64;
        let each = Complex32::from_polar(1.0, -(TAU * hz / shape.rate) as f32);
        let mut carrier = Complex32::new(1.0, 0.0);
        let mut sum = Complex32::default();
        for sample in part(audio, start, shape.symbol) {
            sum += sample * carrier;
            carrier *= each;
        }
        sum.norm()
    });
    if place.swapped {
        -score
    } else {
        score
    }
}

/// The samples there are of a tone that starts at `start`.
fn part(audio: &[Complex32], start: i64, len: usize) -> &[Complex32] {
    let from = (start.max(0) as usize).min(audio.len());
    let to = ((start + len as i64).max(0) as usize).clamp(from, audio.len());
    &audio[from..to]
}

/// Line a candidate up.
fn refine(shape: &Shape, audio: &[Complex32], place: Place) -> Place {
    let mut best = Place {
        score: judge(shape, audio, &place),
        ..place
    };
    let keep = |best: &mut Place, place: Place| {
        let score = judge(shape, audio, &place);
        if score > best.score {
            *best = Place { score, ..place };
        }
    };
    let tries = |count: i32| (-count..=count).filter(|n| *n != 0).map(f64::from);
    // Shares of a tone and of its width, coarse and then fine.
    for [time, hz] in [[1.0 / 16.0, 0.12], [1.0 / 48.0, 0.04]] {
        let from = best;
        for n in tries(3) {
            let start = from.start + (n * time * shape.symbol as f64) as i64;
            keep(&mut best, Place { start, ..from });
        }
        let from = best;
        for n in tries(3) {
            let hz = from.hz + n * hz * shape.baud();
            keep(&mut best, Place { hz, ..from });
        }
        let from = best;
        for n in tries(2) {
            let drift_hz = from.drift_hz + 2.0 * n * hz * shape.baud();
            keep(&mut best, Place { drift_hz, ..from });
        }
    }
    best
}

/// The power of each tone from the lowest on, over the noise, for each symbol.
fn listen(
    shape: &Shape,
    audio: &[Complex32],
    noise: &[f32],
    plan: &Transform,
    place: &Place,
) -> Vec<Vec<f32>> {
    let tones = match shape.mode.family {
        Family::Jt65 => 65,
        Family::Jt9 => 9,
        Family::Jt4 => 4,
    };
    let steps: Vec<usize> = (0..tones).map(|tone| shape.mode.step(tone)).collect();
    let row = place.hz / shape.baud();
    (0..shape.mode.symbols())
        .map(|k| {
            let hz = place.hz + place.drift_hz * shape.along(k);
            let start = place.start + (k * shape.symbol) as i64;
            let each = Complex32::from_polar(1.0, -(TAU * hz / shape.rate) as f32);
            let mut carrier = Complex32::new(1.0, 0.0);
            let mut points = vec![Complex32::default(); shape.symbol];
            for (slot, sample) in points.iter_mut().zip(part(audio, start, shape.symbol)) {
                *slot = sample * carrier;
                carrier *= each;
            }
            plan.run(&mut points);
            steps
                .iter()
                .map(|&step| {
                    let at = (2.0 * (row + step as f64)) as usize;
                    points[step].norm_sqr() / place.noise(noise, at)
                })
                .collect()
        })
        .collect()
}

/// Line a candidate up once more, now by all its tones. One of those that are
/// possible in each symbol stands out where the place is right.
fn polish(
    shape: &Shape,
    audio: &[Complex32],
    noise: &[f32],
    plan: &Transform,
    place: Place,
) -> (Place, Vec<Vec<f32>>) {
    let evidence = |heard: &[Vec<f32>]| -> f32 {
        let one =
            |tones: &Vec<f32>| ln_sum(tones.iter().map(|p| ln_bessel(2.0 * (3.0 * p).sqrt())));
        heard.iter().map(one).sum()
    };
    let heard = listen(shape, audio, noise, plan, &place);
    let mut best = (evidence(&heard), place, heard);
    for size in [2.0, 1.0, 0.5, 0.25] {
        let from = best.1;
        let time = (size * shape.symbol as f64 / 32.0) as i64;
        let hz = size * 0.06 * shape.baud();
        for (time, hz, drift) in [
            (time, 0.0, 0.0),
            (-time, 0.0, 0.0),
            (0, hz, 0.0),
            (0, -hz, 0.0),
            (0, 0.0, 3.0 * hz),
            (0, 0.0, -3.0 * hz),
        ] {
            let place = Place {
                start: from.start + time,
                hz: from.hz + hz,
                drift_hz: from.drift_hz + drift,
                ..from
            };
            let heard = listen(shape, audio, noise, plan, &place);
            let score = evidence(&heard);
            if score > best.0 {
                best = (score, place, heard);
            }
        }
    }
    (best.1, best.2)
}

/// The logarithm of the Bessel function I₀.
fn ln_bessel(z: f32) -> f32 {
    if z > 12.0 {
        return z - 0.5 * (std::f32::consts::TAU * z).ln() + 0.125 / z;
    }
    let (mut term, mut sum) = (1.0f32, 1.0f32);
    for k in 1..24 {
        term *= z * z / (4 * k * k) as f32;
        sum += term;
        if term < sum * 1.0e-4 {
            break;
        }
    }
    sum.ln()
}

/// Turn the powers of the tones that are possible into the logarithm of how
/// likely each is, for a signal of this strength.
fn weigh(powers: &[f32], strength: f32) -> Vec<f32> {
    // A tone much stronger than the known ones belongs to another signal.
    let most = 2.0 * (strength.sqrt() + 4.0).powi(2);
    let each: Vec<f32> = powers
        .iter()
        .map(|&power| if power > most { 1.0 } else { power })
        .map(|power| ln_bessel(2.0 * (strength * power).sqrt()))
        .collect();
    let all = ln_sum(each.iter().copied());
    let upset = UPSET / powers.len() as f32;
    each.iter()
        .map(|x| ((1.0 - UPSET) * (x - all).exp() + upset).ln())
        .collect()
}

/// The logarithm of a sum of numbers given by their logarithms.
fn ln_sum(values: impl Iterator<Item = f32> + Clone) -> f32 {
    let most = values.clone().fold(f32::MIN, f32::max);
    most + values.map(|x| (x - most).exp()).sum::<f32>().ln()
}

/// The exact place of a signal near `place`, and what its tones may be.
fn line_up(
    shape: &Shape,
    audio: &[Complex32],
    noise: &[f32],
    plan: &Transform,
    place: Place,
) -> Option<(Place, Heard)> {
    let place = refine(shape, audio, place);
    if place.score < least(shape.mode.family)[1] {
        return None;
    }
    Some(polish(shape, audio, noise, plan, place))
}

/// The message at a place that is lined up.
fn read(shape: &Shape, noise: &[f32], place: Place, heard: &Heard) -> Option<Read> {
    let known: Vec<f32> = shape
        .marks
        .iter()
        .filter(|mark| mark.on != place.swapped)
        .map(|mark| match shape.mode.family {
            // The other tone of the two that are possible is only noise.
            Family::Jt4 => {
                let low = usize::from(SYNC4[mark.symbol]);
                (heard[mark.symbol][low] + heard[mark.symbol][low + 2] - 1.0) / 2.0
            }
            _ => heard[mark.symbol][0],
        })
        .collect();
    let strength = known.iter().sum::<f32>() / known.len() as f32
        * if shape.mode.family == Family::Jt4 {
            2.0
        } else {
            1.0
        }
        - 1.0;
    if strength < least_strength(shape.mode.family) {
        return None;
    }
    let message = match shape.mode.family {
        Family::Jt65 => {
            let data: Vec<Vec<f32>> = (0..heard.len())
                .filter(|&n| known65(n) == place.swapped)
                .map(|n| weigh(&heard[n][1..], strength))
                .collect();
            read_word(&data)?
        }
        Family::Jt9 => {
            let mut soft = Vec::with_capacity(207);
            for n in (0..heard.len()).filter(|&n| !known9(n)) {
                let likely = weigh(&heard[n][1..], strength);
                for bit in [4, 2, 1] {
                    let of = |one: bool| {
                        let tones = (0..8u8).filter(move |&t| (ungray(t) & bit != 0) == one);
                        ln_sum(tones.map(|t| likely[usize::from(t)]))
                    };
                    soft.push(of(true) - of(false));
                }
            }
            // The last bit only fills up the last tone.
            soft.pop();
            weak::decode(&soft, MESSAGE_BITS, LIMIT)?
        }
        Family::Jt4 => {
            let soft: Vec<f32> = (1..heard.len())
                .map(|n| {
                    let low = usize::from(SYNC4[n]);
                    let likely = weigh(&[heard[n][low], heard[n][low + 2]], strength);
                    likely[1] - likely[0]
                })
                .collect();
            weak::decode(&soft, MESSAGE_BITS, LIMIT)?
        }
    };
    unpack(message)?;
    let tones = shape.mode.tones_of(message, place.swapped);
    let (mut gain, mut most) = (0.0, 0.0);
    let mut power = 0.0;
    for (n, (&tone, heard)) in tones.iter().zip(heard).enumerate() {
        power += heard[usize::from(tone)] / tones.len() as f32;
        // Only the tones that could not be known say anything.
        let (open, at) = match shape.mode.family {
            Family::Jt4 => {
                let low = usize::from(SYNC4[n]);
                (vec![heard[low], heard[low + 2]], usize::from(tone / 2))
            }
            _ if tone == 0 => continue,
            _ => (heard[1..].to_vec(), usize::from(tone) - 1),
        };
        let full = (open.len() as f32).ln();
        gain += weigh(&open, strength)[at] + full;
        most += full;
    }
    let row = ((2.0 * place.hz / shape.baud()) as usize).min(noise.len() - 1);
    power *= place.noise(noise, row);
    (gain > LEAST_GAIN).then(|| Read {
        message,
        tones,
        place,
        quality: gain / most,
        power,
        snr_db: 10.0
            * ((power / noise[row] - 1.0).max(0.01) * (shape.baud() / 2_500.0) as f32).log10(),
    })
}

/// The JT65 message for how likely each of the 64 tones is, in the order they
/// were sent.
fn read_word(data: &[Vec<f32>]) -> Option<u128> {
    let mut hard = [0u8; reed::WORD];
    let mut doubt = [0.0f32; reed::WORD];
    let mut tone_of = [0usize; reed::WORD];
    for (n, likely) in data.iter().enumerate() {
        let best = (0..64).max_by(|&a, &b| likely[a].total_cmp(&likely[b]))?;
        let place = place65(n);
        tone_of[place] = n;
        hard[place] = ungray(best as u8);
        doubt[place] = (1.0 - likely[best].exp()).max(1.0e-6).ln();
    }
    let checks = reed::check(&hard);
    let mut random = 0x9e37_79b9_7f4a_7c15u64;
    let mut order: Vec<(f32, usize)> = Vec::with_capacity(reed::WORD);
    for n in 0..TRIES {
        // Doubtful symbols go first, more and more at random.
        let loose = if n == 0 { 0.0 } else { 0.5 };
        order.clear();
        order.extend(doubt.iter().enumerate().map(|(place, doubt)| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            let flat = ((random >> 40) as f32 + 0.5) / (1u32 << 24) as f32;
            (doubt - loose * (-flat.ln()).ln(), place)
        }));
        let missing = 51 - 2 * (2 + n % 6);
        order.select_nth_unstable_by(missing, |a, b| b.0.total_cmp(&a.0));
        let places: Vec<usize> = order[..missing].iter().map(|&(_, place)| place).collect();
        let Some(word) = reed::correct(&hard, &checks, &places) else {
            continue;
        };
        // A word of 63 equal symbols is what a steady tone looks like, such as
        // the known tone of another signal.
        let message = &word[reed::WORD - reed::MESSAGE..];
        let bits = message.iter().fold(0, |all, &s| all << 6 | u128::from(s));
        if alike(bits) {
            continue;
        }
        let gain: f32 = (0..reed::WORD)
            .map(|place| data[tone_of[place]][usize::from(super::gray(word[place]))] + 64f32.ln())
            .sum();
        if gain > LEAST_GAIN {
            return Some(bits);
        }
    }
    None
}

/// The signal that was read, with height 1.
///
/// Its tones are far apart, so that a small error in time turns each by
/// another angle. The right time is the one that lets the angles follow from
/// one tone to the next.
fn wave(shape: &Shape, audio: &[Complex32], read: &Read) -> Vec<Complex32> {
    let place = &read.place;
    let above: Vec<f64> = read
        .tones
        .iter()
        .map(|&tone| shape.mode.step(tone) as f64 * shape.baud())
        .collect();
    let mut phase = 0.0f64;
    let mut wave = Vec::with_capacity(read.tones.len() * shape.symbol);
    for (k, above) in above.iter().enumerate() {
        let hz = place.hz + place.drift_hz * shape.along(k) + above;
        for _ in 0..shape.symbol {
            wave.push(Complex32::from_polar(1.0, phase as f32));
            phase = (phase + TAU * hz / shape.rate) % TAU;
        }
    }
    let heard: Vec<Complex32> = wave
        .chunks(shape.symbol)
        .enumerate()
        .map(|(k, wave)| {
            let start = place.start + (k * shape.symbol) as i64;
            let sum = wave.iter().enumerate().filter_map(|(n, w)| {
                let at = usize::try_from(start + n as i64).ok()?;
                Some(audio.get(at)? * w.conj())
            });
            sum.sum()
        })
        .collect();
    let turn = |k: usize, late_s: f64| (TAU * above[k] * late_s) as f32;
    let follow = |late_s: f64| -> f32 {
        (1..heard.len())
            .map(|k| {
                let turned = Complex32::from_polar(1.0, turn(k, late_s) - turn(k - 1, late_s));
                (heard[k] * heard[k - 1].conj() * turned).re
            })
            .sum()
    };
    let step = 0.04 / shape.mode.width_hz();
    let reach = (shape.mode.symbol_s() / 24.0 / step) as i32;
    let late_s = (-reach..=reach)
        .map(|n| f64::from(n) * step)
        .max_by(|&a, &b| follow(a).total_cmp(&follow(b)))
        .unwrap_or(0.0);
    for (k, wave) in wave.chunks_mut(shape.symbol).enumerate() {
        let turned = Complex32::from_polar(1.0, -turn(k, late_s));
        for sample in wave {
            *sample *= turned;
        }
    }
    wave
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_equal_symbols_are_alike() {
        let same = (0..12).fold(0u128, |all, _| all << 6 | 33);
        assert!(alike(same) && alike(0));
        assert!((0..72).all(|n| !alike(same ^ 1 << n)));
    }
}
