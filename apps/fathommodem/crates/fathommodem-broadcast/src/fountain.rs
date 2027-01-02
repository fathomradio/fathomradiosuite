// SPDX-License-Identifier: GPL-2.0-or-later

//! Systematic random linear fountain code over GF(256).
//!
//! The transfer data is cut into symbols of `symbol_size` bytes, the
//! last one padded with zeros, and the symbols are split into at most
//! [`MAX_BLOCKS`] source blocks of at most [`MAX_BLOCK_SYMBOLS`] each.
//! Each block is coded on its own.
//!
//! Encoding symbol `esi` of a block with `k` source symbols is source
//! symbol `esi` itself when `esi < k`. Otherwise it is a repair symbol: a
//! combination of all `k` source symbols with coefficients drawn from
//! [`repair_coefficients`], which depends only on the transfer, the
//! block and `esi`. A receiver recovers a block from any `k` encoding
//! symbols whose coefficient vectors are independent. With random
//! coefficients over GF(256), `k` symbols are enough about 99.6% of the
//! time and each extra symbol cuts the chance of failure by a factor of
//! about 256.
//!
//! The partition into blocks, the coefficient generator and the field
//! are the on-air format.

use alloc::vec;
use alloc::vec::Vec;
use core::ops::Range;

use crate::gf256;

/// Most source symbols in one block. Bounds the decoder's work, which
/// grows with the square of the block size.
pub const MAX_BLOCK_SYMBOLS: usize = 1024;

/// Most source blocks in one transfer.
pub const MAX_BLOCKS: usize = 256;

/// Encoding symbol identifiers are 24 bits.
pub const MAX_ESI: u32 = (1 << 24) - 1;

/// Largest transfer data, in bytes. Receivers reject larger transfers
/// before allocating anything for them.
pub const MAX_DATA_SIZE: u64 = 64 << 20;

/// Which block an encoding symbol belongs to and its index in the block.
///
/// On the air it is the block and symbol index fields of a data packet.
/// The coefficient generator mixes them as one 32-bit value, the block
/// in the top 8 bits and `esi` in the low 24.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SymbolId {
    /// Source block.
    pub block: u8,
    /// Encoding symbol index within the block, at most [`MAX_ESI`].
    pub esi: u32,
}

impl SymbolId {
    /// The block and index as one 32-bit value.
    #[must_use]
    pub fn to_seed(self) -> u32 {
        (u32::from(self.block) << 24) | (self.esi & MAX_ESI)
    }

    /// The symbol a 32-bit value from [`SymbolId::to_seed`] names.
    #[must_use]
    pub fn from_seed(seed: u32) -> Self {
        Self {
            block: (seed >> 24) as u8,
            esi: seed & MAX_ESI,
        }
    }
}

/// Why a transfer's size or symbol size cannot be coded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutError {
    /// The data or the symbol size is zero.
    Empty,
    /// The data is larger than [`MAX_DATA_SIZE`], or needs more than
    /// [`MAX_BLOCKS`] blocks at this symbol size.
    TooLarge,
}

impl core::fmt::Display for LayoutError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::Empty => "it is empty",
            Self::TooLarge => "it is too large",
        })
    }
}

/// How transfer data splits into source blocks.
///
/// Blocks differ in size by at most one symbol; the first ones are the
/// larger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    data_size: u64,
    symbol_size: usize,
    symbols: usize,
    blocks: usize,
}

impl Layout {
    /// The layout of `data_size` bytes in symbols of `symbol_size` bytes.
    ///
    /// # Errors
    ///
    /// If either size is zero or the data is too large.
    pub fn new(data_size: u64, symbol_size: usize) -> Result<Self, LayoutError> {
        if data_size == 0 || symbol_size == 0 {
            return Err(LayoutError::Empty);
        }
        if data_size > MAX_DATA_SIZE {
            return Err(LayoutError::TooLarge);
        }
        let symbols = (data_size as usize).div_ceil(symbol_size);
        let blocks = symbols.div_ceil(MAX_BLOCK_SYMBOLS);
        if blocks > MAX_BLOCKS {
            return Err(LayoutError::TooLarge);
        }
        Ok(Self {
            data_size,
            symbol_size,
            symbols,
            blocks,
        })
    }

    /// Size of the data, in bytes.
    #[must_use]
    pub fn data_size(&self) -> u64 {
        self.data_size
    }

    /// Symbol size, in bytes.
    #[must_use]
    pub fn symbol_size(&self) -> usize {
        self.symbol_size
    }

    /// Source symbols in all blocks.
    #[must_use]
    pub fn symbols(&self) -> usize {
        self.symbols
    }

    /// Number of source blocks.
    #[must_use]
    pub fn blocks(&self) -> usize {
        self.blocks
    }

    /// Source symbols in `block`.
    #[must_use]
    pub fn block_symbols(&self, block: usize) -> usize {
        self.symbols / self.blocks + usize::from(block < self.symbols % self.blocks)
    }

    /// Source symbols in the largest block.
    #[must_use]
    pub fn max_block_symbols(&self) -> usize {
        self.block_symbols(0)
    }

    /// Bytes of the data in `block`. The last block may end before its
    /// last symbol does.
    #[must_use]
    pub fn block_bytes(&self, block: usize) -> Range<usize> {
        let first = block * (self.symbols / self.blocks) + block.min(self.symbols % self.blocks);
        let start = first * self.symbol_size;
        let end = (first + self.block_symbols(block)) * self.symbol_size;
        start..end.min(self.data_size as usize)
    }
}

/// Mixes the bits of a 64-bit word.
fn mix(mut x: u64) -> u64 {
    x ^= x >> 31;
    x = x.wrapping_mul(0x2545_F491_4F6C_DD1D);
    x ^= x >> 29;
    x = x.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^ (x >> 32)
}

/// Fill `out` with the coefficients of repair symbol `id` of a block
/// with `out.len()` source symbols, in file `file_id`.
///
/// The generator is a 64-bit xorshift with a multiplied output, seeded
/// from the transfer and the symbol. Bytes are taken from each output
/// word least significant first. If every coefficient comes out zero,
/// coefficient `esi % k` is set to one.
pub fn repair_coefficients(file_id: u32, id: SymbolId, out: &mut [u8]) {
    if out.is_empty() {
        return;
    }
    let mut state = mix((u64::from(file_id) << 32) | u64::from(id.to_seed())) | 1;
    for chunk in out.chunks_mut(8) {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let word = state.wrapping_mul(0x2545_F491_4F6C_DD1D).to_le_bytes();
        chunk.copy_from_slice(&word[..chunk.len()]);
    }
    if out.iter().all(|&c| c == 0) {
        let k = out.len();
        out[id.esi as usize % k] = 1;
    }
}

/// Makes the encoding symbols of one source block.
#[derive(Clone, Debug)]
pub struct BlockEncoder {
    file_id: u32,
    block: u8,
    k: usize,
    symbol_size: usize,
    /// The `k` source symbols, end to end.
    source: Vec<u8>,
    coefficients: Vec<u8>,
}

impl BlockEncoder {
    /// An encoder for block `block` of `file_id`, holding `data`,
    /// which is padded with zeros to `k` symbols of `symbol_size`.
    ///
    /// # Panics
    ///
    /// If `k` or `symbol_size` is zero, or `data` is longer than `k`
    /// symbols.
    #[must_use]
    pub fn new(file_id: u32, block: u8, data: &[u8], k: usize, symbol_size: usize) -> Self {
        assert!(k > 0 && symbol_size > 0, "empty block");
        assert!(data.len() <= k * symbol_size, "block data too long");
        let mut source = data.to_vec();
        source.resize(k * symbol_size, 0);
        Self {
            file_id,
            block,
            k,
            symbol_size,
            source,
            coefficients: vec![0; k],
        }
    }

    /// Source symbols in the block.
    #[must_use]
    pub fn source_symbols(&self) -> usize {
        self.k
    }

    /// Write encoding symbol `esi` to `out`, which is one symbol long.
    ///
    /// # Panics
    ///
    /// If `out` is not one symbol long or `esi` exceeds [`MAX_ESI`].
    pub fn encode(&mut self, esi: u32, out: &mut [u8]) {
        assert_eq!(out.len(), self.symbol_size, "symbol length");
        assert!(esi <= MAX_ESI, "symbol index out of range");
        let t = self.symbol_size;
        let index = esi as usize;
        if index < self.k {
            out.copy_from_slice(&self.source[index * t..(index + 1) * t]);
            return;
        }
        let id = SymbolId {
            block: self.block,
            esi,
        };
        repair_coefficients(self.file_id, id, &mut self.coefficients);
        out.fill(0);
        for (symbol, &c) in self.source.chunks_exact(t).zip(&self.coefficients) {
            gf256::mul_add(out, symbol, c);
        }
    }
}

/// One stored equation: zero before its pivot, one at its pivot.
#[derive(Clone, Debug)]
struct Row {
    /// Coefficients from the pivot column to the end. Empty for a row
    /// that is a source symbol, whose only coefficient is the pivot.
    coefficients: Vec<u8>,
    data: Vec<u8>,
}

/// What a decoder did with an encoding symbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Absorbed {
    /// The symbol added information.
    Useful,
    /// The symbol was a combination of ones already received, or the
    /// block was already complete.
    Redundant,
}

/// Recovers one source block from encoding symbols in any order.
///
/// Each symbol is reduced against the rows held so far, in column
/// order, as it arrives, and kept if anything is left. Rows are stored
/// in upper triangular form, so a source symbol costs one copy and a
/// repair symbol costs at most one row operation per column. When `k`
/// rows are held, back substitution gives the block.
#[derive(Clone, Debug)]
pub struct BlockDecoder {
    file_id: u32,
    block: u8,
    k: usize,
    symbol_size: usize,
    rows: Vec<Option<Row>>,
    rank: usize,
    coefficients: Vec<u8>,
    data: Vec<u8>,
}

impl BlockDecoder {
    /// A decoder for block `block` of `file_id`, with `k` source
    /// symbols of `symbol_size` bytes.
    ///
    /// # Panics
    ///
    /// If `k` or `symbol_size` is zero.
    #[must_use]
    pub fn new(file_id: u32, block: u8, k: usize, symbol_size: usize) -> Self {
        assert!(k > 0 && symbol_size > 0, "empty block");
        Self {
            file_id,
            block,
            k,
            symbol_size,
            rows: vec![None; k],
            rank: 0,
            coefficients: vec![0; k],
            data: vec![0; symbol_size],
        }
    }

    /// Source symbols in the block.
    #[must_use]
    pub fn source_symbols(&self) -> usize {
        self.k
    }

    /// Independent symbols received so far.
    #[must_use]
    pub fn rank(&self) -> usize {
        self.rank
    }

    /// Whether the block can be recovered.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.rank == self.k
    }

    /// Take in encoding symbol `esi`.
    ///
    /// # Panics
    ///
    /// If `symbol` is not one symbol long.
    pub fn push(&mut self, esi: u32, symbol: &[u8]) -> Absorbed {
        assert_eq!(symbol.len(), self.symbol_size, "symbol length");
        if self.is_complete() {
            return Absorbed::Redundant;
        }
        let index = esi as usize;
        if index < self.k {
            if self.rows[index].is_none() {
                self.rows[index] = Some(Row {
                    coefficients: Vec::new(),
                    data: symbol.to_vec(),
                });
                self.rank += 1;
                return Absorbed::Useful;
            }
            self.coefficients.fill(0);
            self.coefficients[index] = 1;
        } else {
            let id = SymbolId {
                block: self.block,
                esi,
            };
            repair_coefficients(self.file_id, id, &mut self.coefficients);
        }
        self.data.copy_from_slice(symbol);
        for column in 0..self.k {
            let c = self.coefficients[column];
            if c == 0 {
                continue;
            }
            match &self.rows[column] {
                Some(row) => {
                    if row.coefficients.is_empty() {
                        self.coefficients[column] = 0;
                    } else {
                        gf256::mul_add(&mut self.coefficients[column..], &row.coefficients, c);
                    }
                    gf256::mul_add(&mut self.data, &row.data, c);
                }
                None => {
                    let scale = gf256::inv(c);
                    gf256::scale(&mut self.coefficients[column..], scale);
                    gf256::scale(&mut self.data, scale);
                    let rest = &self.coefficients[column + 1..];
                    let coefficients = if rest.iter().all(|&x| x == 0) {
                        Vec::new()
                    } else {
                        self.coefficients[column..].to_vec()
                    };
                    self.rows[column] = Some(Row {
                        coefficients,
                        data: self.data.clone(),
                    });
                    self.rank += 1;
                    return Absorbed::Useful;
                }
            }
        }
        Absorbed::Redundant
    }

    /// The recovered block, `k` symbols end to end, or `None` while it
    /// is incomplete. Solves the block on the first call.
    pub fn solve(&mut self) -> Option<Vec<u8>> {
        if !self.is_complete() {
            return None;
        }
        for column in (0..self.k).rev() {
            let (head, tail) = self.rows.split_at_mut(column + 1);
            let row = head[column].as_mut().expect("complete");
            if row.coefficients.is_empty() {
                continue;
            }
            for (offset, &c) in row.coefficients.iter().enumerate().skip(1) {
                if c != 0 {
                    let solved = &tail[offset - 1].as_ref().expect("complete").data;
                    gf256::mul_add(&mut row.data, solved, c);
                }
            }
            row.coefficients = Vec::new();
        }
        let mut out = Vec::with_capacity(self.k * self.symbol_size);
        for row in &self.rows {
            out.extend_from_slice(&row.as_ref().expect("complete").data);
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        repair_coefficients, Absorbed, BlockDecoder, BlockEncoder, Layout, LayoutError, SymbolId,
        MAX_BLOCKS, MAX_BLOCK_SYMBOLS, MAX_DATA_SIZE,
    };

    fn block_data(len: usize, seed: u32) -> Vec<u8> {
        let mut state = seed.wrapping_mul(2_654_435_761) | 1;
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as u8
            })
            .collect()
    }

    /// Feed `esis` to a fresh decoder; return the decoder.
    fn decode(
        encoder: &mut BlockEncoder,
        k: usize,
        t: usize,
        esis: impl IntoIterator<Item = u32>,
    ) -> BlockDecoder {
        let mut decoder = BlockDecoder::new(7, 3, k, t);
        let mut symbol = vec![0; t];
        for esi in esis {
            encoder.encode(esi, &mut symbol);
            decoder.push(esi, &symbol);
            if decoder.is_complete() {
                break;
            }
        }
        decoder
    }

    #[test]
    fn seed_field_round_trips() {
        let id = SymbolId {
            block: 200,
            esi: 70_000,
        };
        assert_eq!(SymbolId::from_seed(id.to_seed()), id);
        assert_eq!(id.to_seed() >> 24, 200);
    }

    #[test]
    fn coefficients_are_fixed() {
        // The generator is part of the on-air format.
        let mut c = [0u8; 12];
        repair_coefficients(1, SymbolId { block: 0, esi: 12 }, &mut c);
        assert_eq!(c, [37, 244, 244, 114, 164, 192, 8, 178, 240, 149, 237, 136]);
        let mut d = [0u8; 12];
        repair_coefficients(2, SymbolId { block: 0, esi: 12 }, &mut d);
        assert_ne!(c, d);
    }

    #[test]
    fn layout_splits_into_even_blocks() {
        assert_eq!(Layout::new(0, 10), Err(LayoutError::Empty));
        assert_eq!(Layout::new(10, 0), Err(LayoutError::Empty));
        assert_eq!(
            Layout::new(MAX_DATA_SIZE + 1, 65_535),
            Err(LayoutError::TooLarge)
        );
        assert_eq!(
            Layout::new((MAX_BLOCKS * MAX_BLOCK_SYMBOLS) as u64 + 1, 1),
            Err(LayoutError::TooLarge)
        );

        let one = Layout::new(1000, 100).expect("layout");
        assert_eq!((one.symbols(), one.blocks()), (10, 1));
        assert_eq!(one.block_bytes(0), 0..1000);

        // 2500 symbols: three blocks of 834, 833, 833.
        let t = 10;
        let size = 2500 * t as u64 - 3;
        let many = Layout::new(size, t).expect("layout");
        assert_eq!(many.blocks(), 3);
        let sizes: Vec<usize> = (0..3).map(|b| many.block_symbols(b)).collect();
        assert_eq!(sizes, [834, 833, 833]);
        assert_eq!(many.block_bytes(0), 0..8340);
        assert_eq!(many.block_bytes(1), 8340..16_670);
        assert_eq!(many.block_bytes(2), 16_670..size as usize);
    }

    #[test]
    fn source_symbols_alone_recover_the_block() {
        let (k, t) = (40, 33);
        let data = block_data(k * t - 5, 1);
        let mut encoder = BlockEncoder::new(7, 3, &data, k, t);
        let mut decoder = decode(&mut encoder, k, t, (0..k as u32).rev());
        let out = decoder.solve().expect("complete");
        assert_eq!(&out[..data.len()], &data[..]);
        assert!(out[data.len()..].iter().all(|&b| b == 0));
    }

    #[test]
    fn repair_symbols_alone_recover_the_block() {
        let (k, t) = (50, 16);
        let data = block_data(k * t, 2);
        let mut encoder = BlockEncoder::new(7, 3, &data, k, t);
        let mut decoder = decode(&mut encoder, k, t, 1000..2000);
        assert_eq!(decoder.solve().expect("complete"), data);
    }

    #[test]
    fn any_mix_of_losses_is_recovered() {
        let (k, t) = (100, 24);
        let data = block_data(k * t, 3);
        let mut encoder = BlockEncoder::new(7, 3, &data, k, t);
        // Lose every third source symbol, make up with repair symbols.
        let esis = (0..k as u32).filter(|e| e % 3 != 0).chain(k as u32..);
        let mut decoder = decode(&mut encoder, k, t, esis);
        assert_eq!(decoder.solve().expect("complete"), data);
    }

    #[test]
    fn duplicates_and_late_symbols_are_redundant() {
        let (k, t) = (4, 8);
        let data = block_data(k * t, 4);
        let mut encoder = BlockEncoder::new(7, 3, &data, k, t);
        let mut decoder = BlockDecoder::new(7, 3, k, t);
        let mut symbol = vec![0; t];
        encoder.encode(1, &mut symbol);
        assert_eq!(decoder.push(1, &symbol), Absorbed::Useful);
        assert_eq!(decoder.push(1, &symbol), Absorbed::Redundant);
        assert!(decoder.solve().is_none());
        for esi in [10, 11, 12] {
            encoder.encode(esi, &mut symbol);
            assert_eq!(decoder.push(esi, &symbol), Absorbed::Useful);
        }
        assert!(decoder.is_complete());
        encoder.encode(0, &mut symbol);
        assert_eq!(decoder.push(0, &symbol), Absorbed::Redundant);
        assert_eq!(decoder.solve().expect("complete"), data);
    }

    #[test]
    fn overhead_matches_a_random_code() {
        // Count the extra symbols needed beyond k over many blocks of
        // repair symbols only. A random code over GF(256) needs none
        // about 99.6% of the time.
        let (k, t) = (32, 4);
        let mut extra = [0usize; 4];
        let trials = 400;
        for trial in 0..trials {
            let data = block_data(k * t, trial);
            let mut encoder = BlockEncoder::new(trial, 0, &data, k, t);
            let mut decoder = BlockDecoder::new(trial, 0, k, t);
            let mut symbol = vec![0; t];
            let mut sent = 0;
            for esi in k as u32.. {
                encoder.encode(esi, &mut symbol);
                decoder.push(esi, &symbol);
                sent += 1;
                if decoder.is_complete() {
                    break;
                }
            }
            extra[(sent - k).min(3)] += 1;
            assert_eq!(decoder.solve().expect("complete"), data);
        }
        assert!(extra[0] >= trials as usize * 97 / 100, "{extra:?}");
        assert_eq!(extra[3], 0, "{extra:?}");
    }
}
