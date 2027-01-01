use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::DomainError;

/// A Parks on the Air reference such as `US-9998`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ParkRef(String);

impl ParkRef {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let s = raw.trim().to_ascii_uppercase();
        if park_shape(&s) {
            Ok(Self(s))
        } else {
            Err(DomainError::Park(raw.trim().to_string()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ParkRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for ParkRef {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ParkRef {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

/// Split a POTA `SIG_INFO` or `MY_SIG_INFO` list (`US-9998,US-9999`). ADIF
/// lets a park in several states say which one, as in `US-9998@US-NH`. The
/// park is the same.
pub fn parse_park_list(raw: &str) -> Result<Vec<ParkRef>, DomainError> {
    let refs: Vec<ParkRef> = raw
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| ParkRef::parse(part.split_once('@').map_or(part, |(park, _)| park)))
        .collect::<Result<_, _>>()?;
    if refs.is_empty() {
        return Err(DomainError::Park(raw.trim().to_string()));
    }
    Ok(refs)
}

/// A Summits on the Air reference such as `W1/XX-001`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SummitRef(String);

impl SummitRef {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let s = raw.trim().to_ascii_uppercase();
        if summit_shape(&s) {
            Ok(Self(s))
        } else {
            Err(DomainError::Summit(raw.trim().to_string()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for SummitRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A World Wide Flora and Fauna reference such as `KFF-9998`: the program's
/// letters or digits, `FF`, and four digits.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FloraRef(String);

impl FloraRef {
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim().to_ascii_uppercase();
        let (prefix, number) = s.split_once('-')?;
        // `FF-9998` alone would be a park.
        let country = prefix.strip_suffix("FF")?;
        let shape = (1..=4).contains(&country.len())
            && country.chars().all(|c| c.is_ascii_alphanumeric())
            && number.len() == 4
            && number.chars().all(|c| c.is_ascii_digit());
        shape.then_some(Self(s))
    }

    /// Every reference in a list with commas. None when one is not.
    pub fn list(raw: &str) -> Option<Vec<Self>> {
        let parts = raw.split(',').map(str::trim).filter(|p| !p.is_empty());
        let all = parts.map(Self::parse).collect::<Option<Vec<_>>>()?;
        (!all.is_empty()).then_some(all)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// IOTA reference shape `NA-999`.
pub fn iota_ok(raw: &str) -> bool {
    let s = raw.trim().as_bytes();
    s.len() == 6
        && s[0].is_ascii_alphabetic()
        && s[1].is_ascii_alphabetic()
        && s[2] == b'-'
        && s[3].is_ascii_digit()
        && s[4].is_ascii_digit()
        && s[5].is_ascii_digit()
}

fn park_shape(s: &str) -> bool {
    let Some((prefix, number)) = s.split_once('-') else {
        return false;
    };
    (1..=2).contains(&prefix.len())
        && prefix.chars().all(|c| c.is_ascii_alphabetic())
        && (4..=5).contains(&number.len())
        && number.chars().all(|c| c.is_ascii_digit())
}

fn summit_shape(s: &str) -> bool {
    let Some((association, rest)) = s.split_once('/') else {
        return false;
    };
    let Some((region, number)) = rest.split_once('-') else {
        return false;
    };
    (1..=3).contains(&association.len())
        && association.chars().all(|c| c.is_ascii_alphanumeric())
        && region.len() == 2
        && region.chars().all(|c| c.is_ascii_alphabetic())
        && number.len() == 3
        && number.chars().all(|c| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flora_reference_is_no_park() {
        for good in ["kff-9998", "DLFF-9999", "9AFF-9998", "VKFF-9999"] {
            assert!(FloraRef::parse(good).is_some(), "{good}");
            assert!(ParkRef::parse(good).is_err(), "{good}");
        }
        for bad in ["FF-9998", "KFF-998", "KFF-99999", "US-9998", "KFF9998", ""] {
            assert!(FloraRef::parse(bad).is_none(), "{bad}");
        }
        assert_eq!(FloraRef::list("KFF-9998, KFF-9999").unwrap().len(), 2);
        assert!(FloraRef::list("KFF-9998,US-9998").is_none());
        assert!(FloraRef::list(" , ").is_none());
    }

    #[test]
    fn pota_two_fer_list() {
        let parks = parse_park_list("us-9998, US-9999").unwrap();
        assert_eq!(parks[0].as_str(), "US-9998");
        assert_eq!(parks[1].as_str(), "US-9999");
        assert!(ParkRef::parse("PARK").is_err());
    }

    #[test]
    fn sota_and_iota_shapes() {
        assert_eq!(SummitRef::parse("w1/xx-001").unwrap().as_str(), "W1/XX-001");
        assert!(SummitRef::parse("W1-XX-001").is_err());
        assert!(iota_ok("NA-999"));
        assert!(!iota_ok("N-999"));
    }
}
