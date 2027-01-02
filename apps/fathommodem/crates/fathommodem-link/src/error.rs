// SPDX-License-Identifier: GPL-2.0-or-later

//! Link layer errors.

use core::fmt;

/// What went wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkError {
    /// The text is not a valid callsign.
    BadCallsign,
    /// The station is already in a session.
    Busy,
    /// The station is not in a session.
    NotConnected,
    /// The data is longer than a session can carry.
    TooLong,
    /// A setting is out of range.
    BadConfig,
    /// This station does not use on-air version 4.
    NoResume,
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::BadCallsign => {
                "a callsign is 3 to 10 letters, digits and '/', with a letter and a digit"
            }
            Self::Busy => "the station is already in a session",
            Self::NotConnected => "the station is not in a session",
            Self::TooLong => "too much data is waiting to be sent",
            Self::BadConfig => "a link setting is out of range",
            Self::NoResume => "this station does not use resumable sessions",
        })
    }
}
