// SPDX-License-Identifier: GPL-2.0-or-later

//! Broadcast packets: what one codeword of a broadcast frame carries.
//!
//! Each codeword's information bytes hold one packet. The first byte is
//! the packet kind and the last two a CRC-16 of everything before them,
//! most significant byte first. An all-zero codeword is fill. Integers
//! are big-endian. Nothing is encrypted.
//!
//! A data packet carries one fountain encoding symbol:
//!
//! | Bytes | Field |
//! |---|---|
//! | 1 | Kind, 1 |
//! | 4 | File ID |
//! | 1 | Source block |
//! | 3 | Encoding symbol index within the block |
//! | 2 | Source symbols in the block, K |
//! | 2 | Symbol size, T |
//! | 4 | Total size of the content, in bytes |
//! | T | The encoding symbol |
//! | 2 | CRC-16 |
//!
//! A metadata packet carries one segment of the metadata record (see
//! [`crate::meta`]). The record is cut into segments that fill the
//! packets, the last one padded with zeros:
//!
//! | Bytes | Field |
//! |---|---|
//! | 1 | Kind, 2 |
//! | 4 | File ID |
//! | 1 | Segment index, from 0 |
//! | 1 | Segment count |
//! | n | The segment |
//! | 2 | CRC-16 |
//!
//! Zero bytes may stand between the end of a data packet's symbol and
//! the CRC, when the symbol is shorter than the codeword allows.

use crate::fountain::{SymbolId, MAX_ESI};

/// Kind byte of a data packet.
pub const KIND_DATA: u8 = 1;
/// Kind byte of a metadata packet.
pub const KIND_META: u8 = 2;
/// Bytes of a data packet that are not the symbol.
pub const DATA_OVERHEAD: usize = 19;
/// Bytes of a metadata packet that are not the segment.
pub const META_OVERHEAD: usize = 9;

/// One data packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DataPacket<'a> {
    /// The file.
    pub file_id: u32,
    /// Which encoding symbol this is.
    pub symbol: SymbolId,
    /// Source symbols in the block.
    pub k: u16,
    /// Total size of the content, in bytes.
    pub total_size: u32,
    /// The encoding symbol. Its length is the symbol size.
    pub payload: &'a [u8],
}

/// One metadata packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MetaSegment<'a> {
    /// The file.
    pub file_id: u32,
    /// Which segment this is, from 0.
    pub index: u8,
    /// Segments in the record.
    pub count: u8,
    /// The segment: as many bytes as the packet holds.
    pub body: &'a [u8],
}

/// A broadcast packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Packet<'a> {
    /// A fountain encoding symbol.
    Data(DataPacket<'a>),
    /// A segment of the metadata record.
    Meta(MetaSegment<'a>),
}

/// Why a codeword holds no packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PacketError {
    /// The codeword is all zero: fill.
    Fill,
    /// The CRC-16 does not match.
    Checksum,
    /// The kind byte is not one this version defines.
    Kind,
    /// A field is out of range, or the lengths do not add up.
    Field,
}

impl Packet<'_> {
    /// The file the packet belongs to.
    #[must_use]
    pub fn file_id(&self) -> u32 {
        match self {
            Self::Data(d) => d.file_id,
            Self::Meta(m) => m.file_id,
        }
    }
}

impl<'a> Packet<'a> {
    /// Read the packet in a codeword's information bytes.
    ///
    /// # Errors
    ///
    /// If the codeword is fill, fails its CRC, or is malformed.
    pub fn decode(unit: &'a [u8]) -> Result<Self, PacketError> {
        let n = unit.len();
        if unit.iter().all(|&b| b == 0) {
            return Err(PacketError::Fill);
        }
        if n < 3 {
            return Err(PacketError::Field);
        }
        let (body, crc) = unit.split_at(n - 2);
        if crc16(body) != u16::from_be_bytes([crc[0], crc[1]]) {
            return Err(PacketError::Checksum);
        }
        let be32 =
            |at: usize| u32::from_be_bytes([body[at], body[at + 1], body[at + 2], body[at + 3]]);
        match body[0] {
            KIND_DATA => {
                if n < DATA_OVERHEAD {
                    return Err(PacketError::Field);
                }
                let esi = u32::from_be_bytes([0, body[6], body[7], body[8]]);
                let k = u16::from_be_bytes([body[9], body[10]]);
                let t = usize::from(u16::from_be_bytes([body[11], body[12]]));
                let payload = body.get(17..17 + t).ok_or(PacketError::Field)?;
                if t == 0 || k == 0 || body[17 + t..].iter().any(|&b| b != 0) {
                    return Err(PacketError::Field);
                }
                Ok(Self::Data(DataPacket {
                    file_id: be32(1),
                    symbol: SymbolId {
                        block: body[5],
                        esi,
                    },
                    k,
                    total_size: be32(13),
                    payload,
                }))
            }
            KIND_META => {
                if n <= META_OVERHEAD {
                    return Err(PacketError::Field);
                }
                let (index, count) = (body[5], body[6]);
                if count == 0 || index >= count {
                    return Err(PacketError::Field);
                }
                Ok(Self::Meta(MetaSegment {
                    file_id: be32(1),
                    index,
                    count,
                    body: &body[7..],
                }))
            }
            _ => Err(PacketError::Kind),
        }
    }
}

impl DataPacket<'_> {
    /// Write the packet into `unit`, a codeword's information bytes.
    /// Returns `false`, and writes zeros, if it does not fit or a field
    /// is out of range.
    pub fn encode(&self, unit: &mut [u8]) -> bool {
        unit.fill(0);
        let t = self.payload.len();
        let n = unit.len();
        if t == 0
            || t > usize::from(u16::MAX)
            || n < DATA_OVERHEAD + t
            || self.symbol.esi > MAX_ESI
            || self.k == 0
        {
            return false;
        }
        unit[0] = KIND_DATA;
        unit[1..5].copy_from_slice(&self.file_id.to_be_bytes());
        unit[5] = self.symbol.block;
        unit[6..9].copy_from_slice(&self.symbol.esi.to_be_bytes()[1..]);
        unit[9..11].copy_from_slice(&self.k.to_be_bytes());
        unit[11..13].copy_from_slice(&(t as u16).to_be_bytes());
        unit[13..17].copy_from_slice(&self.total_size.to_be_bytes());
        unit[17..17 + t].copy_from_slice(self.payload);
        seal(unit);
        true
    }
}

impl MetaSegment<'_> {
    /// Write the packet into `unit`, a codeword's information bytes.
    /// The segment must fill the packet exactly. Returns `false`, and
    /// writes zeros, if it does not or a field is out of range.
    pub fn encode(&self, unit: &mut [u8]) -> bool {
        unit.fill(0);
        let n = unit.len();
        if n != META_OVERHEAD + self.body.len()
            || self.body.is_empty()
            || self.count == 0
            || self.index >= self.count
        {
            return false;
        }
        unit[0] = KIND_META;
        unit[1..5].copy_from_slice(&self.file_id.to_be_bytes());
        unit[5] = self.index;
        unit[6] = self.count;
        unit[7..n - 2].copy_from_slice(self.body);
        seal(unit);
        true
    }
}

fn seal(unit: &mut [u8]) {
    let n = unit.len();
    let crc = crc16(&unit[..n - 2]);
    unit[n - 2..].copy_from_slice(&crc.to_be_bytes());
}

/// CRC-16 of every broadcast packet: polynomial 0x1021, initial value
/// 0xFFFF, not reflected, no final xor.
#[must_use]
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 == 0 {
                crc << 1
            } else {
                (crc << 1) ^ 0x1021
            };
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::{crc16, DataPacket, MetaSegment, Packet, PacketError, DATA_OVERHEAD};
    use crate::fountain::SymbolId;

    #[test]
    fn crc16_check_value() {
        assert_eq!(crc16(b"123456789"), 0x29B1);
    }

    #[test]
    fn data_packets_round_trip_with_and_without_padding() {
        let payload: Vec<u8> = (0..40).collect();
        let packet = DataPacket {
            file_id: 0x0102_0304,
            symbol: SymbolId {
                block: 2,
                esi: 0x00AB_CDEF,
            },
            k: 1000,
            total_size: 300_000,
            payload: &payload,
        };
        for n in [DATA_OVERHEAD + 40, DATA_OVERHEAD + 45] {
            let mut unit = vec![0u8; n];
            assert!(packet.encode(&mut unit));
            assert_eq!(Packet::decode(&unit), Ok(Packet::Data(packet)));
            for i in 0..n {
                let mut bad = unit.clone();
                bad[i] ^= 0x20;
                assert!(Packet::decode(&bad).is_err(), "{n} {i}");
            }
        }
        let mut short = vec![0u8; DATA_OVERHEAD + 39];
        assert!(!packet.encode(&mut short));
        assert_eq!(Packet::decode(&short), Err(PacketError::Fill));
    }

    #[test]
    fn metadata_segments_round_trip() {
        let body = [7u8; 20];
        let seg = MetaSegment {
            file_id: 9,
            index: 1,
            count: 3,
            body: &body,
        };
        let mut unit = vec![0u8; 29];
        assert!(seg.encode(&mut unit));
        assert_eq!(Packet::decode(&unit), Ok(Packet::Meta(seg)));
        let bad = MetaSegment { index: 3, ..seg };
        assert!(!bad.encode(&mut unit));
        let mut other = unit.clone();
        other[0] = 3;
        let n = other.len();
        let crc = crc16(&other[..n - 2]);
        other[n - 2..].copy_from_slice(&crc.to_be_bytes());
        assert_eq!(Packet::decode(&other), Err(PacketError::Kind));
    }
}
