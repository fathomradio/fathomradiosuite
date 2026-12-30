// SPDX-License-Identifier: GPL-2.0-or-later

//! The station's grid square from a GPS receiver, when the operator turned
//! it on with `--gps-grid`.
//!
//! Latitude and longitude come from the NMEA 0183 `GGA` sentence and are
//! turned into a six-character Maidenhead locator, an area of about 5 by
//! 9 km. The coordinates themselves are kept only here, to tell a real move
//! from the noise at the edge of a square.
//!
//! The newest exact position is kept apart, in memory only, for the one
//! place that shows it: the station panel, when the operator presses Show.

use std::time::{Duration, Instant};

/// How long the receiver must stay in another square before it counts.
const SETTLE: Duration = Duration::from_secs(10);
/// How far outside the square it must be, in degrees: about 50 m.
const MARGIN_DEG: f64 = 0.0005;
/// Size of a six-character square, in degrees.
const WIDTH: f64 = 2.0 / 24.0;
const HEIGHT: f64 = 1.0 / 24.0;

/// A position in degrees, or that the receiver has none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fix {
    /// North and east are positive.
    At(f64, f64),
    /// The receiver answers but does not know where it is.
    None,
}

/// Where the receiver is, for the operator's own eyes. Never put it into a
/// report, an event or a log.
#[derive(Clone, Copy, PartialEq, serde::Serialize)]
pub struct Exact {
    pub lat: f64,
    pub lon: f64,
    /// Meters above mean sea level, when the receiver says.
    pub altitude_m: Option<f64>,
}

impl std::fmt::Debug for Exact {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Exact(hidden)")
    }
}

impl Exact {
    /// From the fields of a `GGA` sentence. `None` without a real fix.
    #[must_use]
    pub fn read(fields: &[&str]) -> Option<Self> {
        let Fix::At(lat, lon) = gga(fields)? else {
            return None;
        };
        let altitude_m = fields
            .get(9)
            .filter(|_| fields.get(10) == Some(&"M"))
            .and_then(|text| text.parse::<f64>().ok())
            .filter(|m| m.is_finite());
        Some(Self {
            lat,
            lon,
            altitude_m,
        })
    }

    /// The six-character square it is in.
    #[must_use]
    pub fn grid(&self) -> String {
        name(square(self.lat, self.lon))
    }
}

/// The position in the fields of a `GGA` sentence whose checksum was right.
/// `None` when the fields make no sense.
#[must_use]
pub fn gga(fields: &[&str]) -> Option<Fix> {
    // $xxGGA,time,ddmm.mmm,N,dddmm.mmm,E,quality,...
    match fields.get(6)?.parse::<u8>().ok()? {
        1..=5 | 9 => {}
        // 6 is an estimate, 7 was typed in and 8 is a simulator.
        _ => return Some(Fix::None),
    }
    let lat = degrees(fields.get(2)?, 2, 90.0)?;
    let lon = degrees(fields.get(4)?, 3, 180.0)?;
    let lat = match *fields.get(3)? {
        "N" => lat,
        "S" => -lat,
        _ => return None,
    };
    let lon = match *fields.get(5)? {
        "E" => lon,
        "W" => -lon,
        _ => return None,
    };
    Some(Fix::At(lat, lon))
}

/// `ddmm.mmm` with `digits` digits of degrees.
fn degrees(text: &str, digits: usize, max: f64) -> Option<f64> {
    if !text.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    let whole: f64 = text.get(..digits)?.parse().ok()?;
    let minutes: f64 = text.get(digits..)?.parse().ok()?;
    let value = whole + minutes / 60.0;
    (minutes < 60.0 && value <= max).then_some(value)
}

/// The column and row of the six-character square that holds a position.
fn square(lat: f64, lon: f64) -> (u32, u32) {
    // The pole and the date line belong to the last square.
    let cell = |v: f64, size: f64, count: u32| ((v / size) as u32).min(count - 1);
    (
        cell(lon + 180.0, WIDTH, 18 * 240),
        cell(lat + 90.0, HEIGHT, 18 * 240),
    )
}

fn name((x, y): (u32, u32)) -> String {
    let letter = |first: u8, n: u32| char::from(first + n as u8);
    [
        letter(b'A', x / 240),
        letter(b'A', y / 240),
        letter(b'0', x / 24 % 10),
        letter(b'0', y / 24 % 10),
        letter(b'a', x % 24),
        letter(b'a', y % 24),
    ]
    .iter()
    .collect()
}

/// Which square the station is in.
#[derive(Debug, Default)]
pub struct Place {
    at: Option<(u32, u32)>,
    /// Another square, and since when.
    next: Option<((u32, u32), Instant)>,
    last_fix: Option<Instant>,
}

impl Place {
    /// Take one position that arrived at `now`.
    pub fn observe(&mut self, fix: Fix, now: Instant) {
        let Fix::At(lat, lon) = fix else {
            self.last_fix = None;
            self.next = None;
            return;
        };
        self.last_fix = Some(now);
        let here = square(lat, lon);
        let Some(at) = self.at else {
            self.at = Some(here);
            return;
        };
        if here == at || near(at, lat, lon) {
            self.next = None;
            return;
        }
        match self.next {
            Some((next, since)) if next == here => {
                if now.saturating_duration_since(since) >= SETTLE {
                    self.at = Some(here);
                    self.next = None;
                }
            }
            _ => self.next = Some((here, now)),
        }
    }

    /// The square, and whether the receiver still knows where it is. The
    /// last square stays when the fix is lost.
    #[must_use]
    pub fn grid(&self, now: Instant, stale_after: Duration) -> Option<(String, bool)> {
        let fixed = self
            .last_fix
            .is_some_and(|at| now.saturating_duration_since(at) <= stale_after);
        Some((name(self.at?), fixed))
    }
}

/// Whether a position is in a square or just outside it.
fn near((x, y): (u32, u32), lat: f64, lon: f64) -> bool {
    let west = f64::from(x) * WIDTH - 180.0;
    let south = f64::from(y) * HEIGHT - 90.0;
    (west - MARGIN_DEG..=west + WIDTH + MARGIN_DEG).contains(&lon)
        && (south - MARGIN_DEG..=south + HEIGHT + MARGIN_DEG).contains(&lat)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_exact_position_has_an_altitude_when_given_and_hides_itself() {
        let read = |text: &str| Exact::read(&text.split(',').collect::<Vec<_>>());
        let at = read("GPGGA,140307,0000.500,S,00030.000,W,1,07,1.0,-12.5,M,0.0,M,,").unwrap();
        assert!((at.lat + 0.5 / 60.0).abs() < 1e-9 && (at.lon + 0.5).abs() < 1e-9);
        assert_eq!((at.altitude_m, at.grid().as_str()), (Some(-12.5), "II99sx"));
        assert_eq!(format!("{at:?}"), "Exact(hidden)");
        let at = read("GPGGA,140307,0000.500,N,00000.500,E,1,07,1.0,,,,,,").unwrap();
        assert_eq!(at.altitude_m, None);
        // No fix, and a position that was typed in.
        for quality in [0, 7] {
            let line = format!("GPGGA,140307,0000.500,N,00000.500,E,{quality},07,1.0,1.0,M,,,,");
            assert_eq!(read(&line), None);
        }
    }

    const S: Duration = Duration::from_secs(1);

    fn grid_of(lat: f64, lon: f64) -> String {
        name(square(lat, lon))
    }

    #[test]
    fn a_position_has_its_square() {
        // The middle of FN31pr by its definition: field F N, square 3 1.
        let lon = -180.0 + 5.0 * 20.0 + 3.0 * 2.0 + 15.5 * WIDTH;
        let lat = -90.0 + 13.0 * 10.0 + 1.0 + 17.5 * HEIGHT;
        assert_eq!(grid_of(lat, lon), "FN31pr");
        assert_eq!(grid_of(0.0, 0.0), "JJ00aa");
        assert_eq!(grid_of(-90.0, -180.0), "AA00aa");
        assert_eq!(grid_of(90.0, 180.0), "RR99xx");
    }

    #[test]
    fn only_a_real_fix_is_a_position() {
        let read = |text: &str| gga(&text.split(',').collect::<Vec<_>>());
        assert_eq!(
            read("GPGGA,140307,4130.000,N,07245.000,W,1,07,1.0"),
            Some(Fix::At(41.5, -72.75))
        );
        assert_eq!(
            read("GPGGA,140307,0030.000,S,00015.000,E,2,07,1.0"),
            Some(Fix::At(-0.5, 0.25))
        );
        for quality in ["0", "6", "7", "8"] {
            let line = format!("GPGGA,140307,4130.000,N,07245.000,W,{quality},07,1.0");
            assert_eq!(read(&line), Some(Fix::None));
        }
        assert_eq!(read("GPGGA,140307,,,,,0,00,"), Some(Fix::None));
        for bad in [
            "GPGGA,140307,4160.000,N,07245.000,W,1,07",
            "GPGGA,140307,9130.000,N,07245.000,W,1,07",
            "GPGGA,140307,4130.000,X,07245.000,W,1,07",
            "GPGGA,140307,-130.000,N,07245.000,W,1,07",
            "GPGGA,140307,é130.000,N,07245.000,W,1,07",
            "GPGGA,140307,,,,,1,07",
            "GPGGA,140307",
        ] {
            assert_eq!(read(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_edge_of_a_square_does_not_flicker_and_a_move_counts() {
        let start = Instant::now();
        let mut place = Place::default();
        assert_eq!(place.grid(start, 10 * S), None);
        // JJ00aa ends at 1/24 of a degree north.
        place.observe(Fix::At(HEIGHT - 0.0001, 0.01), start);
        for n in 1..60 {
            let north = if n % 2 == 0 { 0.0002 } else { -0.0002 };
            place.observe(Fix::At(HEIGHT + north, 0.01), start + n * S);
        }
        let now = start + 60 * S;
        assert_eq!(place.grid(now, 10 * S), Some(("JJ00aa".into(), true)));
        // One stray position far away, then back.
        place.observe(Fix::At(20.0, 20.0), now);
        place.observe(Fix::At(0.01, 0.01), now + S);
        place.observe(Fix::At(20.0, 20.0), now + 15 * S);
        assert_eq!(place.grid(now + 15 * S, 10 * S).unwrap().0, "JJ00aa");
        place.observe(Fix::At(0.01, 0.01), now + 16 * S);
        // A real move.
        for n in 0..=10 {
            assert_eq!(place.grid(now + 20 * S, 10 * S).unwrap().0, "JJ00aa");
            place.observe(Fix::At(HEIGHT * 1.5, 0.01), now + (20 + n) * S);
        }
        assert_eq!(place.grid(now + 30 * S, 10 * S).unwrap().0, "JJ00ab");
    }

    #[test]
    fn a_lost_fix_keeps_the_square_and_says_so() {
        let start = Instant::now();
        let mut place = Place::default();
        place.observe(Fix::At(0.01, 0.01), start);
        assert_eq!(
            place.grid(start + 11 * S, 10 * S),
            Some(("JJ00aa".into(), false))
        );
        place.observe(Fix::At(0.01, 0.01), start + 12 * S);
        place.observe(Fix::None, start + 13 * S);
        assert_eq!(
            place.grid(start + 13 * S, 10 * S),
            Some(("JJ00aa".into(), false))
        );
    }
}
