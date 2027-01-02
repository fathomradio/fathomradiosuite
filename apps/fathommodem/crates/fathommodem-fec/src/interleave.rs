// SPDX-License-Identifier: GPL-2.0-or-later

//! Bit interleaving across and within codewords.
//!
//! An [`Interleaver`] frame holds `depth` codewords of `n` bits. On the
//! way out, bit `b` of codeword `c` is first moved to position `p(b)` by
//! a fixed pseudo-random permutation of `0..n`, then the codewords are
//! sent in turn, one bit each: output index `p(b) * depth + c`.
//! Consecutive bits on the air therefore belong to different codewords,
//! and bits of one codeword that are close on the air are far apart in
//! the codeword. A fade or burst that wipes out `L` consecutive bits
//! costs each codeword only about `L / depth` bits, spread over the
//! whole word.
//!
//! The permutation is a seeded shuffle that depends only on `n`, so
//! both ends of a link build the same interleaver from the same sizes.

use alloc::vec::Vec;

use crate::error::{check_len, FecError};

/// Interleaver for frames of `depth` codewords of `n` bits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interleaver {
    depth: usize,
    /// `positions[b]` is where codeword bit `b` goes within its column.
    positions: Vec<u32>,
}

impl Interleaver {
    /// Interleaver for `depth` codewords of `n` bits each.
    pub fn new(n: usize, depth: usize) -> Result<Self, FecError> {
        if n == 0 || depth == 0 || n > u32::MAX as usize {
            return Err(FecError::EmptyInterleaver);
        }
        // Shuffle 0..n with a fixed-seed xorshift generator.
        let mut order: Vec<u32> = (0..n as u32).collect();
        let mut state: u64 = 0x9e37_79b9_7f4a_7c15 ^ n as u64;
        for i in (1..n).rev() {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let j = (state % (i as u64 + 1)) as usize;
            order.swap(i, j);
        }
        Ok(Self {
            depth,
            positions: order,
        })
    }

    /// Codewords per frame.
    #[must_use]
    pub fn depth(&self) -> usize {
        self.depth
    }

    /// Bits per codeword.
    #[must_use]
    pub fn codeword_len(&self) -> usize {
        self.positions.len()
    }

    /// Items per frame: `depth * n`.
    #[must_use]
    pub fn frame_len(&self) -> usize {
        self.depth * self.positions.len()
    }

    /// Interleave one frame. `input` holds the codewords one after
    /// another; `output` gets them in air order. Works on bits, soft
    /// values, or anything else that is `Copy`.
    pub fn interleave<T: Copy>(&self, input: &[T], output: &mut [T]) -> Result<(), FecError> {
        check_len(input.len(), self.frame_len())?;
        check_len(output.len(), self.frame_len())?;
        let n = self.positions.len();
        for (c, word) in input.chunks_exact(n).enumerate() {
            for (&value, &p) in word.iter().zip(&self.positions) {
                output[p as usize * self.depth + c] = value;
            }
        }
        Ok(())
    }

    /// Undo [`Interleaver::interleave`]: `input` in air order, `output`
    /// the codewords one after another.
    pub fn deinterleave<T: Copy>(&self, input: &[T], output: &mut [T]) -> Result<(), FecError> {
        check_len(input.len(), self.frame_len())?;
        check_len(output.len(), self.frame_len())?;
        let n = self.positions.len();
        for (c, word) in output.chunks_exact_mut(n).enumerate() {
            for (value, &p) in word.iter_mut().zip(&self.positions) {
                *value = input[p as usize * self.depth + c];
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Interleaver;
    use crate::FecError;

    #[test]
    fn round_trip() {
        for (n, depth) in [(1, 1), (7, 3), (768, 1), (768, 4), (2304, 2)] {
            let il = Interleaver::new(n, depth).expect("interleaver");
            let data: Vec<u32> = (0..il.frame_len() as u32).collect();
            let mut air = vec![0; data.len()];
            il.interleave(&data, &mut air).expect("interleave");
            let mut back = vec![0; data.len()];
            il.deinterleave(&air, &mut back).expect("deinterleave");
            assert_eq!(back, data);
            if n > 1 {
                assert_ne!(air, data);
            }
            let mut sorted = air.clone();
            sorted.sort_unstable();
            assert_eq!(sorted, data);
        }
    }

    #[test]
    fn neighbours_on_the_air_come_from_different_codewords() {
        let (n, depth) = (768, 4);
        let il = Interleaver::new(n, depth).expect("interleaver");
        let data: Vec<u32> = (0..il.frame_len() as u32).collect();
        let mut air = vec![0; data.len()];
        il.interleave(&data, &mut air).expect("interleave");
        for pair in air.windows(2) {
            assert_ne!(pair[0] as usize / n, pair[1] as usize / n);
        }
    }

    #[test]
    fn a_burst_is_spread_over_every_codeword() {
        let (n, depth) = (1536, 4);
        let il = Interleaver::new(n, depth).expect("interleaver");
        let data: Vec<u32> = (0..il.frame_len() as u32).collect();
        let mut air = vec![0; data.len()];
        il.interleave(&data, &mut air).expect("interleave");
        // Wipe out 400 consecutive bits on the air.
        let hit = &air[1000..1400];
        for c in 0..depth {
            let mut bits: Vec<usize> = hit
                .iter()
                .map(|&x| x as usize)
                .filter(|x| x / n == c)
                .map(|x| x % n)
                .collect();
            assert_eq!(bits.len(), 100);
            // The lost bits are scattered, not a run.
            bits.sort_unstable();
            let longest_run = bits
                .windows(2)
                .fold((1, 1), |(best, run), w| {
                    let run = if w[1] == w[0] + 1 { run + 1 } else { 1 };
                    (best.max(run), run)
                })
                .0;
            assert!(longest_run <= 3, "codeword {c}: run of {longest_run}");
        }
    }

    #[test]
    fn the_permutation_is_fixed() {
        // Both ends of a link must agree, so the shuffle must not change.
        let il = Interleaver::new(16, 1).expect("interleaver");
        let data: Vec<u8> = (0..16).collect();
        let mut air = vec![0; 16];
        il.interleave(&data, &mut air).expect("interleave");
        assert_eq!(air, PINNED);
    }

    const PINNED: [u8; 16] = [12, 11, 9, 2, 13, 7, 14, 5, 3, 1, 6, 10, 8, 15, 0, 4];

    #[test]
    fn rejects_bad_sizes() {
        assert_eq!(
            Interleaver::new(0, 2).err(),
            Some(FecError::EmptyInterleaver)
        );
        assert_eq!(
            Interleaver::new(8, 0).err(),
            Some(FecError::EmptyInterleaver)
        );
        let il = Interleaver::new(8, 2).expect("interleaver");
        assert!(il.interleave(&[0u8; 15], &mut [0u8; 16]).is_err());
        assert!(il.deinterleave(&[0u8; 16], &mut [0u8; 3]).is_err());
    }
}
