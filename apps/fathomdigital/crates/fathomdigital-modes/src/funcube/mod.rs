//! The telemetry of the FUNcube satellites: BPSK with 1200 bits a second and
//! strong error correction, a frame of 256 bytes every five seconds. Heard in
//! SSB. Receive only.
//!
//! Written from "FUNcube-1 Downlink Data", issue 1.0, final as flown, by the
//! FUNcube team, which says what is in a frame, and "Proposed Coded AO-40
//! Telemetry Format", version 1.2, by Phil Karn, KA9Q, which it names for the
//! error correction. No other program was looked at.
//!
//! Neither says how the pulses are shaped, nor which change of phase is a 1.
//! The receiver takes any shape, and finds the second from the bits that are
//! the same in each frame.
//!
//! # How a frame is found
//!
//! The audio is mixed down from several places in the passband at once and
//! filtered to eight values a bit. Every 80th bit of a frame is known. The
//! place in time and frequency where these agree best is tried once every half
//! second. Then the frame's own bits give its exact clock and the drift of its
//! tone, which takes in the Doppler shift that is left.

mod code;
mod telemetry;

use std::collections::VecDeque;
use std::f32::consts::PI;
use std::f64::consts::TAU;

use fathomdigital_core::{DecodeEvent, ModeDecoder, ModeEncoder, ModeError, ModeInfo, SampleRate};
use fathomdigital_dsp::Complex32;

pub use code::BYTES;
pub use telemetry::{made_up, Frame, Payload, Report};

use code::{BITS, COLUMNS, ROWS};
use telemetry::Orbit;

/// Bits a second.
const BAUD: f64 = 1_200.0;
/// Where the middle of the signal belongs in the audio.
pub const CENTRE_HZ: f64 = 1_500.0;
/// The places it is looked for, which are `SPACING_HZ` apart.
const PLACES: usize = 7;
const LOWEST_HZ: f64 = 1_000.0;
const SPACING_HZ: f64 = 200.0;

/// Values for each bit after the filter.
const STEPS: usize = 8;
/// Half the length of the filter, in bits.
const REACH: f64 = 0.8;
/// Values before the first bit that are kept: the bit before, and room for a
/// clock that is off.
const LEAD: usize = 2 * STEPS;
/// Values that a frame needs, with the same room after it.
const SPAN: usize = LEAD + BITS * STEPS + 2 * STEPS;
/// The best place is tried every this many values.
const WINDOW: usize = 600 * STEPS;
/// How well the known bits have to agree for a try, from 0 to 1.
const LEAST: f32 = 0.25;
/// Bits in each part of a frame that is taken as steady.
const PART: usize = 100;

/// One place in the passband.
#[derive(Clone, Debug)]
struct Place {
    turn: Complex32,
    step: Complex32,
    /// The mixed samples the filter still needs.
    mixed: VecDeque<Complex32>,
    values: VecDeque<Complex32>,
}

/// Where a frame may begin.
#[derive(Clone, Copy, Debug)]
struct Candidate {
    place: usize,
    /// Values since the start.
    at: u64,
    agree: f32,
}

/// Audio to frames. Any sample rate from 8000 up works. A change of rate
/// starts over.
#[derive(Clone, Debug, Default)]
pub struct FuncubeReceiver {
    rate: Option<SampleRate>,
    places: Vec<Place>,
    /// The filter at `FINE` places between two samples.
    filters: Vec<Vec<f32>>,
    /// Samples until the next value.
    wait: f64,
    /// Values so far.
    count: u64,
    best: Option<Candidate>,
    /// Where the last frame began.
    last: Option<u64>,
    orbit: Orbit,
}

const FINE: usize = 16;

impl FuncubeReceiver {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Start over after a gap or a retune.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// # Errors
    ///
    /// `rate` is too low for the signal.
    pub fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<Frame>,
    ) -> Result<(), ModeError> {
        if self.rate != Some(rate) {
            check(rate)?;
            self.start(rate);
        }
        let length = self.filters[0].len();
        let each = f64::from(rate.hz()) / (BAUD * STEPS as f64);
        for &sample in samples {
            for place in &mut self.places {
                place.mixed.push_back(place.turn * sample);
                place.turn *= place.step;
                if place.mixed.len() > length {
                    place.mixed.pop_front();
                }
            }
            self.wait -= 1.0;
            // At the lowest rates there is more than one value for a sample.
            while self.wait < 0.0 {
                // The value belongs between this sample and the one before.
                let late = ((-self.wait * FINE as f64) as usize).min(FINE - 1);
                self.wait += each;
                self.value(late, out);
            }
        }
        for place in &mut self.places {
            place.turn /= place.turn.norm();
        }
        Ok(())
    }

    fn start(&mut self, rate: SampleRate) {
        let hz = f64::from(rate.hz());
        let half = REACH * hz / BAUD;
        let length = 2 * half.ceil() as usize + 1;
        self.reset();
        self.rate = Some(rate);
        self.filters = (0..FINE)
            .map(|late| {
                let middle = (length / 2) as f64 - (late as f64 + 0.5) / FINE as f64 + 0.5;
                let bell = |n: usize| {
                    let x = (n as f64 - middle) / half;
                    if x.abs() < 1.0 {
                        (0.5 + 0.5 * (x * TAU / 2.0).cos()) / half
                    } else {
                        0.0
                    }
                };
                (0..length).map(|n| bell(n) as f32).collect()
            })
            .collect();
        self.places = (0..PLACES)
            .map(|n| {
                let angle = -TAU * (LOWEST_HZ + SPACING_HZ * n as f64) / hz;
                Place {
                    turn: Complex32::new(1.0, 0.0),
                    step: Complex32::new(angle.cos() as f32, angle.sin() as f32),
                    mixed: vec![Complex32::default(); length].into(),
                    values: VecDeque::new(),
                }
            })
            .collect();
    }

    /// One more filtered value of each place.
    fn value(&mut self, late: usize, out: &mut Vec<Frame>) {
        let filter = &self.filters[late];
        for place in &mut self.places {
            let sum = place.mixed.iter().zip(filter).map(|(x, h)| x * h).sum();
            place.values.push_back(sum);
            // A frame may be found as late as the end of a window.
            if place.values.len() > SPAN + WINDOW {
                place.values.pop_front();
            }
        }
        self.count += 1;
        // Half as many starts are enough to find one.
        if self.places[0].values.len() >= SPAN && self.count.is_multiple_of(2) {
            for n in 0..PLACES {
                let agree = agreement(&self.places[n].values);
                if agree > self.best.map_or(LEAST, |best| best.agree) {
                    self.best = Some(Candidate {
                        place: n,
                        at: self.count - SPAN as u64,
                        agree,
                    });
                }
            }
        }
        if self.count.is_multiple_of(WINDOW as u64) {
            if let Some(best) = self.best.take() {
                self.attempt(best, out);
            }
        }
    }

    fn attempt(&mut self, found: Candidate, out: &mut Vec<Frame>) {
        // The same frame, on the other side of the end of a window.
        if self
            .last
            .is_some_and(|last| found.at < last + WINDOW as u64)
        {
            return;
        }
        let values = &self.places[found.place].values;
        let first = (self.count - values.len() as u64) as usize;
        let from = found.at as usize - first;
        let span: Vec<Complex32> = values.range(from..from + SPAN).copied().collect();
        if let Some((data, repaired)) = read(&span) {
            self.last = Some(found.at);
            out.push(Frame { data, repaired });
        }
    }

    /// What `frame` says, and the whole orbit when it is the last part.
    pub fn reports(&mut self, frame: &Frame) -> Vec<Report> {
        let mut reports = vec![frame.report()];
        reports.extend(self.orbit.push(frame));
        reports
    }
}

/// How well the known bits agree in the newest values, from 0 to 1.
fn agreement(values: &VecDeque<Complex32>) -> f32 {
    let from = values.len() - SPAN + LEAD;
    let (mut sum, mut all) = (Complex32::default(), 0.0);
    for column in 0..COLUMNS {
        let at = from + column * ROWS * STEPS;
        let turn = values[at] * values[at - STEPS].conj();
        all += turn.norm();
        if code::known(column) {
            sum += turn;
        } else {
            sum -= turn;
        }
    }
    if all > 0.0 {
        sum.norm() / all
    } else {
        0.0
    }
}

/// The frame that begins near `LEAD` in `values`.
fn read(values: &[Complex32]) -> Option<([u8; BYTES], usize)> {
    let bits = sample(values);
    let turns: Vec<Complex32> = bits.windows(2).map(|two| two[1] * two[0].conj()).collect();
    let (start, drift) = tone(&turns);
    // Each bit against the one before, which holds in any fading.
    let levels: Vec<f32> = turns
        .iter()
        .enumerate()
        .map(|(n, turn)| (turn * unit(-start - drift * n as f32)).re)
        .collect();
    code::decode(&levels).or_else(|| code::decode(&steady(&bits, start, drift)))
}

fn unit(angle: f32) -> Complex32 {
    Complex32::new(angle.cos(), angle.sin())
}

/// One value for each bit at its middle, and one for the bit before the first.
/// The strength goes up and down with the bits, which tells the clock and how
/// much it is off over the whole frame.
fn sample(values: &[Complex32]) -> Vec<Complex32> {
    let parts: Vec<Complex32> = values
        .chunks(PART * STEPS)
        .map(|part| {
            let beat = |(n, v): (usize, &Complex32)| {
                unit(-2.0 * PI * (n % STEPS) as f32 / STEPS as f32) * v.norm_sqr()
            };
            part.iter().enumerate().map(beat).sum()
        })
        .collect();
    // Up to 200 millionths, in turns of the beat for each part.
    let (sum, off) = (-20..=20)
        .map(|k| {
            let off = k as f32 * 10e-6 * PART as f32;
            let turned = |(n, part): (usize, &Complex32)| part * unit(-2.0 * PI * off * n as f32);
            let sum: Complex32 = parts.iter().enumerate().map(turned).sum();
            (sum, off / (PART * STEPS) as f32)
        })
        .max_by(|a, b| a.0.norm_sqr().total_cmp(&b.0.norm_sqr()))
        .expect("there are 41");
    let late = -sum.arg() / (2.0 * PI);
    // The known bits were found where they agree in the middle of the frame, so
    // the nearest bit is taken there.
    let middle = (LEAD + BITS * STEPS / 2) as f32;
    let late = (late - (late - off * middle).round()) * STEPS as f32;
    (0..=BITS)
        .map(|n| {
            let bit = (LEAD - STEPS + n * STEPS) as f32;
            let at = (bit + late - off * STEPS as f32 * bit).max(0.0);
            let low = (at as usize).min(values.len() - 2);
            let part = at - low as f32;
            values[low] * (1.0 - part) + values[low + 1] * part
        })
        .collect()
}

/// How far the tone turns from one bit to the next at the start of a frame,
/// and how much that changes with each bit. A change of bit is half a turn, so
/// twice the angle is the same for all bits. The known bits then tell which of
/// two answers is right.
fn tone(turns: &[Complex32]) -> (f32, f32) {
    let parts: Vec<Complex32> = turns
        .chunks(PART)
        .map(|part| part.iter().map(|t| t * t / t.norm().max(1e-20)).sum())
        .collect();
    // Up to 100 Hz a second either way.
    let most = 2.0 * PI * 100.0 / (BAUD * BAUD) as f32;
    let (sum, drift) = (-200..=200)
        .map(|k| {
            let drift = k as f32 / 200.0 * most;
            let turned = |(n, part): (usize, &Complex32)| {
                part * unit(-2.0 * drift * (n * PART + PART / 2) as f32)
            };
            (parts.iter().enumerate().map(turned).sum(), drift)
        })
        .max_by(|a: &(Complex32, f32), b| a.0.norm_sqr().total_cmp(&b.0.norm_sqr()))
        .expect("there are 401");
    let start = sum.arg() / 2.0;
    let agree: f32 = (0..COLUMNS)
        .map(|column| {
            let n = column * ROWS;
            let level = (turns[n] * unit(-start - drift * n as f32)).re;
            if code::known(column) {
                level
            } else {
                -level
            }
        })
        .sum();
    (if agree < 0.0 { start + PI } else { start }, drift)
}

/// The levels by the phase of the tone itself, followed over a few dozen
/// bits. It hears weaker signals than one bit against the next, as long as the
/// phase holds.
fn steady(bits: &[Complex32], start: f32, drift: f32) -> Vec<f32> {
    /// Bits on each side.
    const SIDE: usize = 16;
    let mut angle = 0.0f32;
    let still: Vec<Complex32> = bits
        .iter()
        .enumerate()
        .map(|(n, bit)| {
            let bit = bit * unit(-angle);
            angle = (angle + start + drift * n as f32) % (2.0 * PI);
            bit
        })
        .collect();
    let squares: Vec<Complex32> = still
        .iter()
        .map(|bit| bit * bit / bit.norm().max(1e-20))
        .collect();
    let mut sum: Complex32 = squares[..SIDE].iter().sum();
    let mut before = 0.0f32;
    let levels: Vec<f32> = still
        .iter()
        .enumerate()
        .map(|(n, bit)| {
            if let Some(new) = squares.get(n + SIDE) {
                sum += new;
            }
            if n > SIDE {
                sum -= squares[n - SIDE - 1];
            }
            // The half turn nearest to the one before.
            let phase = sum.arg() / 2.0;
            before = phase + PI * ((before - phase) / PI).round();
            (bit * unit(-before)).re
        })
        .collect();
    levels
        .windows(2)
        .map(|two| two[0].abs().min(two[1].abs()) * two[0].signum() * two[1].signum())
        .collect()
}

fn check(rate: SampleRate) -> Result<(), ModeError> {
    if rate.hz() < 8_000 {
        return Err(ModeError::Invalid("FUNcube needs 8000 samples a second"));
    }
    Ok(())
}

/// Decoder for the FUNcube row of the catalog.
#[derive(Clone, Debug, Default)]
pub struct FuncubeDecoder(FuncubeReceiver);

impl ModeDecoder for FuncubeDecoder {
    fn info(&self) -> ModeInfo {
        crate::mode("funcube").expect("a catalog row")
    }

    fn reset(&mut self) {
        self.0.reset();
    }

    fn push_samples(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<DecodeEvent>,
    ) -> Result<(), ModeError> {
        let mut frames = Vec::new();
        self.0.push(samples, rate, &mut frames)?;
        for frame in frames {
            out.extend(
                self.0
                    .reports(&frame)
                    .into_iter()
                    .map(|report| DecodeEvent {
                        mode_id: "funcube".to_string(),
                        text: format!("{}\n{}\n", report.title, report.text),
                        snr_db: None,
                        offset_hz: None,
                    }),
            );
        }
        Ok(())
    }
}

/// Encoder for test signals. No part of the program that keys a radio offers
/// it.
#[derive(Clone, Copy, Debug)]
pub struct FuncubeEncoder {
    pub centre_hz: f64,
}

impl Default for FuncubeEncoder {
    fn default() -> Self {
        Self {
            centre_hz: CENTRE_HZ,
        }
    }
}

impl FuncubeEncoder {
    /// One frame after another without a pause, with a few bits before and
    /// after.
    ///
    /// # Errors
    ///
    /// `rate` is too low for the signal.
    pub fn frames(
        &self,
        frames: &[[u8; BYTES]],
        rate: SampleRate,
        out: &mut Vec<f32>,
    ) -> Result<(), ModeError> {
        check(rate)?;
        const PAUSE: [bool; 16] = [true; 16];
        let mut up = true;
        let levels: Vec<f64> = PAUSE
            .into_iter()
            .chain(frames.iter().flat_map(code::encode))
            .chain(PAUSE)
            .map(|bit| {
                up ^= bit;
                if up {
                    0.5
                } else {
                    -0.5
                }
            })
            .collect();
        let hz = f64::from(rate.hz());
        let count = (levels.len() as f64 * hz / BAUD) as usize;
        out.extend((0..count).map(|n| {
            // From the middle of one bit to the middle of the next.
            let at = n as f64 * BAUD / hz;
            let bit = at as usize;
            let next = levels.get(bit + 1).copied().unwrap_or(0.0);
            let part = 0.5 - 0.5 * (TAU / 2.0 * at.fract()).cos();
            let level = levels[bit] + (next - levels[bit]) * part;
            (level * (TAU * self.centre_hz * n as f64 / hz).sin()) as f32
        }));
        Ok(())
    }
}

impl ModeEncoder for FuncubeEncoder {
    fn info(&self) -> ModeInfo {
        crate::mode("funcube").expect("a catalog row")
    }

    /// `text` as the first message of a made-up satellite.
    fn encode(
        &mut self,
        text: &str,
        rate: SampleRate,
        out: &mut Vec<f32>,
    ) -> Result<(), ModeError> {
        self.frames(&[made_up(14, 1, 100, text.as_bytes())], rate, out)
    }
}
