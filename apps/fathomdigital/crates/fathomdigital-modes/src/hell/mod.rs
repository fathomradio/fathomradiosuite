//! Feld-Hell: text sent as a picture of its letters, to be read by eye.
//!
//! Written from "Hellschreiber Modes - Technical Specifications" (Greenman,
//! 1998). 17.5 columns a second are scanned from the bottom to the top, with
//! 14 half dots in each. A dark half dot is a tone, a light one is silence. No
//! part of a column is shorter than a dot, 8.16 ms. The receiver shows every
//! column twice, one above the other, so that no line up is needed. It never
//! decides what a letter is. The letters here were drawn for this project.

mod font;

use std::collections::VecDeque;
use std::f64::consts::TAU;

use fathomdigital_core::{ModeEncoder, ModeError, ModeInfo, SampleRate};
use fathomdigital_dsp::Complex32;

pub use font::{can_send, column_count};

/// Columns in a second.
pub const COLUMNS_S: f64 = 17.5;
/// Half dots in a column.
const HALF_DOTS: usize = 14;
/// Shades in a received column, from the bottom to the top.
pub const ROWS: usize = 28;
/// How wide the receiver listens, in hertz.
pub const WIDTH_HZ: f64 = 245.0;
/// Length of the receiver's filter in dots.
const FILTER_DOTS: f64 = 1.6;
/// The strongest shade follows a weaker signal in this time, seconds.
const FADE_S: f64 = 4.0;

/// Where the tone is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HellConfig {
    pub centre_hz: f64,
}

impl Default for HellConfig {
    fn default() -> Self {
        Self { centre_hz: 1_000.0 }
    }
}

impl HellConfig {
    fn check(self, rate: SampleRate) -> Result<(), ModeError> {
        let (hz, half) = (f64::from(rate.hz()), WIDTH_HZ / 2.0);
        // Negated so that a place that is not a number is refused too.
        if !(self.centre_hz - half > 0.0 && self.centre_hz + half < hz * 0.45) {
            return Err(ModeError::Invalid(
                "the signal is outside the audio at this sample rate",
            ));
        }
        Ok(())
    }
}

/// Sends text as letters. Small letters are sent as large ones, and the start
/// of a new line as a space.
#[derive(Clone, Debug, Default)]
pub struct HellEncoder {
    config: HellConfig,
}

impl HellEncoder {
    #[must_use]
    pub fn new(config: HellConfig) -> Self {
        Self { config }
    }
}

impl ModeEncoder for HellEncoder {
    fn info(&self) -> ModeInfo {
        crate::mode("hell").expect("the row is in the catalog")
    }

    fn encode(
        &mut self,
        text: &str,
        rate: SampleRate,
        out: &mut Vec<f32>,
    ) -> Result<(), ModeError> {
        self.config.check(rate)?;
        let columns = font::columns(text).ok_or(ModeError::Invalid(
            "Feld-Hell here has the letters A to Z, digits and . , ? ! / + - = : ( ) ' \" @",
        ))?;
        let hz = f64::from(rate.hz());
        let dots: Vec<bool> = (columns.iter())
            .flat_map(|column| (0..HALF_DOTS).map(move |row| column >> row & 1 == 1))
            .collect();
        let a_half_dot = hz / (COLUMNS_S * HALF_DOTS as f64);
        let dark = |n: i64| {
            let dot = usize::try_from(n).ok().and_then(|n| dots.get(n));
            f64::from(u8::from(dot.copied().unwrap_or(false)))
        };
        let count = (dots.len() as f64 * a_half_dot).round() as usize;
        out.reserve(count);
        for n in 0..count {
            // From the middle of one half dot to that of the next, the level
            // goes along a raised cosine.
            let at = n as f64 / a_half_dot - 0.5;
            let (from, to) = (dark(at.floor() as i64), dark(at.floor() as i64 + 1));
            let part = 0.5 - 0.5 * (TAU / 2.0 * (at - at.floor())).cos();
            let level = from + (to - from) * part;
            let turn = (self.config.centre_hz * n as f64 / hz).fract();
            out.push((0.8 * level * (TAU * turn).sin()) as f32);
        }
        Ok(())
    }
}

/// One column as it came, darkest 255, from the bottom to the top.
pub type Column = [u8; ROWS];

/// Turns audio into columns of shades.
#[derive(Clone, Debug)]
pub struct HellReceiver {
    config: HellConfig,
    front: Option<Front>,
}

#[derive(Clone, Debug)]
struct Front {
    rate: SampleRate,
    filter: Vec<f32>,
    /// The signal turned to 0 Hz, newest last.
    recent: VecDeque<Complex32>,
    turn: f64,
    /// Samples until the next shade.
    wait: f64,
    top: f32,
    column: Column,
    row: usize,
}

impl HellReceiver {
    #[must_use]
    pub fn new(config: HellConfig) -> Self {
        Self {
            config,
            front: None,
        }
    }

    /// Read `samples`. A change of rate starts over.
    ///
    /// # Errors
    ///
    /// [`ModeError::Invalid`] when the audio does not hold the signal.
    pub fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<Column>,
    ) -> Result<(), ModeError> {
        if self.front.as_ref().is_none_or(|front| front.rate != rate) {
            self.config.check(rate)?;
            self.front = Some(Front::new(rate));
        }
        if let Some(front) = &mut self.front {
            for sample in samples {
                front.push(*sample, self.config.centre_hz, out);
            }
        }
        Ok(())
    }

    /// Listen at another place, and go on with the same column.
    pub fn tune(&mut self, config: HellConfig) {
        self.config = config;
    }

    /// Start over after a gap.
    pub fn reset(&mut self) {
        self.front = None;
    }
}

impl Front {
    fn new(rate: SampleRate) -> Self {
        let dot = f64::from(rate.hz()) / (COLUMNS_S * HALF_DOTS as f64) * 2.0;
        let length = (FILTER_DOTS * dot).round() as usize;
        let shape = |n: usize| 0.5 - 0.5 * (TAU * (n as f64 + 0.5) / length as f64).cos();
        let all: f64 = (0..length).map(shape).sum();
        let filter: Vec<f32> = (0..length).map(|n| (shape(n) / all) as f32).collect();
        Self {
            rate,
            recent: VecDeque::from(vec![Complex32::default(); length]),
            filter,
            turn: 0.0,
            wait: 0.0,
            top: 0.0,
            column: [0; ROWS],
            row: 0,
        }
    }

    fn push(&mut self, sample: f32, centre_hz: f64, out: &mut Vec<Column>) {
        let hz = f64::from(self.rate.hz());
        let sample = if sample.is_finite() { sample } else { 0.0 };
        self.turn = (self.turn + centre_hz / hz).fract();
        let (sin, cos) = (TAU * self.turn).sin_cos();
        self.recent.pop_front();
        self.recent
            .push_back(Complex32::new(sample * cos as f32, -sample * sin as f32));
        self.wait -= 1.0;
        if self.wait > 0.0 {
            return;
        }
        let shades_s = COLUMNS_S * ROWS as f64;
        self.wait += hz / shades_s;
        let mut sum = Complex32::default();
        for (point, weight) in self.recent.iter().zip(&self.filter) {
            sum += *point * *weight;
        }
        let level = sum.norm();
        let fade = (-1.0 / (FADE_S * shades_s)).exp() as f32;
        self.top = (self.top * fade).max(level);
        let shade = if self.top > 1e-7 {
            level / self.top
        } else {
            0.0
        };
        self.column[self.row] = (255.0 * shade).round() as u8;
        self.row += 1;
        if self.row == ROWS {
            self.row = 0;
            out.push(self.column);
        }
    }
}

/// The columns as text for a screen that has only letters, each of them twice,
/// one above the other.
#[must_use]
pub fn drawn(columns: &[Column]) -> String {
    let dark = |column: &Column, row: usize| {
        // Two shades for each half dot.
        (u16::from(column[2 * row]) + u16::from(column[2 * row + 1])) > 255
    };
    let mut text = String::new();
    for line in (0..HALF_DOTS).rev() {
        let rows = [(2 * line + 1) % HALF_DOTS, 2 * line % HALF_DOTS];
        let row: String = (columns.iter())
            .map(|column| match rows.map(|row| dark(column, row)) {
                [true, true] => '█',
                [true, false] => '▀',
                [false, true] => '▄',
                _ => ' ',
            })
            .collect();
        text.push_str(row.trim_end());
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_part_of_a_column_is_shorter_than_a_dot() {
        for ch in font::ALL.chars() {
            for column in font::columns(&ch.to_string()).unwrap() {
                // Below and above it is light.
                assert!(column < 1 << 12 && column & 0b11 == 0, "{ch}");
                let mut run = 2;
                for row in 1..HALF_DOTS {
                    if column >> row & 1 == column >> (row - 1) & 1 {
                        run += 1;
                    } else {
                        assert!(run >= 2, "{ch}: {column:014b}");
                        run = 1;
                    }
                }
            }
        }
    }

    #[test]
    fn letters_differ_and_time_is_as_described() {
        let all: Vec<_> = (font::ALL.chars())
            .map(|ch| font::columns(&ch.to_string()).unwrap())
            .collect();
        for (n, one) in all.iter().enumerate() {
            assert_eq!(one.len(), 7);
            assert_eq!((one[0], one[6]), (0, 0));
            assert!(!all[..n].contains(one), "{n}");
        }
        // 2.5 characters a second.
        let mut pcm = Vec::new();
        let mut encoder = HellEncoder::default();
        let rate = SampleRate::HZ_12K;
        encoder.encode("n0call fn31", rate, &mut pcm).unwrap();
        assert_eq!(pcm.len(), 11 * 12_000 * 2 / 5);
        assert!(encoder.encode("Ü", rate, &mut pcm).is_err());
        let low = SampleRate::new(2_000).unwrap();
        assert!(encoder.encode("K", low, &mut pcm).is_err());
    }
}
