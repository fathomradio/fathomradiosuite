// SPDX-License-Identifier: GPL-2.0-or-later

//! CRC-16 that guards every link message.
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

#[cfg(test)]
mod tests {
    use super::crc16;

    #[test]
    fn check_value() {
        // The standard check input for this parameter set.
        assert_eq!(crc16(b"123456789"), 0x29B1);
    }

    #[test]
    fn detects_a_flipped_bit() {
        let mut data = *b"station identification";
        let good = crc16(&data);
        data[3] ^= 4;
        assert_ne!(crc16(&data), good);
    }
}
