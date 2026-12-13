// SPDX-License-Identifier: GPL-2.0-or-later

//! Rate 1/2 convolutional code for the frame header.
//!
//! Constraint length 7, generator polynomials 171 and 133 (octal). The
//! encoder starts in the zero state and is flushed back to it with six
//! zero bits, so the decoder knows both ends of the trellis. Decoding is
//! soft-decision maximum likelihood over the whole block.

use alloc::vec;
use alloc::vec::Vec;

const K: usize = 7;
const STATES: usize = 1 << (K - 1);
const G0: u32 = 0o171;
const G1: u32 = 0o133;
/// Zero bits that flush the encoder.
pub(crate) const TAIL: usize = K - 1;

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
pub(crate) fn encode(bits: &[bool]) -> Vec<bool> {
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

/// Most likely `count` input bits for the soft values `llrs`, two per
/// input and tail bit, positive for a 0 bit.
pub(crate) fn decode(llrs: &[f32], count: usize) -> Vec<bool> {
    let steps = count + TAIL;
    debug_assert_eq!(llrs.len(), 2 * steps);
    let mut metric = vec![f32::NEG_INFINITY; STATES];
    metric[0] = 0.0;
    // Surviving input bit and previous state for each step and state.
    let mut from = vec![(false, 0u8); steps * STATES];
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
        for (state, &m) in metric.iter().enumerate() {
            if m == f32::NEG_INFINITY {
                continue;
            }
            for &bit in inputs {
                let (a, b) = outputs(state, bit);
                let candidate = m + sign(a, l0) + sign(b, l1);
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
    bits
}

#[cfg(test)]
mod tests {
    use super::{decode, encode, TAIL};

    #[test]
    fn decodes_clean_and_corrects_errors() {
        let bits: Vec<bool> = (0..32).map(|i| (i * 7 + 3) % 5 < 2).collect();
        let coded = encode(&bits);
        assert_eq!(coded.len(), 2 * (32 + TAIL));
        let mut llrs: Vec<f32> = coded.iter().map(|&b| if b { -1.0 } else { 1.0 }).collect();
        assert_eq!(decode(&llrs, 32), bits);
        // Flip a few spread-out coded bits.
        for i in [3, 20, 41, 60] {
            llrs[i] = -llrs[i];
        }
        assert_eq!(decode(&llrs, 32), bits);
    }
}
