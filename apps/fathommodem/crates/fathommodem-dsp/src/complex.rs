// SPDX-License-Identifier: GPL-2.0-or-later

//! Single-precision complex numbers for baseband samples.

use core::ops::{Add, AddAssign, Mul, MulAssign, Neg, Sub, SubAssign};

/// Complex number with `f32` parts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Complex32 {
    /// Real part.
    pub re: f32,
    /// Imaginary part.
    pub im: f32,
}

impl Complex32 {
    /// Zero.
    pub const ZERO: Self = Self { re: 0.0, im: 0.0 };
    /// One.
    pub const ONE: Self = Self { re: 1.0, im: 0.0 };
    /// The imaginary unit.
    pub const J: Self = Self { re: 0.0, im: 1.0 };

    /// Build from real and imaginary parts.
    #[must_use]
    pub const fn new(re: f32, im: f32) -> Self {
        Self { re, im }
    }

    /// Unit phasor `exp(j * angle)`, with `angle` in radians.
    #[must_use]
    pub fn from_angle(angle: f32) -> Self {
        let (sin, cos) = libm::sincosf(angle);
        Self { re: cos, im: sin }
    }

    /// Complex conjugate.
    #[must_use]
    pub const fn conj(self) -> Self {
        Self {
            re: self.re,
            im: -self.im,
        }
    }

    /// Squared magnitude.
    #[must_use]
    pub fn norm_sqr(self) -> f32 {
        self.re * self.re + self.im * self.im
    }

    /// Magnitude.
    #[must_use]
    pub fn abs(self) -> f32 {
        libm::hypotf(self.re, self.im)
    }

    /// Phase angle in radians, in `-pi..=pi`.
    #[must_use]
    pub fn arg(self) -> f32 {
        libm::atan2f(self.im, self.re)
    }

    /// Multiply by a real scale factor.
    #[must_use]
    pub fn scale(self, factor: f32) -> Self {
        Self {
            re: self.re * factor,
            im: self.im * factor,
        }
    }

    /// Multiply by `j`, a quarter turn counter-clockwise.
    #[must_use]
    pub const fn mul_j(self) -> Self {
        Self {
            re: -self.im,
            im: self.re,
        }
    }
}

impl Add for Complex32 {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self::new(self.re + rhs.re, self.im + rhs.im)
    }
}

impl AddAssign for Complex32 {
    fn add_assign(&mut self, rhs: Self) {
        self.re += rhs.re;
        self.im += rhs.im;
    }
}

impl Sub for Complex32 {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.re - rhs.re, self.im - rhs.im)
    }
}

impl SubAssign for Complex32 {
    fn sub_assign(&mut self, rhs: Self) {
        self.re -= rhs.re;
        self.im -= rhs.im;
    }
}

impl Mul for Complex32 {
    type Output = Self;
    fn mul(self, rhs: Self) -> Self {
        Self::new(
            self.re * rhs.re - self.im * rhs.im,
            self.re * rhs.im + self.im * rhs.re,
        )
    }
}

impl MulAssign for Complex32 {
    fn mul_assign(&mut self, rhs: Self) {
        *self = *self * rhs;
    }
}

impl Mul<f32> for Complex32 {
    type Output = Self;
    fn mul(self, rhs: f32) -> Self {
        self.scale(rhs)
    }
}

impl Neg for Complex32 {
    type Output = Self;
    fn neg(self) -> Self {
        Self::new(-self.re, -self.im)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiplication_adds_angles() {
        let a = Complex32::from_angle(0.4);
        let b = Complex32::from_angle(1.1);
        let c = a * b;
        assert!((c.arg() - 1.5).abs() < 1e-6);
        assert!((c.abs() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn conj_and_mul_j() {
        let z = Complex32::new(3.0, -4.0);
        assert_eq!(z.conj(), Complex32::new(3.0, 4.0));
        assert_eq!(z.mul_j(), z * Complex32::J);
        assert!((z.abs() - 5.0).abs() < 1e-6);
        assert_eq!(z.norm_sqr(), 25.0);
    }
}
