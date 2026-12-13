// SPDX-License-Identifier: GPL-2.0-or-later

//! Fixed-length header for one broadcast fountain packet.
//!
//! The header is plain text framing: it identifies the transfer and the
//! fountain seed, and it carries no ciphertext. Bytes after the header
//! are the payload.

/// On-wire size of [`PacketHeader`], in bytes.
pub const HEADER_LEN: usize = 28;

/// Framing bytes at the start of every header.
pub const MAGIC: [u8; 4] = *b"THWG";

/// Header version this crate encodes and accepts.
pub const VERSION: u8 = 1;

/// Feature bits in a broadcast packet header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeaderFlags {
    bits: u8,
}

impl HeaderFlags {
    /// The payload is zstd-compressed.
    pub const COMPRESSED: u8 = 1 << 0;
    /// The transfer data ends with an ed25519 public key and signature.
    ///
    /// The signature is an authenticity check. It is not encryption.
    pub const SIGNED: u8 = 1 << 1;

    const KNOWN: u8 = Self::COMPRESSED | Self::SIGNED;

    /// No feature bits set.
    pub const fn empty() -> Self {
        Self { bits: 0 }
    }

    /// Build flags from raw bits.
    ///
    /// Unknown bits are rejected so a newer flag cannot be ignored.
    pub fn from_bits(bits: u8) -> Result<Self, HeaderError> {
        if bits & !Self::KNOWN == 0 {
            Ok(Self { bits })
        } else {
            Err(HeaderError::BadFlags)
        }
    }

    /// Raw feature bits.
    pub const fn bits(self) -> u8 {
        self.bits
    }
}

/// Why a header could not be decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderError {
    /// Fewer than [`HEADER_LEN`] bytes were available.
    Truncated,
    /// The framing bytes were not [`MAGIC`].
    BadMagic,
    /// The version byte was not [`VERSION`].
    BadVersion,
    /// A feature bit this version does not define was set.
    BadFlags,
    /// The CRC-16 over the header did not match.
    BadChecksum,
}

/// Broadcast packet header.
///
/// A receiver uses these fields to join a transfer and to rebuild the
/// fountain combination for this packet. Receivers do not ask the sender
/// for a missing packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PacketHeader {
    /// Protocol version. Only [`VERSION`] is accepted on decode.
    pub version: u8,
    /// Feature bits. Unknown bits are rejected.
    pub flags: HeaderFlags,
    /// Identifies one file transfer. Independent of packet order.
    pub transfer_id: u32,
    /// Which encoding symbol the payload is: the source block in the
    /// top 8 bits and the symbol index in the low 24. See
    /// [`crate::fountain::SymbolId`].
    pub seed: u32,
    /// Size of the transfer data the fountain code carries, in bytes:
    /// the file, compressed when that helps, with its description and
    /// any signature. See [`crate::data`].
    pub data_size: u64,
    /// Fountain symbol size, in bytes.
    pub symbol_size: u16,
    /// Length of the payload that follows the header, in bytes.
    pub payload_len: u16,
}

impl PacketHeader {
    /// Encode the header, including its checksum.
    #[must_use]
    pub fn to_bytes(self) -> [u8; HEADER_LEN] {
        let mut bytes = [0u8; HEADER_LEN];
        bytes[..4].copy_from_slice(&MAGIC);
        bytes[4] = self.version;
        bytes[5] = self.flags.bits();
        bytes[6..8].copy_from_slice(&self.payload_len.to_le_bytes());
        bytes[8..12].copy_from_slice(&self.transfer_id.to_le_bytes());
        bytes[12..16].copy_from_slice(&self.seed.to_le_bytes());
        bytes[16..24].copy_from_slice(&self.data_size.to_le_bytes());
        bytes[24..26].copy_from_slice(&self.symbol_size.to_le_bytes());
        let crc = crc16(&bytes[..26]);
        bytes[26..28].copy_from_slice(&crc.to_le_bytes());
        bytes
    }

    /// Decode a header from the front of `bytes`.
    ///
    /// Bytes after the header are the payload and are ignored. The magic
    /// is checked first, then the CRC-16, then the version and flag bits.
    /// A damaged header with the right magic reports
    /// [`HeaderError::BadChecksum`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, HeaderError> {
        if bytes.len() < HEADER_LEN {
            return Err(HeaderError::Truncated);
        }
        let bytes = &bytes[..HEADER_LEN];
        if bytes[..4] != MAGIC {
            return Err(HeaderError::BadMagic);
        }
        let stored = u16::from_le_bytes(read_array(bytes, 26));
        if stored != crc16(&bytes[..26]) {
            return Err(HeaderError::BadChecksum);
        }
        if bytes[4] != VERSION {
            return Err(HeaderError::BadVersion);
        }
        let flags = HeaderFlags::from_bits(bytes[5])?;
        Ok(Self {
            version: bytes[4],
            flags,
            payload_len: u16::from_le_bytes(read_array(bytes, 6)),
            transfer_id: u32::from_le_bytes(read_array(bytes, 8)),
            seed: u32::from_le_bytes(read_array(bytes, 12)),
            data_size: u64::from_le_bytes(read_array(bytes, 16)),
            symbol_size: u16::from_le_bytes(read_array(bytes, 24)),
        })
    }
}

fn read_array<const N: usize>(bytes: &[u8], offset: usize) -> [u8; N] {
    let mut buf = [0u8; N];
    buf.copy_from_slice(&bytes[offset..offset + N]);
    buf
}

/// CRC-16/CCITT-FALSE: polynomial 0x1021, initial value 0xFFFF,
/// not reflected, no final xor.
fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            if crc & 0x8000 == 0 {
                crc <<= 1;
            } else {
                crc = (crc << 1) ^ 0x1021;
            }
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::{crc16, HeaderError, HeaderFlags, PacketHeader, HEADER_LEN, MAGIC, VERSION};

    fn sample() -> PacketHeader {
        PacketHeader {
            version: VERSION,
            flags: HeaderFlags::from_bits(HeaderFlags::COMPRESSED | HeaderFlags::SIGNED)
                .expect("known flags"),
            transfer_id: 0x0102_0304,
            seed: 42,
            data_size: 1_048_576,
            symbol_size: 128,
            payload_len: 96,
        }
    }

    #[test]
    fn crc16_ccitt_false_check_value() {
        assert_eq!(crc16(b""), 0xFFFF);
        assert_eq!(crc16(b"123456789"), 0x29B1);
    }

    #[test]
    fn round_trip_preserves_every_field() {
        let header = sample();
        let bytes = header.to_bytes();
        assert_eq!(bytes.len(), HEADER_LEN);
        assert_eq!(&bytes[..4], &MAGIC);
        assert_eq!(PacketHeader::from_bytes(&bytes).expect("decode"), header);

        let mut with_payload = bytes.to_vec();
        with_payload.extend_from_slice(&[9, 8, 7, 6]);
        assert_eq!(
            PacketHeader::from_bytes(&with_payload).expect("decode with payload"),
            header
        );
    }

    #[test]
    fn round_trip_covers_empty_flags_and_max_integers() {
        let header = PacketHeader {
            version: VERSION,
            flags: HeaderFlags::empty(),
            transfer_id: u32::MAX,
            seed: u32::MAX,
            data_size: u64::MAX,
            symbol_size: u16::MAX,
            payload_len: u16::MAX,
        };
        assert_eq!(
            PacketHeader::from_bytes(&header.to_bytes()).expect("decode"),
            header
        );
    }

    #[test]
    fn transfer_id_is_little_endian() {
        let bytes = sample().to_bytes();
        assert_eq!(&bytes[8..12], &[0x04, 0x03, 0x02, 0x01]);
    }

    #[test]
    fn rejects_a_short_buffer_and_a_wrong_magic() {
        let bytes = sample().to_bytes();
        assert_eq!(
            PacketHeader::from_bytes(&bytes[..HEADER_LEN - 1]),
            Err(HeaderError::Truncated)
        );
        assert_eq!(PacketHeader::from_bytes(&[]), Err(HeaderError::Truncated));

        let mut bad_magic = bytes;
        bad_magic[0] = b'X';
        assert_eq!(
            PacketHeader::from_bytes(&bad_magic),
            Err(HeaderError::BadMagic)
        );
    }

    #[test]
    fn rejects_a_bad_checksum_version_and_unknown_flag() {
        let bytes = sample().to_bytes();

        let mut damaged = bytes;
        damaged[12] ^= 0x01;
        assert_eq!(
            PacketHeader::from_bytes(&damaged),
            Err(HeaderError::BadChecksum)
        );

        let mut bad_version = bytes;
        bad_version[4] = VERSION.wrapping_add(1);
        let crc = crc16(&bad_version[..26]);
        bad_version[26..28].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(
            PacketHeader::from_bytes(&bad_version),
            Err(HeaderError::BadVersion)
        );

        let mut bad_flags = bytes;
        bad_flags[5] |= 0b1000_0000;
        let crc = crc16(&bad_flags[..26]);
        bad_flags[26..28].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(
            PacketHeader::from_bytes(&bad_flags),
            Err(HeaderError::BadFlags)
        );
    }
}
