//! Finds every DominoEX, THOR and MFSK signal in the audio.
//!
//! A spectrum of the whole passband is made once for each symbol rate. For
//! each mode, receivers stand close enough together that one of them has any
//! signal in its range. Where several read the same signal, the one whose
//! rules it follows best is shown.

use fathomdigital_core::{ModeError, SampleRate};
use fathomdigital_dsp::{map_parallel, Complex32, Transform, Transforms};

use super::receive::{Follower, FINE, STEPS};
use super::{Kind, Tones, TonesConfig};
use crate::rtty_find::{Decimator, Found};

/// Rate the audio is brought down to, when it can be.
const WORK_HZ: u32 = 8_000;
/// Middle of the lowest and the highest signal.
const LOW_HZ: f64 = 250.0;
const HIGH_HZ: f64 = 3_000.0;
/// Characters before a signal is shown, and how long it is compared, seconds.
const LEAST_CHARACTERS: usize = 5;
const COMPARE_S: f64 = 3.0;
/// It is compared for at least this many symbols too.
const COMPARE: usize = 32;
/// Four times as long where this share of the stronger tones is outside the
/// range, so that a place that has only a part of a signal does not come first.
const MOST_OUTSIDE: f32 = 0.1;
/// How well a signal has to follow the rules of its mode.
const LEAST_SCORE: f32 = 0.93;
/// A signal is gone after this long without one, seconds.
const LOST_S: f64 = 10.0;
/// Characters that wait for a signal to be shown.
const MOST_HELD: usize = 400;

/// Where a signal is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TonesSignal {
    pub mode: Tones,
    pub centre_hz: f64,
}

struct Place {
    /// Middle of the range in points of the spectrum.
    middle: usize,
    follower: Follower,
    held: String,
    /// Share of the time that a tone just outside the range is the strongest.
    outside: f32,
    /// Steps since there was a signal, and since text came.
    gone: usize,
    there: usize,
    shown: Option<Shown>,
}

struct Shown {
    id: u32,
    centre_hz: f64,
}

/// The places of the modes with one symbol rate.
struct Bank {
    baud: f64,
    /// Samples in a step, and until the next one.
    step: f64,
    wait: f64,
    length: usize,
    transform: Transform,
    points: Vec<Complex32>,
    /// Level by frequency, with zeros beyond either end.
    levels: Vec<f32>,
    margin: usize,
    places: Vec<Place>,
}

struct Work {
    input: SampleRate,
    decimate: Decimator,
    /// The newest samples, as many as the longest symbol has.
    audio: Vec<f32>,
    banks: Vec<Bank>,
}

/// Follows every signal of the modes in [`Tones::ALL`]. On lower sideband the
/// tones are upside down, which `reverse` puts right.
pub struct TonesFinder {
    reverse: bool,
    work: Option<Work>,
    next_id: u32,
}

impl Default for TonesFinder {
    fn default() -> Self {
        Self::new(false)
    }
}

impl TonesFinder {
    #[must_use]
    pub fn new(reverse: bool) -> Self {
        Self {
            reverse,
            work: None,
            next_id: 1,
        }
    }

    /// Read `samples`. A change of rate starts over.
    ///
    /// # Errors
    ///
    /// [`ModeError::Invalid`] when the rate is too low for the passband.
    pub fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<Found<TonesSignal>>,
    ) -> Result<(), ModeError> {
        if self.work.as_ref().is_none_or(|work| work.input != rate) {
            self.reset(out);
            self.work = Some(Work::new(rate, self.reverse)?);
        }
        let Some(work) = &mut self.work else {
            return Ok(());
        };
        let mut low = Vec::with_capacity(samples.len() / work.decimate.factor + 1);
        work.decimate.push(samples, &mut low);
        // Short enough that text and its signal come in order.
        for part in low.chunks(2_000) {
            work.read(part);
            choose(&mut work.banks, &mut self.next_id, out);
        }
        Ok(())
    }

    /// Forget every signal, as after a retune.
    pub fn reset(&mut self, out: &mut Vec<Found<TonesSignal>>) {
        let banks = self.work.take().into_iter().flat_map(|work| work.banks);
        let shown = banks.flat_map(|bank| bank.places).filter_map(|p| p.shown);
        out.extend(shown.map(|shown| Found::Lost { id: shown.id }));
    }
}

impl Work {
    fn new(input: SampleRate, reverse: bool) -> Result<Self, ModeError> {
        let factor = (input.hz() / WORK_HZ).max(1);
        let hz = f64::from(input.hz()) / f64::from(factor);
        if hz < f64::from(WORK_HZ) {
            return Err(ModeError::Invalid(
                "the sample rate is too low to look for these signals",
            ));
        }
        let mut bauds: Vec<f64> = Tones::ALL.iter().map(|mode| mode.baud).collect();
        bauds.sort_by(f64::total_cmp);
        bauds.dedup();
        let mut plans = Transforms::default();
        let banks: Vec<Bank> = (bauds.into_iter())
            .map(|baud| Bank::new(baud, hz, reverse, &mut plans))
            .collect();
        let longest = banks.iter().map(|bank| bank.length).max().unwrap_or(1);
        Ok(Self {
            input,
            decimate: Decimator::new(factor as usize),
            audio: vec![0.0; longest],
            banks,
        })
    }

    fn read(&mut self, samples: &[f32]) {
        let size = self.audio.len();
        let mut run = std::mem::take(&mut self.audio);
        run.extend(samples.iter().map(|s| if s.is_finite() { *s } else { 0.0 }));
        map_parallel(&mut self.banks, |bank| bank.read(&run, size));
        self.audio = run.split_off(run.len() - size);
    }
}

impl Bank {
    fn new(baud: f64, hz: f64, reverse: bool, plans: &mut Transforms) -> Self {
        let size = (hz / baud * FINE as f64).round() as usize;
        let point = baud / FINE as f64;
        let mut places = Vec::new();
        let mut margin = 0;
        for mode in Tones::ALL.into_iter().filter(|mode| mode.baud == baud) {
            let config = TonesConfig {
                mode,
                centre_hz: 0.0,
                reverse,
            };
            let apart = match mode.kind {
                // Within two and a half tones of any signal.
                Kind::Mfsk(_) => 4.0 * baud,
                _ => 90.0,
            };
            margin = margin.max(2 * Follower::new(config).reach());
            let count = ((HIGH_HZ - LOW_HZ) / apart).ceil() as usize;
            places.extend((0..=count).map(|n| {
                let middle = ((LOW_HZ + apart * n as f64) / point).round() as usize;
                let config = TonesConfig {
                    centre_hz: middle as f64 * point,
                    ..config
                };
                Place {
                    middle,
                    follower: Follower::new(config),
                    held: String::new(),
                    outside: 0.0,
                    gone: 0,
                    there: 0,
                    shown: None,
                }
            }));
        }
        let step = hz / baud / STEPS as f64;
        Self {
            baud,
            step,
            wait: step,
            length: (hz / baud).round() as usize,
            transform: plans.plan(size, false),
            points: vec![Complex32::default(); size],
            levels: vec![0.0; size / 2 + 2 * margin + 1],
            margin,
            places,
        }
    }

    /// Read `run` from `from` on. What is before was read already.
    fn read(&mut self, run: &[f32], from: usize) {
        for end in from + 1..=run.len() {
            self.wait -= 1.0;
            if self.wait > 0.0 {
                continue;
            }
            self.wait += self.step;
            self.points.fill(Complex32::default());
            for (point, sample) in self.points.iter_mut().zip(&run[end - self.length..end]) {
                point.re = *sample;
            }
            self.transform.run(&mut self.points);
            let half = self.points.len() / 2;
            for (level, point) in self.levels[self.margin..]
                .iter_mut()
                .zip(&self.points[..half])
            {
                *level = point.norm();
            }
            for place in &mut self.places {
                place.step(&self.levels, self.margin);
            }
        }
    }

    fn seconds(&self, steps: usize) -> f64 {
        steps as f64 / (self.baud * STEPS as f64)
    }
}

impl Place {
    fn step(&mut self, levels: &[f32], margin: usize) {
        let reach = self.follower.reach();
        let middle = self.middle + margin;
        let range = &levels[middle - reach..=middle + reach];
        let text = self.follower.step(range);
        let most = |levels: &[f32]| levels.iter().fold(0.0_f32, |most, level| most.max(*level));
        let beside = most(&levels[middle - 3 * reach / 2..middle - reach])
            .max(most(&levels[middle + reach + 1..=middle + 3 * reach / 2]));
        let outside = f32::from(u8::from(beside > most(range)));
        self.outside += (outside - self.outside) / (24 * STEPS) as f32;
        if self.follower.is_open() {
            self.gone = 0;
            self.there += 1;
        } else {
            self.gone += 1;
        }
        if let Some(text) = text {
            if self.held.len() < MOST_HELD {
                self.held.push_str(&text);
            }
        }
    }
}

/// Text of the signals that are shown, and signals to show or to drop.
fn choose(banks: &mut [Bank], next_id: &mut u32, out: &mut Vec<Found<TonesSignal>>) {
    let mut taken: Vec<(f64, f64)> = Vec::new();
    for bank in banks.iter_mut() {
        for n in 0..bank.places.len() {
            let gone = bank.seconds(bank.places[n].gone);
            let place = &mut bank.places[n];
            let mode = place.follower.mode();
            if gone > LOST_S || place.shown.is_none() && gone > 2.0 {
                place.there = 0;
                place.held.clear();
                if let Some(shown) = place.shown.take() {
                    out.push(Found::Lost { id: shown.id });
                }
            }
            let Some(shown) = &mut place.shown else {
                continue;
            };
            if let Some(hz) = place.follower.centre_hz() {
                // A signal that drifts takes its mark along.
                if (hz - shown.centre_hz).abs() > 5.0 {
                    shown.centre_hz = hz;
                    out.push(Found::Signal {
                        id: shown.id,
                        config: TonesSignal {
                            mode,
                            centre_hz: hz,
                        },
                    });
                }
            }
            if !place.held.is_empty() {
                out.push(Found::Text {
                    id: shown.id,
                    text: std::mem::take(&mut place.held),
                });
            }
            taken.push((shown.centre_hz, mode.width_hz()));
        }
    }
    // The best of those that are not shown yet, one after the other.
    let mut waiting: Vec<(usize, usize, f64, f64, f32)> = Vec::new();
    // DominoEX and THOR have the same tones. A weak signal is not shown as the
    // first where the code of the second fits better than it would by chance.
    let coded: Vec<(f64, f64)> = (banks.iter().flat_map(|bank| &bank.places))
        .filter(|place| place.follower.mode().kind == Kind::Thor && place.follower.score() > 0.89)
        .filter_map(|place| Some((place.follower.mode().baud, place.follower.centre_hz()?)))
        .collect();
    for (b, bank) in banks.iter().enumerate() {
        for (p, place) in bank.places.iter().enumerate() {
            // Where only a part of the tones is in range, noise is stronger.
            let score = place.follower.score();
            let order = score - 0.1 * place.follower.rival();
            let Some(hz) = place.follower.centre_hz() else {
                continue;
            };
            let mode = place.follower.mode();
            let coded = mode.kind == Kind::Domino
                && coded
                    .iter()
                    .any(|(baud, at)| *baud == mode.baud && (at - hz).abs() < 2.0 * baud);
            if coded {
                continue;
            }
            if place.shown.is_none() && score >= LEAST_SCORE && place.follower.is_at_speed() {
                waiting.push((b, p, hz, place.follower.mode().width_hz(), order));
            }
        }
    }
    waiting.sort_by(|a, b| b.4.total_cmp(&a.4));
    for (b, p, centre_hz, width, _) in waiting {
        let beside = |(hz, wide): &(f64, f64)| (hz - centre_hz).abs() > (wide + width) / 2.0 * 0.95;
        if !taken.iter().all(beside) {
            continue;
        }
        // Nothing weaker is shown here before this one has been compared.
        taken.push((centre_hz, width));
        let there = banks[b].places[p].there;
        let there = if banks[b].places[p].outside > MOST_OUTSIDE {
            there / 4
        } else {
            there
        };
        let compared = banks[b].seconds(there) >= COMPARE_S && there >= COMPARE * STEPS;
        let place = &mut banks[b].places[p];
        let letters = place.held.chars().filter(|ch| !ch.is_whitespace()).count();
        if !compared || letters < LEAST_CHARACTERS {
            continue;
        }
        let id = *next_id;
        *next_id += 1;
        let mode = place.follower.mode();
        out.push(Found::Signal {
            id,
            config: TonesSignal { mode, centre_hz },
        });
        out.push(Found::Text {
            id,
            text: std::mem::take(&mut place.held),
        });
        place.shown = Some(Shown { id, centre_hz });
    }
}
