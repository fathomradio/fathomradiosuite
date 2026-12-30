//! Telemetry of satellites with a GomSpace AX.100 radio, in its framing mode
//! 5: frequency shift keying with a sync word, a protected length, and
//! Reed-Solomon error correction. Heard in FM. Receive only.
//!
//! Written from the "NanoCom AX100 Manual", 3.13.0, by GomSpace: the sync
//! word, the fields, and what is done to the data in which order. The manual
//! leaves some things open. These were found in recordings of passes in the
//! SatNOGS network, next to the frames that its stations read:
//!
//! - The sync word is on the air as 930B51DE, which is the manual's with its
//!   bits in reverse.
//! - The length takes the lower 12 bits of its field and counts the check
//!   bytes too. The upper 12 come from the extended Golay code in its form of
//!   a circulant with a border, made of the squares modulo 11.
//! - The Reed-Solomon code is the one of [`crate::reed`], and the sequence of
//!   the randomizer starts with eight ones.
//!
//! Its mode 6 is AX.25 with the scrambler of G3RUH, which
//! [`crate::packet::audio`] reads.

use std::collections::VecDeque;
use std::f64::consts::PI;

use fathomdigital_core::{DecodeEvent, ModeDecoder, ModeEncoder, ModeError, ModeInfo, SampleRate};

use crate::packet::shape;
use crate::reed;

/// The speeds that are listened for at the same time.
pub const BAUDS: [u32; 4] = [1_200, 2_400, 4_800, 9_600];

/// First bit highest.
const SYNC: u32 = 0x930B_51DE;
const SYNC_BITS: usize = 32;
const LENGTH_BITS: usize = 24;
/// Bytes of a frame with its check bytes.
const MOST: usize = 255;

/// Values for each bit after the filter.
const STEPS: usize = 8;
/// Bits that the filter spans, and where it cuts off in bit rates.
const SPAN: f64 = 6.0;
const CUTOFF: f64 = 0.5;
/// Places between two samples that the filter is worked out for.
const PLACES: usize = 32;
/// How well the sync word has to agree, up to 1.
const LEAST: f32 = 0.7;
/// Values that are kept: a whole frame, its sync word and some room.
const KEPT: usize = (SYNC_BITS + LENGTH_BITS + 8 * MOST + 8) * STEPS;

/// The 12 bits that protect a length.
///
/// The extended Golay code of 24 bits with 12 of data. Eleven of its checks are
/// the squares modulo 11 and 0, turned by one place each, and all of them have
/// the lowest bit of the data too. The twelfth has all the others.
fn checks(length: u16) -> u16 {
    const FIRST: u16 = 0b100_0111_0110;
    let odd = |row: u16| u16::from((row & length).count_ones() % 2 == 1);
    let mut row = FIRST;
    let mut out = 0;
    for _ in 0..11 {
        out = out << 1 | odd(row << 1 | 1);
        row = (row << 1 | row >> 10) & 0x7ff;
    }
    out << 1 | odd(0xffe)
}

/// The length in a field with up to three wrong bits.
fn length(field: u32) -> Option<usize> {
    (0..4096u16)
        .find(|&n| ((u32::from(checks(n)) << 12 | u32::from(n)) ^ field).count_ones() <= 3)
        .map(usize::from)
}

/// The sequence x^8 + x^7 + x^5 + x^3 + 1 that is added to the data.
fn randomize(data: &mut [u8]) {
    let mut memory = 0xffu8;
    for byte in data {
        let mut mask = 0;
        for _ in 0..8 {
            mask = mask << 1 | memory >> 7;
            let next = (memory >> 7 ^ memory >> 4 ^ memory >> 2 ^ memory) & 1;
            memory = memory << 1 | next;
        }
        *byte ^= mask;
    }
}

/// CRC-32C, which the radio may add to the data of a frame.
fn crc(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            crc >> 1 ^ if crc & 1 == 1 { 0x82F6_3B78 } else { 0 }
        })
    })
}

/// A frame that was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub baud: u32,
    /// What it carries, without the check bytes.
    pub data: Vec<u8>,
    /// Bytes that were put right.
    pub repaired: usize,
}

impl Frame {
    /// The data without its CRC-32C, when it ends in one that is right. It
    /// counts the bytes after the first four, or all.
    #[must_use]
    pub fn checked(&self) -> Option<&[u8]> {
        let (data, sum) = self.data.split_last_chunk::<4>()?;
        let sum = u32::from_be_bytes(*sum);
        let right = crc(data) == sum || data.len() > 4 && crc(&data[4..]) == sum;
        right.then_some(data)
    }

    #[must_use]
    pub fn title(&self) -> String {
        let sum = if self.checked().is_some() {
            " | checksum right"
        } else {
            ""
        };
        format!(
            "AX.100 | {} baud | {} bytes{sum} | {} repaired",
            self.baud,
            self.data.len(),
            self.repaired
        )
    }

    /// The bytes, 8 to a line, with what can be read of them beside.
    #[must_use]
    pub fn text(&self) -> String {
        let lines = self.data.chunks(8).enumerate().map(|(n, bytes)| {
            let hex: Vec<String> = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
            let plain: String = bytes
                .iter()
                .map(|&byte| match byte {
                    b' '..=b'~' => char::from(byte),
                    _ => '.',
                })
                .collect();
            format!("{:03x}  {:23}  {plain}", 8 * n, hex.join(" "))
        });
        lines.collect::<Vec<_>>().join("\n")
    }
}

/// Where a sync word was heard.
#[derive(Clone, Copy, Debug)]
struct Start {
    /// The value at the middle of its last bit, counted from the first ever.
    at: u64,
    fit: f32,
    /// The level between a 1 and a 0, and how far a 1 is above it.
    middle: f32,
    height: f32,
}

/// Listens at one speed.
#[derive(Clone, Debug)]
struct Ear {
    baud: u32,
    /// The filter at each of [`PLACES`] places between two samples.
    taps: Vec<Vec<f32>>,
    recent: VecDeque<f32>,
    /// Samples from one filtered value to the next, and to the coming one.
    step: f64,
    until: f64,
    values: VecDeque<f32>,
    /// Values so far.
    count: u64,
    best: Option<Start>,
    waiting: Vec<Start>,
}

impl Ear {
    fn new(baud: u32, rate: f64) -> Self {
        let bit = rate / f64::from(baud);
        let half = SPAN / 2.0 * bit;
        let count = (2.0 * half).ceil() as usize + 1;
        let taps = (0..=PLACES)
            .map(|place| {
                let mut taps: Vec<f64> = (0..count)
                    .map(|n| {
                        let t = n as f64 - place as f64 / PLACES as f64 - half;
                        if t.abs() >= half {
                            return 0.0;
                        }
                        let x = 2.0 * CUTOFF * t / bit;
                        let sinc = if x.abs() < 1.0e-9 {
                            1.0
                        } else {
                            (PI * x).sin() / (PI * x)
                        };
                        sinc * (0.54 + 0.46 * (PI * t / half).cos())
                    })
                    .collect();
                let sum: f64 = taps.iter().sum();
                taps.iter_mut().for_each(|tap| *tap /= sum);
                taps.into_iter().map(|tap| tap as f32).collect()
            })
            .collect();
        Self {
            baud,
            taps,
            recent: vec![0.0; count].into(),
            step: bit / STEPS as f64,
            until: 0.0,
            values: vec![0.0; KEPT].into(),
            count: 0,
            best: None,
            waiting: Vec::new(),
        }
    }

    fn push(&mut self, sample: f32, out: &mut Vec<Frame>) {
        self.recent.pop_front();
        self.recent.push_back(sample);
        self.until -= 1.0;
        while self.until < 0.0 {
            // The value lies this far before the newest sample.
            let place = (-self.until * PLACES as f64).round() as usize;
            let taps = &self.taps[place.min(PLACES)];
            let (front, back) = self.recent.as_slices();
            let newest_first = back.iter().rev().chain(front.iter().rev());
            let value = newest_first.zip(taps).map(|(x, tap)| x * tap).sum();
            self.until += self.step;
            self.values.pop_front();
            self.values.push_back(value);
            self.count += 1;
            self.look();
            self.read(out);
        }
    }

    /// See whether a sync word ends at the newest value.
    fn look(&mut self) {
        let level = |bit: usize| self.values[KEPT - 1 - (SYNC_BITS - 1 - bit) * STEPS];
        let (mut sum, mut squares, mut fit) = (0.0f32, 0.0f32, 0.0f32);
        for bit in 0..SYNC_BITS {
            let value = level(bit);
            sum += value;
            squares += value * value;
            // It has as many ones as zeros, so the middle does not matter.
            fit += if SYNC >> (31 - bit) & 1 == 1 {
                value
            } else {
                -value
            };
        }
        let bits = SYNC_BITS as f32;
        let (middle, height) = (sum / bits, fit / bits);
        let spread = (squares / bits - middle * middle).max(1.0e-20).sqrt();
        let new = Start {
            at: self.count,
            fit: height.abs() / spread,
            middle,
            height,
        };
        // The best place within a bit.
        if self.best.is_none_or(|best| new.fit > best.fit) && new.fit > LEAST {
            self.best = Some(new);
        } else if let Some(best) = self.best {
            if new.at - best.at >= STEPS as u64 {
                self.waiting.push(best);
                self.best = None;
            }
        }
    }

    /// Read the frames whose last bit has come.
    fn read(&mut self, out: &mut Vec<Frame>) {
        // Bits of what is after the sync word, with room for the clock.
        let here =
            |start: &Start, bits: usize| self.count - start.at >= ((bits + 1) * STEPS) as u64;
        let mut done = None;
        for (n, start) in self.waiting.iter().enumerate() {
            if !here(start, LENGTH_BITS) {
                continue;
            }
            // Only looked at when it can be decided, once a bit.
            if !(self.count - start.at).is_multiple_of(STEPS as u64) {
                continue;
            }
            let field = self.bits(start, LENGTH_BITS);
            let field = field.iter().fold(0, |all, &bit| all << 1 | u32::from(bit));
            let Some(length) = length(field).filter(|n| (reed::PARITY + 1..=MOST).contains(n))
            else {
                done = Some(n);
                break;
            };
            let bits = LENGTH_BITS + 8 * length;
            if here(start, bits) {
                done = Some(n);
                let bits = self.bits(start, bits);
                let mut data: Vec<u8> = bits[LENGTH_BITS..]
                    .chunks(8)
                    .map(|byte| byte.iter().fold(0, |all, &bit| all << 1 | u8::from(bit)))
                    .collect();
                randomize(&mut data);
                if let Some(repaired) = reed::repair(&mut data) {
                    data.truncate(length - reed::PARITY);
                    out.push(Frame {
                        baud: self.baud,
                        data,
                        repaired,
                    });
                }
                break;
            }
        }
        if let Some(n) = done {
            self.waiting.remove(n);
        }
    }

    /// The bits after a sync word, with the clock and the middle followed.
    fn bits(&self, start: &Start, count: usize) -> Vec<bool> {
        let first = KEPT as f32 - 1.0 - (self.count - start.at) as f32;
        let value = |at: f32| {
            let whole = (at as usize).min(KEPT - 2);
            let part = (at - whole as f32).min(1.0);
            self.values[whole] * (1.0 - part) + self.values[whole + 1] * part
        };
        let steps = STEPS as f32;
        let (mut at, mut middle) = (first, start.middle);
        // One is above the middle, or below when the signal is upside down.
        let up = start.height.signum();
        let height = start.height.abs().max(1.0e-20);
        let mut before = value(at) - middle;
        (0..count)
            .map(|_| {
                at += steps;
                let now = value(at) - middle;
                if (now > 0.0) != (before > 0.0) {
                    // Halfway between them the level is in the middle.
                    let half = value(at - steps / 2.0) - middle;
                    let late = (half * now.signum() / height).clamp(-1.0, 1.0);
                    at -= 0.04 * steps * late;
                }
                let off = now - height * now.signum();
                middle += 0.02 * off.clamp(-height, height);
                before = now;
                now * up > 0.0
            })
            .collect()
    }
}

/// Reads frames at every speed that the audio has room for.
#[derive(Clone, Debug, Default)]
pub struct Ax100Receiver {
    rate: Option<SampleRate>,
    ears: Vec<Ear>,
}

impl Ax100Receiver {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.rate = None;
        self.ears.clear();
    }

    /// Read `samples`. A change of rate starts over.
    ///
    /// # Errors
    ///
    /// [`ModeError::Invalid`] when the rate is too low for every speed.
    pub fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<Frame>,
    ) -> Result<(), ModeError> {
        if self.rate != Some(rate) {
            let bauds = BAUDS.into_iter().filter(|baud| rate.hz() >= 2 * baud);
            let ears: Vec<Ear> = bauds
                .map(|baud| Ear::new(baud, f64::from(rate.hz())))
                .collect();
            if ears.is_empty() {
                return Err(ModeError::Invalid("the sample rate is too low for AX.100"));
            }
            self.ears = ears;
            self.rate = Some(rate);
        }
        for sample in samples {
            let sample = if sample.is_finite() { *sample } else { 0.0 };
            for ear in &mut self.ears {
                ear.push(sample, out);
            }
        }
        Ok(())
    }
}

/// [`Ax100Receiver`] for the registry.
#[derive(Clone, Debug, Default)]
pub struct Ax100Decoder(Ax100Receiver);

impl ModeDecoder for Ax100Decoder {
    fn info(&self) -> ModeInfo {
        crate::mode("ax100").expect("a catalog row")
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
        out.extend(frames.into_iter().map(|frame| DecodeEvent {
            mode_id: "ax100".to_string(),
            text: format!("{}\n{}\n", frame.title(), frame.text()),
            snr_db: None,
            offset_hz: None,
        }));
        Ok(())
    }
}

/// Encoder for test signals. No part of the program that keys a radio offers
/// it.
#[derive(Clone, Copy, Debug)]
pub struct Ax100Encoder {
    pub baud: u32,
}

impl Default for Ax100Encoder {
    fn default() -> Self {
        Self { baud: 4_800 }
    }
}

impl Ax100Encoder {
    /// One frame with `data`, after 50 bytes of ones and zeros in turn.
    ///
    /// # Errors
    ///
    /// The data is too long, or `rate` too low for the speed.
    pub fn frame(
        &self,
        data: &[u8],
        rate: SampleRate,
        out: &mut Vec<f32>,
    ) -> Result<(), ModeError> {
        if data.is_empty() || data.len() > MOST - reed::PARITY {
            return Err(ModeError::Invalid("a frame carries 1 to 223 bytes"));
        }
        if rate.hz() < 2 * self.baud {
            return Err(ModeError::Invalid("the sample rate is too low for AX.100"));
        }
        let mut coded = data.to_vec();
        coded.extend(reed::parity(data));
        randomize(&mut coded);
        let length = coded.len() as u16;
        let field = u32::from(checks(length)) << 12 | u32::from(length);
        let mut bytes = vec![0xAA; 50];
        bytes.extend(SYNC.to_be_bytes());
        bytes.extend(&field.to_be_bytes()[1..]);
        bytes.extend(coded);
        bytes.push(0xAA);
        let bits: Vec<bool> = bytes
            .iter()
            .flat_map(|byte| (0..8).rev().map(move |bit| byte >> bit & 1 == 1))
            .collect();
        let hz = f64::from(rate.hz());
        out.extend(shape(&bits, f64::from(self.baud), hz, true).map(|level| 0.5 * level as f32));
        Ok(())
    }
}

impl ModeEncoder for Ax100Encoder {
    fn info(&self) -> ModeInfo {
        crate::mode("ax100").expect("a catalog row")
    }

    /// `text` as one frame.
    fn encode(
        &mut self,
        text: &str,
        rate: SampleRate,
        out: &mut Vec<f32>,
    ) -> Result<(), ModeError> {
        self.frame(text.as_bytes(), rate, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lengths and their checks from frames of three satellites.
    #[test]
    fn the_checks_are_those_that_satellites_send() {
        for (length, sent) in [
            (40, 1626),
            (137, 3122),
            (189, 3009),
            (219, 873),
            (240, 3770),
            (248, 935),
            (249, 3161),
        ] {
            assert_eq!(checks(length), sent, "{length}");
        }
    }

    #[test]
    fn three_wrong_bits_of_a_length_are_put_right() {
        for n in [33u16, 128, 255] {
            let sent = u32::from(checks(n)) << 12 | u32::from(n);
            for (a, b, c) in [(0, 1, 2), (5, 12, 23), (0, 11, 12)] {
                assert_eq!(
                    length(sent ^ 1 << a ^ 1 << b ^ 1 << c),
                    Some(usize::from(n))
                );
            }
        }
        let least = (1..4096u16)
            .map(|n| n.count_ones() + checks(n).count_ones())
            .min();
        assert_eq!(least, Some(8));
    }

    #[test]
    fn the_sequence_and_the_checksum_are_the_published_ones() {
        let mut zeros = [0; 6];
        randomize(&mut zeros);
        assert_eq!(zeros, [0xff, 0x48, 0x0e, 0xc0, 0x9a, 0x0d]);
        assert_eq!(crc(b"123456789"), 0xE306_9283);
    }
}
