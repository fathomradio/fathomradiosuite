// SPDX-License-Identifier: GPL-2.0-or-later

//! Rate 1/2 convolutional code for the frame header.
//!
//! Constraint length 7, generator polynomials 171 and 133 (octal). The
//! encoder starts in the zero state and is flushed back to it with six
//! zero bits, so the decoder knows both ends of the trellis. Decoding is
//! soft-decision maximum likelihood over the whole block.

pub(crate) use fathom_fec::{decode, encode, TAIL};

#[cfg(test)]
mod tests {
    use super::{decode, encode, TAIL};

    #[test]
    fn header_generator_order_is_stable() {
        let coded = encode(&[true, false, true, true]);
        let wire: Vec<_> = coded.into_iter().map(u8::from).collect();
        assert_eq!(
            wire,
            [1, 1, 1, 0, 0, 0, 1, 0, 0, 1, 0, 1, 0, 0, 0, 1, 1, 0, 1, 1]
        );
    }

    #[test]
    fn decodes_clean_and_corrects_errors() {
        let bits: Vec<bool> = (0..32).map(|i| (i * 7 + 3) % 5 < 2).collect();
        let coded = encode(&bits);
        assert_eq!(coded.len(), 2 * (32 + TAIL));
        let mut llrs: Vec<f32> = coded.iter().map(|&b| if b { -1.0 } else { 1.0 }).collect();
        assert_eq!(decode(&llrs, 32).unwrap(), bits);
        // Flip a few spread-out coded bits.
        for i in [3, 20, 41, 60] {
            llrs[i] = -llrs[i];
        }
        assert_eq!(decode(&llrs, 32).unwrap(), bits);
    }
}
