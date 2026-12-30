// SPDX-License-Identifier: GPL-2.0-or-later

//! The two laws of ITU-T Recommendation G.711, which put a sample in 8 bits
//! with finer steps for quiet sound.
//!
//! Written from tables 1a to 2b. Both laws have segments of 16 even steps, and
//! the steps double from one segment to the next.

/// Full scale of the uniform code that each law maps to: 13 bits and 14 bits.
const A_FULL: f32 = 4_096.0;
const U_FULL: f32 = 8_192.0;
/// Added to a value of the µ-law, it makes every segment begin at a power of 2.
const U_SHIFT: u32 = 33;

/// The size in steps of the uniform code. Rust makes 0 of NaN, and holds what
/// is too loud.
fn size(value: f32, full: f32, most: u32) -> u32 {
    ((value.abs() * full) as u32).min(most)
}

/// The sign bit. It is set for positive values.
fn sign(value: f32) -> u8 {
    if value < 0.0 {
        0
    } else {
        0x80
    }
}

fn signed(octet: u8, size: u32, full: f32) -> f32 {
    let value = size as f32 / full;
    if octet & 0x80 == 0 {
        -value
    } else {
        value
    }
}

#[must_use]
pub fn to_a(value: f32) -> u8 {
    let size = size(value, A_FULL, 4_095);
    // The number of the decision value below, column 4 of the table.
    let n = if size < 64 {
        size / 2
    } else {
        let segment = size.ilog2() - 5;
        16 * segment + (size >> (segment + 1))
    };
    // The even bits are inverted.
    (sign(value) | n as u8) ^ 0x55
}

#[must_use]
pub fn from_a(octet: u8) -> f32 {
    let octet = octet ^ 0x55;
    let (segment, step) = (u32::from(octet >> 4 & 7), u32::from(octet & 15));
    let size = match segment {
        0 => 2 * step + 1,
        _ => (2 * step + 33) << (segment - 1),
    };
    signed(octet, size, A_FULL)
}

#[must_use]
pub fn to_u(value: f32) -> u8 {
    let size = size(value, U_FULL, 8_158) + U_SHIFT;
    let segment = size.ilog2() - 5;
    let n = 16 * segment + (size >> (segment + 1)) - 16;
    sign(value) | (127 - n as u8)
}

#[must_use]
pub fn from_u(octet: u8) -> f32 {
    let n = 127 - (octet & 0x7F);
    let (segment, step) = (u32::from(n >> 4), u32::from(n & 15));
    let size = ((2 * step + 33) << segment) - U_SHIFT;
    signed(octet, size, U_FULL)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (character signal, decision value below, quantized value) at both ends
    /// of each segment, as printed in columns 5 to 7 of tables 1a and 2a.
    const A: [(u8, u32, u32); 9] = [
        (0b1000_0000, 0, 1),
        (0b1010_0000, 64, 66),
        (0b1011_0000, 128, 132),
        (0b1100_0000, 256, 264),
        (0b1101_0000, 512, 528),
        (0b1110_0000, 1_024, 1_056),
        (0b1111_0000, 2_048, 2_112),
        (0b1111_1111, 3_968, 4_032),
        (0b1001_1111, 62, 63),
    ];
    const U: [(u8, u32, u32); 10] = [
        (0b1111_1111, 0, 0),
        (0b1111_1110, 1, 2),
        (0b1110_1111, 31, 33),
        (0b1101_1111, 95, 99),
        (0b1100_1111, 223, 231),
        (0b1011_1111, 479, 495),
        (0b1010_1111, 991, 1_023),
        (0b1001_1111, 2_015, 2_079),
        (0b1000_1111, 4_063, 4_191),
        (0b1000_0000, 7_903, 8_031),
    ];

    #[test]
    fn the_values_are_those_of_the_tables() {
        for (signal, decision, value) in A {
            let (decision, value) = (decision as f32 / A_FULL, value as f32 / A_FULL);
            assert_eq!(from_a(signal ^ 0x55), value, "{signal:08b}");
            assert_eq!(from_a(signal ^ 0x55 ^ 0x80), -value);
            assert_eq!(to_a(decision) ^ 0x55, signal);
            assert_eq!(to_a(value) ^ 0x55, signal);
        }
        for (signal, decision, value) in U {
            let (decision, value) = (decision as f32 / U_FULL, value as f32 / U_FULL);
            assert_eq!(from_u(signal), value, "{signal:08b}");
            assert_eq!(from_u(signal ^ 0x80), -value);
            assert_eq!(to_u(decision), signal);
            assert_eq!(to_u(value), signal);
        }
    }

    #[test]
    fn every_octet_comes_back_and_louder_is_never_quieter() {
        for (to, from, first) in [
            (to_a as fn(f32) -> u8, from_a as fn(u8) -> f32, 0xD5),
            (to_u, from_u, 0xFF),
        ] {
            for octet in 0..=255 {
                // The µ-law has two zeros, and only one has a sign to read.
                if from(octet) != 0.0 {
                    assert_eq!(to(from(octet)), octet);
                }
            }
            let mut last = -2.0;
            for i in -40_000..=40_000 {
                let value = i as f32 / 32_768.0;
                let back = from(to(value));
                assert!(back >= last, "{value}");
                last = back;
                // Half of the widest step, or of the step at this level.
                let held = value.clamp(-1.0, 1.0);
                assert!(
                    (back - held).abs() <= held.abs() / 32.0 + 0.000_5,
                    "{value}"
                );
            }
            assert_eq!(to(f32::NAN) | 0x80, first);
        }
    }

    /// Tables 5 and 6: a tone of 1 kHz at 0 dBm0, where full scale is 3.14
    /// dBm0 with the A-law and 3.17 dBm0 with the µ-law.
    #[test]
    fn the_test_tone_has_the_level_of_the_standard() {
        let a = [0x34, 0x21, 0x21, 0x34, 0xB4, 0xA1, 0xA1, 0xB4];
        let u = [0x1E, 0x0B, 0x0B, 0x1E, 0x9E, 0x8B, 0x8B, 0x9E];
        // `most` is the level of a full tone in hundredths of a dBm0.
        let level = |values: [f32; 8], most: i16| {
            let mean = values.iter().map(|v| v * v).sum::<f32>() / 8.0;
            10.0 * (2.0 * mean).log10() + f32::from(most) / 100.0
        };
        assert!(level(a.map(from_a), 314).abs() < 0.03);
        let scale = 20.0 * (U_FULL / 8_159.0).log10();
        assert!((level(u.map(from_u), 317) + scale).abs() < 0.03);
    }
}
