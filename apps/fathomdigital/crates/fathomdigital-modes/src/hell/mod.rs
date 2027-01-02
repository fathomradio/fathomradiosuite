//! Hell: text sent as a picture of its letters, to be read by eye. Here is
//! Feld-Hell. The multi-tone kinds are in `tones`.
//!
//! Written from "Hellschreiber Modes - Technical Specifications" (Greenman,
//! 1998). 17.5 columns a second are scanned from the bottom to the top, with
//! 14 half dots in each. A dark half dot is a tone, a light one is silence. No
//! part of a column is shorter than a dot, 8.16 ms. The receiver shows every
//! column twice, one above the other, so that no line up is needed. It never
//! decides what a letter is. The letters here were drawn for this project.

mod font;
mod tones;

use std::collections::VecDeque;
use std::f64::consts::TAU;

use fathomdigital_core::{ModeEncoder, ModeError, ModeInfo, SampleRate};
use fathomdigital_dsp::Complex32;

pub use font::{can_send, column_count};

/// Columns of Feld-Hell in a second.
pub const COLUMNS_S: f64 = 17.5;
/// Half dots in a column.
const HALF_DOTS: usize = 14;
/// Shades in a received column, from the bottom to the top.
pub const ROWS: usize = 28;
/// Length of the receiver's filter in dots.
const FILTER_DOTS: f64 = 1.6;
/// The strongest shade follows a weaker signal in this time, seconds.
const FADE_S: f64 = 4.0;

/// How the dots of the letters are sent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HellKind {
    /// Feld-Hell: one tone on or off, dot after dot.
    #[default]
    Feld,
    /// S/MT-Hell: a tone for each row, one at a time.
    Sequential,
    /// C/MT-Hell: a tone for each row, all of a column together.
    Concurrent,
}

impl HellKind {
    pub const ALL: [Self; 3] = [Self::Feld, Self::Sequential, Self::Concurrent];

    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Feld => "hell",
            Self::Sequential => "hell-smt",
            Self::Concurrent => "hell-cmt",
        }
    }

    #[must_use]
    pub fn named(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.id() == id)
    }

    /// What the signal takes, in hertz.
    #[must_use]
    pub fn width_hz(self) -> f64 {
        match self {
            Self::Feld => 245.0,
            Self::Sequential => 180.0,
            Self::Concurrent => 200.0,
        }
    }

    /// Received columns in a second.
    #[must_use]
    pub fn columns_s(self) -> f64 {
        match self {
            Self::Feld => COLUMNS_S,
            // Twice for each dot.
            _ => 2.0 * self.speed(),
        }
    }

    /// Dots or columns in a second, and hertz between two rows.
    fn speed(self) -> f64 {
        match self {
            Self::Feld => COLUMNS_S,
            Self::Sequential => 30.0,
            Self::Concurrent => 20.0,
        }
    }

    /// What the receiver listens to, in hertz.
    fn shown_hz(self) -> f64 {
        match self {
            Self::Feld => self.width_hz(),
            _ => tones::SHOWN_HZ,
        }
    }
}

/// The kind and the middle of the signal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HellConfig {
    pub kind: HellKind,
    pub centre_hz: f64,
}

impl Default for HellConfig {
    fn default() -> Self {
        Self::of(HellKind::Feld)
    }
}

impl HellConfig {
    /// `kind` at its usual place.
    #[must_use]
    pub fn of(kind: HellKind) -> Self {
        Self {
            kind,
            centre_hz: 1_000.0,
        }
    }

    fn check(self, rate: SampleRate) -> Result<(), ModeError> {
        let (hz, half) = (f64::from(rate.hz()), self.kind.shown_hz() / 2.0);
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
        crate::mode(self.config.kind.id()).expect("the row is in the catalog")
    }

    fn encode(
        &mut self,
        text: &str,
        rate: SampleRate,
        out: &mut Vec<f32>,
    ) -> Result<(), ModeError> {
        self.config.check(rate)?;
        const UNKNOWN: ModeError = ModeError::Invalid(
            "Hell here has the letters A to Z, digits and . , ? ! / + - = : ( ) ' \" @",
        );
        let hz = f64::from(rate.hz());
        if self.config.kind != HellKind::Feld {
            return tones::encode(self.config.kind, text, self.config.centre_hz, hz, out)
                .ok_or(UNKNOWN);
        }
        let columns = font::columns(text).ok_or(UNKNOWN)?;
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
    front: Option<(SampleRate, Listening)>,
}

#[derive(Clone, Debug)]
enum Listening {
    Feld(Front),
    Tones(tones::Front),
}

#[derive(Clone, Debug)]
struct Front {
    hz: f64,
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
        if self.front.as_ref().is_none_or(|front| front.0 != rate) {
            self.config.check(rate)?;
            let front = match self.config.kind {
                HellKind::Feld => Listening::Feld(Front::new(rate)),
                kind => Listening::Tones(tones::Front::new(kind, rate)),
            };
            self.front = Some((rate, front));
        }
        if let Some((_, front)) = &mut self.front {
            for sample in samples {
                match front {
                    Listening::Feld(front) => front.push(*sample, self.config.centre_hz, out),
                    Listening::Tones(front) => front.push(*sample, self.config.centre_hz, out),
                }
            }
        }
        Ok(())
    }

    /// Listen at another place, and go on with the same column. Another kind
    /// starts over.
    pub fn tune(&mut self, config: HellConfig) {
        if config.kind != self.config.kind {
            self.front = None;
        }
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
            hz: f64::from(rate.hz()),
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
        let hz = self.hz;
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

/// Columns in a line of [`drawn`] that is `places` letters of a screen wide.
#[must_use]
pub fn columns_in(kind: HellKind, places: usize) -> usize {
    places * columns_a_place(kind)
}

/// So that letters come out about as wide as they are high.
fn columns_a_place(kind: HellKind) -> usize {
    match kind {
        HellKind::Feld => 1,
        HellKind::Sequential => 5,
        HellKind::Concurrent => 2,
    }
}

/// Two places, one above the other, as one letter of a screen.
fn block(upper: bool, lower: bool) -> char {
    match (upper, lower) {
        (true, true) => '█',
        (true, false) => '▀',
        (false, true) => '▄',
        _ => ' ',
    }
}

/// The columns as text for a screen that has only letters. Those of Feld-Hell
/// are there twice, one above the other.
#[must_use]
pub fn drawn(kind: HellKind, columns: &[Column]) -> String {
    if kind != HellKind::Feld {
        return tones::drawn(columns, columns_a_place(kind));
    }
    let dark = |column: &Column, row: usize| {
        // Two shades for each half dot.
        (u16::from(column[2 * row]) + u16::from(column[2 * row + 1])) > 255
    };
    let mut text = String::new();
    for line in (0..HALF_DOTS).rev() {
        let rows = [(2 * line + 1) % HALF_DOTS, 2 * line % HALF_DOTS];
        let row: String = (columns.iter())
            .map(|column| block(dark(column, rows[0]), dark(column, rows[1])))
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
