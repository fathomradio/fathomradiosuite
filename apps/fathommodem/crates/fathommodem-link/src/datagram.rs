// SPDX-License-Identifier: GPL-2.0-or-later

//! Datagrams: one unacknowledged message in one frame.
//!
//! A datagram frame's codewords hold one datagram. Their information
//! bytes, taken in order and joined, are laid out as follows, with
//! integers big-endian:
//!
//! | Bytes | Field |
//! |---|---|
//! | 10 | Source callsign, ASCII, padded with zero bytes |
//! | 10 | Destination callsign, the same way; all zero for every station |
//! | 1 | Port: which program or message type it is for |
//! | 2 | Length of the data, n |
//! | n | The data |
//! | 4 | CRC-32 of everything before it |
//! | rest | Zero padding to the end of the last codeword |
//!
//! The sending station's callsign is plain text, so a datagram frame
//! identifies its station. Nothing is encrypted. No station
//! acknowledges a datagram; a sender that wants a better chance sends
//! the frame more than once.

use alloc::vec::Vec;

use crate::callsign::Callsign;
use crate::crc::crc32;

/// Bytes of a datagram that are not data.
pub const DATAGRAM_OVERHEAD: usize = 2 * Callsign::LEN + 1 + 2 + 4;

/// One datagram.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Datagram {
    /// The sending station.
    pub from: Callsign,
    /// The station it is for, or `None` for every station.
    pub to: Option<Callsign>,
    /// Which program or message type it is for.
    pub port: u8,
    /// The data.
    pub data: Vec<u8>,
}

impl Datagram {
    /// Bytes the datagram takes before padding.
    #[must_use]
    pub fn encoded_len(&self) -> usize {
        DATAGRAM_OVERHEAD + self.data.len()
    }

    /// Write the datagram into `out`, the joined information bytes of a
    /// frame's codewords, padding with zeros. Returns `false`, and
    /// writes zeros, if it does not fit.
    pub fn encode(&self, out: &mut [u8]) -> bool {
        out.fill(0);
        let n = self.encoded_len();
        let Ok(len) = u16::try_from(self.data.len()) else {
            return false;
        };
        if out.len() < n {
            return false;
        }
        let c = Callsign::LEN;
        out[..c].copy_from_slice(&self.from.to_field());
        if let Some(to) = self.to {
            out[c..2 * c].copy_from_slice(&to.to_field());
        }
        out[2 * c] = self.port;
        out[2 * c + 1..2 * c + 3].copy_from_slice(&len.to_be_bytes());
        out[2 * c + 3..n - 4].copy_from_slice(&self.data);
        let crc = crc32(&out[..n - 4]);
        out[n - 4..n].copy_from_slice(&crc.to_be_bytes());
        true
    }

    /// Read a datagram from the joined information bytes of a frame's
    /// codewords. Returns `None` if a field is malformed, the CRC fails
    /// or the padding is not zero.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let c = Callsign::LEN;
        if bytes.len() < DATAGRAM_OVERHEAD {
            return None;
        }
        let len = usize::from(u16::from_be_bytes([bytes[2 * c + 1], bytes[2 * c + 2]]));
        let n = DATAGRAM_OVERHEAD + len;
        if bytes.len() < n || bytes[n..].iter().any(|&b| b != 0) {
            return None;
        }
        let crc = u32::from_be_bytes(bytes[n - 4..n].try_into().ok()?);
        if crc32(&bytes[..n - 4]) != crc {
            return None;
        }
        let from = Callsign::from_field(&bytes[..c])?;
        let to_field = &bytes[c..2 * c];
        let to = if to_field.iter().all(|&b| b == 0) {
            None
        } else {
            Some(Callsign::from_field(to_field)?)
        };
        Some(Self {
            from,
            to,
            port: bytes[2 * c],
            data: bytes[2 * c + 3..n - 4].to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Datagram, DATAGRAM_OVERHEAD};
    use crate::callsign::Callsign;

    fn sample() -> Datagram {
        Datagram {
            from: Callsign::new("N0CALL").unwrap(),
            to: Some(Callsign::new("K1AMXT").unwrap()),
            port: 7,
            data: b"e2e4".to_vec(),
        }
    }

    #[test]
    fn round_trips_with_padding() {
        for d in [
            sample(),
            Datagram {
                to: None,
                data: Vec::new(),
                ..sample()
            },
        ] {
            let mut out = vec![0u8; 96];
            assert!(d.encode(&mut out));
            assert_eq!(&out[..6], b"N0CALL");
            assert_eq!(Datagram::decode(&out), Some(d.clone()));
            assert_eq!(Datagram::decode(&out[..d.encoded_len()]), Some(d));
        }
    }

    /// Test vector from `docs/on-air-format.md`: one 96-byte codeword.
    #[test]
    fn matches_the_documented_vector() {
        let bytes: Vec<u8> = [
            "4E 30 43 41 4C 4C 00 00 00 00 4B 31 41 4D 58 54",
            "00 00 00 00 07 00 04 65 32 65 34 9C 3A 84 42 00",
        ]
        .iter()
        .flat_map(|l| l.split_whitespace())
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .chain(core::iter::repeat_n(0, 64))
        .collect();
        let mut out = vec![0u8; 96];
        assert!(sample().encode(&mut out));
        assert_eq!(out, bytes);
        assert_eq!(Datagram::decode(&bytes), Some(sample()));
    }

    #[test]
    fn damage_and_bad_padding_are_rejected() {
        let d = sample();
        let mut out = vec![0u8; 48];
        assert!(d.encode(&mut out));
        for i in 0..out.len() {
            let mut bad = out.clone();
            bad[i] ^= 0x10;
            assert_eq!(Datagram::decode(&bad), None, "{i}");
        }
        let mut short = vec![0u8; DATAGRAM_OVERHEAD + 3];
        assert!(!d.encode(&mut short));
        assert!(short.iter().all(|&b| b == 0));
    }
}
