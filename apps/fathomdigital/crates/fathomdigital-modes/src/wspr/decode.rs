//! Every WSPR signal in one period.
//!
//! Half of what each tone says is known, so signals are found by how well the
//! louder tones agree with that half. Each candidate is lined up in time,
//! frequency and drift, and read from single tones, then from pairs and groups
//! of three, whose phases hold together on a steady path. What was read is
//! taken out of the audio, and a second look finds what it covered.

use std::f64::consts::TAU;

use fathomdigital_core::SampleRate;
use fathomdigital_dsp::{map_parallel, Complex32, Transform, Transforms};

use super::code::{self, SYMBOLS, SYNC};
use super::message::unpack;
use super::{length_s, PERIOD_MS, START_S, SYMBOL_S, USUAL_HZ};

/// Rate everything is worked out at, in complex samples around [`USUAL_HZ`].
const RATE: f64 = 375.0;
/// Samples of a period and of a tone at that rate.
const LEN: usize = (PERIOD_MS as f64 / 1_000.0 * RATE) as usize;
const SYMBOL: usize = 256;
/// How far from the middle a signal can be.
const REACH_HZ: f64 = 180.0;

/// Columns of the first search are this many samples apart, and their rows
/// half a tone.
const HOP: usize = 64;
const POINTS: usize = 2 * SYMBOL;
/// The latest start that is looked for, in seconds from the start of a period.
const LATEST_S: f64 = 5.0;
/// How far a transmission may drift from its start to its end, to each side.
const DRIFT_HZ: i32 = 4;

const LOOKS: usize = 2;
const CANDIDATES: usize = 150;
/// How much the known half has to stand out. Noise alone has a few places
/// above it in each period.
const LEAST_SCORE: f32 = 0.07;
/// Steps through the tree of messages before a candidate is given up.
const LIMIT: usize = 50_000;
/// Share of the soft bits, by weight, that a message has to agree with.
/// What was sent agrees by 0.82 and more at the weakest levels that are read.
const LEAST_AGREE: f32 = 0.7;

/// One message that was read.
#[derive(Clone, Debug, PartialEq)]
pub struct Decode {
    pub text: String,
    /// The 50 bits it came as.
    pub bits: u64,
    /// Signal to noise in 2500 Hz.
    pub snr_db: f32,
    /// How much later than usual it started, in seconds.
    pub dt_s: f32,
    /// Halfway between its lowest and highest tone, in audio hertz, in the
    /// middle of the transmission.
    pub freq_hz: f64,
    /// How much its frequency rose from start to end, in hertz.
    pub drift_hz: f32,
    /// How well it agrees with what was heard, up to 1.
    pub quality: f32,
}

/// Where a signal may be. The frequency is from [`USUAL_HZ`], in the middle
/// of the transmission and of the tones.
#[derive(Clone, Copy, Debug)]
struct Place {
    start: i64,
    hz: f64,
    drift_hz: f64,
    score: f32,
}

#[derive(Clone, Copy, Debug)]
struct Read {
    message: u64,
    place: Place,
    quality: f32,
}

/// What each tone of a transmission would be, for the four tones.
type Heard = [[Complex32; 4]; SYMBOLS];

/// Reads whole periods.
#[derive(Default)]
pub struct PeriodDecoder {
    plans: Transforms,
}

impl PeriodDecoder {
    /// Read the messages in `audio`, whose first sample is the start of a
    /// period. It may be shorter than one.
    pub fn decode(&mut self, audio: &[f32], rate: SampleRate) -> Vec<Decode> {
        let mut left = self.prepare(audio, rate);
        let noise = noise(&columns(&left, &self.plans.plan(POINTS, false)));
        let mut found: Vec<Decode> = Vec::new();
        for _ in 0..LOOKS {
            let columns = columns(&left, &self.plans.plan(POINTS, false));
            let mut places = search(&columns);
            let mut reads: Vec<Read> = map_parallel(&mut places, |place| read(&left, *place))
                .into_iter()
                .flatten()
                .collect();
            // A signal is often read from several places near it.
            reads.sort_by(|a, b| b.quality.total_cmp(&a.quality));
            let before = found.len();
            for read in reads {
                if found.iter().any(|old| old.bits == read.message) {
                    continue;
                }
                let Some(text) = unpack(read.message) else {
                    continue;
                };
                let power = subtract(&mut left, &read);
                let ratio = power / (noise * 2_500.0).max(1.0e-30);
                found.push(Decode {
                    text,
                    bits: read.message,
                    snr_db: 10.0 * ratio.max(1.0e-4).log10(),
                    dt_s: (read.place.start as f64 / RATE - START_S) as f32,
                    freq_hz: USUAL_HZ + read.place.hz,
                    drift_hz: read.place.drift_hz as f32,
                    quality: read.quality,
                });
            }
            if found.len() == before {
                break;
            }
        }
        found.sort_by(|a, b| a.freq_hz.total_cmp(&b.freq_hz));
        found
    }

    /// The audio around [`USUAL_HZ`] at [`RATE`].
    fn prepare(&mut self, audio: &[f32], rate: SampleRate) -> Vec<Complex32> {
        let from = LEN / RATE as usize * rate.hz() as usize;
        let mut samples = vec![Complex32::default(); from];
        for (slot, &sample) in samples.iter_mut().zip(audio) {
            slot.re = if sample.is_finite() { sample } else { 0.0 };
        }
        self.plans.plan(from, false).run(&mut samples);
        // A point is as many hertz before as after, since both hold a period.
        let middle = (USUAL_HZ * LEN as f64 / RATE) as usize;
        let mut out = vec![Complex32::default(); LEN];
        for (n, slot) in out.iter_mut().enumerate() {
            let at = if n < LEN / 2 {
                middle + n
            } else {
                middle + n - LEN
            };
            if at < from / 2 {
                *slot = samples[at] * (2.0 / from as f32);
            }
        }
        self.plans.plan(LEN, true).run(&mut out);
        out
    }
}

/// The strength of each row, column after column.
fn columns(audio: &[Complex32], plan: &Transform) -> Vec<[f32; POINTS]> {
    let mut starts: Vec<usize> = (0..=audio.len() - SYMBOL).step_by(HOP).collect();
    map_parallel(&mut starts, |start| {
        let mut points = [Complex32::default(); POINTS];
        points[..SYMBOL].copy_from_slice(&audio[*start..*start + SYMBOL]);
        plan.run(&mut points);
        points.map(|point| point.norm())
    })
}

/// Row of a frequency.
fn row(hz: f64) -> usize {
    (hz * POINTS as f64 / RATE)
        .round()
        .rem_euclid(POINTS as f64) as usize
}

/// Noise power in one hertz. Most rows hold no signal most of the time, and
/// noise alone has its median at 0.69 of the mean.
fn noise(columns: &[[f32; POINTS]]) -> f32 {
    let reach = (REACH_HZ * POINTS as f64 / RATE) as usize;
    // The last seconds of a period may not have been listened to.
    let used = (length_s() * RATE) as usize / HOP;
    let mut rows: Vec<f32> = (POINTS - reach..POINTS + reach)
        .map(|row| {
            let mut all: Vec<f32> = columns[..used]
                .iter()
                .map(|column| column[row % POINTS].powi(2))
                .collect();
            let middle = all.len() / 2;
            *all.select_nth_unstable_by(middle, f32::total_cmp).1 / std::f32::consts::LN_2
        })
        .collect();
    let low = rows.len() * 2 / 5;
    let power = *rows.select_nth_unstable_by(low, f32::total_cmp).1;
    power / (SYMBOL as f32 * RATE as f32)
}

/// How much more the louder tones agree with the known half than not.
fn agreement(strengths: impl Iterator<Item = [f32; 4]>) -> f32 {
    let (mut agree, mut all) = (0.0, 1.0e-30);
    for (tones, sync) in strengths.zip(SYNC) {
        let odd = tones[1] + tones[3];
        let even = tones[0] + tones[2];
        agree += if sync == 1 { odd - even } else { even - odd };
        all += odd + even;
    }
    agree / all
}

/// Places where a signal may be, the clearest first.
fn search(columns: &[[f32; POINTS]]) -> Vec<Place> {
    let step = RATE / POINTS as f64;
    let reach = (REACH_HZ / step) as i32;
    let mut rows: Vec<i32> = (-reach..=reach).collect();
    let mut places: Vec<Place> = map_parallel(&mut rows, |n| {
        let hz = f64::from(*n) * step;
        let mut best = Place {
            start: 0,
            hz,
            drift_hz: 0.0,
            score: 0.0,
        };
        for drift in -DRIFT_HZ..=DRIFT_HZ {
            let rows: Vec<[usize; 4]> = (0..SYMBOLS)
                .map(|k| {
                    let off = f64::from(drift) * along(k);
                    std::array::from_fn(|tone| row(hz + off + (tone as f64 - 1.5) / SYMBOL_S))
                })
                .collect();
            for first in 0..=(LATEST_S * RATE) as usize / HOP {
                let score = agreement(rows.iter().enumerate().map(|(k, rows)| {
                    match columns.get(first + k * SYMBOL / HOP) {
                        Some(column) => rows.map(|row| column[row]),
                        None => [0.0; 4],
                    }
                }));
                if score > best.score {
                    best = Place {
                        start: (first * HOP) as i64,
                        drift_hz: f64::from(drift),
                        score,
                        ..best
                    };
                }
            }
        }
        best
    });
    places.retain(|place| place.score > LEAST_SCORE);
    places.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut out: Vec<Place> = Vec::new();
    for place in places {
        let beside = |old: &Place| (old.hz - place.hz).abs() < 1.5 * step;
        if !out.iter().any(beside) {
            out.push(place);
        }
    }
    out.truncate(CANDIDATES);
    out
}

/// Where a tone is in the transmission, from -0.5 to 0.5.
fn along(symbol: usize) -> f64 {
    (symbol as f64 + 0.5) / SYMBOLS as f64 - 0.5
}

/// Listen at a place for each of the tones. Their phases can be compared from
/// one to the next, since a tone turns a whole number of times.
fn listen(audio: &[Complex32], place: &Place) -> Heard {
    let mut out = [[Complex32::default(); 4]; SYMBOLS];
    let mut phase = 0.0f64;
    let quarter = |n: usize| Complex32::from_polar(1.0, -(TAU * n as f64 / SYMBOL as f64) as f32);
    let turns: [Complex32; SYMBOL] = std::array::from_fn(quarter);
    for (k, tones) in out.iter_mut().enumerate() {
        let hz = place.hz + place.drift_hz * along(k) - 1.5 / SYMBOL_S;
        let turn = TAU * hz / RATE;
        let mut carrier = Complex32::from_polar(1.0, -phase as f32);
        let each = Complex32::from_polar(1.0, -turn as f32);
        let start = place.start + (k * SYMBOL) as i64;
        for n in 0..SYMBOL {
            let sample = usize::try_from(start + n as i64)
                .ok()
                .and_then(|at| audio.get(at));
            if let Some(sample) = sample {
                let sample = sample * carrier;
                for (tone, sum) in tones.iter_mut().enumerate() {
                    *sum += sample * turns[tone * n % SYMBOL];
                }
            }
            carrier *= each;
        }
        phase = (phase + turn * SYMBOL as f64) % TAU;
    }
    out
}

/// Line a candidate up.
fn refine(audio: &[Complex32], place: Place) -> (Place, Heard) {
    let score = |place: &Place| {
        let heard = listen(audio, place);
        let score = agreement(heard.iter().map(|tones| tones.map(|tone| tone.norm())));
        (score, heard)
    };
    let (first, heard) = score(&place);
    let mut best = (
        Place {
            score: first,
            ..place
        },
        heard,
    );
    let tries = |count: i32| (-count..=count).filter(|n| *n != 0).map(f64::from);
    // Samples, hertz and hertz of drift, coarse and then fine.
    for [time, hz, drift] in [[16.0, 0.12, 0.33], [5.0, 0.04, 0.12]] {
        let from = best.0;
        let times = tries(3).map(|n| Place {
            start: from.start + (n * time) as i64,
            ..from
        });
        for place in times.collect::<Vec<_>>() {
            keep(&mut best, place, &score);
        }
        let from = best.0;
        for n in tries(3) {
            let hz = from.hz + n * hz;
            keep(&mut best, Place { hz, ..from }, &score);
        }
        let from = best.0;
        for n in tries(2) {
            let drift_hz = from.drift_hz + n * drift;
            keep(&mut best, Place { drift_hz, ..from }, &score);
        }
    }
    best
}

fn keep(best: &mut (Place, Heard), place: Place, score: &impl Fn(&Place) -> (f32, Heard)) {
    let (score, heard) = score(&place);
    if score > best.0.score {
        *best = (Place { score, ..place }, heard);
    }
}

/// Soft bits from groups of `size` tones, positive for a one.
fn soften(heard: &Heard, size: usize) -> [f32; SYMBOLS] {
    let mut soft = [0.0f32; SYMBOLS];
    for (group, soft) in soft.chunks_mut(size).enumerate() {
        let first = group * size;
        // The loudest way to hear the group, for each bit and value.
        let mut most = [[0.0f32; 2]; 3];
        for bits in 0..1usize << soft.len() {
            let bit = |n: usize| bits >> n & 1;
            let sum: Complex32 = (0..soft.len())
                .map(|n| heard[first + n][usize::from(SYNC[first + n]) + 2 * bit(n)])
                .sum();
            for (n, most) in most.iter_mut().enumerate().take(soft.len()) {
                most[bit(n)] = most[bit(n)].max(sum.norm());
            }
        }
        for (soft, most) in soft.iter_mut().zip(most) {
            *soft = most[1] - most[0];
        }
    }
    let mean = soft.iter().map(|x| x * x).sum::<f32>() / SYMBOLS as f32;
    let scale = SOFTNESS / mean.sqrt().max(1.0e-30);
    soft.map(|x| x * scale)
}

/// Mean size of a log-likelihood ratio where reading just begins to work.
const SOFTNESS: f32 = 1.7;

fn read(audio: &[Complex32], place: Place) -> Option<Read> {
    let (place, heard) = refine(audio, place);
    if place.score < LEAST_SCORE {
        return None;
    }
    (1..=3).find_map(|size| {
        let soft = soften(&heard, size);
        let message = code::decode(&soft, LIMIT)?;
        unpack(message)?;
        let sent = code::tones(message);
        let (mut agree, mut all) = (0.0, 1.0e-30);
        for (soft, tone) in soft.iter().zip(sent) {
            agree += if tone >= 2 { *soft } else { -soft };
            all += soft.abs();
        }
        let quality = agree / all;
        (quality > LEAST_AGREE).then_some(Read {
            message,
            place,
            quality,
        })
    })
}

/// Take a signal out of the audio. Gives its power.
fn subtract(audio: &mut [Complex32], read: &Read) -> f32 {
    let sent = code::tones(read.message);
    let place = &read.place;
    let mut phase = 0.0f64;
    let mut wave = Vec::with_capacity(SYMBOLS * SYMBOL);
    for (k, tone) in sent.into_iter().enumerate() {
        let hz = place.hz + place.drift_hz * along(k) + (f64::from(tone) - 1.5) / SYMBOL_S;
        for _ in 0..SYMBOL {
            wave.push(Complex32::from_polar(1.0, phase as f32));
            phase = (phase + TAU * hz / RATE) % TAU;
        }
    }
    let at = |n: usize| usize::try_from(place.start + n as i64).ok();
    // The path, over a quarter of a tone at a time and then smoothed over
    // about a tone to each side.
    let part = SYMBOL / 4;
    let path: Vec<Complex32> = wave
        .chunks(part)
        .enumerate()
        .map(|(k, wave)| {
            let sum: Complex32 = wave
                .iter()
                .enumerate()
                .filter_map(|(n, w)| Some(audio.get(at(k * part + n)?)? * w.conj()))
                .sum();
            sum / part as f32
        })
        .collect();
    let reach = 5i64;
    let weight = |d: i64| (TAU as f32 * d as f32 / (4 * (reach + 1)) as f32).cos();
    let (mut own, mut squares) = (0.0f32, 0.0f32);
    for d in -reach..=reach {
        own += weight(d);
        squares += weight(d).powi(2);
    }
    let smooth: Vec<Complex32> = (0..path.len() as i64)
        .map(|k| {
            let (mut sum, mut all) = (Complex32::default(), 0.0);
            for d in -reach..=reach {
                if let Some(value) = usize::try_from(k + d).ok().and_then(|at| path.get(at)) {
                    sum += value * weight(d);
                    all += weight(d);
                }
            }
            sum / all
        })
        .collect();
    let mean = |values: &[Complex32]| {
        values.iter().map(Complex32::norm_sqr).sum::<f32>() / values.len() as f32
    };
    // Noise is in both means, but in the smooth one only this share of it.
    let share = squares / (own * own);
    let power = (mean(&smooth) - share * mean(&path)) / (1.0 - share);
    for (n, wave) in wave.iter().enumerate() {
        let x = ((n as f32 + 0.5) / part as f32 - 0.5).clamp(0.0, (smooth.len() - 1) as f32);
        let low = x as usize;
        let high = (low + 1).min(smooth.len() - 1);
        let gain = smooth[low] * (1.0 - x.fract()) + smooth[high] * x.fract();
        if let Some(slot) = at(n).and_then(|at| audio.get_mut(at)) {
            *slot -= gain * wave;
        }
    }
    power.max(0.0)
}
