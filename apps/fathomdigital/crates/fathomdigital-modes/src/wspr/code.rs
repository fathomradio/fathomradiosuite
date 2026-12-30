//! From the bits of a message to its 162 tones, and back.
//!
//! The code is convolutional with a constraint length of 32. That has far too
//! many states to follow all of them, so the receiver explores the tree of
//! messages from the most likely branch on (a stack decoder, after Zigangirov
//! and Jelinek).

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use super::message::MESSAGE_BITS;

/// Tones of a transmission.
pub const SYMBOLS: usize = 162;
/// Bits that go into the code: the message, and zeros that flush it.
const STEPS: usize = SYMBOLS / 2;

const TAPS: [u32; 2] = [0xf2d0_5351, 0xe461_3c47];

/// The low bit of every tone, which is known.
#[rustfmt::skip]
pub const SYNC: [u8; SYMBOLS] = [
    1,1,0,0,0,0,0,0,1,0,0,0,1,1,1,0,0,0,1,0,0,1,0,1,1,1,1,0,0,0,0,0,0,0,1,0,0,1,0,1,0,0,
    0,0,0,0,1,0,1,1,0,0,1,1,0,1,0,0,0,1,1,0,1,0,0,0,0,1,1,0,1,0,1,0,1,0,1,0,0,1,0,0,1,0,
    1,1,0,0,0,1,1,0,1,0,1,0,0,0,1,0,0,0,0,0,1,0,0,1,0,0,1,1,1,0,1,1,0,0,1,1,0,1,0,0,0,1,
    1,1,0,0,0,0,0,1,0,1,0,0,1,1,0,0,0,0,0,0,0,1,1,0,1,0,1,1,0,0,0,1,1,0,0,0,
];

/// Where each coded bit is sent: the places from 0 to 255 with their eight
/// bits reversed, without those past the end.
fn places() -> impl Iterator<Item = usize> {
    (0..=255u8)
        .map(|n| usize::from(n.reverse_bits()))
        .filter(|&place| place < SYMBOLS)
}

/// The two coded bits after the register took in a bit.
fn branch(register: u32) -> [bool; 2] {
    TAPS.map(|taps| (register & taps).count_ones() % 2 == 1)
}

/// The bit of `message` that goes in at `step`.
fn bit(message: u64, step: usize) -> bool {
    step < MESSAGE_BITS && message >> (MESSAGE_BITS - 1 - step) & 1 == 1
}

/// The tones of a message, from 0 to 3.
#[must_use]
pub fn tones(message: u64) -> [u8; SYMBOLS] {
    let mut out = SYNC;
    let mut register = 0u32;
    let coded = (0..STEPS).flat_map(|step| {
        register = register << 1 | u32::from(bit(message, step));
        branch(register)
    });
    for (coded, place) in coded.zip(places()) {
        out[place] += 2 * u8::from(coded);
    }
    out
}

/// A message as far as it was explored.
#[derive(Clone, Copy)]
struct Path {
    metric: f32,
    steps: u8,
    /// The bits of the message so far, the last one lowest.
    bits: u64,
}

impl PartialEq for Path {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Path {}

impl PartialOrd for Path {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Path {
    fn cmp(&self, other: &Self) -> Ordering {
        self.metric
            .total_cmp(&other.metric)
            .then(self.steps.cmp(&other.steps))
            .then(self.bits.cmp(&other.bits))
    }
}

/// The most likely message for `soft`, the log-likelihood ratio of the data
/// bit of each tone in the order they are sent. Gives up after `limit` steps.
#[must_use]
pub fn decode(soft: &[f32; SYMBOLS], limit: usize) -> Option<u64> {
    // For each coded bit, what it adds to the metric when it is 0 and 1. The
    // half is the rate of the code.
    let mut gains = [[0.0f32; 2]; SYMBOLS];
    for (gain, place) in gains.iter_mut().zip(places()) {
        let gives = |llr: f32| 0.5 - (-llr).exp().ln_1p() / std::f32::consts::LN_2;
        *gain = [gives(-soft[place]), gives(soft[place])];
    }
    let mut open = BinaryHeap::with_capacity(limit + 2);
    open.push(Path {
        metric: 0.0,
        steps: 0,
        bits: 0,
    });
    for _ in 0..limit {
        let path = open.pop()?;
        let step = usize::from(path.steps);
        if step == STEPS {
            return Some(path.bits);
        }
        // After the message only zeros go in.
        let zeros = (step + 1).saturating_sub(MESSAGE_BITS);
        let choices = if zeros == 0 { 0..=1 } else { 0..=0 };
        for next in choices {
            let bits = if zeros == 0 {
                path.bits << 1 | next
            } else {
                path.bits
            };
            let [first, second] = branch((bits << zeros) as u32);
            open.push(Path {
                metric: path.metric
                    + gains[2 * step][usize::from(first)]
                    + gains[2 * step + 1][usize::from(second)],
                steps: path.steps + 1,
                bits,
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::message::pack;
    use super::*;

    #[test]
    fn places_are_those_of_the_description() {
        let all: Vec<usize> = places().collect();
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
        let coded: Vec<u8> = places().map(|at| sent[at] / 2).collect();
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
