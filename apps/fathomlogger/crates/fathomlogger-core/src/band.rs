use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::DomainError;

/// An amateur band, stored as the ADIF band token (`20M`, `70CM`).
///
/// Ranges are the union of the common regional allocations so a logged QSO is not
/// rejected for being legal in another ITU region. They are not a transmitting check.
/// Bands order by frequency.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Band {
    M160,
    M80,
    M60,
    M40,
    M30,
    M20,
    M17,
    M15,
    M12,
    M10,
    M6,
    M2,
    M1_25,
    Cm70,
    Cm33,
    Cm23,
}

impl Band {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let token = raw.trim().to_ascii_uppercase();
        Self::from_token(&token).ok_or(DomainError::Band(raw.trim().to_string()))
    }

    pub fn as_adif(self) -> &'static str {
        match self {
            Self::M160 => "160M",
            Self::M80 => "80M",
            Self::M60 => "60M",
            Self::M40 => "40M",
            Self::M30 => "30M",
            Self::M20 => "20M",
            Self::M17 => "17M",
            Self::M15 => "15M",
            Self::M12 => "12M",
            Self::M10 => "10M",
            Self::M6 => "6M",
            Self::M2 => "2M",
            Self::M1_25 => "1.25M",
            Self::Cm70 => "70CM",
            Self::Cm33 => "33CM",
            Self::Cm23 => "23CM",
        }
    }

    pub fn contains_hz(self, hz: u64) -> bool {
        let (low, high) = self.range_hz();
        (low..=high).contains(&hz)
    }

    /// Every band, lowest first.
    pub const ALL: [Band; 16] = ALL;

    pub fn from_hz(hz: u64) -> Option<Self> {
        ALL.into_iter().find(|band| band.contains_hz(hz))
    }

    /// Cabrillo frequency column, in kilohertz, at the bottom of the band.
    pub fn cabrillo_khz(self) -> u64 {
        self.range_hz().0 / 1000
    }

    pub fn range_hz(self) -> (u64, u64) {
        match self {
            Self::M160 => (1_800_000, 2_000_000),
            Self::M80 => (3_500_000, 4_000_000),
            Self::M60 => (5_330_000, 5_407_000),
            Self::M40 => (7_000_000, 7_300_000),
            Self::M30 => (10_100_000, 10_150_000),
            Self::M20 => (14_000_000, 14_350_000),
            Self::M17 => (18_068_000, 18_168_000),
            Self::M15 => (21_000_000, 21_450_000),
            Self::M12 => (24_890_000, 24_990_000),
            Self::M10 => (28_000_000, 29_700_000),
            Self::M6 => (50_000_000, 54_000_000),
            Self::M2 => (144_000_000, 148_000_000),
            Self::M1_25 => (220_000_000, 225_000_000),
            Self::Cm70 => (420_000_000, 450_000_000),
            Self::Cm33 => (902_000_000, 928_000_000),
            Self::Cm23 => (1_240_000_000, 1_300_000_000),
        }
    }

    fn from_token(token: &str) -> Option<Self> {
        Some(match token {
            "160M" => Self::M160,
            "80M" => Self::M80,
            "60M" => Self::M60,
            "40M" => Self::M40,
            "30M" => Self::M30,
            "20M" => Self::M20,
            "17M" => Self::M17,
            "15M" => Self::M15,
            "12M" => Self::M12,
            "10M" => Self::M10,
            "6M" => Self::M6,
            "2M" => Self::M2,
            "1.25M" => Self::M1_25,
            "70CM" => Self::Cm70,
            "33CM" => Self::Cm33,
            "23CM" => Self::Cm23,
            _ => return None,
        })
    }
}

const ALL: [Band; 16] = [
    Band::M160,
    Band::M80,
    Band::M60,
    Band::M40,
    Band::M30,
    Band::M20,
    Band::M17,
    Band::M15,
    Band::M12,
    Band::M10,
    Band::M6,
    Band::M2,
    Band::M1_25,
    Band::Cm70,
    Band::Cm33,
    Band::Cm23,
];

impl Serialize for Band {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_adif())
    }
}

impl<'de> Deserialize<'de> for Band {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twenty_meters_contains_the_cw_segment() {
        assert!(Band::M20.contains_hz(14_025_000));
        assert_eq!(Band::from_hz(14_025_000), Some(Band::M20));
        assert!(!Band::M20.contains_hz(7_074_000));
    }

    #[test]
    fn every_band_reads_back_by_name_and_by_frequency_in_order() {
        for band in Band::ALL {
            assert_eq!(Band::parse(band.as_adif()), Ok(band));
            assert_eq!(Band::from_hz(band.range_hz().0), Some(band));
        }
        assert!(Band::ALL
            .windows(2)
            .all(|w| w[0] < w[1] && w[0].range_hz().1 < w[1].range_hz().0));
        assert_eq!(Band::from_hz(1_296_100_000), Some(Band::Cm23));
    }
}
