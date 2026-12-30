// SPDX-License-Identifier: GPL-2.0-or-later

//! Errors from the FEC blocks.

use core::fmt;

/// Something the caller passed does not fit the code or interleaver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FecError {
    /// A buffer has the wrong length. `expected` is the length needed.
    Length {
        /// Length the call needs.
        expected: usize,
        /// Length it was given.
        actual: usize,
    },
    /// An interleaver needs at least one codeword of at least one bit.
    EmptyInterleaver,
    /// A code has at most [`crate::ldpc::MAX_INCREMENTS`] increments of
    /// extra parity, numbered from 1.
    Increments {
        /// Increment, or number of increments, asked for.
        requested: usize,
    },
}

impl fmt::Display for FecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Length { expected, actual } => {
                write!(f, "buffer holds {actual} items, expected {expected}")
            }
            Self::EmptyInterleaver => f.write_str("interleaver needs a non-empty frame"),
            Self::Increments { requested } => write!(
                f,
                "increment {requested} is out of range; codes have at most {} increments",
                crate::ldpc::MAX_INCREMENTS
            ),
        }
    }
}

pub(crate) fn check_len(actual: usize, expected: usize) -> Result<(), FecError> {
    if actual == expected {
        Ok(())
    } else {
        Err(FecError::Length { expected, actual })
    }
}
