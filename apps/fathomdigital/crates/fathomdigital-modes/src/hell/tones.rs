//! Multi-tone Hell: each row of the letters has a tone of its own.
//!
//! From the same document as Feld-Hell. The rows are as far apart in hertz as
//! dots follow each other in a second. The bottom row is the lowest tone.
//!
//! - One tone at a time (S/MT-Hell): five rows 30 Hz apart, 30 dots a second,
//!   columns from the bottom to the top. Light dots above and below the dark
//!   ones need not be sent. The document leaves open how many are. Here a
//!   column takes three dots or more, so that a letter keeps its shape.
//! - Tones together (C/MT-Hell): nine rows 20 Hz apart, 20 columns a second,
//!   two letters a second.

use std::collections::VecDeque;
use std::f64::consts::{PI, TAU};

use fathomdigital_core::SampleRate;
use fathomdigital_dsp::Complex32;

use super::{font, Column, HellKind, FADE_S, ROWS};

/// Rows of the letters that are sent one tone at a time.
const FEW: usize = 5;
/// Rows of the letters that are sent with tones together.
const MANY: usize = 9;
/// The least dots in a column of one tone at a time.
const LEAST: usize = 3;
/// Light columns between words, beside the one after each letter.
const WORD: usize = 2;
/// Between two rows of a received column, in hertz.
const STEP_HZ: f64 = 10.0;
/// How much of the band a received column shows.
pub(super) const SHOWN_HZ: f64 = STEP_HZ * ROWS as f64;

/// The dots of `text` in the order they are sent. A dark one has its row.
fn one_by_one(text: &str) -> Option<Vec<Option<usize>>> {
    let mut dots = Vec::new();
    for rows in font::letters(text)? {
        let dark = |row: usize, at: usize| rows[FEW - 1 - row].as_bytes()[at] == b'#';
        let inked: Vec<usize> = (0..FEW)
            .filter(|at| (0..FEW).any(|r| dark(r, *at)))
            .collect();
        // Letters are as wide as they need to be.
        let (Some(first), Some(last)) = (inked.first(), inked.last()) else {
            dots.resize(dots.len() + WORD * LEAST, None);
            continue;
        };
        for at in *first..=*last {
            let mut column = Vec::new();
            for row in (0..FEW).filter(|row| dark(*row, at)) {
                if column.last().is_some_and(|last| *last != Some(row - 1)) {
                    column.push(None);
                }
                column.push(Some(row));
            }
            // A dot keeps its place in a short column.
            let low = (column.first().copied().flatten()).is_none_or(|row| row < FEW / 2);
            let high = (column.last().copied().flatten()).is_none_or(|row| row > FEW / 2);
            while column.len() < LEAST {
                let before = if low == high {
                    column.len() % 2 == 1
                } else {
                    high
                };
                column.insert(if before { 0 } else { column.len() }, None);
            }
            dots.extend(column);
        }
        dots.resize(dots.len() + LEAST, None);
    }
    Some(dots)
}

/// The columns of `text` with nine rows, the bottom one lowest. Between two
/// dark dots of the font that touch, also at a corner, there is another.
fn together(text: &str) -> Option<Vec<u16>> {
    let mut columns = Vec::new();
    for rows in font::letters(text)? {
        let dark = |row: usize, at: usize| rows[row].as_bytes()[at] == b'#';
        for x in 0..MANY {
            let (at, next) = (x / 2, x.div_ceil(2));
            let mut column = 0;
            for y in 0..MANY {
                let (row, below) = (y / 2, y.div_ceil(2));
                let down = dark(row, at) && dark(below, next);
                let up = dark(below, at) && dark(row, next);
                column = column << 1 | u16::from(down || up);
            }
            columns.push(column);
        }
        columns.push(0);
    }
    Some(columns)
}

/// A raised cosine from 0 to 1.
fn rise(part: f64) -> f64 {
    0.5 - 0.5 * (PI * part.clamp(0.0, 1.0)).cos()
}

/// How far the tone of `row` is from the middle, in rows.
fn from_middle(row: usize, rows: usize) -> f64 {
    row as f64 - (rows - 1) as f64 / 2.0
}

pub(super) fn encode(
    kind: HellKind,
    text: &str,
    centre_hz: f64,
    hz: f64,
    out: &mut Vec<f32>,
) -> Option<()> {
    match kind {
        HellKind::Sequential => encode_one_by_one(&one_by_one(text)?, centre_hz, hz, out),
        _ => encode_together(&together(text)?, centre_hz, hz, out),
    }
    Some(())
}

fn encode_one_by_one(dots: &[Option<usize>], centre_hz: f64, hz: f64, out: &mut Vec<f32>) {
    let speed = HellKind::Sequential.speed();
    let a_dot = hz / speed;
    // Dots one above the other are one tone that slides up.
    let joined = |n: usize| {
        let one = |n: usize| dots.get(n).copied().flatten();
        one(n).is_some_and(|row| one(n + 1) == Some(row + 1))
    };
    let tone = |row: usize| centre_hz + speed * from_middle(row, FEW);
    let mut turn = 0.0_f64;
    let mut inside = None;
    for n in 0..(dots.len() as f64 * a_dot).round() as usize {
        let at = n as f64 / a_dot;
        let dot = (at as usize).min(dots.len() - 1);
        let part = at - dot as f64;
        let Some(row) = dots[dot] else {
            out.push(0.0);
            continue;
        };
        let (before, after) = (dot > 0 && joined(dot - 1), joined(dot));
        // Each stroke starts in step with the tone of its row, so that the
        // dots of a line across add up in the receiver.
        if !before && inside != Some(dot) {
            turn = (tone(row) * n as f64 / hz).fract();
        }
        inside = Some(dot);
        // The tone reaches its row in the middle of the dot.
        let slide = if part < 0.5 && before || part > 0.5 && after {
            part - 0.5
        } else {
            0.0
        };
        let edge = |on: bool, part: f64| if on { 1.0 } else { rise(4.0 * part) };
        let level = edge(before, part) * edge(after, 1.0 - part);
        out.push((0.8 * level * (TAU * turn).sin()) as f32);
        turn = (turn + (tone(row) + speed * slide) / hz).fract();
    }
}

fn encode_together(columns: &[u16], centre_hz: f64, hz: f64, out: &mut Vec<f32>) {
    let speed = HellKind::Concurrent.speed();
    let a_column = hz / speed;
    let dark = |n: i64, row: usize| {
        let column = usize::try_from(n).ok().and_then(|n| columns.get(n));
        f64::from(column.copied().unwrap_or(0) >> row & 1)
    };
    for n in 0..(columns.len() as f64 * a_column).round() as usize {
        // From the middle of one column to that of the next, as in Feld-Hell.
        let at = n as f64 / a_column - 0.5;
        let (from, part) = (at.floor() as i64, rise(at - at.floor()));
        let mut sum = 0.0;
        for row in 0..MANY {
            let level = dark(from, row) + (dark(from + 1, row) - dark(from, row)) * part;
            if level > 0.0 {
                let tone = centre_hz + speed * from_middle(row, MANY);
                // Phases that keep the tones from adding up at one moment.
                let phase = PI * (row * row) as f64 / MANY as f64;
                sum += level * (TAU * (tone * n as f64 / hz).fract() + phase).sin();
            }
        }
        out.push((sum * 0.8 / LOUDEST) as f32);
    }
}

/// The highest level the tones of a column come to together.
const LOUDEST: f64 = 5.2;

/// Looks at the band a few times for each dot.
#[derive(Clone, Debug)]
pub(super) struct Front {
    /// For each row, what the newest samples are multiplied by.
    filters: Vec<Vec<Complex32>>,
    /// The signal turned to 0 Hz, newest last.
    recent: VecDeque<Complex32>,
    hz: f64,
    columns_s: f64,
    turn: f64,
    wait: f64,
    top: f32,
}

impl Front {
    pub(super) fn new(kind: HellKind, rate: SampleRate) -> Self {
        let hz = f64::from(rate.hz());
        // Tones together: as long as two dots, so that the next row is just
        // left out. One at a time: the document's example, 1024 points at
        // 5.5 kHz for 30 dots a second. It joins the dots of a line across.
        let dots = match kind {
            HellKind::Sequential => 1_024.0 / 5_500.0 * 30.0,
            _ => 2.0,
        };
        let length = (dots * hz / kind.speed()).round() as usize;
        let shape = |n: usize| 0.5 - 0.5 * (TAU * (n as f64 + 0.5) / length as f64).cos();
        let all: f64 = (0..length).map(shape).sum();
        let filters = (0..ROWS)
            .map(|row| {
                let turns = STEP_HZ * from_middle(row, ROWS) / hz;
                (0..length)
                    .map(|n| {
                        let (sin, cos) = (TAU * turns * n as f64).sin_cos();
                        let weight = shape(n) / all;
                        Complex32::new((weight * cos) as f32, (-weight * sin) as f32)
                    })
                    .collect()
            })
            .collect();
        Self {
            filters,
            recent: VecDeque::from(vec![Complex32::default(); length]),
            hz,
            columns_s: kind.columns_s(),
            turn: 0.0,
            wait: 0.0,
            top: 0.0,
        }
    }

    pub(super) fn push(&mut self, sample: f32, centre_hz: f64, out: &mut Vec<Column>) {
        let sample = if sample.is_finite() { sample } else { 0.0 };
        self.turn = (self.turn + centre_hz / self.hz).fract();
        let (sin, cos) = (TAU * self.turn).sin_cos();
        self.recent.pop_front();
        self.recent
            .push_back(Complex32::new(sample * cos as f32, -sample * sin as f32));
        self.wait -= 1.0;
        if self.wait > 0.0 {
            return;
        }
        self.wait += self.hz / self.columns_s;
        let (older, newer) = self.recent.as_slices();
        let mut levels = [0.0_f32; ROWS];
        for (level, filter) in levels.iter_mut().zip(&self.filters) {
            let mut sum = Complex32::default();
            let (first, second) = filter.split_at(older.len());
            for (point, weight) in older.iter().zip(first).chain(newer.iter().zip(second)) {
                sum += *point * *weight;
            }
            *level = sum.norm();
        }
        let fade = (-1.0 / (FADE_S * self.columns_s)).exp() as f32;
        self.top = levels.iter().copied().fold(self.top * fade, f32::max);
        let top = self.top;
        out.push(levels.map(|level| {
            if top > 1e-7 {
                (255.0 * level / top).round() as u8
            } else {
                0
            }
        }));
    }
}

/// The columns as text for a screen that has only letters.
pub(super) fn drawn(columns: &[Column], columns_a_place: usize) -> String {
    // Two rows of shades and a few columns are one place.
    let places: Vec<[bool; ROWS / 2]> = columns
        .chunks(columns_a_place)
        .map(|part| {
            std::array::from_fn(|row| part.iter().any(|c| c[2 * row].max(c[2 * row + 1]) > 150))
        })
        .collect();
    let mut text = String::new();
    for line in (0..ROWS / 4).rev() {
        let row: String = places
            .iter()
            .map(|place| super::block(place[2 * line + 1], place[2 * line]))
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
    fn the_letters_have_their_rows() {
        let show = |ch: &str| -> Vec<String> {
            let columns = together(ch).unwrap();
            (0..MANY)
                .rev()
                .map(|row| {
                    let dots = columns
                        .iter()
                        .map(|c| if c >> row & 1 == 1 { '#' } else { '.' });
                    dots.collect()
                })
                .collect()
        };
        assert_eq!(
            show("X"),
            [
                "#.......#.",
                ".#.....#..",
                "..#...#...",
                "...#.#....",
                "....#.....",
                "...#.#....",
                "..#...#...",
                ".#.....#..",
                "#.......#.",
            ]
        );
        assert_eq!(show("=")[2], "#########.");
        assert_eq!(show("=")[3], "..........");
    }

    #[test]
    fn a_column_rises_and_keeps_the_shape_of_a_letter() {
        let dots = |text| -> String {
            let dots = one_by_one(text).unwrap();
            dots.iter()
                .map(|dot| dot.map_or('.', |row| (b'0' + row as u8) as char))
                .collect()
        };
        assert_eq!(dots("L"), "012340..0..0..0.....");
        assert_eq!(dots("T"), "..4..401234..4..4...");
        assert_eq!(dots("-"), ".2..2..2....");
        assert_eq!(dots("="), "1.31.31.31.31.3...");
        assert_eq!(dots("I I").len(), dots("I").len() * 2 + 6);
    }

    #[test]
    fn letters_differ_and_never_go_over_the_top() {
        let all: Vec<String> = font::ALL.chars().map(String::from).collect();
        let rate = SampleRate::HZ_12K;
        for kind in [HellKind::Sequential, HellKind::Concurrent] {
            let mut seen: Vec<Vec<f32>> = Vec::new();
            for letter in &all {
                let mut pcm = Vec::new();
                encode(kind, letter, 1_000.0, f64::from(rate.hz()), &mut pcm).unwrap();
                let peak = pcm.iter().fold(0.0_f32, |top, s| top.max(s.abs()));
                assert!(peak <= 0.8, "{letter}: {peak}");
                assert!(!seen.contains(&pcm), "{letter}");
                seen.push(pcm);
            }
        }
        assert!(together("Ü").is_none() && one_by_one("Ü").is_none());
    }
}
