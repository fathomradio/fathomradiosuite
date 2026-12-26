//! Slow-scan television: still pictures, sent as a tone that is higher where
//! the picture is brighter.
//!
//! Written from "Proposal for SSTV Mode Specifications" by JL Barber, N7CXI,
//! presented at the Dayton SSTV forum on 20 May 2000. Every time and tone
//! here is from that paper, and so are its color formulas.
//!
//! FAX480 is a gray picture from the same paper. A tone and phasing lines come
//! before it, and no code.
//!
//! [`SstvReceiver`] finds pictures by their header, or by the regular pulses
//! when the header was missed. [`encode`] makes the tones of a picture.

mod header;
mod pulses;
mod receive;
mod send;
mod start;

pub use receive::{PictureEvent, SstvReceiver};
pub use send::encode;

/// The tone of a sync pulse.
pub const SYNC_HZ: f64 = 1_200.0;
/// The tones of black and of white.
pub const BLACK_HZ: f64 = 1_500.0;
pub const WHITE_HZ: f64 = 2_300.0;
/// The leader before a picture.
const LEADER_HZ: f64 = 1_900.0;

/// White lines with sync pulses, before a FAX480 picture.
const PHASING: usize = 20;

/// What one scan paints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Paint {
    Red,
    Green,
    Blue,
    /// Gray from black to white.
    Gray,
    /// The brightness of this row of the line.
    Bright(usize),
    /// Red less brightness, for every row of the line.
    RedDiff,
    BlueDiff,
}

/// A piece of a line, with its length in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Part {
    Tone(f64, f64),
    Scan(f64, Paint),
}

impl Part {
    fn ms(self) -> f64 {
        match self {
            Self::Tone(ms, _) | Self::Scan(ms, _) => ms,
        }
    }
}

/// A picture format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SstvMode {
    Martin1,
    Martin2,
    Scottie1,
    Scottie2,
    ScottieDx,
    Robot36,
    Robot72,
    Wraase180,
    P3,
    P5,
    P7,
    Pd50,
    Pd90,
    Pd120,
    Pd160,
    Pd180,
    Pd240,
    Pd290,
    Fax480,
}

impl SstvMode {
    pub const ALL: [Self; 19] = [
        Self::Martin1,
        Self::Martin2,
        Self::Scottie1,
        Self::Scottie2,
        Self::ScottieDx,
        Self::Robot36,
        Self::Robot72,
        Self::Wraase180,
        Self::P3,
        Self::P5,
        Self::P7,
        Self::Pd50,
        Self::Pd90,
        Self::Pd120,
        Self::Pd160,
        Self::Pd180,
        Self::Pd240,
        Self::Pd290,
        Self::Fax480,
    ];

    /// Short name for commands and files.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Martin1 => "martin-1",
            Self::Martin2 => "martin-2",
            Self::Scottie1 => "scottie-1",
            Self::Scottie2 => "scottie-2",
            Self::ScottieDx => "scottie-dx",
            Self::Robot36 => "robot-36",
            Self::Robot72 => "robot-72",
            Self::Wraase180 => "sc2-180",
            Self::P3 => "p3",
            Self::P5 => "p5",
            Self::P7 => "p7",
            Self::Pd50 => "pd-50",
            Self::Pd90 => "pd-90",
            Self::Pd120 => "pd-120",
            Self::Pd160 => "pd-160",
            Self::Pd180 => "pd-180",
            Self::Pd240 => "pd-240",
            Self::Pd290 => "pd-290",
            Self::Fax480 => "fax480",
        }
    }

    /// Name for people.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Martin1 => "Martin 1",
            Self::Martin2 => "Martin 2",
            Self::Scottie1 => "Scottie 1",
            Self::Scottie2 => "Scottie 2",
            Self::ScottieDx => "Scottie DX",
            Self::Robot36 => "Robot 36",
            Self::Robot72 => "Robot 72",
            Self::Wraase180 => "SC2-180",
            Self::P3 => "P3",
            Self::P5 => "P5",
            Self::P7 => "P7",
            Self::Pd50 => "PD 50",
            Self::Pd90 => "PD 90",
            Self::Pd120 => "PD 120",
            Self::Pd160 => "PD 160",
            Self::Pd180 => "PD 180",
            Self::Pd240 => "PD 240",
            Self::Pd290 => "PD 290",
            Self::Fax480 => "FAX480",
        }
    }

    #[must_use]
    pub fn named(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.id() == id)
    }

    /// The code in the header. FAX480 has none.
    #[must_use]
    pub const fn code(self) -> Option<u8> {
        Some(match self {
            Self::Martin1 => 44,
            Self::Martin2 => 40,
            Self::Scottie1 => 60,
            Self::Scottie2 => 56,
            Self::ScottieDx => 76,
            Self::Robot36 => 8,
            Self::Robot72 => 12,
            Self::Wraase180 => 55,
            Self::P3 => 113,
            Self::P5 => 114,
            Self::P7 => 115,
            Self::Pd50 => 93,
            Self::Pd90 => 99,
            Self::Pd120 => 95,
            Self::Pd160 => 98,
            Self::Pd180 => 96,
            Self::Pd240 => 97,
            Self::Pd290 => 94,
            Self::Fax480 => return None,
        })
    }

    /// Width and height in pixels, with the 16 rows of header.
    #[must_use]
    pub const fn size(self) -> (usize, usize) {
        match self {
            Self::Robot36 | Self::Robot72 => (320, 240),
            Self::P3 | Self::P5 | Self::P7 | Self::Pd120 | Self::Pd180 | Self::Pd240 => (640, 496),
            Self::Pd160 => (512, 400),
            Self::Pd290 => (800, 616),
            Self::Fax480 => (512, 480),
            _ => (320, 256),
        }
    }

    /// Rows of the picture in one line.
    pub(crate) const fn rows(self) -> usize {
        match self {
            Self::Pd50
            | Self::Pd90
            | Self::Pd120
            | Self::Pd160
            | Self::Pd180
            | Self::Pd240
            | Self::Pd290 => 2,
            _ => 1,
        }
    }

    pub(crate) const fn lines(self) -> usize {
        self.size().1 / self.rows()
    }

    /// Scottie pictures begin with one more sync pulse.
    pub(crate) const fn first_ms(self) -> f64 {
        match self {
            Self::Scottie1 | Self::Scottie2 | Self::ScottieDx => 9.0,
            _ => 0.0,
        }
    }

    /// How long the picture takes, without its header. The start tone and the
    /// phasing lines of FAX480 count.
    #[must_use]
    pub fn seconds(self) -> f64 {
        let before = match self {
            Self::Fax480 => send::START_MS + self.line_ms() * PHASING as f64,
            _ => self.first_ms(),
        };
        (before + self.line_ms() * self.lines() as f64) / 1_000.0
    }

    pub(crate) fn line_ms(self) -> f64 {
        self.parts(0).iter().map(|part| part.ms()).sum()
    }

    /// Start of the sync pulse in the line, and its length.
    pub(crate) fn sync(self) -> (f64, f64) {
        let mut at = 0.0;
        for part in self.parts(0) {
            if let Part::Tone(ms, SYNC_HZ) = part {
                return (at, ms);
            }
            at += part.ms();
        }
        (0.0, 0.0)
    }

    /// Everything in line `line`, in order.
    pub(crate) fn parts(self, line: usize) -> Vec<Part> {
        use Paint::{Blue, BlueDiff, Bright, Gray, Green, Red, RedDiff};
        use Part::{Scan, Tone};
        let black = |ms| Tone(ms, BLACK_HZ);
        let martin = |scan| {
            vec![
                Tone(4.862, SYNC_HZ),
                black(0.572),
                Scan(scan, Green),
                black(0.572),
                Scan(scan, Blue),
                black(0.572),
                Scan(scan, Red),
                black(0.572),
            ]
        };
        let scottie = |scan| {
            vec![
                black(1.5),
                Scan(scan, Green),
                black(1.5),
                Scan(scan, Blue),
                Tone(9.0, SYNC_HZ),
                black(1.5),
                Scan(scan, Red),
            ]
        };
        let pasokon = |sync, porch, scan| {
            vec![
                Tone(sync, SYNC_HZ),
                black(porch),
                Scan(scan, Red),
                black(porch),
                Scan(scan, Green),
                black(porch),
                Scan(scan, Blue),
                black(porch),
            ]
        };
        let pd = |scan| {
            vec![
                Tone(20.0, SYNC_HZ),
                black(2.08),
                Scan(scan, Bright(0)),
                Scan(scan, RedDiff),
                Scan(scan, BlueDiff),
                Scan(scan, Bright(1)),
            ]
        };
        match self {
            Self::Martin1 => martin(146.432),
            Self::Martin2 => martin(73.216),
            Self::Scottie1 => scottie(138.24),
            Self::Scottie2 => scottie(88.064),
            Self::ScottieDx => scottie(345.6),
            Self::Robot36 => {
                let even = line.is_multiple_of(2);
                vec![
                    Tone(9.0, SYNC_HZ),
                    black(3.0),
                    Scan(88.0, Bright(0)),
                    Tone(4.5, if even { BLACK_HZ } else { WHITE_HZ }),
                    Tone(1.5, LEADER_HZ),
                    Scan(44.0, if even { RedDiff } else { BlueDiff }),
                ]
            }
            Self::Robot72 => vec![
                Tone(9.0, SYNC_HZ),
                black(3.0),
                Scan(138.0, Bright(0)),
                black(4.5),
                Tone(1.5, LEADER_HZ),
                Scan(69.0, RedDiff),
                Tone(4.5, WHITE_HZ),
                black(1.5),
                Scan(69.0, BlueDiff),
            ],
            Self::Wraase180 => vec![
                Tone(5.522_5, SYNC_HZ),
                black(0.5),
                Scan(235.0, Red),
                Scan(235.0, Green),
                Scan(235.0, Blue),
            ],
            Self::P3 => pasokon(5.208, 1.042, 133.333),
            Self::P5 => pasokon(7.813, 1.563, 200.0),
            Self::P7 => pasokon(10.417, 2.083, 266.666),
            Self::Pd50 => pd(91.52),
            Self::Pd90 => pd(170.24),
            Self::Pd120 => pd(121.6),
            Self::Pd160 => pd(195.584),
            Self::Pd180 => pd(183.04),
            Self::Pd240 => pd(244.48),
            Self::Pd290 => pd(228.8),
            Self::Fax480 => vec![Tone(5.12, SYNC_HZ), Scan(262.144, Gray)],
        }
    }
}

/// A picture: rows from the top, each pixel red, green and blue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
}

impl Picture {
    /// A black picture.
    #[must_use]
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            rgb: vec![0; width * height * 3],
        }
    }

    #[must_use]
    pub fn pixel(&self, x: usize, y: usize) -> [u8; 3] {
        let at = 3 * (y * self.width + x);
        [self.rgb[at], self.rgb[at + 1], self.rgb[at + 2]]
    }

    pub fn set(&mut self, x: usize, y: usize, color: [u8; 3]) {
        let at = 3 * (y * self.width + x);
        self.rgb[at..at + 3].copy_from_slice(&color);
    }
}

/// Appendix B: brightness, red and blue less brightness, each 0 to 255.
fn split([r, g, b]: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = [r, g, b].map(f32::from);
    [
        16.0 + 0.003_906 * (65.738 * r + 129.057 * g + 25.064 * b),
        128.0 + 0.003_906 * (112.439 * r - 94.154 * g - 18.285 * b),
        128.0 + 0.003_906 * (-37.945 * r - 74.494 * g + 112.439 * b),
    ]
}

/// Brightness from black to white, 0 to 255.
fn gray(color: [u8; 3]) -> u8 {
    joined([split(color)[0], 128.0, 128.0])[0]
}

fn joined([y, ry, by]: [f32; 3]) -> [u8; 3] {
    let (y, ry, by) = (298.082 * (y - 16.0), ry - 128.0, by - 128.0);
    [
        y + 408.583 * ry,
        y - 100.291 * by - 208.12 * ry,
        y + 516.411 * by,
    ]
    .map(|v| (0.003_906 * v).round().clamp(0.0, 255.0) as u8)
}

/// Power of the tone `hz` in `samples`, at exactly that place.
fn tone_power(samples: &[f32], rate: f64, hz: f64) -> f64 {
    let (sin, cos) = (std::f64::consts::TAU * hz / rate).sin_cos();
    let (mut re, mut im) = (1.0, 0.0);
    let mut sum = [0.0; 2];
    for &sample in samples {
        sum[0] += f64::from(sample) * re;
        sum[1] += f64::from(sample) * im;
        (re, im) = (re * cos - im * sin, re * sin + im * cos);
    }
    sum[0] * sum[0] + sum[1] * sum[1]
}

/// A picture for tests and for trying the program without a radio.
#[must_use]
pub fn test_picture(mode: SstvMode) -> Picture {
    let (width, height) = mode.size();
    let mut picture = Picture::new(width, height);
    const BARS: [[u8; 3]; 8] = [
        [255, 255, 255],
        [255, 255, 0],
        [0, 255, 255],
        [0, 255, 0],
        [255, 0, 255],
        [255, 0, 0],
        [0, 0, 255],
        [0, 0, 0],
    ];
    for y in 0..height {
        for x in 0..width {
            let (across, down) = (x as f32 / width as f32, y as f32 / height as f32);
            let shade = (255.0 * across) as u8;
            let color = if down < 0.5 {
                BARS[(8.0 * across) as usize].map(|v| v / 4 * 3)
            } else if down < 0.7 {
                [shade; 3]
            } else {
                // A disc on a slope of color.
                let (dx, dy) = (across - 0.5, (down - 0.85) * height as f32 / width as f32);
                if dx * dx + dy * dy < 0.008 {
                    [250, 200, 40]
                } else {
                    [shade / 2, 60, 200 - shade / 2]
                }
            };
            let color = match mode {
                SstvMode::Fax480 => [gray(color); 3],
                _ => color,
            };
            picture.set(x, y, color);
        }
    }
    picture
}

#[cfg(test)]
mod tests;
