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
//!
//! [`LdpcCode::with_increments`] extends a code with up to three
//! increments of extra parity, for sending to a receiver that failed to
//! decode the first transmission. Each increment adds 24 block rows that
//! each check a few columns of the first transmission plus one new
//! parity block of their own, so the extended codes are lower-rate
//! protograph codes that contain the first transmission unchanged. The
//! decoder treats an extended code like any other; an increment that
//! has not arrived is passed as zero soft values.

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
/// Block rows, and block columns, in each increment of extra parity.
const INCREMENT_ROWS: usize = BASE_COLUMNS;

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

/// Extra parity increments a code can add to its first transmission.
pub const MAX_INCREMENTS: usize = 3;

/// One code: a rate and a block size, with its lifted base matrix, and
/// optionally some increments of extra parity.
///
/// A code built with [`LdpcCode::new`] is the code of a first
/// transmission. [`LdpcCode::with_increments`] adds up to
/// [`MAX_INCREMENTS`] increments of extra parity, each as long as the
/// first transmission. Each increment adds 24 block rows and 24 block
/// columns: row `j` of increment `i` checks a few columns of the first
/// transmission and parity block `j` of the increment, which takes part
/// in no other check. The first transmission is unchanged, so the codes
/// with 0 to 3 increments form a rate-compatible family: rate `r`, `r/2`,
/// `r/3` and `r/4`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LdpcCode {
    rate: Rate,
    size: BlockSize,
    increments: usize,
    /// Nonzero blocks of each block row, information columns first.
    rows: Vec<Vec<Block>>,
}

impl LdpcCode {
    /// Build the code for `rate` and `size`, without extra parity.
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
        Self {
            rate,
            size,
            increments: 0,
            rows,
        }
    }

    /// Build the code for `rate` and `size` with `increments` increments
    /// of extra parity, at most [`MAX_INCREMENTS`].
    pub fn with_increments(
        rate: Rate,
        size: BlockSize,
        increments: usize,
    ) -> Result<Self, FecError> {
        if increments > MAX_INCREMENTS {
            return Err(FecError::Increments {
                requested: increments,
            });
        }
        let mut code = Self::new(rate, size);
        let z = size.lift();
        let table = tables::extension(rate);
        for increment in 1..=increments {
            for j in 0..INCREMENT_ROWS {
                let entries = table[(increment - 1) * INCREMENT_ROWS + j];
                let mut blocks: Vec<Block> = entries
                    .iter()
                    .map(|&(col, shift)| Block {
                        col: u16::from(col),
                        shift: (usize::from(shift) * z / TABLE_LIFT) as u16,
                    })
                    .collect();
                blocks.push(Block {
                    col: (increment * BASE_COLUMNS + j) as u16,
                    shift: 0,
                });
                code.rows.push(blocks);
            }
        }
        code.increments = increments;
        Ok(code)
    }

    /// Code rate of the first transmission.
    #[must_use]
    pub fn rate(&self) -> Rate {
        self.rate
    }

    /// Block size.
    #[must_use]
    pub fn size(&self) -> BlockSize {
        self.size
    }

    /// Increments of extra parity.
    #[must_use]
    pub fn increments(&self) -> usize {
        self.increments
    }

    /// Lifting size.
    #[must_use]
    pub fn lift(&self) -> usize {
        self.size.lift()
    }

    /// Codeword length `n` in bits: the first transmission and every
    /// increment.
    #[must_use]
    pub fn codeword_bits(&self) -> usize {
        (1 + self.increments) * self.size.codeword_bits()
    }

    /// Length in bits of the first transmission, and of each increment:
    /// [`BlockSize::codeword_bits`].
    #[must_use]
    pub fn increment_bits(&self) -> usize {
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

    /// Length in bytes of the first transmission and of each increment.
    #[must_use]
    pub fn increment_bytes(&self) -> usize {
        self.increment_bits() / 8
    }

    /// Every nonzero block of the base matrix as (block row, block
    /// column, cyclic shift at this code's lifting size), row by row.
    pub fn base_matrix(&self) -> impl Iterator<Item = (usize, usize, usize)> + '_ {
        self.rows.iter().enumerate().flat_map(|(row, blocks)| {
            blocks
                .iter()
                .map(move |b| (row, usize::from(b.col), usize::from(b.shift)))
        })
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
    /// codeword starts with the information bits, then the parity bits
    /// of the first transmission, then each increment in turn.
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
        for (row, blocks) in self.rows[..mb].iter().enumerate() {
            let sum = &mut sums[row * z..][..z];
            for block in blocks.iter().filter(|b| usize::from(b.col) < kb) {
                let column = &bits[usize::from(block.col) * z..][..z];
                xor_rotated(sum, column, usize::from(block.shift));
            }
        }

        let (first_word, extra) = bits.split_at_mut(self.increment_bits());
        let (_, parity) = first_word.split_at_mut(self.info_bits());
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
        self.extend(first_word, &self.rows[mb..], extra);
        pack(&bits, codeword);
        Ok(())
    }

    /// Compute increment `increment` (1 to [`MAX_INCREMENTS`]) of the
    /// extra parity of `first` and write it to `out`. `first` is a
    /// packed first transmission, as [`LdpcCode::encode`] writes for a
    /// code without increments, and `out` is as long. This works on a
    /// code with any number of increments, so a sender can keep only
    /// the first transmission and compute increments when asked for them.
    pub fn encode_increment(
        &self,
        first: &[u8],
        increment: usize,
        out: &mut [u8],
    ) -> Result<(), FecError> {
        check_len(first.len(), self.increment_bytes())?;
        check_len(out.len(), self.increment_bytes())?;
        if increment == 0 || increment > MAX_INCREMENTS {
            return Err(FecError::Increments {
                requested: increment,
            });
        }
        let code = Self::with_increments(self.rate, self.size, increment)?;
        let n = self.increment_bits();
        let mut bits = vec![0u8; 2 * n];
        let (first_bits, extra) = bits.split_at_mut(n);
        unpack(first, first_bits);
        let rows = &code.rows[code.rows.len() - INCREMENT_ROWS..];
        self.extend(first_bits, rows, extra);
        pack(&bits[n..], out);
        Ok(())
    }

    /// Fill the extra parity `extra` (one bit per byte, increments in
    /// turn) from the first transmission `first` for the increment
    /// block rows `rows`, each of which ends with its own parity block.
    fn extend(&self, first: &[u8], rows: &[Vec<Block>], extra: &mut [u8]) {
        let z = self.lift();
        for (blocks, out) in rows.iter().zip(extra.chunks_exact_mut(z)) {
            out.fill(0);
            let Some((own, checked)) = blocks.split_last() else {
                continue;
            };
            debug_assert!(usize::from(own.col) >= BASE_COLUMNS && own.shift == 0);
            for block in checked {
                let column = &first[usize::from(block.col) * z..][..z];
                xor_rotated(out, column, usize::from(block.shift));
            }
        }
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
    for (chunk, byte) in bits.as_chunks_mut::<8>().0.iter_mut().zip(bytes) {
        for (i, bit) in chunk.iter_mut().enumerate() {
            *bit = (byte >> (7 - i)) & 1;
        }
    }
}

/// Packed bytes from one bit per byte, most significant bit first.
pub(crate) fn pack(bits: &[u8], bytes: &mut [u8]) {
    for (byte, chunk) in bytes.iter_mut().zip(bits.as_chunks::<8>().0) {
        *byte = chunk.iter().fold(0, |acc, &bit| (acc << 1) | (bit & 1));
    }
}

#[cfg(test)]
mod tests {
    use super::{BlockSize, LdpcCode, Rate, BASE_COLUMNS, MAX_INCREMENTS};
    use crate::FecError;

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
        // Increment parity blocks sit in one row each, so only the
        // columns of the first transmission can close a cycle.
        for size in BlockSize::ALL {
            for rate in Rate::ALL {
                let code = LdpcCode::with_increments(rate, size, MAX_INCREMENTS).expect("code");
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
    fn increments_extend_the_first_transmission() {
        for size in BlockSize::ALL {
            for rate in Rate::ALL {
                let first_code = LdpcCode::new(rate, size);
                let info = random_bytes(first_code.info_bytes(), 7);
                let mut first = vec![0; first_code.codeword_bytes()];
                first_code.encode(&info, &mut first).expect("encode");
                for increments in 1..=MAX_INCREMENTS {
                    let code = LdpcCode::with_increments(rate, size, increments).expect("code");
                    assert_eq!(code.increments(), increments);
                    assert_eq!(code.info_bits(), first_code.info_bits());
                    assert_eq!(code.increment_bits(), first_code.codeword_bits());
                    assert_eq!(
                        code.codeword_bits(),
                        (1 + increments) * first_code.codeword_bits()
                    );
                    let mut word = vec![0; code.codeword_bytes()];
                    code.encode(&info, &mut word).expect("encode");
                    let n = code.increment_bytes();
                    assert_eq!(&word[..n], &first[..], "{rate:?} {size:?}");
                    assert!(code.is_codeword(&word).expect("check"), "{rate:?} {size:?}");
                    // Each increment can be made from the first
                    // transmission alone, by a code of any length.
                    let mut out = vec![0; n];
                    for increment in 1..=increments {
                        first_code
                            .encode_increment(&first, increment, &mut out)
                            .expect("increment");
                        assert_eq!(&word[increment * n..][..n], &out[..]);
                    }
                    let last = n * increments;
                    word[last + 3] ^= 0x01;
                    assert!(!code.is_codeword(&word).expect("check"));
                }
            }
        }
    }

    /// The first bytes of each increment for a fixed message, as listed
    /// in `docs/on-air-format.md`.
    #[test]
    fn increments_match_the_documented_vectors() {
        let expected: [(Rate, [&str; 3]); 4] = [
            (
                Rate::R1_2,
                [
                    "5E C7 6B 0E 69 7B 0C 3A",
                    "B1 90 D8 72 25 59 D6 F2",
                    "5C 5D 0E B1 11 5B 47 96",
                ],
            ),
            (
                Rate::R2_3,
                [
                    "EE C7 B8 5D A7 86 40 51",
                    "33 7A 73 5B 02 81 F0 23",
                    "4C 58 31 45 7D 91 4E 4E",
                ],
            ),
            (
                Rate::R3_4,
                [
                    "92 18 6E 4D FF 68 F8 ED",
                    "C4 F0 FC 62 FA C0 4C 7A",
                    "F0 A8 45 3E 75 F4 C1 4B",
                ],
            ),
            (
                Rate::R5_6,
                [
                    "F2 00 E8 4B AD BB 3A 99",
                    "89 B9 86 62 DE A5 B0 B1",
                    "9B 42 23 C8 63 38 38 86",
                ],
            ),
        ];
        for (rate, vectors) in expected {
            let code =
                LdpcCode::with_increments(rate, BlockSize::Short, MAX_INCREMENTS).expect("code");
            let info: Vec<u8> = (0..code.info_bytes())
                .map(|i| (i as u8).wrapping_mul(37).wrapping_add(1))
                .collect();
            let mut word = vec![0; code.codeword_bytes()];
            code.encode(&info, &mut word).expect("encode");
            let n = code.increment_bytes();
            for (increment, vector) in vectors.iter().enumerate() {
                let head: String = word[(increment + 1) * n..][..8]
                    .iter()
                    .map(|b| format!("{b:02X} "))
                    .collect();
                assert_eq!(
                    head.trim_end(),
                    *vector,
                    "{rate:?} increment {}",
                    increment + 1
                );
            }
        }
    }

    #[test]
    fn rejects_too_many_increments() {
        let err = LdpcCode::with_increments(Rate::R1_2, BlockSize::Short, MAX_INCREMENTS + 1);
        assert_eq!(err, Err(FecError::Increments { requested: 4 }));
        let code = LdpcCode::new(Rate::R1_2, BlockSize::Short);
        let first = vec![0; code.increment_bytes()];
        let mut out = vec![0; code.increment_bytes()];
        for bad in [0, MAX_INCREMENTS + 1] {
            assert!(code.encode_increment(&first, bad, &mut out).is_err());
        }
        assert!(code.encode_increment(&first[1..], 1, &mut out).is_err());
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
