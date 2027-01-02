// SPDX-License-Identifier: GPL-2.0-or-later

//! The frame header.
//!
//! Every frame on the air starts with the same versioned header, whatever
//! it carries. It tells a receiver what the frame is and how to
//! demodulate and decode the rest of it. It is 48 bits, sent most
//! significant bit first:
//!
//! | byte | bits | field                                                   |
//! |------|------|---------------------------------------------------------|
//! | 0    | 7-4  | format version, [`VERSION`] or [`SESSION_VERSION`]       |
//! | 0    | 3-0  | frame type: ARQ data, control, broadcast, datagram        |
//! | 1    | 7-5  | profile                                                 |
//! | 1    | 4-2  | modulation                                              |
//! | 1    | 1-0  | block size: short, medium, long                         |
//! | 2    | 7-5  | code: none, or LDPC rate 1/2, 2/3, 3/4, 5/6              |
//! | 2    | 4-0  | blocks in the frame, 1 to 31                            |
//! | 3    | 7-0  | sequence number                                         |
//! | 4    | 7-4  | flags, reserved and zero in this version                |
//! | 4    | 3-2  | redundancy version, 0 for a first transmission          |
//! | 4    | 1-0  | reserved for retransmission fields, zero                |
//! | 5    | 7-0  | CRC-8 (polynomial `x^8 + x^2 + x + 1`) of bytes 0-4      |
//!
//! A receiver drops a frame whose header has another version, a value
//! this version does not define, or a reserved bit set. Any later change
//! to the on-air format takes a new version number.
//!
//! The payload is `blocks` LDPC codewords of the given size, interleaved
//! together. Without a code it is the same number of raw bits. The
//! layout of every frame type is in `docs/on-air-format.md`.

use fathommodem_fec::{BlockSize, Rate};

use crate::modulation::Modulation;
use crate::profile::ProfileId;

/// Header length in bits.
pub const HEADER_BITS: usize = 48;
/// Header length in bytes.
pub const HEADER_BYTES: usize = HEADER_BITS / 8;
/// Largest number of blocks in one frame.
pub const MAX_BLOCKS: u8 = 31;
/// On-air format version of every frame unless its sender asks for another.
pub const VERSION: u8 = 3;
/// The draft version whose connected sessions can be resumed. Only frames of
/// connected sessions exist in it.
pub const SESSION_VERSION: u8 = 4;
/// Highest redundancy version.
pub const MAX_REDUNDANCY: u8 = 3;

/// What a frame carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FrameType {
    /// Data of a connected session.
    ArqData,
    /// Control messages of a connected session: handshake,
    /// acknowledgements, turn changes, identification.
    Control,
    /// Packets of a one-to-many broadcast transfer.
    Broadcast,
    /// One unacknowledged datagram.
    Datagram,
}

impl FrameType {
    /// Every frame type.
    pub const ALL: [Self; 4] = [
        Self::ArqData,
        Self::Control,
        Self::Broadcast,
        Self::Datagram,
    ];

    /// The value sent in the header.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::ArqData => 0,
            Self::Control => 1,
            Self::Broadcast => 2,
            Self::Datagram => 3,
        }
    }

    /// The type a header value names.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::ArqData),
            1 => Some(Self::Control),
            2 => Some(Self::Broadcast),
            3 => Some(Self::Datagram),
            _ => None,
        }
    }
}

/// Contents of a frame header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameHeader {
    /// Format version, [`VERSION`] or [`SESSION_VERSION`].
    pub version: u8,
    /// What the frame carries.
    pub frame_type: FrameType,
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
    /// Sequence number. Its meaning depends on the frame type.
    pub sequence: u8,
    /// Redundancy version, 0 to [`MAX_REDUNDANCY`]. 0 is a first
    /// transmission of each codeword.
    pub redundancy: u8,
}

impl FrameHeader {
    /// Codeword slot length in bits. A slot of a first transmission
    /// holds the codeword followed by the profile's
    /// [`extra_parity`](crate::Profile::extra_parity) increments; any
    /// other slot is as long as the codeword.
    #[must_use]
    pub fn slot_bits(&self) -> usize {
        let extra = if self.rate.is_some() && self.redundancy == 0 {
            self.profile.profile().extra_parity
        } else {
            0
        };
        (1 + extra) * self.block_size.codeword_bits()
    }

    /// Payload bits on the air: the slot bits of every block.
    #[must_use]
    pub fn payload_bits(&self) -> usize {
        usize::from(self.blocks) * self.slot_bits()
    }

    /// Whether every field is in range. [`SESSION_VERSION`] has only ARQ
    /// data and control frames. A redundancy version the
    /// profile already sends with each first transmission is out of
    /// range.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let extra = self.profile.profile().extra_parity;
        let known = match self.version {
            VERSION => true,
            SESSION_VERSION => matches!(self.frame_type, FrameType::ArqData | FrameType::Control),
            _ => false,
        };
        known
            && (1..=MAX_BLOCKS).contains(&self.blocks)
            && self.redundancy <= MAX_REDUNDANCY
            && (self.redundancy == 0 || usize::from(self.redundancy) > extra)
    }

    /// The header as bytes, CRC included.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; HEADER_BYTES] {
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
        let mut bytes = [
            (self.version << 4) | self.frame_type.code(),
            (self.profile.code() << 5) | (self.modulation.code() << 2) | size,
            (rate << 5) | (self.blocks & 31),
            self.sequence,
            (self.redundancy & 3) << 2,
            0,
        ];
        bytes[5] = crc8(&bytes[..5]);
        bytes
    }

    /// Parse header bytes. Returns `None` if the CRC fails, the version
    /// is not known, a field is out of range or a reserved bit is
    /// set.
    #[must_use]
    pub fn from_bytes(bytes: &[u8; HEADER_BYTES]) -> Option<Self> {
        if crc8(&bytes[..5]) != bytes[5] {
            return None;
        }
        // Flags and the low two bits of byte 4 are reserved.
        if bytes[4] & 0xF3 != 0 {
            return None;
        }
        let frame_type = FrameType::from_code(bytes[0] & 15)?;
        let profile = ProfileId::from_code(bytes[1] >> 5)?;
        let modulation = Modulation::from_code((bytes[1] >> 2) & 7)?;
        let block_size = match bytes[1] & 3 {
            0 => BlockSize::Short,
            1 => BlockSize::Medium,
            2 => BlockSize::Long,
            _ => return None,
        };
        let rate = match bytes[2] >> 5 {
            0 => None,
            1 => Some(Rate::R1_2),
            2 => Some(Rate::R2_3),
            3 => Some(Rate::R3_4),
            4 => Some(Rate::R5_6),
            _ => return None,
        };
        let header = Self {
            version: bytes[0] >> 4,
            frame_type,
            profile,
            modulation,
            rate,
            block_size,
            blocks: bytes[2] & 31,
            sequence: bytes[3],
            redundancy: (bytes[4] >> 2) & 3,
        };
        header.is_valid().then_some(header)
    }

    /// The header as bits, most significant bit of byte 0 first.
    #[must_use]
    pub fn to_bits(&self) -> [bool; HEADER_BITS] {
        let bytes = self.to_bytes();
        let mut bits = [false; HEADER_BITS];
        for (i, bit) in bits.iter_mut().enumerate() {
            *bit = (bytes[i / 8] >> (7 - i % 8)) & 1 == 1;
        }
        bits
    }

    /// Parse header bits. See [`FrameHeader::from_bytes`].
    #[must_use]
    pub fn from_bits(bits: &[bool; HEADER_BITS]) -> Option<Self> {
        let mut bytes = [0u8; HEADER_BYTES];
        for (i, &bit) in bits.iter().enumerate() {
            bytes[i / 8] |= u8::from(bit) << (7 - i % 8);
        }
        Self::from_bytes(&bytes)
    }
}

/// CRC-8 of `bytes`, most significant bit first, with polynomial
/// `x^8 + x^2 + x + 1`, a zero start value and no final inversion.
fn crc8(bytes: &[u8]) -> u8 {
    let mut crc: u8 = 0;
    for &byte in bytes {
        crc ^= byte;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 {
                (crc << 1) ^ 7
            } else {
                crc << 1
            };
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::{crc8, FrameHeader, FrameType, HEADER_BITS, SESSION_VERSION, VERSION};
    use crate::modulation::Modulation;
    use crate::profile::ProfileId;
    use fathommodem_fec::{BlockSize, Rate};

    fn sample() -> FrameHeader {
        FrameHeader {
            version: VERSION,
            frame_type: FrameType::ArqData,
            profile: ProfileId::Wide2300,
            modulation: Modulation::Qam16,
            rate: Some(Rate::R3_4),
            block_size: BlockSize::Long,
            blocks: 4,
            sequence: 201,
            redundancy: 0,
        }
    }

    #[test]
    fn crc8_check_value() {
        assert_eq!(crc8(b"123456789"), 0xF4);
    }

    #[test]
    fn round_trips_every_field() {
        for frame_type in FrameType::ALL {
            for modulation in Modulation::ALL {
                for rate in [None, Some(Rate::R1_2), Some(Rate::R5_6)] {
                    for block_size in BlockSize::ALL {
                        for redundancy in 0..=3 {
                            let header = FrameHeader {
                                frame_type,
                                modulation,
                                rate,
                                block_size,
                                blocks: 31,
                                redundancy,
                                ..sample()
                            };
                            assert_eq!(FrameHeader::from_bits(&header.to_bits()), Some(header));
                        }
                    }
                }
            }
        }
        assert_eq!(sample().payload_bits(), 4 * 2304);
    }

    /// Test vectors from `docs/on-air-format.md`.
    #[test]
    fn matches_the_documented_vectors() {
        let vectors: [(FrameHeader, [u8; 6]); 8] = [
            (sample(), [0x30, 0x0A, 0x64, 0xC9, 0x00, 0xF4]),
            (
                FrameHeader {
                    frame_type: FrameType::Control,
                    modulation: Modulation::Bpsk,
                    rate: Some(Rate::R1_2),
                    block_size: BlockSize::Short,
                    blocks: 2,
                    sequence: 0,
                    ..sample()
                },
                [0x31, 0x00, 0x22, 0x00, 0x00, 0xA1],
            ),
            (
                FrameHeader {
                    frame_type: FrameType::Broadcast,
                    modulation: Modulation::Bpsk,
                    rate: Some(Rate::R1_2),
                    block_size: BlockSize::Long,
                    blocks: 4,
                    sequence: 7,
                    ..sample()
                },
                [0x32, 0x02, 0x24, 0x07, 0x00, 0x3D],
            ),
            (
                FrameHeader {
                    frame_type: FrameType::Datagram,
                    modulation: Modulation::Qpsk,
                    rate: Some(Rate::R1_2),
                    block_size: BlockSize::Medium,
                    blocks: 1,
                    sequence: 0,
                    redundancy: 2,
                    ..sample()
                },
                [0x33, 0x05, 0x21, 0x00, 0x08, 0xAE],
            ),
            (
                FrameHeader {
                    frame_type: FrameType::Control,
                    profile: ProfileId::Robust2300,
                    modulation: Modulation::Bpsk,
                    rate: Some(Rate::R1_2),
                    block_size: BlockSize::Short,
                    blocks: 1,
                    sequence: 0,
                    ..sample()
                },
                [0x31, 0x20, 0x21, 0x00, 0x00, 0xD2],
            ),
            (
                FrameHeader {
                    profile: ProfileId::Robust2300,
                    modulation: Modulation::Qpsk,
                    rate: Some(Rate::R1_2),
                    block_size: BlockSize::Medium,
                    blocks: 2,
                    sequence: 0x13,
                    ..sample()
                },
                [0x30, 0x25, 0x22, 0x13, 0x00, 0x2B],
            ),
            (
                FrameHeader {
                    frame_type: FrameType::Broadcast,
                    profile: ProfileId::Narrow500,
                    modulation: Modulation::Bpsk,
                    rate: Some(Rate::R1_2),
                    block_size: BlockSize::Long,
                    blocks: 1,
                    sequence: 5,
                    ..sample()
                },
                [0x32, 0x42, 0x21, 0x05, 0x00, 0x4C],
            ),
            (
                FrameHeader {
                    profile: ProfileId::Wide2800,
                    modulation: Modulation::Qam16,
                    rate: Some(Rate::R3_4),
                    block_size: BlockSize::Long,
                    blocks: 4,
                    sequence: 0x21,
                    ..sample()
                },
                [0x30, 0x6A, 0x64, 0x21, 0x00, 0x4A],
            ),
        ];
        for (header, bytes) in vectors {
            assert_eq!(header.to_bytes(), bytes, "{header:?}");
            assert_eq!(FrameHeader::from_bytes(&bytes), Some(header));
        }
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
    fn other_versions_and_reserved_bits_are_rejected() {
        let good = sample().to_bytes();
        let resign = |mut b: [u8; 6]| {
            b[5] = crc8(&b[..5]);
            b
        };
        for version in [0, 1, 2, 5, 15] {
            let mut b = good;
            b[0] = (version << 4) | (b[0] & 15);
            assert_eq!(FrameHeader::from_bytes(&resign(b)), None, "{version}");
        }
        assert_eq!(VERSION, 3);
        for bit in [0x80, 0x40, 0x20, 0x10, 0x02, 0x01] {
            let mut b = good;
            b[4] |= bit;
            assert_eq!(FrameHeader::from_bytes(&resign(b)), None, "{bit:#x}");
        }
        let mut b = good;
        b[0] = (b[0] & 0xF0) | 4;
        assert_eq!(FrameHeader::from_bytes(&resign(b)), None);
    }

    /// Test vectors from `docs/on-air-format-v4.md`.
    #[test]
    fn matches_the_documented_version_4_vectors() {
        let data = FrameHeader {
            version: SESSION_VERSION,
            ..sample()
        };
        let control = FrameHeader {
            frame_type: FrameType::Control,
            profile: ProfileId::Robust2300,
            modulation: Modulation::Bpsk,
            rate: Some(Rate::R1_2),
            block_size: BlockSize::Short,
            blocks: 1,
            sequence: 0,
            ..data
        };
        assert_eq!(data.to_bytes(), [0x40, 0x0A, 0x64, 0xC9, 0x00, 0x6A]);
        assert_eq!(control.to_bytes(), [0x41, 0x20, 0x21, 0x00, 0x00, 0x4C]);
    }

    #[test]
    fn version_4_has_only_session_frames() {
        for frame_type in FrameType::ALL {
            let header = FrameHeader {
                version: SESSION_VERSION,
                frame_type,
                ..sample()
            };
            let session = matches!(frame_type, FrameType::ArqData | FrameType::Control);
            assert_eq!(header.is_valid(), session);
            assert_eq!(
                FrameHeader::from_bytes(&header.to_bytes()),
                session.then_some(header)
            );
        }
    }

    #[test]
    fn robust_frames_carry_their_extra_parity() {
        let first = FrameHeader {
            profile: ProfileId::Robust2300,
            modulation: Modulation::Bpsk,
            rate: Some(Rate::R1_2),
            block_size: BlockSize::Short,
            blocks: 2,
            ..sample()
        };
        assert_eq!(first.slot_bits(), 4 * 768);
        assert_eq!(first.payload_bits(), 2 * 4 * 768);
        // The increments the profile already sends cannot come again.
        for redundancy in 1..=3 {
            let later = FrameHeader {
                redundancy,
                ..first
            };
            assert!(!later.is_valid());
            assert_eq!(FrameHeader::from_bits(&later.to_bits()), None);
        }
        let raw = FrameHeader {
            rate: None,
            ..first
        };
        assert_eq!(raw.slot_bits(), 768);
        // The 2300 Hz profile sends no extra parity.
        assert_eq!(sample().slot_bits(), 2304);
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
