//! The error correction of MFSK and THOR.
//!
//! From "The MFSK FEC Coder" and "The IZ8BLY Diagonal Interleaver": each bit
//! is sent as two, made from the last seven, and the bits of one tone are then
//! spread over the tones that follow. Neither needs a start to be found.

use std::collections::VecDeque;

/// The bits, newest lowest, whose sum is sent first and second.
const TAPS: [u32; 2] = [0b110_1101, 0b100_1111];
const STATES: usize = 64;
/// A bit is decided when this many came after it.
pub(super) const DEPTH: usize = 42;

/// Tones between two bits of one symbol on the air, "L" in the description.
///
/// That names 10. MFSK4 and MFSK8, with five bits to a tone, have 5:
/// recordings made by another program read with that alone, and those of MFSK11
/// to MFSK64 with 10.
pub(super) fn spread(bits: usize) -> usize {
    if bits == 5 {
        5
    } else {
        10
    }
}

fn coded(last_seven: u32) -> [bool; 2] {
    TAPS.map(|taps| (last_seven & taps).count_ones() % 2 == 1)
}

/// Two bits for each of `bits`.
pub(super) fn encode(bits: &[bool]) -> Vec<bool> {
    let mut last = 0;
    bits.iter()
        .flat_map(|bit| {
            last = (last << 1 | u32::from(*bit)) & 0x7f;
            coded(last)
        })
        .collect()
}

/// Delays each bit of a symbol: to send, the later ones most.
#[derive(Clone, Debug)]
pub(super) struct Spread<T> {
    lines: Vec<VecDeque<T>>,
}

impl<T: Copy + Default> Spread<T> {
    pub(super) fn new(bits: usize, sending: bool) -> Self {
        let line = |bit: usize| {
            let delay = if sending { bit } else { bits - 1 - bit };
            vec![T::default(); delay * spread(bits)].into()
        };
        Self {
            lines: (0..bits).map(line).collect(),
        }
    }

    pub(super) fn push(&mut self, symbol: &mut [T]) {
        for (value, line) in symbol.iter_mut().zip(&mut self.lines) {
            line.push_back(*value);
            *value = line.pop_front().unwrap_or_default();
        }
    }
}

/// Finds the likeliest bits in what was heard.
#[derive(Clone, Debug)]
pub(super) struct Decoder {
    scores: [f32; STATES],
    /// The bits that lead to each state, newest lowest.
    paths: [u64; STATES],
    heard: VecDeque<[f32; 2]>,
    half: Option<f32>,
    fit: f32,
    all: f32,
    /// Bits since there was something to hear.
    count: usize,
}

impl Decoder {
    /// The first value heard is the second of a pair if `late`.
    pub(super) fn new(late: bool) -> Self {
        Self {
            scores: [0.0; STATES],
            paths: [0; STATES],
            heard: vec![[0.0; 2]; DEPTH + 1].into(),
            half: late.then_some(0.0),
            fit: 0.0,
            all: 0.0,
            count: 0,
        }
    }

    /// Take a value, above 0 for a 1, and return a bit for every other one.
    pub(super) fn push(&mut self, value: f32) -> Option<bool> {
        let Some(first) = self.half.take() else {
            self.half = Some(value);
            return None;
        };
        let pair = [first, value];
        self.heard.push_back(pair);
        self.heard.pop_front();
        let agree = |pair: [f32; 2], last: u32| -> f32 {
            let sent = coded(last);
            (0..2)
                .map(|n| if sent[n] { pair[n] } else { -pair[n] })
                .sum()
        };
        let (scores, paths) = (self.scores, self.paths);
        for state in 0..STATES {
            let ways = [state, state | STATES]
                .map(|last| (scores[last >> 1] + agree(pair, last as u32), last >> 1));
            let (score, from) = if ways[1].0 > ways[0].0 {
                ways[1]
            } else {
                ways[0]
            };
            self.scores[state] = score;
            self.paths[state] = paths[from] << 1 | (state as u64 & 1);
        }
        let best = (0..STATES)
            .max_by(|a, b| self.scores[*a].total_cmp(&self.scores[*b]))
            .unwrap_or(0);
        let top = self.scores[best];
        self.scores.iter_mut().for_each(|score| *score -= top);
        let path = self.paths[best] >> DEPTH;
        let old = self.heard[0];
        let share = 1.0 / 48.0;
        self.fit += (agree(old, path as u32 & 0x7f) - self.fit) * share;
        self.all += (old[0].abs() + old[1].abs() - self.all) * share;
        self.count = if self.all > 1e-6 { self.count + 1 } else { 0 };
        Some(path & 1 == 1)
    }

    /// How well the bits fit what was heard, up to 1. Noise fits too, but less.
    pub(super) fn quality(&self) -> f32 {
        if self.count > 2 * DEPTH {
            self.fit / self.all
        } else {
            0.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_is_that_of_the_description() {
        // A single 1 walks through the seven stages O1 to O7.
        let mut one = vec![false; 7];
        one[0] = true;
        let sent = encode(&one);
        let dibit = |n: usize| -> Vec<usize> {
            (0..7)
                .filter(|at| sent[2 * at + n])
                .map(|at| at + 1)
                .collect()
        };
        assert_eq!(
            (dibit(0), dibit(1)),
            (vec![1, 3, 4, 6, 7], vec![1, 2, 3, 4, 7])
        );
    }

    #[test]
    fn bits_are_spread_as_in_the_worked_example() {
        let text: Vec<char> = ('A'..='Z').chain('0'..='9').chain('a'..='z').collect();
        let mut spread = Spread::new(4, true);
        let sent: Vec<String> = text
            .chunks(4)
            .chain(std::iter::repeat_n(&['-'; 4][..], 20))
            .map(|four| {
                let mut four = four.to_vec();
                four.resize(4, '-');
                spread.push(&mut four);
                four.iter()
                    .map(|ch| if *ch == '\0' { ' ' } else { *ch })
                    .collect()
            })
            .collect();
        let wanted = [
            (0, "A   "),
            (1, "E   "),
            (9, "a   "),
            (10, "eB  "),
            (16, "-Z  "),
            (20, "-fC "),
            (30, "--gD"),
            (31, "--kH"),
        ];
        for (at, letters) in wanted {
            assert_eq!(sent[at], letters, "{at}");
        }
    }

    #[test]
    fn errors_are_corrected_and_the_order_of_the_pairs_shows() {
        let mut x = 7u32;
        let mut random = || {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            x >> 16
        };
        let bits: Vec<bool> = (0..600).map(|_| random() % 2 == 1).collect();
        let mut heard: Vec<f32> = encode(&bits)
            .iter()
            .map(|b| if *b { 1.0 } else { -1.0 })
            .collect();
        for value in heard.iter_mut().filter(|_| random() % 25 == 0) {
            *value = -*value;
        }
        let mut right = Decoder::new(false);
        let mut wrong = Decoder::new(true);
        let read: Vec<bool> = heard.iter().filter_map(|v| right.push(*v)).collect();
        heard.iter().for_each(|v| {
            wrong.push(*v);
        });
        assert_eq!(read[DEPTH..], bits[..600 - DEPTH]);
        assert!(
            right.quality() > 0.85 && wrong.quality() < 0.8,
            "{} {}",
            right.quality(),
            wrong.quality()
        );
    }
}
