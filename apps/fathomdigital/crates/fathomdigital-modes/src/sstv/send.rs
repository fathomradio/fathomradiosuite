//! The tones of a picture.

use fathomdigital_core::{ModeError, SampleRate};

use super::{
    gray, split, Paint, Part, Picture, SstvMode, BLACK_HZ, LEADER_HZ, PHASING, SYNC_HZ, WHITE_HZ,
};

const LEVEL: f64 = 0.8;
/// The start tone of FAX480: white and black for so long each, so many times.
const TURN_MS: f64 = 2.05;
const TURNS: usize = 1_220;
pub(super) const START_MS: f64 = 2.0 * TURN_MS * TURNS as f64;
/// How often it repeats in a second.
pub(super) const START_HZ: f64 = 500.0 / TURN_MS;

/// Milliseconds and tone of everything in the header.
pub(crate) fn header(code: u8) -> Vec<(f64, f64)> {
    let mut parts = vec![
        (300.0, LEADER_HZ),
        (10.0, SYNC_HZ),
        (300.0, LEADER_HZ),
        (30.0, SYNC_HZ),
    ];
    let odd = code.count_ones() % 2 == 1;
    let bits = (0..7).map(|n| code >> n & 1 == 1).chain([odd]);
    parts.extend(bits.map(|one| (30.0, if one { 1_100.0 } else { 1_300.0 })));
    parts.push((30.0, SYNC_HZ));
    parts
}

/// Append `picture` as audio to `pcm`, with its header.
///
/// # Errors
///
/// The picture is not of the mode's size, or the rate is too low.
pub fn encode(
    mode: SstvMode,
    picture: &Picture,
    rate: SampleRate,
    pcm: &mut Vec<f32>,
) -> Result<(), ModeError> {
    if (picture.width, picture.height) != mode.size() {
        let (w, h) = mode.size();
        let name = mode.name();
        return Err(ModeError::Message(format!("{name} takes {w} by {h}")));
    }
    if rate.hz() < 8_000 {
        return Err(ModeError::SampleRate {
            expected: 8_000,
            got: rate.hz(),
        });
    }
    let mut tones = Tones {
        rate: f64::from(rate.hz()),
        end_ms: 0.0,
        start: pcm.len(),
        phase: 0.0,
        pcm,
    };
    match mode.code() {
        Some(code) => (header(code).into_iter()).for_each(|(ms, hz)| tones.play(ms, |_| hz)),
        None => {
            for _ in 0..TURNS {
                tones.play(TURN_MS, |_| WHITE_HZ);
                tones.play(TURN_MS, |_| BLACK_HZ);
            }
            for part in (0..PHASING).flat_map(|line| mode.parts(line)) {
                let hz = match part {
                    Part::Tone(_, hz) => hz,
                    Part::Scan(..) => WHITE_HZ,
                };
                tones.play(part.ms(), |_| hz);
            }
        }
    }
    if mode.first_ms() > 0.0 {
        tones.play(mode.first_ms(), |_| SYNC_HZ);
    }
    for line in 0..mode.lines() {
        for part in mode.parts(line) {
            match part {
                Part::Tone(ms, hz) => tones.play(ms, |_| hz),
                Part::Scan(ms, paint) => {
                    let row = scan(mode, picture, line, paint);
                    tones.play(ms, |share| {
                        let x = (share * row.len() as f64) as usize;
                        let value = f64::from(row[x.min(row.len() - 1)]);
                        BLACK_HZ + value / 255.0 * (WHITE_HZ - BLACK_HZ)
                    });
                }
            }
        }
    }
    Ok(())
}

struct Tones<'a> {
    rate: f64,
    /// Everything so far, so that no line starts at a rounded sample.
    end_ms: f64,
    start: usize,
    phase: f64,
    pcm: &'a mut Vec<f32>,
}

impl Tones<'_> {
    /// A tone for `ms`. `hz` is asked with the share of it that is over.
    fn play(&mut self, ms: f64, hz: impl Fn(f64) -> f64) {
        let from = self.end_ms / 1_000.0 * self.rate;
        self.end_ms += ms;
        let len = ms / 1_000.0 * self.rate;
        while ((self.pcm.len() - self.start) as f64) < from + len {
            let share = ((self.pcm.len() - self.start) as f64 - from) / len;
            self.phase = (self.phase + hz(share.max(0.0)) / self.rate).fract();
            self.pcm
                .push((LEVEL * (std::f64::consts::TAU * self.phase).sin()) as f32);
        }
    }
}

/// The values of one scan, 0 to 255.
fn scan(mode: SstvMode, picture: &Picture, line: usize, paint: Paint) -> Vec<f32> {
    let first = line * mode.rows();
    // The rows that share their color, two in some modes.
    let shared = match mode {
        SstvMode::Robot36 => [line & !1, line | 1],
        _ => [first, first + mode.rows() - 1],
    };
    let diff = |x: usize, n: usize| {
        let [a, b] = shared.map(|y| split(picture.pixel(x, y))[n]);
        (a + b) / 2.0
    };
    (0..picture.width)
        .map(|x| match paint {
            Paint::Red => f32::from(picture.pixel(x, first)[0]),
            Paint::Green => f32::from(picture.pixel(x, first)[1]),
            Paint::Blue => f32::from(picture.pixel(x, first)[2]),
            Paint::Gray => f32::from(gray(picture.pixel(x, first))),
            Paint::Bright(row) => split(picture.pixel(x, first + row))[0],
            Paint::RedDiff => diff(x, 1),
            Paint::BlueDiff => diff(x, 2),
        })
        .collect()
}
