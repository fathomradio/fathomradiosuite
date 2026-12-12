// SPDX-License-Identifier: GPL-2.0-or-later

//! The frame header.
//!
//! The header tells a receiver how to demodulate the rest of the frame.
//! It is 32 bits, most significant first:
//!
//! | bits  | field                                              |
//! |-------|----------------------------------------------------|
//! | 0-1   | version, 0                                         |
//! | 2-3   | profile                                            |
//! | 4-5   | modulation                                         |
//! | 6-8   | code: none, or LDPC rate 1/2, 2/3, 3/4, 5/6        |
//! | 9-10  | block size: short, medium, long                    |
//! | 11-15 | blocks in the frame, 1 to 31                       |
//! | 16-23 | frame sequence number                              |
//! | 24-31 | CRC-8 (polynomial `x^8 + x^2 + x + 1`) of bits 0-23 |
//!
//! The payload is `blocks` LDPC codewords of the given size, interleaved
//! together. Without a code it is the same number of raw bits.

use thalweg_fec::{BlockSize, Rate};

use crate::modulation::Modulation;
use crate::profile::ProfileId;

/// Header length in bits.
pub const HEADER_BITS: usize = 32;
/// Largest number of blocks in one frame.
pub const MAX_BLOCKS: u8 = 31;

/// Contents of a frame header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameHeader {
    /// Profile of the frame.
    pub profile: ProfileId,
    /// Payload modulation.
    pub modulation: Modulation,
    /// LDPC code rate, or `None` for uncoded bits.
    pub rate: Option<Rate>,
    /// Codeword length.
    pub block_size: BlockSize,
    /// Codewords in the frame, 1 to [`MAX_BLOCKS`].
    pub blocks: u8,
    /// Sequence number, counting frames modulo 256.
    pub sequence: u8,
}

impl FrameHeader {
    /// Payload bits on the air: codeword bits of every block.
    #[must_use]
    pub fn payload_bits(&self) -> usize {
        usize::from(self.blocks) * self.block_size.codeword_bits()
    }

    /// Whether every field is in range.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        (1..=MAX_BLOCKS).contains(&self.blocks)
    }

    /// The header as bits, CRC included.
    #[must_use]
    pub fn to_bits(&self) -> [bool; HEADER_BITS] {
        let rate = match self.rate {
            None => 0,
            Some(Rate::R1_2) => 1,
            Some(Rate::R2_3) => 2,
            Some(Rate::R3_4) => 3,
            Some(Rate::R5_6) => 4,
        };
        let size = match self.block_size {
            BlockSize::Short => 0,
            BlockSize::Medium => 1,
            BlockSize::Long => 2,
        };
        let word: u32 = (u32::from(self.profile.code()) << 20)
            | (u32::from(self.modulation.code()) << 18)
            | (rate << 15)
            | (size << 13)
            | (u32::from(self.blocks & 31) << 8)
            | u32::from(self.sequence);
        let word = (word << 8) | u32::from(crc8(word));
        let mut bits = [false; HEADER_BITS];
        for (i, bit) in bits.iter_mut().enumerate() {
            *bit = (word >> (HEADER_BITS - 1 - i)) & 1 == 1;
        }
        bits
    }

    /// Parse header bits. Returns `None` if the CRC fails or a field is
    /// out of range.
    #[must_use]
    pub fn from_bits(bits: &[bool; HEADER_BITS]) -> Option<Self> {
        let word = bits.iter().fold(0u32, |acc, &b| (acc << 1) | u32::from(b));
        let body = word >> 8;
        if crc8(body) != (word & 255) as u8 {
            return None;
        }
        if body >> 22 != 0 {
            return None;
        }
        let profile = ProfileId::from_code(((body >> 20) & 3) as u8)?;
        let modulation = Modulation::from_code(((body >> 18) & 3) as u8)?;
        let rate = match (body >> 15) & 7 {
            0 => None,
            1 => Some(Rate::R1_2),
            2 => Some(Rate::R2_3),
            3 => Some(Rate::R3_4),
            4 => Some(Rate::R5_6),
            _ => return None,
        };
        let block_size = match (body >> 13) & 3 {
            0 => BlockSize::Short,
            1 => BlockSize::Medium,
            2 => BlockSize::Long,
            _ => return None,
        };
        let header = Self {
            profile,
            modulation,
            rate,
            block_size,
            blocks: ((body >> 8) & 31) as u8,
            sequence: (body & 255) as u8,
        };
        header.is_valid().then_some(header)
    }
}

/// CRC-8 of the low 24 bits of `word`, most significant first, with
/// polynomial `x^8 + x^2 + x + 1` and a zero start value.
fn crc8(word: u32) -> u8 {
    let mut crc: u8 = 0;
    for i in (0..24).rev() {
        let bit = ((word >> i) & 1) as u8;
        let top = (crc >> 7) ^ bit;
        crc <<= 1;
        if top == 1 {
            crc ^= 7;
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::{FrameHeader, HEADER_BITS};
    use crate::modulation::Modulation;
    use crate::profile::ProfileId;
    use thalweg_fec::{BlockSize, Rate};

    fn sample() -> FrameHeader {
        FrameHeader {
            profile: ProfileId::Wide2300,
            modulation: Modulation::Qam16,
            rate: Some(Rate::R3_4),
            block_size: BlockSize::Long,
            blocks: 4,
            sequence: 201,
        }
    }

    #[test]
    fn round_trips_every_field() {
        for modulation in Modulation::ALL {
            for rate in [None, Some(Rate::R1_2), Some(Rate::R5_6)] {
                for block_size in BlockSize::ALL {
                    let header = FrameHeader {
                        modulation,
                        rate,
                        block_size,
                        blocks: 31,
                        ..sample()
                    };
                    assert_eq!(FrameHeader::from_bits(&header.to_bits()), Some(header));
                }
            }
        }
        assert_eq!(sample().payload_bits(), 4 * 2304);
    }

    #[test]
    fn single_and_double_bit_errors_are_caught() {
        let bits = sample().to_bits();
        for i in 0..HEADER_BITS {
            let mut flipped = bits;
            flipped[i] = !flipped[i];
            assert_eq!(FrameHeader::from_bits(&flipped), None);
            for j in i + 1..HEADER_BITS {
                let mut twice = flipped;
                twice[j] = !twice[j];
                assert_eq!(FrameHeader::from_bits(&twice), None);
            }
        }
    }

    #[test]
    fn zero_blocks_is_rejected() {
        let header = FrameHeader {
            blocks: 0,
            ..sample()
        };
        assert!(!header.is_valid());
        assert_eq!(FrameHeader::from_bits(&header.to_bits()), None);
    }
}
