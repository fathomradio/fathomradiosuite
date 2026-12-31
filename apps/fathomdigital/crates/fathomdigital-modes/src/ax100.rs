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

use fathomdigital_core::{DecodeEvent, ModeDecoder, ModeEncoder, ModeError, ModeInfo, SampleRate};

use crate::framed::{bytes_of, Ear, Layout, Next};
use crate::packet::shape;
use crate::reed;

/// The speeds that are listened for at the same time.
pub const BAUDS: [u32; 4] = [1_200, 2_400, 4_800, 9_600];

/// First bit highest.
const SYNC: u32 = 0x930B_51DE;
const LENGTH_BITS: usize = 24;
/// Bytes of a frame with its check bytes.
const MOST: usize = 255;

const LAYOUT: Layout = Layout {
    sync: SYNC,
    sync_bits: 32,
    least: 0.7,
    header: LENGTH_BITS,
    most: LENGTH_BITS + 8 * MOST,
};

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

/// Read the bits after a sync word.
fn read(baud: u32, bits: &[bool], out: &mut Vec<Frame>) -> Next {
    let field = bits[..LENGTH_BITS].iter();
    let field = field.fold(0, |all, &bit| all << 1 | u32::from(bit));
    let right = |n: &usize| (reed::PARITY + 1..=MOST).contains(n);
    let Some(length) = length(field).filter(right) else {
        return Next::Done;
    };
    let all = LENGTH_BITS + 8 * length;
    if bits.len() < all {
        return Next::Need(all);
    }
    let mut data = bytes_of(&bits[LENGTH_BITS..all]);
    randomize(&mut data);
    if let Some(repaired) = reed::repair(&mut data) {
        data.truncate(length - reed::PARITY);
        out.push(Frame {
            baud,
            data,
            repaired,
        });
    }
    Next::Done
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
                .map(|baud| Ear::new(baud, f64::from(rate.hz()), LAYOUT))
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
                ear.push(sample, &mut |baud, bits| read(baud, bits, out));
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
