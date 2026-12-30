// SPDX-License-Identifier: GPL-2.0-or-later

#![no_std]
#![forbid(unsafe_code)]

//! Rate 1/2 convolutional code, constraint length 7.
//!
//! Generator polynomials are 171 and 133 (octal), the NASA / CCSDS pair.
//! The encoder starts in the zero state and is flushed back to it with six
//! zero bits, so the decoder knows both ends of the trellis. [`decode`] is
//! soft-decision maximum likelihood over the whole block. A positive
//! log-likelihood ratio means the coded bit is more likely a 0.

extern crate alloc;

use alloc::{vec, vec::Vec};
use core::fmt;

const K: usize = 7;
const STATES: usize = 1 << (K - 1);
const G0: u32 = 0o171;
const G1: u32 = 0o133;
/// Zero bits that flush the encoder.
pub const TAIL: usize = K - 1;

/// A convolutional block did not match this code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FecError {
    /// Soft values were not two per data bit and per tail bit.
    Length,
}

impl fmt::Display for FecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "soft block length must be twice the data bits plus the {TAIL}-bit tail"
        )
    }
}

impl core::error::Error for FecError {}

fn parity(x: u32) -> bool {
    x.count_ones() % 2 == 1
}

/// The two output bits for input `bit` from `state`.
fn outputs(state: usize, bit: bool) -> (bool, bool) {
    let reg = (u32::from(bit) << (K - 1)) | state as u32;
    (parity(reg & G0), parity(reg & G1))
}

fn next_state(state: usize, bit: bool) -> usize {
    ((usize::from(bit) << (K - 1)) | state) >> 1
}

/// Coded bits for `bits`: two per input bit and per tail bit.
#[must_use]
pub fn encode(bits: &[bool]) -> Vec<bool> {
    let mut state = 0;
    let mut out = Vec::with_capacity(2 * (bits.len() + TAIL));
    for &bit in bits.iter().chain([false; TAIL].iter()) {
        let (a, b) = outputs(state, bit);
        out.push(a);
        out.push(b);
        state = next_state(state, bit);
    }
    out
}

/// Hard bits as log-likelihood ratios. `confidence` is the magnitude; a
/// 1 bit becomes negative.
#[must_use]
pub fn hard_llr(bits: &[bool], confidence: f32) -> Vec<f32> {
    bits.iter()
        .map(|&bit| if bit { -confidence } else { confidence })
        .collect()
}

/// Most likely `count` input bits for the soft values `llrs`.
///
/// `llrs` holds two values per input bit and per tail bit, positive for a
/// 0 bit. The returned bits omit the tail.
///
/// # Errors
///
/// [`FecError::Length`] when `llrs` does not cover `count` bits and the tail.
pub fn decode(llrs: &[f32], count: usize) -> Result<Vec<bool>, FecError> {
    let steps = count.checked_add(TAIL).ok_or(FecError::Length)?;
    if Some(llrs.len()) != steps.checked_mul(2) {
        return Err(FecError::Length);
    }
    let mut metric = vec![f32::NEG_INFINITY; STATES];
    metric[0] = 0.0;
    let mut from = vec![(false, 0u8); steps.checked_mul(STATES).ok_or(FecError::Length)?];
    let mut next = vec![f32::NEG_INFINITY; STATES];
    let sign = |bit: bool, llr: f32| if bit { -llr } else { llr };
    for step in 0..steps {
        next.fill(f32::NEG_INFINITY);
        let (l0, l1) = (llrs[2 * step], llrs[2 * step + 1]);
        let inputs: &[bool] = if step < count {
            &[false, true]
        } else {
            &[false]
        };
        for (state, &cost) in metric.iter().enumerate() {
            if cost == f32::NEG_INFINITY {
                continue;
            }
            for &bit in inputs {
                let (a, b) = outputs(state, bit);
                let candidate = cost + sign(a, l0) + sign(b, l1);
                let to = next_state(state, bit);
                if candidate > next[to] {
                    next[to] = candidate;
                    from[step * STATES + to] = (bit, state as u8);
                }
            }
        }
        core::mem::swap(&mut metric, &mut next);
    }
    let mut bits = vec![false; steps];
    let mut state = 0usize;
    for step in (0..steps).rev() {
        let (bit, previous) = from[step * STATES + state];
        bits[step] = bit;
        state = usize::from(previous);
    }
    bits.truncate(count);
    Ok(bits)
}

#[cfg(test)]
mod tests {
    use super::{decode, encode, hard_llr, TAIL};
    use alloc::vec::Vec;

    #[test]
    fn decodes_clean_and_corrects_errors() {
        let bits: Vec<bool> = (0..32).map(|i| (i * 7 + 3) % 5 < 2).collect();
        let coded = encode(&bits);
        assert_eq!(coded.len(), 2 * (32 + TAIL));
        let mut llrs = hard_llr(&coded, 1.0);
        assert_eq!(decode(&llrs, 32).unwrap(), bits);
        for i in [3, 20, 41, 60] {
            llrs[i] = -llrs[i];
        }
        assert_eq!(decode(&llrs, 32).unwrap(), bits);
    }

    #[test]
    fn an_empty_block_round_trips() {
        let coded = encode(&[]);
        assert_eq!(coded.len(), 2 * TAIL);
        assert_eq!(decode(&hard_llr(&coded, 4.0), 0).unwrap(), []);
    }

    #[test]
    fn impossible_lengths_are_rejected() {
        for count in [usize::MAX, usize::MAX / 2] {
            assert_eq!(decode(&[], count), Err(super::FecError::Length));
        }
    }

    #[test]
    fn a_short_block_is_rejected() {
        assert!(decode(&[1.0, -1.0], 8).is_err());
    }
}
