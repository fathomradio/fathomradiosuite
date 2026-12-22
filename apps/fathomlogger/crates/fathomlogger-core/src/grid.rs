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

    /// Degrees north and east of the middle of the square or subsquare.
    fn centre(&self) -> (f64, f64) {
        let b = self.0.as_bytes();
        let at = |i: usize, first: u8| f64::from(b[i] - first);
        let mut lon = at(0, b'A') * 20.0 + at(2, b'0') * 2.0 - 180.0;
        let mut lat = at(1, b'A') * 10.0 + at(3, b'0') - 90.0;
        if b.len() == 6 {
            lon += (at(4, b'A') + 0.5) / 12.0;
            lat += (at(5, b'A') + 0.5) / 24.0;
        } else {
            lon += 1.0;
            lat += 0.5;
        }
        (lat, lon)
    }

    /// The great circle between the middles of two grids, on a round Earth.
    pub fn km_to(&self, other: &Self) -> f64 {
        let radians = |(lat, lon): (f64, f64)| (lat.to_radians(), lon.to_radians());
        let ((lat1, lon1), (lat2, lon2)) = (radians(self.centre()), radians(other.centre()));
        let half = |a: f64, b: f64| ((b - a) / 2.0).sin().powi(2);
        let h = half(lat1, lat2) + lat1.cos() * lat2.cos() * half(lon1, lon2);
        2.0 * 6371.0 * h.sqrt().min(1.0).asin()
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

    #[test]
    fn distances_run_between_the_middles() {
        let km = |a: &str, b: &str| Grid::parse(a).unwrap().km_to(&Grid::parse(b).unwrap());
        assert_eq!(km("FN31", "FN31"), 0.0);
        // One square north is one degree, and east is two degrees of longitude.
        assert!((km("FN31", "FN32") - 111.195).abs() < 0.01);
        assert!((km("JJ00", "JJ10") - 222.38).abs() < 0.05);
        assert!((km("JJ00", "FN31") - km("FN31", "JJ00")).abs() < 1e-6);
        // Opposite sides of the Earth, and a subsquare near its square's middle.
        assert!((km("JJ00", "AI09") - 20015.09).abs() < 0.1);
        assert!(km("FN31", "FN31LM") < 5.0);
    }
}
