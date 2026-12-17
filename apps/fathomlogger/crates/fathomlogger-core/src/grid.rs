use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::DomainError;

/// A 4- or 6-character Maidenhead locator.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Grid(String);

impl Grid {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let s = raw.trim().to_ascii_uppercase();
        if maidenhead(&s) {
            Ok(Self(s))
        } else {
            Err(DomainError::Grid(raw.trim().to_string()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The 4-character square used by VUCC.
    pub fn square(&self) -> &str {
        &self.0[..4]
    }
}

impl std::fmt::Display for Grid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for Grid {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Grid {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

fn maidenhead(s: &str) -> bool {
    let b = s.as_bytes();
    let field = |c: u8| (b'A'..=b'R').contains(&c);
    let sub = |c: u8| (b'A'..=b'X').contains(&c);
    match b.len() {
        4 => field(b[0]) && field(b[1]) && b[2].is_ascii_digit() && b[3].is_ascii_digit(),
        6 => {
            field(b[0])
                && field(b[1])
                && b[2].is_ascii_digit()
                && b[3].is_ascii_digit()
                && sub(b[4])
                && sub(b[5])
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_field_and_subsquare() {
        assert_eq!(Grid::parse("fn31").unwrap().as_str(), "FN31");
        assert_eq!(Grid::parse("FN31pr").unwrap().square(), "FN31");
    }

    #[test]
    fn rejects_a_short_or_out_of_range_locator() {
        assert!(Grid::parse("FN").is_err());
        assert!(Grid::parse("ZZ31").is_err());
        assert!(Grid::parse("FN31ZZ").is_err());
    }
}
