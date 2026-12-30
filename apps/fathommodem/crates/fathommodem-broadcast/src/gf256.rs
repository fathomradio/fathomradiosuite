// SPDX-License-Identifier: GPL-2.0-or-later

//! Arithmetic in GF(256).
//!
//! The field is GF(2)[x] modulo x^8 + x^4 + x^3 + x^2 + 1 (0x11D), with
//! x as the generator. Addition is exclusive or. Multiplication uses a
//! full 64 KiB product table built at compile time, so the row
//! operations of the fountain decoder are one table lookup per byte.
//!
//! The field and its polynomial are part of the on-air format.

/// The reduction polynomial, with the x^8 term.
const POLY: u16 = 0x11D;

/// `EXP[i]` is x^i, for `i` in `0..510`, so a sum of two logarithms
/// needs no reduction.
const EXP: [u8; 510] = {
    let mut table = [0u8; 510];
    let mut value: u16 = 1;
    let mut i = 0;
    while i < 510 {
        table[i] = value as u8;
        value <<= 1;
        if value & 0x100 != 0 {
            value ^= POLY;
        }
        i += 1;
    }
    table
};

/// `LOG[a]` is the power of x equal to `a`. `LOG[0]` is unused.
const LOG: [u16; 256] = {
    let mut table = [0u16; 256];
    let mut i = 0;
    while i < 255 {
        table[EXP[i] as usize] = i as u16;
        i += 1;
    }
    table
};

/// `MUL[a][b]` is the product of `a` and `b`.
static MUL: [[u8; 256]; 256] = {
    let mut table = [[0u8; 256]; 256];
    let mut a = 1;
    while a < 256 {
        let mut b = 1;
        while b < 256 {
            table[a][b] = EXP[(LOG[a] + LOG[b]) as usize];
            b += 1;
        }
        a += 1;
    }
    table
};

/// Product of `a` and `b`.
#[inline]
#[must_use]
pub fn mul(a: u8, b: u8) -> u8 {
    MUL[usize::from(a)][usize::from(b)]
}

/// Multiplicative inverse of `a`.
///
/// # Panics
///
/// If `a` is zero.
#[must_use]
pub fn inv(a: u8) -> u8 {
    assert!(a != 0, "zero has no inverse");
    EXP[usize::from(255 - LOG[usize::from(a)])]
}

/// `dst += c * src`, element by element. The slices must be the same
/// length.
#[inline]
pub fn mul_add(dst: &mut [u8], src: &[u8], c: u8) {
    debug_assert_eq!(dst.len(), src.len());
    match c {
        0 => {}
        1 => {
            for (d, &s) in dst.iter_mut().zip(src) {
                *d ^= s;
            }
        }
        _ => {
            let row = &MUL[usize::from(c)];
            for (d, &s) in dst.iter_mut().zip(src) {
                *d ^= row[usize::from(s)];
            }
        }
    }
}

/// `data *= c`, element by element.
#[inline]
pub fn scale(data: &mut [u8], c: u8) {
    if c != 1 {
        let row = &MUL[usize::from(c)];
        for d in data.iter_mut() {
            *d = row[usize::from(*d)];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{inv, mul, mul_add, scale, EXP, LOG};

    /// Carry-less multiply and reduce, bit by bit.
    fn slow_mul(a: u8, b: u8) -> u8 {
        let (mut a, mut b, mut p) = (u16::from(a), b, 0u16);
        while b != 0 {
            if b & 1 != 0 {
                p ^= a;
            }
            a <<= 1;
            if a & 0x100 != 0 {
                a ^= 0x11D;
            }
            b >>= 1;
        }
        p as u8
    }

    #[test]
    fn table_matches_the_definition() {
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                assert_eq!(mul(a, b), slow_mul(a, b), "{a} * {b}");
            }
        }
    }

    #[test]
    fn x_generates_the_whole_group() {
        let mut seen = [false; 256];
        for &value in &EXP[..255] {
            assert!(!seen[usize::from(value)]);
            seen[usize::from(value)] = true;
        }
        assert!(!seen[0]);
        assert_eq!(LOG[1], 0);
        assert_eq!(EXP[255], 1);
    }

    #[test]
    fn every_nonzero_element_has_an_inverse() {
        for a in 1..=255u8 {
            assert_eq!(mul(a, inv(a)), 1, "{a}");
        }
    }

    #[test]
    fn row_operations_match_scalar_ones() {
        let src: Vec<u8> = (0..=255).collect();
        for c in [0u8, 1, 2, 29, 255] {
            let mut dst: Vec<u8> = (0..=255u8).rev().collect();
            let want: Vec<u8> = dst.iter().zip(&src).map(|(&d, &s)| d ^ mul(c, s)).collect();
            mul_add(&mut dst, &src, c);
            assert_eq!(dst, want);

            let mut scaled = src.clone();
            scale(&mut scaled, c);
            let want: Vec<u8> = src.iter().map(|&s| mul(c, s)).collect();
            assert_eq!(scaled, want);
        }
    }
}
