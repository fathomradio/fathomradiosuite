use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::DomainError;

/// An amateur callsign, stored uppercase, including a portable designator such as `K1AMXT/P`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Callsign(String);

/// Real calls without a figure. `RAEM` is the memorial station of Ernst
/// Krenkel, which is on the air in the RAEM contest.
const WITHOUT_FIGURE: &[&str] = &["RAEM"];

impl Callsign {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let s = raw.trim().to_ascii_uppercase();
        let known = WITHOUT_FIGURE.contains(&s.as_str());
        if known || ((3..=20).contains(&s.len()) && fathom_callsign::is_plausible(&s)) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_the_fictional_set_and_a_portable() {
        for call in [
            "N0CALL", "k1abc", "K1AMXT", "W1AMXY", "K1AMXT/P", "K1AMXT/7", "raem",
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
