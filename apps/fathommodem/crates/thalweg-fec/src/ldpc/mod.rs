// SPDX-License-Identifier: GPL-2.0-or-later

//! Quasi-cyclic LDPC codes.
//!
//! Every code is lifted from a base matrix of 24 block columns. A base
//! entry stands for a `z x z` cyclic shift of the identity: check `k` of
//! the block row touches bit `(k + shift) mod z` of the block column. The
//! lifting size `z` is 32, 64 or 96, for codewords of 768, 1536 or 2304
//! bits.
//!
//! The codeword is the information bits followed by the parity bits. The
//! parity part of the base matrix is a staircase: parity block `j`, for
//! `j` from 1, sits on block rows `j - 1` and `j` with shift 0, so each
//! parity block is the running sum of the rows above it. The first
//! parity block sits on rows 0, `mb / 2` and `mb - 1` with shifts 1, 0
//! and 1. Adding up every row cancels all the other parity blocks, which
//! gives the first one directly, and the rest follow in one pass. The
//! information part has no 4-cycles at any lifting size; the tests check
//! this.

mod decode;
mod tables;

use alloc::vec;
use alloc::vec::Vec;

pub use decode::{DecodeResult, Decoder};

use crate::error::{check_len, FecError};

/// Columns in every base matrix.
const BASE_COLUMNS: usize = 24;
/// Lifting size the table shifts are given for.
const TABLE_LIFT: usize = 96;

/// Code rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rate {
    /// 1/2: 12 information and 12 parity block columns.
    R1_2,
    /// 2/3: 16 information and 8 parity block columns.
    R2_3,
    /// 3/4: 18 information and 6 parity block columns.
    R3_4,
    /// 5/6: 20 information and 4 parity block columns.
    R5_6,
}

impl Rate {
    /// Every rate, lowest first.
    pub const ALL: [Self; 4] = [Self::R1_2, Self::R2_3, Self::R3_4, Self::R5_6];

    /// Numerator and denominator.
    #[must_use]
    pub const fn fraction(self) -> (u32, u32) {
        match self {
            Self::R1_2 => (1, 2),
            Self::R2_3 => (2, 3),
            Self::R3_4 => (3, 4),
            Self::R5_6 => (5, 6),
        }
    }

    /// The rate as a number.
    #[must_use]
    pub fn value(self) -> f64 {
        let (num, den) = self.fraction();
        f64::from(num) / f64::from(den)
    }

    /// Parity block rows of the base matrix.
    const fn parity_blocks(self) -> usize {
        match self {
            Self::R1_2 => 12,
            Self::R2_3 => 8,
            Self::R3_4 => 6,
            Self::R5_6 => 4,
        }
    }

    /// Shift of base entry `(row, col)` in the information part, at the
    /// table's lifting size.
    fn table_shift(self, row: usize, col: usize) -> i8 {
        match self {
            Self::R1_2 => tables::RATE_1_2[row][col],
            Self::R2_3 => tables::RATE_2_3[row][col],
            Self::R3_4 => tables::RATE_3_4[row][col],
            Self::R5_6 => tables::RATE_5_6[row][col],
        }
    }
}

/// Codeword length.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockSize {
    /// 768 bits, lifting size 32.
    Short,
    /// 1536 bits, lifting size 64.
    Medium,
    /// 2304 bits, lifting size 96.
    Long,
}

impl BlockSize {
    /// Every size, shortest first.
    pub const ALL: [Self; 3] = [Self::Short, Self::Medium, Self::Long];

    /// Lifting size.
    #[must_use]
    pub const fn lift(self) -> usize {
        match self {
            Self::Short => 32,
            Self::Medium => 64,
            Self::Long => 96,
        }
    }

    /// Codeword length in bits.
    #[must_use]
    pub const fn codeword_bits(self) -> usize {
        BASE_COLUMNS * self.lift()
    }
}

/// One nonzero block of the base matrix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Block {
    /// Block column.
    pub col: u16,
    /// Cyclic shift at the code's lifting size.
    pub shift: u16,
}

/// One code: a rate and a block size, with its lifted base matrix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LdpcCode {
    rate: Rate,
    size: BlockSize,
    /// Nonzero blocks of each block row, information columns first.
    rows: Vec<Vec<Block>>,
}

impl LdpcCode {
    /// Build the code for `rate` and `size`.
    #[must_use]
    pub fn new(rate: Rate, size: BlockSize) -> Self {
        let z = size.lift();
        let mb = rate.parity_blocks();
        let kb = BASE_COLUMNS - mb;
        let mut rows: Vec<Vec<Block>> = (0..mb)
            .map(|row| {
                (0..kb)
                    .filter_map(|col| {
                        let shift = rate.table_shift(row, col);
                        (shift >= 0).then(|| Block {
                            col: col as u16,
                            shift: (shift as usize * z / TABLE_LIFT) as u16,
                        })
                    })
                    .collect()
            })
            .collect();
        let parity = |j: usize, shift: u16| Block {
            col: (kb + j) as u16,
            shift,
        };
        for (row, blocks) in rows.iter_mut().enumerate() {
            if row == 0 || row == mb - 1 {
                blocks.push(parity(0, 1));
            } else if row == mb / 2 {
                blocks.push(parity(0, 0));
            }
            if row >= 1 {
                blocks.push(parity(row, 0));
            }
            if row + 1 < mb {
                blocks.push(parity(row + 1, 0));
            }
        }
        Self { rate, size, rows }
    }

    /// Code rate.
    #[must_use]
    pub fn rate(&self) -> Rate {
        self.rate
    }

    /// Block size.
    #[must_use]
    pub fn size(&self) -> BlockSize {
        self.size
    }

    /// Lifting size.
    #[must_use]
    pub fn lift(&self) -> usize {
        self.size.lift()
    }

    /// Codeword length `n` in bits.
    #[must_use]
    pub fn codeword_bits(&self) -> usize {
        self.size.codeword_bits()
    }

    /// Information length `k` in bits. Always a multiple of 8.
    #[must_use]
    pub fn info_bits(&self) -> usize {
        (BASE_COLUMNS - self.rate.parity_blocks()) * self.lift()
    }

    /// Information length in bytes.
    #[must_use]
    pub fn info_bytes(&self) -> usize {
        self.info_bits() / 8
    }

    /// Codeword length in bytes.
    #[must_use]
    pub fn codeword_bytes(&self) -> usize {
        self.codeword_bits() / 8
    }

    /// Nonzero blocks of each block row.
    pub(crate) fn rows(&self) -> &[Vec<Block>] {
        &self.rows
    }

    /// Edges in the lifted graph, divided by the lifting size.
    pub(crate) fn base_edges(&self) -> usize {
        self.rows.iter().map(Vec::len).sum()
    }

    /// Encode `info` (packed, [`LdpcCode::info_bytes`] long) into
    /// `codeword` (packed, [`LdpcCode::codeword_bytes`] long). The
    /// codeword starts with the information bits.
    pub fn encode(&self, info: &[u8], codeword: &mut [u8]) -> Result<(), FecError> {
        check_len(info.len(), self.info_bytes())?;
        check_len(codeword.len(), self.codeword_bytes())?;
        let z = self.lift();
        let mb = self.rate.parity_blocks();
        let kb = BASE_COLUMNS - mb;
        let mut bits = vec![0u8; self.codeword_bits()];
        unpack(info, &mut bits[..self.info_bits()]);

        // Row sums of the information part, one block per row.
        let mut sums = vec![0u8; mb * z];
        for (row, blocks) in self.rows.iter().enumerate() {
            let sum = &mut sums[row * z..][..z];
            for block in blocks.iter().filter(|b| usize::from(b.col) < kb) {
                let column = &bits[usize::from(block.col) * z..][..z];
                xor_rotated(sum, column, usize::from(block.shift));
            }
        }

        let (_, parity) = bits.split_at_mut(self.info_bits());
        let (first, rest) = parity.split_at_mut(z);
        // First parity block: the sum of every row.
        for row in sums.chunks_exact(z) {
            for (p, s) in first.iter_mut().zip(row) {
                *p ^= s;
            }
        }
        // Row 0 gives parity block 1, and row j gives block j + 1.
        let mut previous = vec![0u8; z];
        xor_rotated(&mut previous, first, 1);
        for row in 0..mb - 1 {
            if row == mb / 2 {
                for (p, f) in previous.iter_mut().zip(first.iter()) {
                    *p ^= f;
                }
            }
            let block = &mut rest[row * z..][..z];
            for ((out, p), s) in block.iter_mut().zip(&previous).zip(&sums[row * z..][..z]) {
                *out = p ^ s;
            }
            previous.copy_from_slice(block);
        }
        pack(&bits, codeword);
        Ok(())
    }

    /// Whether the packed `codeword` satisfies every parity check.
    pub fn is_codeword(&self, codeword: &[u8]) -> Result<bool, FecError> {
        check_len(codeword.len(), self.codeword_bytes())?;
        let z = self.lift();
        let mut bits = vec![0u8; self.codeword_bits()];
        unpack(codeword, &mut bits);
        let mut sum = vec![0u8; z];
        for blocks in &self.rows {
            sum.fill(0);
            for block in blocks {
                let column = &bits[usize::from(block.col) * z..][..z];
                xor_rotated(&mut sum, column, usize::from(block.shift));
            }
            if sum.iter().any(|&s| s != 0) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// `sum[k] ^= column[(k + shift) % z]`.
fn xor_rotated(sum: &mut [u8], column: &[u8], shift: usize) {
    let z = column.len();
    let (head, tail) = sum.split_at_mut(z - shift);
    for (s, c) in head.iter_mut().zip(&column[shift..]) {
        *s ^= c;
    }
    for (s, c) in tail.iter_mut().zip(&column[..shift]) {
        *s ^= c;
    }
}

/// One bit per byte from packed bytes, most significant bit first.
pub(crate) fn unpack(bytes: &[u8], bits: &mut [u8]) {
    for (chunk, byte) in bits.chunks_exact_mut(8).zip(bytes) {
        for (i, bit) in chunk.iter_mut().enumerate() {
            *bit = (byte >> (7 - i)) & 1;
        }
    }
}

/// Packed bytes from one bit per byte, most significant bit first.
pub(crate) fn pack(bits: &[u8], bytes: &mut [u8]) {
    for (byte, chunk) in bytes.iter_mut().zip(bits.chunks_exact(8)) {
        *byte = chunk.iter().fold(0, |acc, &bit| (acc << 1) | (bit & 1));
    }
}

#[cfg(test)]
mod tests {
    use super::{BlockSize, LdpcCode, Rate, BASE_COLUMNS};

    fn random_bytes(len: usize, seed: u64) -> Vec<u8> {
        let mut state = seed;
        (0..len)
            .map(|_| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                (state >> 56) as u8
            })
            .collect()
    }

    #[test]
    fn sizes_and_rates() {
        for size in BlockSize::ALL {
            for rate in Rate::ALL {
                let code = LdpcCode::new(rate, size);
                let (num, den) = rate.fraction();
                assert_eq!(code.codeword_bits(), BASE_COLUMNS * size.lift());
                assert_eq!(
                    code.info_bits() * den as usize,
                    code.codeword_bits() * num as usize
                );
                assert_eq!(code.info_bits() % 8, 0);
            }
        }
        assert_eq!(BlockSize::Short.codeword_bits(), 768);
        assert_eq!(BlockSize::Long.codeword_bits(), 2304);
    }

    #[test]
    fn every_column_is_used_and_parity_has_the_staircase() {
        for rate in Rate::ALL {
            let code = LdpcCode::new(rate, BlockSize::Long);
            let mut degree = [0usize; BASE_COLUMNS];
            for row in code.rows() {
                for block in row {
                    degree[usize::from(block.col)] += 1;
                }
            }
            let kb = code.info_bits() / code.lift();
            assert!(degree[..kb].iter().all(|&d| d >= 3), "{rate:?} {degree:?}");
            assert_eq!(degree[kb], 3);
            assert!(degree[kb + 1..].iter().all(|&d| d == 2));
        }
    }

    /// No two block columns share two block rows with equal shift
    /// differences, so the lifted graph has no 4-cycles.
    #[test]
    fn no_four_cycles() {
        for size in BlockSize::ALL {
            for rate in Rate::ALL {
                let code = LdpcCode::new(rate, size);
                let z = code.lift() as i64;
                let shift = |row: usize, col: u16| {
                    code.rows()[row]
                        .iter()
                        .find(|b| b.col == col)
                        .map(|b| i64::from(b.shift))
                };
                let rows = code.rows().len();
                for a in 0..rows {
                    for b in a + 1..rows {
                        for c1 in 0..BASE_COLUMNS as u16 {
                            for c2 in c1 + 1..BASE_COLUMNS as u16 {
                                let (Some(a1), Some(b1), Some(a2), Some(b2)) =
                                    (shift(a, c1), shift(b, c1), shift(a, c2), shift(b, c2))
                                else {
                                    continue;
                                };
                                assert_ne!(
                                    (a1 - b1 - a2 + b2).rem_euclid(z),
                                    0,
                                    "{rate:?} {size:?} rows {a},{b} cols {c1},{c2}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn encoded_words_pass_every_check() {
        for size in BlockSize::ALL {
            for rate in Rate::ALL {
                let code = LdpcCode::new(rate, size);
                for seed in 1..4 {
                    let info = random_bytes(code.info_bytes(), seed);
                    let mut word = vec![0; code.codeword_bytes()];
                    code.encode(&info, &mut word).expect("encode");
                    assert_eq!(&word[..info.len()], &info[..]);
                    assert!(code.is_codeword(&word).expect("check"), "{rate:?} {size:?}");
                    word[seed as usize] ^= 0x10;
                    assert!(!code.is_codeword(&word).expect("check"));
                }
            }
        }
    }

    #[test]
    fn single_information_bits_give_independent_codewords() {
        // The encoder is linear, so every unit vector must encode to a
        // codeword, and the zero word to zero.
        let code = LdpcCode::new(Rate::R2_3, BlockSize::Short);
        let mut word = vec![0; code.codeword_bytes()];
        code.encode(&vec![0; code.info_bytes()], &mut word)
            .expect("encode");
        assert!(word.iter().all(|&b| b == 0));
        for bit in 0..code.info_bits() {
            let mut info = vec![0; code.info_bytes()];
            info[bit / 8] = 0x80 >> (bit % 8);
            code.encode(&info, &mut word).expect("encode");
            assert!(code.is_codeword(&word).expect("check"));
            let weight: u32 = word.iter().map(|b| b.count_ones()).sum();
            assert!(weight >= 4, "bit {bit} weight {weight}");
        }
    }

    #[test]
    fn rejects_wrong_lengths() {
        let code = LdpcCode::new(Rate::R1_2, BlockSize::Short);
        let mut word = vec![0; code.codeword_bytes()];
        assert!(code.encode(&[0; 3], &mut word).is_err());
        assert!(code
            .encode(&vec![0; code.info_bytes()], &mut [0; 4])
            .is_err());
        assert!(code.is_codeword(&[0; 2]).is_err());
    }
}
