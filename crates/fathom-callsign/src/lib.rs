// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! Callsign normalization, DXCC lookup from a `cty.dat` or
//! `cty.csv` file, and a
//! loader for a Super Check Partial `Master.scp` the operator supplies.
//!
//! Neither file is downloaded or shipped. Tests use short fixtures
//! written for this crate.

mod cty;
mod master;

pub use cty::{country_part, mobile, Cty, CtyError, Dxcc, Mobile};
pub use master::MasterScp;

use thiserror::Error;

/// An amateur callsign, stored uppercase, including a portable designator such as `K1AMXT/P`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Callsign(String);

/// `raw` is not a plausible callsign.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[error("not a callsign: {0}")]
pub struct CallsignError(pub String);

impl Callsign {
    /// Trim and uppercase `raw`, and accept it when it looks like a callsign.
    ///
    /// # Errors
    ///
    /// [`CallsignError`] when `raw` is empty, too long, or not a callsign.
    pub fn parse(raw: &str) -> Result<Self, CallsignError> {
        let normalized = normalize(raw);
        if is_plausible(&normalized) {
            Ok(Self(normalized))
        } else {
            Err(CallsignError(raw.trim().to_string()))
        }
    }

    /// The stored text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Callsign {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Trim, drop interior spaces, and uppercase.
#[must_use]
pub fn normalize(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<String>()
        .to_ascii_uppercase()
}

/// A call is one to three slash-separated parts. At least one part has a digit and a letter.
#[must_use]
pub fn is_plausible(call: &str) -> bool {
    let parts: Vec<&str> = call.split('/').collect();
    if parts.is_empty() || parts.len() > 3 || parts.iter().any(|part| part.is_empty()) {
        return false;
    }
    if !parts
        .iter()
        .all(|part| part.chars().all(|c| c.is_ascii_alphanumeric()))
    {
        return false;
    }
    if !(3..=20).contains(&call.len()) {
        return false;
    }
    parts.iter().any(|part| {
        (2..=10).contains(&part.len())
            && part.chars().any(|c| c.is_ascii_digit())
            && part.chars().any(|c| c.is_ascii_alphabetic())
    })
}

/// The home call inside a portable form: `K1AMXT` in `DL/K1AMXT` and in `K1AMXT/P`.
///
/// A prefix can look like a call, as in `VP2E/K1AMXT`. The longer one is the
/// call, and the later one when they are as long as each other.
#[must_use]
pub fn base_call(call: &str) -> &str {
    let longest = |full: bool| {
        call.split('/')
            .filter(|part| looks_like_home(part))
            .filter(|part| !full || part.ends_with(|c: char| c.is_ascii_alphabetic()))
            .max_by_key(|part| part.len())
    };
    longest(true).or_else(|| longest(false)).unwrap_or(call)
}

fn looks_like_home(part: &str) -> bool {
    (3..=10).contains(&part.len())
        && part.chars().any(|c| c.is_ascii_digit())
        && part.chars().any(|c| c.is_ascii_alphabetic())
        && part.chars().all(|c| c.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_the_fictional_set_and_a_portable() {
        for call in [
            "N0CALL", "k1abc", "K1AMXT", "W1AMXY", "K1AMXT/P", "K1AMXT/7",
        ] {
            let parsed = Callsign::parse(call).unwrap();
            assert_eq!(parsed.as_str(), normalize(call));
        }
    }

    #[test]
    fn rejects_words_and_empty() {
        for call in ["", "HELLO", "12345", "AB", "K1AMXT/P/Q/1"] {
            assert!(Callsign::parse(call).is_err(), "{call}");
        }
    }

    #[test]
    fn base_call_drops_the_portable_part() {
        assert_eq!(base_call("DL/K1AMXT"), "K1AMXT");
        assert_eq!(base_call("K1AMXT/KH6"), "K1AMXT");
        assert_eq!(base_call("K1AMXT/P"), "K1AMXT");
        assert_eq!(base_call("KH6/K1AMXT"), "K1AMXT");
        assert_eq!(base_call("VP2E/K1AMXT/P"), "K1AMXT");
        assert_eq!(base_call("VP2E/K1AB"), "K1AB");
    }
}
