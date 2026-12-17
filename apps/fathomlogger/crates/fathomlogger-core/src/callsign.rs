use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::DomainError;

/// An amateur callsign, stored uppercase, including a portable designator such as `K1AMXT/P`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Callsign(String);

impl Callsign {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let s = raw.trim().to_ascii_uppercase();
        if (3..=20).contains(&s.len()) && plausible(&s) {
            Ok(Self(s))
        } else {
            Err(DomainError::Callsign(raw.trim().to_string()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Callsign {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for Callsign {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Callsign {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

/// A call is one to three slash-separated parts. At least one part has a digit and a letter.
fn plausible(call: &str) -> bool {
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
    parts.iter().any(|part| {
        (3..=10).contains(&part.len())
            && part.chars().any(|c| c.is_ascii_digit())
            && part.chars().any(|c| c.is_ascii_alphabetic())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_the_fictional_set_and_a_portable() {
        for call in [
            "N0CALL", "k1abc", "K1AMXT", "W1AMXY", "K1AMXT/P", "K1AMXT/7",
        ] {
            assert!(Callsign::parse(call).is_ok(), "{call}");
        }
    }

    #[test]
    fn rejects_words_and_empty() {
        for call in ["", "HELLO", "12345", "AB", "K1AMXT/P/Q/1"] {
            assert!(Callsign::parse(call).is_err(), "{call}");
        }
    }
}
