// SPDX-License-Identifier: GPL-2.0-or-later

//! Seeded pseudo-random numbers for the simulator.
//!
//! The generator is a 64-bit xorshift. It is fast and repeatable, which is
//! what a simulator needs. It is not suitable for anything that must be
//! unpredictable.

use std::f64::consts::TAU;

use crate::complex::Complex;

/// Repeatable pseudo-random source. The state is never zero.
#[derive(Clone, Debug)]
pub(crate) struct Rng {
    state: u64,
}

impl Rng {
    /// Start a generator. Returns `None` for a zero seed.
    pub(crate) fn new(seed: u64) -> Option<Self> {
        if seed == 0 {
            None
        } else {
            Some(Self { state: seed })
        }
    }

    pub(crate) fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    /// Uniform draw on (0, 1].
    pub(crate) fn next_unit_open(&mut self) -> f64 {
        let bits = self.next_u64() >> 11;
        (bits as f64 + 1.0) / ((1u64 << 53) as f64)
    }

    /// Fair coin.
    pub(crate) fn next_bool(&mut self) -> bool {
        self.next_u64() >> 63 == 1
    }

    /// Standard normal draw (mean 0, variance 1).
    pub(crate) fn next_standard_normal(&mut self) -> f64 {
        let u1 = self.next_unit_open();
        let u2 = self.next_unit_open();
        let magnitude = (-2.0 * u1.ln()).sqrt();
        magnitude * (u2 * TAU).cos()
    }

    /// Circular complex normal draw with `E[|z|^2] = 1`.
    pub(crate) fn next_complex_normal(&mut self) -> Complex {
        let u1 = self.next_unit_open();
        let u2 = self.next_unit_open();
        let magnitude = (-u1.ln()).sqrt();
        let (sin, cos) = (u2 * TAU).sin_cos();
        Complex::new(magnitude * cos, magnitude * sin)
    }
}

/// Derive an independent, non-zero seed for one part of the simulator
/// from a master seed and a stream number.
pub(crate) fn derive_seed(master: u64, stream: u64) -> u64 {
    let mut z = master ^ stream.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    if z == 0 {
        1
    } else {
        z
    }
}

#[cfg(test)]
mod tests {
    use super::{derive_seed, Rng};

    #[test]
    fn zero_seed_is_rejected() {
        assert!(Rng::new(0).is_none());
    }

    #[test]
    fn complex_normal_has_unit_power() {
        let mut rng = Rng::new(0x1234_5678).expect("rng");
        let n = 200_000;
        let power = (0..n)
            .map(|_| rng.next_complex_normal().norm_sqr())
            .sum::<f64>()
            / n as f64;
        assert!((power - 1.0).abs() < 0.02, "power {power}");
    }

    #[test]
    fn derived_seeds_differ_by_stream() {
        let a = derive_seed(7, 1);
        let b = derive_seed(7, 2);
        let c = derive_seed(8, 1);
        assert!(a != b && a != c && b != c);
        assert_ne!(a, 0);
    }
}
