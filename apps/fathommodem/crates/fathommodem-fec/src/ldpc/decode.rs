// SPDX-License-Identifier: GPL-2.0-or-later

//! Layered normalized min-sum decoding.
//!
//! The decoder keeps one soft value per codeword bit and one message per
//! edge of the lifted graph, all as 16-bit integers, one unit being 1/8
//! of a natural-log likelihood ratio. It visits the block rows in order.
//! Within a block row every bit appears at most once, so the row's `z`
//! checks are updated together, lane by lane, which lets the compiler use
//! the target's SIMD unit. Check messages are the smallest and
//! second-smallest input magnitudes scaled by 3/4, with the product of
//! the input signs. Decoding stops as soon as the hard decisions satisfy
//! every check, or after the iteration limit.

use alloc::vec;
use alloc::vec::Vec;

use super::{pack, LdpcCode};
use crate::error::{check_len, FecError};

/// Fixed-point units per natural-log likelihood ratio.
const LLR_SCALE: f32 = 8.0;
/// Largest channel input magnitude, in fixed-point units.
const CHANNEL_LIMIT: i32 = 2047;
/// Largest soft value magnitude. Keeping clear of `i16::MIN` lets
/// `abs` and negation work on every value.
const LIMIT: i16 = i16::MAX;
/// Default iteration limit.
pub const DEFAULT_ITERATIONS: u32 = 20;

/// Outcome of decoding one codeword.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeResult {
    /// Full iterations run. Zero when the channel decisions were already
    /// a codeword.
    pub iterations: u32,
    /// Whether the decided bits satisfy every parity check. When false,
    /// the output holds the decoder's best guess and has errors.
    pub converged: bool,
}

/// Decoder for one code. Each decoder holds its own working memory, so
/// separate decoders can run on separate threads.
#[derive(Clone, Debug)]
pub struct Decoder {
    code: LdpcCode,
    max_iterations: u32,
    /// Soft value per codeword bit.
    soft: Vec<i16>,
    /// Check-to-bit message per edge, `z` lanes per base edge.
    messages: Vec<i16>,
    /// Bit-to-check inputs of the current block row, `z` lanes per block.
    inputs: Vec<i16>,
    min1: Vec<i16>,
    min2: Vec<i16>,
    min_index: Vec<i16>,
    signs: Vec<i16>,
    hard: Vec<u8>,
}

impl Decoder {
    /// Decoder for `code`, running at most [`DEFAULT_ITERATIONS`].
    #[must_use]
    pub fn new(code: &LdpcCode) -> Self {
        let z = code.lift();
        let widest = code.rows().iter().map(Vec::len).max().unwrap_or(0);
        Self {
            code: code.clone(),
            max_iterations: DEFAULT_ITERATIONS,
            soft: vec![0; code.codeword_bits()],
            messages: vec![0; code.base_edges() * z],
            inputs: vec![0; widest * z],
            min1: vec![0; z],
            min2: vec![0; z],
            min_index: vec![0; z],
            signs: vec![0; z],
            hard: vec![0; code.codeword_bits()],
        }
    }

    /// Set the iteration limit. Zero means hard decisions only.
    #[must_use]
    pub fn with_max_iterations(mut self, iterations: u32) -> Self {
        self.max_iterations = iterations;
        self
    }

    /// The code this decoder decodes.
    #[must_use]
    pub fn code(&self) -> &LdpcCode {
        &self.code
    }

    /// Iteration limit.
    #[must_use]
    pub fn max_iterations(&self) -> u32 {
        self.max_iterations
    }

    /// Decode one codeword from `llrs`, one per codeword bit in codeword
    /// order, positive for a 0 bit. Write the information bits, packed,
    /// to `info` ([`LdpcCode::info_bytes`] long).
    ///
    /// Infinite and NaN inputs are clamped and zeroed. A punctured or
    /// erased bit is passed as 0.0.
    pub fn decode(&mut self, llrs: &[f32], info: &mut [u8]) -> Result<DecodeResult, FecError> {
        check_len(llrs.len(), self.code.codeword_bits())?;
        check_len(info.len(), self.code.info_bytes())?;
        self.load(llrs);
        self.messages.fill(0);
        let mut result = DecodeResult {
            iterations: 0,
            converged: self.syndrome_is_zero(),
        };
        while !result.converged && result.iterations < self.max_iterations {
            self.iterate();
            result.iterations += 1;
            result.converged = self.syndrome_is_zero();
        }
        for (bit, &soft) in self.hard.iter_mut().zip(&self.soft) {
            *bit = u8::from(soft < 0);
        }
        pack(&self.hard[..self.code.info_bits()], info);
        Ok(result)
    }

    /// Hard decisions on every codeword bit from the last decode, packed
    /// into `codeword` ([`LdpcCode::codeword_bytes`] long).
    pub fn codeword(&self, codeword: &mut [u8]) -> Result<(), FecError> {
        check_len(codeword.len(), self.code.codeword_bytes())?;
        pack(&self.hard, codeword);
        Ok(())
    }

    fn load(&mut self, llrs: &[f32]) {
        let limit = CHANNEL_LIMIT as f32;
        for (soft, &llr) in self.soft.iter_mut().zip(llrs) {
            let scaled = (llr * LLR_SCALE).clamp(-limit, limit);
            // Round half away from zero. NaN fails both clamps and
            // converts to 0.
            let rounded = if scaled >= 0.0 {
                scaled + 0.5
            } else {
                scaled - 0.5
            };
            *soft = rounded as i16;
        }
    }

    /// Whether the signs of the soft values satisfy every check.
    fn syndrome_is_zero(&mut self) -> bool {
        let z = self.code.lift();
        let acc = &mut self.signs;
        for blocks in self.code.rows() {
            acc.fill(0);
            for block in blocks {
                let column = &self.soft[usize::from(block.col) * z..][..z];
                let shift = usize::from(block.shift);
                let (head, tail) = acc.split_at_mut(z - shift);
                for (a, &s) in head.iter_mut().zip(&column[shift..]) {
                    *a ^= s;
                }
                for (a, &s) in tail.iter_mut().zip(&column[..shift]) {
                    *a ^= s;
                }
            }
            if acc.iter().fold(0, |any, &a| any | a) < 0 {
                return false;
            }
        }
        true
    }

    /// One pass over every block row.
    fn iterate(&mut self) {
        let z = self.code.lift();
        let mut edge = 0;
        for blocks in self.code.rows() {
            let degree = blocks.len();
            self.min1.fill(LIMIT);
            self.min2.fill(LIMIT);
            self.min_index.fill(0);
            self.signs.fill(0);

            // Bit-to-check inputs: soft value less the old message.
            for (index, block) in blocks.iter().enumerate() {
                let column = &self.soft[usize::from(block.col) * z..][..z];
                let shift = usize::from(block.shift);
                let input = &mut self.inputs[index * z..][..z];
                input[..z - shift].copy_from_slice(&column[shift..]);
                input[z - shift..].copy_from_slice(&column[..shift]);
                let old = &self.messages[(edge + index) * z..][..z];
                let lane = index as i16;
                let min1 = &mut self.min1[..z];
                let min2 = &mut self.min2[..z];
                let min_index = &mut self.min_index[..z];
                let signs = &mut self.signs[..z];
                for k in 0..z {
                    let v = input[k].saturating_sub(old[k]).max(-LIMIT);
                    let a = v.abs();
                    let (m1, m2, mi) = (min1[k], min2[k], min_index[k]);
                    input[k] = v;
                    min2[k] = m2.min(m1.max(a));
                    min1[k] = m1.min(a);
                    min_index[k] = if a < m1 { lane } else { mi };
                    signs[k] ^= v;
                }
            }

            // New messages, and soft values updated with them.
            for (index, block) in blocks.iter().enumerate() {
                let input = &mut self.inputs[index * z..][..z];
                let new = &mut self.messages[(edge + index) * z..][..z];
                let lane = index as i16;
                let min1 = &self.min1[..z];
                let min2 = &self.min2[..z];
                let min_index = &self.min_index[..z];
                let signs = &self.signs[..z];
                for k in 0..z {
                    let magnitude = if min_index[k] == lane {
                        min2[k]
                    } else {
                        min1[k]
                    };
                    let magnitude = magnitude - (magnitude >> 2);
                    let message = if (signs[k] ^ input[k]) < 0 {
                        -magnitude
                    } else {
                        magnitude
                    };
                    new[k] = message;
                    input[k] = input[k].saturating_add(message).max(-LIMIT);
                }
                let column = &mut self.soft[usize::from(block.col) * z..][..z];
                let shift = usize::from(block.shift);
                column[shift..].copy_from_slice(&input[..z - shift]);
                column[..shift].copy_from_slice(&input[z - shift..]);
            }
            edge += degree;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Decoder;
    use crate::ldpc::{BlockSize, LdpcCode, Rate};

    struct Noise(u64);

    impl Noise {
        fn uniform(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            ((self.0 >> 11) as f64 + 0.5) / (1u64 << 53) as f64
        }
        fn gaussian(&mut self) -> f64 {
            let (u, v) = (self.uniform(), self.uniform());
            (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
        }
    }

    /// BPSK over AWGN at `eb_n0_db`: LLRs for `word`.
    fn channel(code: &LdpcCode, word: &[u8], eb_n0_db: f64, noise: &mut Noise) -> Vec<f32> {
        let es_n0 = 10f64.powf(eb_n0_db / 10.0) * code.rate().value();
        let sigma = (1.0 / (2.0 * es_n0)).sqrt();
        (0..code.codeword_bits())
            .map(|i| {
                let bit = (word[i / 8] >> (7 - i % 8)) & 1;
                let x = if bit == 0 { 1.0 } else { -1.0 };
                let y = x + sigma * noise.gaussian();
                (2.0 * y / (sigma * sigma)) as f32
            })
            .collect()
    }

    fn info(code: &LdpcCode, seed: u8) -> Vec<u8> {
        (0..code.info_bytes())
            .map(|i| (i as u8).wrapping_mul(37).wrapping_add(seed))
            .collect()
    }

    #[test]
    fn clean_input_decodes_without_iterating() {
        let code = LdpcCode::new(Rate::R3_4, BlockSize::Medium);
        let data = info(&code, 5);
        let mut word = vec![0; code.codeword_bytes()];
        code.encode(&data, &mut word).expect("encode");
        let llrs: Vec<f32> = (0..code.codeword_bits())
            .map(|i| {
                if (word[i / 8] >> (7 - i % 8)) & 1 == 0 {
                    4.0
                } else {
                    -4.0
                }
            })
            .collect();
        let mut decoder = Decoder::new(&code);
        let mut out = vec![0; code.info_bytes()];
        let result = decoder.decode(&llrs, &mut out).expect("decode");
        assert!(result.converged);
        assert_eq!(result.iterations, 0);
        assert_eq!(out, data);
        let mut decided = vec![0; code.codeword_bytes()];
        decoder.codeword(&mut decided).expect("codeword");
        assert_eq!(decided, word);
    }

    /// Each code, at an Eb/N0 where hard decisions alone have many
    /// errors, decodes every trial word.
    #[test]
    fn corrects_noisy_words_at_every_rate_and_size() {
        let points = [
            (Rate::R1_2, 2.5),
            (Rate::R2_3, 3.3),
            (Rate::R3_4, 3.9),
            (Rate::R5_6, 4.6),
        ];
        let mut noise = Noise(0x1234_5678_9abc_def1);
        for size in BlockSize::ALL {
            for (rate, eb_n0_db) in points {
                let code = LdpcCode::new(rate, size);
                let mut decoder = Decoder::new(&code).with_max_iterations(30);
                for seed in 0..4 {
                    let data = info(&code, seed);
                    let mut word = vec![0; code.codeword_bytes()];
                    code.encode(&data, &mut word).expect("encode");
                    let llrs = channel(&code, &word, eb_n0_db, &mut noise);
                    let raw_errors = llrs
                        .iter()
                        .enumerate()
                        .filter(|&(i, &l)| (l < 0.0) != ((word[i / 8] >> (7 - i % 8)) & 1 == 1))
                        .count();
                    assert!(raw_errors > 3, "{rate:?} {size:?}: {raw_errors}");
                    let mut out = vec![0; code.info_bytes()];
                    let result = decoder.decode(&llrs, &mut out).expect("decode");
                    assert!(result.converged, "{rate:?} {size:?} seed {seed}");
                    assert_eq!(out, data, "{rate:?} {size:?} seed {seed}");
                }
            }
        }
    }

    /// BPSK LLRs for `word` at `es_n0_db` per channel bit, with bits
    /// from `skip` onward erased.
    fn channel_es(
        word: &[u8],
        bits: usize,
        es_n0_db: f64,
        skip: usize,
        noise: &mut Noise,
    ) -> Vec<f32> {
        let sigma = (1.0 / (2.0 * 10f64.powf(es_n0_db / 10.0))).sqrt();
        (0..bits)
            .map(|i| {
                if i >= skip {
                    return 0.0;
                }
                let x = if (word[i / 8] >> (7 - i % 8)) & 1 == 0 {
                    1.0
                } else {
                    -1.0
                };
                let y = x + sigma * noise.gaussian();
                (2.0 * y / (sigma * sigma)) as f32
            })
            .collect()
    }

    /// Where the first transmission alone fails, one increment of extra
    /// parity is enough, and an increment that never arrived (all zero)
    /// does no harm.
    #[test]
    fn extra_parity_rescues_a_failed_word() {
        let mut noise = Noise(0x5151_2026_0007_0003);
        for rate in Rate::ALL {
            let first = LdpcCode::new(rate, BlockSize::Medium);
            let code = LdpcCode::with_increments(rate, BlockSize::Medium, 2).expect("code");
            let n = code.increment_bits();
            let mut alone = Decoder::new(&first);
            let mut extended = Decoder::new(&code);
            let mut out = vec![0; code.info_bytes()];
            for seed in 0..3 {
                let data = info(&code, seed);
                let mut word = vec![0; code.codeword_bytes()];
                code.encode(&data, &mut word).expect("encode");
                // Well below where the first transmission alone decodes.
                let snr = 10.0 * (2f64.powf(2.0 * rate.value()) - 1.0).log10() - 4.0;
                let llrs = channel_es(&word, 2 * n, snr, 2 * n, &mut noise);
                let result = alone.decode(&llrs[..n], &mut out).expect("decode");
                assert!(!result.converged || out != data, "{rate:?} seed {seed}");
                let mut with_extra = llrs.clone();
                with_extra.resize(code.codeword_bits(), 0.0);
                let result = extended.decode(&with_extra, &mut out).expect("decode");
                assert!(result.converged, "{rate:?} seed {seed}");
                assert_eq!(out, data, "{rate:?} seed {seed}");
                // Increment 1 lost, increment 2 received.
                let mut gap = channel_es(&word, code.codeword_bits(), snr + 3.0, 3 * n, &mut noise);
                gap[n..2 * n].fill(0.0);
                let result = extended.decode(&gap, &mut out).expect("decode");
                assert!(result.converged, "{rate:?} seed {seed} gap");
                assert_eq!(out, data, "{rate:?} seed {seed} gap");
            }
        }
    }

    #[test]
    fn hopeless_input_reports_failure() {
        let code = LdpcCode::new(Rate::R5_6, BlockSize::Short);
        let mut noise = Noise(99);
        let llrs: Vec<f32> = (0..code.codeword_bits())
            .map(|_| noise.gaussian() as f32)
            .collect();
        let mut decoder = Decoder::new(&code).with_max_iterations(10);
        let mut out = vec![0; code.info_bytes()];
        let result = decoder.decode(&llrs, &mut out).expect("decode");
        assert!(!result.converged);
        assert_eq!(result.iterations, 10);
    }

    #[test]
    fn erasures_and_odd_values_are_handled() {
        let code = LdpcCode::new(Rate::R1_2, BlockSize::Short);
        let data = info(&code, 9);
        let mut word = vec![0; code.codeword_bytes()];
        code.encode(&data, &mut word).expect("encode");
        let mut llrs: Vec<f32> = (0..code.codeword_bits())
            .map(|i| {
                if (word[i / 8] >> (7 - i % 8)) & 1 == 0 {
                    f32::INFINITY
                } else {
                    -1.0e9
                }
            })
            .collect();
        // Erase one bit in eight and poison one with NaN.
        for llr in llrs.iter_mut().step_by(8) {
            *llr = 0.0;
        }
        llrs[3] = f32::NAN;
        let mut decoder = Decoder::new(&code);
        let mut out = vec![0; code.info_bytes()];
        let result = decoder.decode(&llrs, &mut out).expect("decode");
        assert!(result.converged);
        assert_eq!(out, data);
    }

    #[test]
    fn decoding_is_repeatable() {
        let code = LdpcCode::new(Rate::R2_3, BlockSize::Long);
        let data = info(&code, 1);
        let mut word = vec![0; code.codeword_bytes()];
        code.encode(&data, &mut word).expect("encode");
        let llrs = channel(&code, &word, 2.6, &mut Noise(77));
        let mut first = Decoder::new(&code);
        let mut out_a = vec![0; code.info_bytes()];
        let a = first.decode(&llrs, &mut out_a).expect("decode");
        // A decoder that has worked on other input gives the same answer.
        let mut second = Decoder::new(&code);
        let mut scratch = vec![0; code.info_bytes()];
        let other = channel(&code, &word, 1.0, &mut Noise(3));
        second.decode(&other, &mut scratch).expect("decode");
        let mut out_b = vec![0; code.info_bytes()];
        let b = second.decode(&llrs, &mut out_b).expect("decode");
        assert_eq!(a, b);
        assert_eq!(out_a, out_b);
    }

    #[test]
    fn rejects_wrong_lengths() {
        let code = LdpcCode::new(Rate::R1_2, BlockSize::Short);
        let mut decoder = Decoder::new(&code);
        let mut out = vec![0; code.info_bytes()];
        assert!(decoder.decode(&[0.0; 10], &mut out).is_err());
        let llrs = vec![0.0; code.codeword_bits()];
        assert!(decoder.decode(&llrs, &mut [0; 1]).is_err());
    }
}
