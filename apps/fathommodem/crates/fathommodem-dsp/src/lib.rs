// SPDX-License-Identifier: GPL-2.0-or-later

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Baseband numeric helpers for the modem.
//!
//! - [`fft`]: power-of-two complex and real FFTs, and spectrum helpers.
//! - [`window`]: window functions and Kaiser design formulas.
//! - [`fir`]: windowed-sinc lowpass and bandpass design, and a streaming
//!   FIR filter for real or complex samples.
//! - [`resample`]: rational polyphase resampler between audio rates.
//! - [`nco`]: numerically controlled oscillator for mixing and frequency
//!   correction.
//!
//! The crate is `no_std` and needs only `alloc`. Every block is
//! single-threaded and deterministic: the same input gives bit-identical
//! output on a given target. Plans, filters and buffers are allocated when
//! a block is built; processing does not allocate. Hot loops are written
//! so the compiler can vectorise them with the target's SIMD unit.

extern crate alloc;

pub mod complex;
pub mod error;
pub mod fft;
pub mod fir;
pub mod nco;
pub mod resample;
pub mod sample;
pub mod window;

pub use complex::Complex32;
pub use error::DspError;
pub use fft::{Fft, RealFft};
pub use fir::Fir;
pub use nco::Nco;
pub use resample::{Quality, Resampler};
pub use sample::Sample;
pub use window::Window;

#[cfg(test)]
mod tests {
    #[test]
    fn package_name_is_stable() {
        assert_eq!(env!("CARGO_PKG_NAME"), "fathommodem-dsp");
    }
}
