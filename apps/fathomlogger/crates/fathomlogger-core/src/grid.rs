use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::DomainError;

/// A 4- or 6-character Maidenhead locator. One with more characters is cut to
/// the subsquare it lies in.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Grid(String);

impl Grid {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let mut s = raw.trim().to_ascii_uppercase();
        if finer(&s) {
            s.truncate(6);
        }
        if maidenhead(&s) {
            Ok(Self(s))
        } else {
            Err(DomainError::Grid(raw.trim().to_string()))
        }
    }

    /// The subsquare that holds a point, in degrees north and east.
    pub fn at(lat: f64, lon: f64) -> Option<Self> {
        if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
            return None;
        }
        // The pole and the date line belong to the last square before them.
        let (x, y) = (
            ((lon + 180.0) * 12.0).floor().clamp(0.0, 4319.0) as u32,
            ((lat + 90.0) * 24.0).floor().clamp(0.0, 4319.0) as u32,
        );
        let letter = |n: u32| char::from(b'A' + n as u8);
        let digit = |n: u32| char::from(b'0' + n as u8);
        let text: String = [
            letter(x / 240),
            letter(y / 240),
            digit(x / 24 % 10),
            digit(y / 24 % 10),
            letter(x % 24),
            letter(y % 24),
        ]
        .iter()
        .collect();
        Self::parse(&text).ok()
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The 4-character square used by VUCC.
    pub fn square(&self) -> &str {
        &self.0[..4]
    }

    /// Degrees north and east of the middle of the square or subsquare.
    pub fn centre(&self) -> (f64, f64) {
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
        km_between(self.centre(), other.centre())
    }
}

/// The mean radius of the Earth.
pub const EARTH_KM: f64 = 6371.0;

/// The great circle between two points in degrees north and east, on a round
/// Earth.
pub fn km_between(from: (f64, f64), to: (f64, f64)) -> f64 {
    let radians = |(lat, lon): (f64, f64)| (lat.to_radians(), lon.to_radians());
    let ((lat1, lon1), (lat2, lon2)) = (radians(from), radians(to));
    let half = |a: f64, b: f64| ((b - a) / 2.0).sin().powi(2);
    let h = half(lat1, lat2) + lat1.cos() * lat2.cos() * half(lon1, lon2);
    2.0 * EARTH_KM * h.sqrt().min(1.0).asin()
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

/// Whether `s` goes on after the subsquare as a locator does: a pair of digits,
/// then perhaps a pair of letters.
fn finer(s: &str) -> bool {
    let b = s.as_bytes();
    s.is_ascii()
        && matches!(b.len(), 8 | 10)
        && b[6..8].iter().all(u8::is_ascii_digit)
        && b[8..].iter().all(|c| (b'A'..=b'X').contains(c))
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
        for finer in ["FN31pr12", "FN31pr12ab"] {
            assert_eq!(Grid::parse(finer).unwrap().as_str(), "FN31PR");
        }
        for bad in [
            "FN31pr1",
            "FN31prab",
            "FN31pr12zz",
            "FN31zz12",
            "FN31p\u{e9}1",
        ] {
            assert!(Grid::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_point_has_a_subsquare_and_its_middle_leads_back() {
        for (lat, lon, grid) in [
            (41.5, -72.5, "FN31SM"),
            (-33.9, 18.4, "JF96EC"),
            (90.0, 180.0, "RR99XX"),
            (-90.0, -180.0, "AA00AA"),
        ] {
            let found = Grid::at(lat, lon).unwrap();
            assert_eq!(found.as_str(), grid);
            let (lat, lon) = found.centre();
            assert_eq!(Grid::at(lat, lon), Some(found));
        }
        assert_eq!(Grid::at(91.0, 0.0), None);
        assert_eq!(Grid::at(f64::NAN, 0.0), None);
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
