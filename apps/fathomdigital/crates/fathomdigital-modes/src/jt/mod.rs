//! JT65, JT9 and JT4: short messages in one-minute periods, slow enough to be
//! read far below the noise.
//!
//! Written from "The JT65 Communications Protocol" by Joe Taylor, K1JT (March
//! 2005, published by the ARRL), and "The JT9 Coding Process" (March 2016) and
//! "The JT4 Coding Process" (July 2009) by Andy Talbot, G4JNT. These leave out
//! the numbers that stand for CQ, for reports and for the like. Those come from
//! `jt65.py` in Robert Morris's weakmon, which is under the MIT license. No
//! code was taken from it.
//!
//! The shorthand messages of JT65 are two tones in turn. Those of JT4 and the
//! periods of the fast kinds of JT9 are not described there and are not here.
//!
//! [`decode::PeriodDecoder`] reads a whole period at once. [`JtDecoder`] and
//! [`JtEncoder`] are the same behind the traits every mode has. Those have no
//! clock, so there a period starts with the first sample.

use std::f64::consts::{PI, TAU};

use fathomdigital_core::{DecodeEvent, ModeDecoder, ModeEncoder, ModeError, ModeInfo, SampleRate};

pub mod decode;
pub mod message;
mod reed;

use crate::ft::periods::{Periods, Timing};
use crate::weak;
use decode::PeriodDecoder;
use message::{pack, MessageError, MESSAGE_BITS};

/// Periods start on every minute.
pub const PERIOD_MS: u32 = 60_000;
/// When a transmission starts in its period.
pub const START_S: f64 = 1.0;
/// Later than usual that a signal can start and still be heard to its end. The
/// way to the moon and back takes 2.5 s.
const LATE_S: f64 = 3.5;
/// Height of what [`JtEncoder`] makes.
const LEVEL: f64 = 0.5;
/// How long the level takes to rise and fall at the ends.
const EDGE_S: f64 = 0.02;
/// Said after a message of JT65 whose known and other tones changed places.
const OOO: &str = " OOO";

/// The shorthand messages of JT65, and how far apart their two tones are, in
/// tens of the usual spacing.
const SHORT: [(&str, u8); 3] = [("RO", 2), ("RRR", 3), ("73", 4)];
/// How many tones long each of the two lasts.
const SHORT_RUN: usize = 4;

/// The three modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Jt65,
    Jt9,
    Jt4,
}

/// One of the modes with one of its spacings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Jt {
    /// Catalog id.
    pub id: &'static str,
    pub family: Family,
    /// Tones are this many times as far apart as they have to be.
    pub spread: u16,
}

const fn jt(id: &'static str, family: Family, spread: u16) -> Jt {
    Jt { id, family, spread }
}

impl Jt {
    pub const ALL: [Self; 18] = [
        jt("jt65-a", Family::Jt65, 1),
        jt("jt65-b", Family::Jt65, 2),
        jt("jt65-c", Family::Jt65, 4),
        jt("jt9-a", Family::Jt9, 1),
        jt("jt9-b", Family::Jt9, 2),
        jt("jt9-c", Family::Jt9, 4),
        jt("jt9-d", Family::Jt9, 8),
        jt("jt9-e", Family::Jt9, 16),
        jt("jt9-f", Family::Jt9, 32),
        jt("jt9-g", Family::Jt9, 64),
        jt("jt9-h", Family::Jt9, 128),
        jt("jt4-a", Family::Jt4, 1),
        jt("jt4-b", Family::Jt4, 2),
        jt("jt4-c", Family::Jt4, 4),
        jt("jt4-d", Family::Jt4, 9),
        jt("jt4-e", Family::Jt4, 18),
        jt("jt4-f", Family::Jt4, 36),
        jt("jt4-g", Family::Jt4, 72),
    ];

    /// Length of a tone in samples, and the rate those are counted at.
    fn grid(self) -> (usize, usize) {
        match self.family {
            Family::Jt65 => (4_096, 11_025),
            Family::Jt9 => (6_912, 12_000),
            Family::Jt4 => (2_520, 11_025),
        }
    }

    /// Length of a tone. One over it is the least spacing.
    #[must_use]
    pub fn symbol_s(self) -> f64 {
        let (samples, rate) = self.grid();
        samples as f64 / rate as f64
    }

    /// Tones of a transmission.
    #[must_use]
    pub fn symbols(self) -> usize {
        match self.family {
            Family::Jt65 => 126,
            Family::Jt9 => 85,
            Family::Jt4 => 207,
        }
    }

    /// How far a tone is above the lowest, in least spacings.
    fn step(self, tone: u8) -> usize {
        let tone = match self.family {
            // One place stays empty beside the known tone.
            Family::Jt65 if tone > 0 => usize::from(tone) + 1,
            _ => usize::from(tone),
        };
        tone * usize::from(self.spread)
    }

    fn highest(self) -> usize {
        self.step(match self.family {
            Family::Jt65 => 64,
            Family::Jt9 => 8,
            Family::Jt4 => 3,
        })
    }

    /// Width of a signal, from the lowest tone to past the highest.
    #[must_use]
    pub fn width_hz(self) -> f64 {
        (self.highest() + 1) as f64 / self.symbol_s()
    }

    /// Where the lowest tone usually is, in audio hertz.
    #[must_use]
    pub fn usual_hz(self) -> f64 {
        // JT65 and JT4 share this place, which JT4 has in its middle.
        let shared = 11_025.0 * 118.0 / 1_024.0;
        match self.family {
            Family::Jt65 => shared,
            // The widest leave less room.
            Family::Jt9 => 1_500f64.min(3_000.0 - self.width_hz()),
            Family::Jt4 => shared - 1.5 * f64::from(self.spread) / self.symbol_s(),
        }
    }

    /// How long a transmission is on the air.
    #[must_use]
    pub fn length_s(self) -> f64 {
        self.symbols() as f64 * self.symbol_s()
    }

    /// How live audio is cut into periods.
    #[must_use]
    pub fn timing(self) -> Timing {
        Timing {
            period_ms: PERIOD_MS,
            listened_s: START_S + self.length_s() + LATE_S,
        }
    }

    /// The tones for a text, where 0 is the lowest.
    ///
    /// # Errors
    ///
    /// The text does not fit in a message.
    pub fn tones(self, text: &str) -> Result<Vec<u8>, MessageError> {
        let text = text.trim();
        if self.family == Family::Jt65 {
            let mut all = SHORT.iter();
            if let Some(&(_, tens)) = all.find(|(word, _)| text.eq_ignore_ascii_case(word)) {
                // A place is empty above the lowest, so tone 19 is 20 away.
                let tones = (0..self.symbols()).map(|n| n / SHORT_RUN % 2);
                return Ok(tones.map(|high| high as u8 * (10 * tens - 1)).collect());
            }
        }
        let short = text
            .len()
            .checked_sub(OOO.len())
            .filter(|_| self.family == Family::Jt65)
            .and_then(|at| text.split_at_checked(at))
            .filter(|(_, end)| end.eq_ignore_ascii_case(OOO));
        Ok(match short {
            Some((text, _)) => self.tones_of(pack(text)?, true),
            None => self.tones_of(pack(text)?, false),
        })
    }

    /// The tones for 72 bits. `swapped` stands for the report OOO in JT65.
    fn tones_of(self, bits: u128, swapped: bool) -> Vec<u8> {
        match self.family {
            Family::Jt65 => {
                let message = std::array::from_fn(|n| (bits >> (66 - 6 * n)) as u8 & 63);
                let word = reed::encode(&message);
                let mut data = (0..reed::WORD).map(|n| 1 + gray(word[place65(n)]));
                (0..self.symbols())
                    .map(|n| {
                        if known65(n) == swapped {
                            data.next().unwrap_or(0)
                        } else {
                            0
                        }
                    })
                    .collect()
            }
            Family::Jt9 => {
                let mut coded = weak::encode(bits, MESSAGE_BITS);
                coded.push(false);
                let mut data = coded.chunks(3).map(|bits| {
                    1 + gray(bits.iter().fold(0, |all, &bit| all << 1 | u8::from(bit)))
                });
                (0..self.symbols())
                    .map(|n| {
                        if known9(n) {
                            0
                        } else {
                            data.next().unwrap_or(0)
                        }
                    })
                    .collect()
            }
            Family::Jt4 => std::iter::once(false)
                .chain(weak::encode(bits, MESSAGE_BITS))
                .zip(SYNC4)
                .map(|(bit, sync)| sync + 2 * u8::from(bit))
                .collect(),
        }
    }

    /// A transmission whose lowest tone is `hz`, with height 1.
    #[must_use]
    pub fn waveform(self, tones: &[u8], hz: f64, rate: f64) -> Vec<f32> {
        let symbol = self.symbol_s() * rate;
        let total = (tones.len() as f64 * symbol).round() as usize;
        let edge = EDGE_S * rate;
        let mut phase = 0.0_f64;
        (0..total)
            .map(|n| {
                let tone = tones[((n as f64 / symbol) as usize).min(tones.len() - 1)];
                let near = ((n.min(total - 1 - n) as f64 + 0.5) / edge).min(1.0);
                let sample = (near * PI / 2.0).sin().powi(2) * phase.sin();
                let hz = hz + self.step(tone) as f64 / self.symbol_s();
                phase = (phase + TAU * hz / rate) % TAU;
                sample as f32
            })
            .collect()
    }
}

/// Neighbouring tones differ in one bit.
fn gray(value: u8) -> u8 {
    value ^ value >> 1
}

fn ungray(mut value: u8) -> u8 {
    let mut out = 0;
    while value > 0 {
        out ^= value;
        value >>= 1;
    }
    out
}

/// Whether a tone of JT65 is the known one, for messages without OOO.
fn known65(n: usize) -> bool {
    const SYNC: u128 = 0x263f_5164_73db_c6ac_d520_6034_b54c_90ff;
    SYNC >> (125 - n) & 1 == 1
}

/// Where in its word a symbol of JT65 comes from: written in rows of seven and
/// read down the columns.
fn place65(n: usize) -> usize {
    n % 9 * 7 + n / 9
}

/// Whether a tone of JT9 is the known one.
fn known9(n: usize) -> bool {
    const SYNC: [usize; 16] = [1, 2, 5, 10, 16, 23, 33, 35, 51, 52, 55, 60, 66, 73, 83, 85];
    SYNC.contains(&(n + 1))
}

/// The low bit of every tone of JT4, which is known.
#[rustfmt::skip]
const SYNC4: [u8; 207] = [
    0,0,0,0,1,1,0,0,0,1,1,0,1,1,0,0,1,0,1,0,0,0,0,0,0,0,1,1,0,0,0,0,0,0,0,0,0,0,0,0,
    1,0,1,1,0,1,1,0,1,0,1,1,1,1,1,0,1,0,0,0,1,0,0,1,0,0,1,1,1,1,1,0,0,0,1,0,1,0,0,0,
    1,1,1,1,0,1,1,0,0,1,0,0,0,1,1,0,1,0,1,0,1,0,1,0,1,1,1,1,1,0,1,0,1,0,1,1,0,1,0,1,
    0,1,1,1,0,0,1,0,1,1,0,1,1,1,1,0,0,0,0,1,1,0,1,1,0,0,0,1,1,1,0,1,1,1,0,1,1,1,0,0,
    1,0,0,0,1,1,0,1,1,0,0,1,0,0,0,1,1,1,1,1,1,0,0,1,1,0,0,0,0,1,1,0,0,0,1,0,1,1,0,1,
    1,1,1,0,1,0,1,
];

/// Reads period after period, the first starting with the first sample.
pub struct JtDecoder {
    mode: Jt,
    decoder: PeriodDecoder,
    periods: Periods,
    heard: u64,
}

impl JtDecoder {
    #[must_use]
    pub fn new(mode: Jt) -> Self {
        Self {
            mode,
            decoder: PeriodDecoder::new(mode),
            periods: Periods::timed(mode.timing()),
            heard: 0,
        }
    }
}

impl ModeDecoder for JtDecoder {
    fn info(&self) -> ModeInfo {
        crate::mode(self.mode.id).expect("the modes are in the catalog")
    }

    fn reset(&mut self) {
        self.periods.reset();
        self.heard = 0;
    }

    fn push_samples(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<DecodeEvent>,
    ) -> Result<(), ModeError> {
        // In pieces, so that the clock made up from their number stays close.
        for piece in samples.chunks(rate.hz() as usize / 10 + 1) {
            self.heard += piece.len() as u64;
            let now = (self.heard * 1_000).div_ceil(u64::from(rate.hz()));
            for period in self.periods.push(piece, rate, now as i64) {
                let found = self.decoder.decode(&period.audio, rate);
                out.extend(found.into_iter().map(|decode| DecodeEvent {
                    mode_id: self.mode.id.into(),
                    text: decode.text,
                    snr_db: Some(decode.snr_db),
                    offset_hz: Some(decode.freq_hz as f32),
                }));
            }
        }
        Ok(())
    }
}

/// Makes the audio of one whole period for each message.
#[derive(Clone, Copy, Debug)]
pub struct JtEncoder {
    mode: Jt,
    hz: f64,
}

impl JtEncoder {
    /// `hz` is the lowest tone.
    #[must_use]
    pub fn new(mode: Jt, hz: f64) -> Self {
        Self { mode, hz }
    }

    /// The message without the silence around it. It belongs [`START_S`] into
    /// a period.
    ///
    /// # Errors
    ///
    /// The place is outside the audio, or the text does not fit in a message.
    pub fn signal(&self, text: &str, rate: SampleRate) -> Result<Vec<f32>, ModeError> {
        let hz = f64::from(rate.hz());
        if !(self.hz > 10.0 && self.hz + self.mode.width_hz() < hz * 0.45) {
            return Err(ModeError::Invalid(
                "the signal is outside the audio at this sample rate",
            ));
        }
        let tones = self
            .mode
            .tones(text)
            .map_err(|e| ModeError::Message(e.to_string()))?;
        let mut signal = self.mode.waveform(&tones, self.hz, hz);
        signal.iter_mut().for_each(|sample| *sample *= LEVEL as f32);
        Ok(signal)
    }
}

impl ModeEncoder for JtEncoder {
    fn info(&self) -> ModeInfo {
        crate::mode(self.mode.id).expect("the modes are in the catalog")
    }

    fn encode(
        &mut self,
        text: &str,
        rate: SampleRate,
        out: &mut Vec<f32>,
    ) -> Result<(), ModeError> {
        let hz = f64::from(rate.hz());
        let signal = self.signal(text, rate)?;
        let from = out.len();
        let whole = (f64::from(PERIOD_MS) / 1_000.0 * hz) as usize;
        out.resize(from + (START_S * hz) as usize, 0.0);
        out.extend(signal);
        out.resize(from + whole, 0.0);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data65(bits: [u8; 12]) -> Vec<u8> {
        let bits = bits.iter().fold(0u128, |all, &b| all << 6 | u128::from(b));
        let tones = Jt::ALL[0].tones_of(bits, false);
        assert!((0..126).all(|n| known65(n) == (tones[n] == 0)));
        tones.iter().filter(|&&t| t > 0).map(|t| t - 1).collect()
    }

    /// The three messages of figure 2 in the paper, as numbers.
    #[test]
    fn jt65_is_as_printed() {
        let [first, second, third] = [(9, 16), (5, 16), (9, 17)]
            .map(|(a, b)| data65([61, 37, 30, 28, a, 27, 61, 58, 26, 3, 49, b]));
        #[rustfmt::skip]
        assert_eq!(first, [
            14, 16, 9, 18, 4, 60, 41, 18, 22, 63, 43, 5, 30, 13, 15, 9, 25, 35, 50, 21, 0,
            36, 17, 42, 33, 35, 39, 22, 25, 39, 46, 3, 47, 39, 55, 23, 61, 25, 58, 47, 16, 38,
            39, 17, 2, 36, 4, 56, 5, 16, 15, 55, 18, 41, 7, 26, 51, 17, 18, 49, 10, 13, 24,
        ]);
        #[rustfmt::skip]
        assert_eq!(second, [
            20, 34, 19, 5, 36, 6, 30, 15, 22, 20, 3, 62, 57, 59, 19, 56, 17, 35, 2, 9, 41,
            10, 23, 24, 41, 35, 39, 60, 48, 33, 34, 49, 54, 53, 55, 23, 24, 59, 7, 9, 39, 51,
            23, 17, 2, 12, 49, 6, 46, 7, 61, 49, 18, 41, 50, 16, 40, 8, 45, 55, 45, 7, 24,
        ]);
        #[rustfmt::skip]
        assert_eq!(third, [
            47, 27, 46, 50, 58, 26, 38, 24, 22, 3, 14, 54, 10, 58, 36, 23, 63, 35, 41, 56, 53,
            62, 11, 49, 14, 35, 39, 60, 40, 44, 15, 45, 7, 44, 55, 23, 12, 49, 39, 11, 18, 36,
            26, 17, 2, 8, 60, 44, 37, 5, 48, 44, 18, 41, 32, 63, 4, 49, 55, 57, 37, 13, 25,
        ]);
    }

    /// The text of the examples in the descriptions of JT9 and JT4, as the
    /// places of its characters among the 42.
    fn example(codes: [u128; 13]) -> u128 {
        let number = |codes: &[u128]| codes.iter().fold(0, |all, code| all * 42 + code);
        let (a, b, c) = (
            number(&codes[..5]),
            number(&codes[5..10]),
            number(&codes[10..]),
        );
        let (a, b) = (a << 1 | c >> 15 & 1, b << 1 | c >> 16);
        a << 44 | b << 16 | c & 0x7fff | 0x8000
    }

    /// JT9's example has its space at the end, and JT4's at the start.
    const AT_END: [u128; 13] = [16, 4, 19, 23, 29, 36, 18, 24, 9, 0, 18, 31, 36];
    const AT_START: [u128; 13] = [36, 16, 4, 19, 23, 29, 36, 18, 24, 9, 0, 18, 31];

    #[test]
    fn jt9_is_as_printed() {
        let printed = "0013088410316140434772015416744704034183685436868100720867705677\
                       10618663044831521707 0";
        let printed = printed.replace(' ', "");
        let tones = Jt::ALL[3].tones_of(example(AT_END), false);
        let tones: String = tones.iter().map(|t| char::from(b'0' + t)).collect();
        assert_eq!(tones, printed);
    }

    #[test]
    fn jt4_is_as_printed() {
        #[rustfmt::skip]
        let printed = [
            0x20u8, 0xda, 0x3e, 0x50, 0xcc, 0xaa, 0x2d, 0x20, 0x00, 0x82, 0x65, 0x34, 0xc5, 0xd4,
            0x4a, 0xe1, 0x25, 0xf4, 0x06, 0xc0, 0x75, 0x96, 0x18, 0x14, 0x6c, 0xee, 0x55, 0xc4,
            0xc7, 0xbb, 0x37, 0x86, 0xf3, 0xf4, 0xa3, 0x45, 0x29, 0xd9, 0xd9, 0xf2, 0x40, 0xf1,
            0x63, 0x03, 0x5f, 0xcb, 0x48, 0x16, 0x8c, 0x71, 0x54, 0xcc,
        ];
        let mut tones = Jt::ALL[11].tones_of(example(AT_START), false);
        tones.push(0);
        let bytes: Vec<u8> = tones
            .chunks(4)
            .map(|four| four.iter().fold(0, |all, tone| all << 2 | tone))
            .collect();
        assert_eq!(bytes, printed);
    }

    #[test]
    fn places_and_widths_are_those_of_the_descriptions() {
        let hz = |mode: Jt, tone| mode.usual_hz() + mode.step(tone) as f64 / mode.symbol_s();
        let near = |a: f64, b: f64| assert!((a - b).abs() < 0.05, "{a} {b}");
        near(hz(Jt::ALL[0], 0), 1_270.5);
        near(hz(Jt::ALL[0], 1), 1_270.5 + 2.6917 * 2.0);
        near(hz(Jt::ALL[2], 64), 1_270.5 + 2.691_65 * 65.0 * 4.0);
        near(hz(Jt::ALL[17], 0), 797.959);
        near(hz(Jt::ALL[17], 1) - hz(Jt::ALL[17], 0), 315.0);
        near(Jt::ALL[3].width_hz(), 15.625);
        for mode in Jt::ALL {
            assert!(mode.usual_hz() > 300.0);
            assert!(mode.usual_hz() + mode.width_hz() < 3_001.0);
        }
    }

    #[test]
    fn ooo_swaps_the_tones() {
        let plain = Jt::ALL[1].tones("K1ABC K1ABD FN31").unwrap();
        let swapped = Jt::ALL[1].tones("k1abc k1abd fn31 ooo").unwrap();
        assert!((0..126).all(|n| (plain[n] == 0) != (swapped[n] == 0)));
        assert!(Jt::ALL[3].tones("K1ABC K1ABD FN31 OOO").is_err());
        assert!((0..64).all(|n| ungray(gray(n)) == n));
    }
}
