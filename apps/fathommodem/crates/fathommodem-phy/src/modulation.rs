// SPDX-License-Identifier: GPL-2.0-or-later

//! Carrier modulations: BPSK and Gray-coded square QAM.
//!
//! QAM points carry their first half of bits on the in-phase axis and the
//! second half on the quadrature axis, most significant first, with a
//! Gray code along each axis. Every constellation has unit mean energy.
//! A 0 bit maps to the positive BPSK point, and soft values are
//! log-likelihood ratios, positive for a 0 bit.

use fathommodem_dsp::Complex32;

/// Modulation of the payload carriers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Modulation {
    /// One bit per carrier.
    Bpsk,
    /// Two bits per carrier.
    Qpsk,
    /// Four bits per carrier.
    Qam16,
    /// Six bits per carrier.
    Qam64,
}

/// Largest number of levels on one axis.
const MAX_LEVELS: usize = 8;

impl Modulation {
    /// Every modulation, most robust first.
    pub const ALL: [Self; 4] = [Self::Bpsk, Self::Qpsk, Self::Qam16, Self::Qam64];

    /// Bits carried by one carrier in one symbol.
    #[must_use]
    pub const fn bits_per_symbol(self) -> usize {
        match self {
            Self::Bpsk => 1,
            Self::Qpsk => 2,
            Self::Qam16 => 4,
            Self::Qam64 => 6,
        }
    }

    /// Short name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Bpsk => "BPSK",
            Self::Qpsk => "QPSK",
            Self::Qam16 => "16-QAM",
            Self::Qam64 => "64-QAM",
        }
    }

    pub(crate) const fn code(self) -> u8 {
        match self {
            Self::Bpsk => 0,
            Self::Qpsk => 1,
            Self::Qam16 => 2,
            Self::Qam64 => 3,
        }
    }

    pub(crate) const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Bpsk),
            1 => Some(Self::Qpsk),
            2 => Some(Self::Qam16),
            3 => Some(Self::Qam64),
            _ => None,
        }
    }

    /// Bits per axis of a square QAM constellation.
    const fn axis_bits(self) -> usize {
        self.bits_per_symbol() / 2
    }

    /// Distance from zero to the nearest level, for unit mean energy.
    fn axis_scale(self) -> f32 {
        match self {
            Self::Bpsk => 1.0,
            // Mean energy of the levels +-1, +-3, ... on two axes is
            // 2 (M^2 - 1) / 3.
            _ => {
                let levels = (1usize << self.axis_bits()) as f32;
                libm::sqrtf(3.0 / (2.0 * (levels * levels - 1.0)))
            }
        }
    }

    /// Map [`Modulation::bits_per_symbol`] bits to a point.
    ///
    /// # Panics
    ///
    /// Panics if `bits` has the wrong length.
    #[must_use]
    pub fn map(self, bits: &[bool]) -> Complex32 {
        assert_eq!(bits.len(), self.bits_per_symbol());
        if self == Self::Bpsk {
            return Complex32::new(if bits[0] { -1.0 } else { 1.0 }, 0.0);
        }
        let m = self.axis_bits();
        let scale = self.axis_scale();
        Complex32::new(axis_level(&bits[..m], scale), axis_level(&bits[m..], scale))
    }

    /// The constellation point whose bits have the signs of `llrs`.
    #[must_use]
    pub fn nearest(self, llrs: &[f32]) -> Complex32 {
        let mut bits = [false; 6];
        let n = self.bits_per_symbol();
        for (b, &l) in bits.iter_mut().zip(llrs) {
            *b = l < 0.0;
        }
        self.map(&bits[..n])
    }

    /// Max-log soft values for the point `z`, already divided by the
    /// channel gain. `precision` is the inverse of the noise variance of
    /// `z`, both axes together. Writes [`Modulation::bits_per_symbol`]
    /// values to `llrs`.
    ///
    /// # Panics
    ///
    /// Panics if `llrs` has the wrong length.
    pub fn demap(self, z: Complex32, precision: f32, llrs: &mut [f32]) {
        assert_eq!(llrs.len(), self.bits_per_symbol());
        if self == Self::Bpsk {
            // ((z + 1)^2 - (z - 1)^2) / (2 sigma^2) with sigma^2 per axis
            // half the total.
            llrs[0] = 4.0 * z.re * precision;
            return;
        }
        let m = self.axis_bits();
        let scale = self.axis_scale();
        let (i_llrs, q_llrs) = llrs.split_at_mut(m);
        axis_llrs(z.re, m, scale, precision, i_llrs);
        axis_llrs(z.im, m, scale, precision, q_llrs);
    }
}

/// Amplitude of the Gray-coded level whose bits are `bits`.
fn axis_level(bits: &[bool], scale: f32) -> f32 {
    let gray = bits
        .iter()
        .fold(0usize, |acc, &b| (acc << 1) | usize::from(b));
    let mut index = gray;
    let mut shift = gray >> 1;
    while shift != 0 {
        index ^= shift;
        shift >>= 1;
    }
    let levels = 1usize << bits.len();
    (2.0 * index as f32 - (levels as f32 - 1.0)) * scale
}

/// Soft values for the bits of one axis.
fn axis_llrs(y: f32, m: usize, scale: f32, precision: f32, out: &mut [f32]) {
    let levels = 1usize << m;
    let mut best = [[f32::INFINITY; 2]; MAX_LEVELS];
    for index in 0..levels {
        let amplitude = (2.0 * index as f32 - (levels as f32 - 1.0)) * scale;
        let d = (y - amplitude) * (y - amplitude);
        let gray = index ^ (index >> 1);
        for (bit, pair) in best.iter_mut().take(m).enumerate() {
            let value = (gray >> (m - 1 - bit)) & 1;
            if d < pair[value] {
                pair[value] = d;
            }
        }
    }
    for (llr, pair) in out.iter_mut().zip(&best) {
        *llr = (pair[1] - pair[0]) * precision;
    }
}

#[cfg(test)]
mod tests {
    use super::Modulation;
    use fathommodem_dsp::Complex32;

    fn bits_of(value: usize, n: usize) -> Vec<bool> {
        (0..n).map(|i| (value >> (n - 1 - i)) & 1 == 1).collect()
    }

    #[test]
    fn constellations_have_unit_energy_and_round_trip() {
        for m in Modulation::ALL {
            let n = m.bits_per_symbol();
            let mut energy = 0.0;
            for value in 0..1usize << n {
                let bits = bits_of(value, n);
                let point = m.map(&bits);
                energy += point.norm_sqr();
                let mut llrs = vec![0.0; n];
                m.demap(point, 10.0, &mut llrs);
                let decided: Vec<bool> = llrs.iter().map(|&l| l < 0.0).collect();
                assert_eq!(decided, bits, "{m:?} {value}");
                assert!(llrs.iter().all(|l| l.abs() > 0.1));
            }
            let mean = energy / (1usize << n) as f32;
            assert!((mean - 1.0).abs() < 1e-5, "{m:?} {mean}");
        }
    }

    #[test]
    fn neighbours_differ_in_one_bit() {
        for m in [Modulation::Qam16, Modulation::Qam64] {
            let n = m.bits_per_symbol();
            let points: Vec<(Complex32, usize)> = (0..1usize << n)
                .map(|v| (m.map(&bits_of(v, n)), v))
                .collect();
            let step = points
                .iter()
                .flat_map(|a| points.iter().map(move |b| (a.0 - b.0).abs()))
                .filter(|&d| d > 1e-6)
                .fold(f32::INFINITY, f32::min);
            for a in &points {
                for b in &points {
                    if ((a.0 - b.0).abs() - step).abs() < 1e-4 {
                        assert_eq!((a.1 ^ b.1).count_ones(), 1);
                    }
                }
            }
        }
    }

    #[test]
    fn soft_values_scale_with_precision() {
        let mut a = [0.0];
        let mut b = [0.0];
        Modulation::Bpsk.demap(Complex32::new(0.5, 0.3), 1.0, &mut a);
        Modulation::Bpsk.demap(Complex32::new(0.5, 0.3), 2.0, &mut b);
        assert!((a[0] - 2.0).abs() < 1e-6);
        assert!((b[0] - 2.0 * a[0]).abs() < 1e-6);
    }
}
