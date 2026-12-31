//! Check sums after some commands.
//!
//! From the js8 crate by Pieter Ibelings (<https://github.com/ibelinp/js8>),
//! copyright 2026, under the MIT License in `LICENSE-js8`. Section numbers are
//! those of its `JS8_SPEC.md`.

const ALPHABET41: &[u8; 41] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ+-./?";

fn base41_16(v: u32) -> String {
    [v / 1681, (v / 41) % 41, v % 41]
        .iter()
        .map(|&d| ALPHABET41[d as usize] as char)
        .collect()
}

fn crc16_kermit(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0x8408
            } else {
                crc >> 1
            };
        }
    }
    crc
}

/// 3-character checksum (CRC-16/KERMIT in base 41) used by most buffered
/// commands.
pub(crate) fn checksum16(text: &str) -> String {
    base41_16(crc16_kermit(&crate::data::to_latin1(text)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_reference_vectors() {
        assert_eq!(crc16_kermit(b"HELLO WORLD"), 9071);
        assert_eq!(checksum16("HELLO WORLD"), "5GA");
        assert_eq!(checksum16("TEST MESSAGE 123"), "B-U");
    }
}
