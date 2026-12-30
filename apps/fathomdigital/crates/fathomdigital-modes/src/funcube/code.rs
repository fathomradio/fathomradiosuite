//! The error correction of a FUNcube frame: 256 bytes become 5200 bits and
//! back. From "Proposed Coded AO-40 Telemetry Format", version 1.2, by Phil
//! Karn, KA9Q.
//!
//! The bytes are dealt to two Reed-Solomon codewords of 128 and 32 bytes,
//! scrambled, dealt back, coded at half rate with K = 7 and written into 80
//! rows of 65 bits. The first row is always the same, and a frame is sent
//! column by column.

use crate::reed::{parity, repair, PARITY};

/// Bytes in a frame.
pub const BYTES: usize = 256;
/// Bits on the air for one.
pub const BITS: usize = ROWS * COLUMNS;
/// Every this many bits one is known.
pub const ROWS: usize = 80;
/// How many bits are known.
pub const COLUMNS: usize = 65;

/// The first row.
const KNOWN: &[u8; COLUMNS] = b"11111110000111011110010110010010000001000100110001011101011011000";

/// Bytes of one codeword.
const WORD: usize = BYTES / 2 + PARITY;

/// The known bit of a column.
pub fn known(column: usize) -> bool {
    KNOWN[column] == b'1'
}

/// The scrambler of x^8 + x^7 + x^5 + x^3 + 1, started with ones.
fn scramble(bytes: &mut [u8]) {
    let mut next = [true; 8];
    for byte in bytes {
        let mut mask = 0;
        for _ in 0..8 {
            mask = mask << 1 | u8::from(next[0]);
            let new = next[7] ^ next[5] ^ next[3] ^ next[0];
            next.rotate_left(1);
            next[7] = new;
        }
        *byte ^= mask;
    }
}

/// The bits of a frame in the order they are sent.
pub fn encode(data: &[u8; BYTES]) -> Vec<bool> {
    let half = |odd: usize| -> Vec<u8> { data.iter().skip(odd).step_by(2).copied().collect() };
    let (even, odd) = (parity(&half(0)), parity(&half(1)));
    let mut bytes = data.to_vec();
    bytes.extend(even.iter().zip(&odd).flat_map(|(a, b)| [*a, *b]));
    scramble(&mut bytes);
    let bits: Vec<bool> = bytes
        .iter()
        .flat_map(|byte| (0..8).rev().map(move |n| byte >> n & 1 != 0))
        .collect();
    let mut table = vec![false; BITS];
    for (column, bit) in table[..COLUMNS].iter_mut().enumerate() {
        *bit = known(column);
    }
    let coded = fathom_fec::encode(&bits);
    for (n, (bit, coded)) in table[COLUMNS..].iter_mut().zip(coded).enumerate() {
        // The second of each two is sent upside down.
        *bit = coded ^ (n % 2 == 1);
    }
    (0..BITS)
        .map(|n| table[n % ROWS * COLUMNS + n / ROWS])
        .collect()
}

/// The frame in `levels`, above 0 for a 1, in the order they were heard. Also
/// how many bytes the outer code repaired. Nothing when it could not.
pub fn decode(levels: &[f32]) -> Option<([u8; BYTES], usize)> {
    let count = 8 * 2 * WORD;
    let coded: Vec<f32> = (0..2 * (count + fathom_fec::TAIL))
        .map(|n| {
            let at = n + COLUMNS;
            let level = levels[at % COLUMNS * ROWS + at / COLUMNS];
            // The code wants 0 above.
            if n % 2 == 1 {
                level
            } else {
                -level
            }
        })
        .collect();
    let bits = fathom_fec::decode(&coded, count).ok()?;
    let mut bytes: Vec<u8> = bits
        .chunks(8)
        .map(|bits| bits.iter().fold(0, |byte, bit| byte << 1 | u8::from(*bit)))
        .collect();
    scramble(&mut bytes);
    let mut data = [0; BYTES];
    let mut repaired = 0;
    for half in 0..2 {
        let mut word: [u8; WORD] = std::array::from_fn(|n| bytes[2 * n + half]);
        repaired += repair(&mut word)?;
        for (n, byte) in word[..BYTES / 2].iter().enumerate() {
            data[2 * n + half] = *byte;
        }
    }
    Some((data, repaired))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first row is given both as bits and as x^7 + x^3 + 1.
    #[test]
    fn the_known_bits_follow_their_polynomial() {
        assert!((0..7).all(known));
        assert!((7..COLUMNS).all(|n| known(n) == (known(n - 4) ^ known(n - 7))));
    }

    #[test]
    fn a_frame_survives_a_long_hole_and_scattered_errors() {
        let data = std::array::from_fn(|n| (n * 7) as u8);
        let mut levels: Vec<f32> = encode(&data)
            .iter()
            .map(|b| if *b { 1.0 } else { -1.0 })
            .collect();
        assert_eq!(levels.len(), BITS);
        assert_eq!(decode(&levels), Some((data, 0)));
        levels[1_000..1_900].fill(0.0);
        for level in levels.iter_mut().step_by(17) {
            *level = -*level;
        }
        assert_eq!(decode(&levels).unwrap().0, data);
        levels[2_000..4_000].fill(0.0);
        assert_eq!(decode(&levels), None);
    }
}
