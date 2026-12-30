// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! Base DSP primitives for the Fathom suite.
//!
//! Windows, a power-of-two complex FFT, a real spectrum in decibels, a
//! windowed-sinc FIR, and a linear resampler. Blocks are deterministic:
//! the same input yields the same output. Plans and taps are allocated
//! when a block is built.

mod fft;
mod fir;
mod resample;
mod window;

pub use fft::{spectrum_db, Complex32, Fft};
pub use fir::{lowpass_taps, Fir};
pub use resample::Resampler;
pub use window::{kaiser_beta, kaiser_len, Window};

use thiserror::Error;

/// A DSP block was asked for a length or a rate it cannot use.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DspError {
    /// Length was zero or not a power of two where one is required.
    #[error("length must be a power of two of at least 2")]
    Length,
    /// A cutoff, transition, or sample rate was outside the open range the block accepts.
    #[error("value is outside the range this block accepts")]
    Range,
}
