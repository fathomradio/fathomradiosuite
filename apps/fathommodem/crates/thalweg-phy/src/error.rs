// SPDX-License-Identifier: GPL-2.0-or-later

//! Errors returned by the physical layer.

use core::fmt;

/// Reason a frame could not be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhyError {
    /// A header field is out of range, or the header names another
    /// profile.
    BadHeader,
    /// The payload does not have the length the header gives.
    PayloadLength,
}

impl fmt::Display for PhyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadHeader => f.write_str("frame header is out of range for this profile"),
            Self::PayloadLength => f.write_str("payload length does not match the frame header"),
        }
    }
}
