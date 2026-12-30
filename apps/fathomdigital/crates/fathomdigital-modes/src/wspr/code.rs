//! From the bits of a message to its 162 tones, and back.

use super::message::MESSAGE_BITS;
use crate::weak;

/// Tones of a transmission.
pub const SYMBOLS: usize = 162;
/// The low bit of every tone, which is known.
#[rustfmt::skip]
pub const SYNC: [u8; SYMBOLS] = [
    1,1,0,0,0,0,0,0,1,0,0,0,1,1,1,0,0,0,1,0,0,1,0,1,1,1,1,0,0,0,0,0,0,0,1,0,0,1,0,1,0,0,
    0,0,0,0,1,0,1,1,0,0,1,1,0,1,0,0,0,1,1,0,1,0,0,0,0,1,1,0,1,0,1,0,1,0,1,0,0,1,0,0,1,0,
    1,1,0,0,0,1,1,0,1,0,1,0,0,0,1,0,0,0,0,0,1,0,0,1,0,0,1,1,1,0,1,1,0,0,1,1,0,1,0,0,0,1,
    1,1,0,0,0,0,0,1,0,1,0,0,1,1,0,0,0,0,0,0,0,1,1,0,1,0,1,1,0,0,0,1,1,0,0,0,
];

/// The tones of a message, from 0 to 3.
#[must_use]
pub fn tones(message: u64) -> [u8; SYMBOLS] {
    let coded = weak::encode(message.into(), MESSAGE_BITS);
    std::array::from_fn(|n| SYNC[n] + 2 * u8::from(coded[n]))
}

/// The most likely message for `soft`, the log-likelihood ratio of the data
/// bit of each tone in the order they are sent. Gives up after `limit` steps.
#[must_use]
pub fn decode(soft: &[f32; SYMBOLS], limit: usize) -> Option<u64> {
    weak::decode(soft, MESSAGE_BITS, limit).map(|bits| bits as u64)
}

#[cfg(test)]
mod tests {
    use super::super::message::pack;
    use super::*;
    use crate::weak::{places, FLUSH, TAPS};

    const STEPS: usize = MESSAGE_BITS + FLUSH;

    #[test]
    fn places_are_those_of_the_description() {
        let all: Vec<usize> = places(SYMBOLS).collect();
        assert_eq!(all.len(), SYMBOLS);
        assert_eq!(all[..5], [0, 128, 64, 32, 160]);
        let mut sorted = all.clone();
        sorted.sort_unstable();
        assert!(sorted.into_iter().eq(0..SYMBOLS));
    }

    #[test]
    fn the_first_bit_alone_gives_the_taps() {
        // One bit walks through the register, so each tap shows once.
        let sent = tones(1 << (MESSAGE_BITS - 1));
        let coded: Vec<u8> = places(SYMBOLS).map(|at| sent[at] / 2).collect();
        for step in 0..STEPS {
            for (n, taps) in TAPS.into_iter().enumerate() {
                let tap = taps.checked_shr(step as u32).unwrap_or(0) & 1;
                assert_eq!(u32::from(coded[2 * step + n]), tap);
            }
        }
        assert!(sent.iter().zip(SYNC).all(|(tone, sync)| tone % 2 == sync));
    }

    #[test]
    fn wrong_and_missing_bits_are_corrected() {
        let message = pack("K1ABC FN31 37").unwrap();
        let sent = tones(message);
        let mut soft: [f32; SYMBOLS] = std::array::from_fn(|n| f32::from(sent[n] / 2) * 6.0 - 3.0);
        assert_eq!(decode(&soft, 100), Some(message));
        // Every twentieth is wrong and every seventh is missing.
        for (n, soft) in soft.iter_mut().enumerate() {
            if n % 20 == 4 {
                *soft = -*soft;
            } else if n % 7 == 3 {
                *soft = 0.0;
            }
        }
        assert_eq!(decode(&soft, 10_000), Some(message));
        assert_eq!(decode(&[0.0; SYMBOLS], 1_000), None);
    }
}
