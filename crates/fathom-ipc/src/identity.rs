// SPDX-License-Identifier: GPL-2.0-or-later

//! Whose station this is, as the operator wrote it on the station panel.

use serde::{Deserialize, Serialize};

/// The operator's callsign, grid square, height, units and theme. An empty text or `None`
/// was not given. API 1.28.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StationIdentity {
    /// The station's callsign, in capital letters.
    pub call: String,
    /// A Maidenhead locator of four or six characters, such as `FN31pr`.
    pub grid: String,
    /// Height of the ground above mean sea level, in meters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height_m: Option<f64>,
    /// `metric` or `imperial`, from API 1.43.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub units: String,
    /// The look of the apps, by its name in `@fathom/theme`, from API 1.43.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub theme: String,
}

impl std::fmt::Debug for StationIdentity {
    // A log that prints an event does not tell who the operator is.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("StationIdentity(hidden)")
    }
}

impl StationIdentity {
    /// Nothing was given.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.call.is_empty()
            && self.grid.is_empty()
            && self.height_m.is_none()
            && self.units.is_empty()
            && self.theme.is_empty()
    }

    /// The same in its usual form, or what is wrong with it.
    ///
    /// # Errors
    ///
    /// The callsign, the grid or the height makes no sense.
    pub fn checked(self) -> Result<Self, String> {
        let call = self.call.trim().to_ascii_uppercase();
        if !call.is_empty() && !plausible(&call) {
            return Err("that is not a callsign".into());
        }
        let grid = if self.grid.trim().is_empty() {
            String::new()
        } else {
            locator(self.grid.trim()).ok_or("a grid square looks like FN31 or FN31pr")?
        };
        // The Dead Sea's shore, and above any mountain.
        if self
            .height_m
            .is_some_and(|m| !(-450.0..=9000.0).contains(&m))
        {
            return Err("the height is between -450 and 9000 meters".into());
        }
        if !["", "metric", "imperial"].contains(&self.units.as_str()) {
            return Err("the units are metric or imperial".into());
        }
        // An app that does not know a theme keeps its own.
        let named = self
            .theme
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b == b'-');
        if !named || self.theme.len() > 24 {
            return Err("that is not a theme".into());
        }
        Ok(Self {
            call,
            grid,
            height_m: self.height_m,
            units: self.units,
            theme: self.theme,
        })
    }
}

/// Letters, digits and strokes, with at least one of each of the first two.
fn plausible(call: &str) -> bool {
    (3..=16).contains(&call.len())
        && call.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'/')
        && call.bytes().any(|b| b.is_ascii_digit())
        && call.bytes().any(|b| b.is_ascii_alphabetic())
        && !call.starts_with('/')
        && !call.ends_with('/')
}

fn locator(text: &str) -> Option<String> {
    let b = text.as_bytes();
    let field = |b: u8| (b'A'..=b'R').contains(&b.to_ascii_uppercase());
    let fine = |b: u8| (b'a'..=b'x').contains(&b.to_ascii_lowercase());
    let good = matches!(b.len(), 4 | 6)
        && b[..2].iter().all(|b| field(*b))
        && b[2..4].iter().all(u8::is_ascii_digit)
        && b[4..].iter().all(|b| fine(*b));
    good.then(|| text[..4].to_ascii_uppercase() + &text[4..].to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(call: &str, grid: &str, height_m: Option<f64>) -> Result<StationIdentity, String> {
        StationIdentity {
            call: call.into(),
            grid: grid.into(),
            height_m,
            ..StationIdentity::default()
        }
        .checked()
    }

    #[test]
    fn it_takes_its_usual_form() {
        let mine = of(" n0call/p", "fn31PR ", Some(-3.5)).unwrap();
        assert_eq!((&*mine.call, &*mine.grid), ("N0CALL/P", "FN31pr"));
        assert_eq!(of("", "fn31", None).unwrap().grid, "FN31");
        assert!(of("", " ", None).unwrap().is_empty());
        assert_eq!(format!("{mine:?}"), "StationIdentity(hidden)");
    }

    #[test]
    fn units_and_theme_are_names() {
        let look = |units: &str, theme: &str| {
            StationIdentity {
                units: units.into(),
                theme: theme.into(),
                ..StationIdentity::default()
            }
            .checked()
        };
        assert!(!look("", "night").unwrap().is_empty());
        assert!(!look("imperial", "").unwrap().is_empty());
        assert!(look("feet", "").is_err() && look("", "Night, red").is_err());
    }

    #[test]
    fn what_makes_no_sense_is_refused() {
        for (call, grid, height) in [
            ("NOBODY", "", None),
            ("12345", "", None),
            ("N0 CALL", "", None),
            ("/N0CALL", "", None),
            ("", "FN3", None),
            ("", "FN31p", None),
            ("", "SN31", None),
            ("", "FN31yy", None),
            ("", "éN31", None),
            ("", "", Some(f64::NAN)),
            ("", "", Some(9001.0)),
        ] {
            assert!(of(call, grid, height).is_err(), "{call} {grid} {height:?}");
        }
    }
}
