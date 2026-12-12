// SPDX-License-Identifier: GPL-2.0-or-later

//! Errors returned when building DSP blocks.

use core::fmt;

/// Reason a DSP block could not be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DspError {
    /// A transform length was zero or not a power of two.
    InvalidLength(usize),
    /// A sample rate was zero.
    InvalidRate,
    /// A frequency was outside the range the block accepts.
    InvalidFrequency,
}

impl fmt::Display for DspError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLength(n) => write!(f, "length {n} is not a supported power of two"),
            Self::InvalidRate => f.write_str("sample rate must be greater than zero"),
            Self::InvalidFrequency => f.write_str("frequency is out of range"),
        }
    }
}
