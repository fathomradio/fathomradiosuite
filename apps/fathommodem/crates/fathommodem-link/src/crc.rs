// SPDX-License-Identifier: GPL-2.0-or-later

//! Checksums: the CRC-16 that guards every link message, and the
//! CRC-32 that guards a datagram.
//!
//! Polynomial `x^16 + x^12 + x^5 + 1`, initial value all ones, no
//! reflection, no final inversion. The LDPC parity check already rejects
//! most damaged codewords; the CRC catches the rare one that converges
//! to the wrong codeword.

const POLY: u16 = 0x1021;

/// CRC-16 of `bytes`.
#[must_use]
pub fn crc16(bytes: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ POLY
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// CRC-32 of `bytes`: reflected polynomial 0xEDB88320, initial value
/// and final xor all ones, as zip and Ethernet use.
#[must_use]
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = Crc32::new();
    crc.update(bytes);
    crc.value()
}

/// [`crc32`] of bytes that come in pieces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crc32(u32);

impl Crc32 {
    /// Of no bytes.
    #[must_use]
    pub const fn new() -> Self {
        Self(!0)
    }

    /// Going on from the CRC-32 of the bytes before.
    #[must_use]
    pub const fn from_value(value: u32) -> Self {
        Self(!value)
    }

    /// Take in the next bytes.
    pub fn update(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u32::from(byte);
            for _ in 0..8 {
                self.0 = if self.0 & 1 != 0 {
                    (self.0 >> 1) ^ 0xEDB8_8320
                } else {
                    self.0 >> 1
                };
            }
        }
    }

    /// The CRC-32 of every byte so far.
    #[must_use]
    pub const fn value(self) -> u32 {
        !self.0
    }
}

#[cfg(test)]
mod tests {
    use super::{crc16, crc32, Crc32};

    #[test]
    fn check_value() {
        // The standard check input for these parameter sets.
        assert_eq!(crc16(b"123456789"), 0x29B1);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn pieces_give_the_crc_of_the_whole() {
        let mut crc = Crc32::new();
        assert_eq!(crc.value(), crc32(b""));
        crc.update(b"1234");
        let mut later = Crc32::from_value(crc.value());
        later.update(b"56789");
        assert_eq!(later.value(), 0xCBF4_3926);
    }

    #[test]
    fn detects_a_flipped_bit() {
        let mut data = *b"station identification";
        let good = crc16(&data);
        data[3] ^= 4;
        assert_ne!(crc16(&data), good);
    }
}
