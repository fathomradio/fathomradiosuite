//! Saved messages with fields to fill in.
//!
//! `{call}` in a macro is replaced when the operator uses it. Filling one in
//! only makes text. Sending it is a separate operator action.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Fields that stay the same from contact to contact, and can be saved.
pub const STATION_FIELDS: [&str; 4] = ["mycall", "mygrid", "myname", "myexchange"];
/// Fields that belong to one contact. They are never saved, so one contact's
/// details cannot be sent to the next.
pub const CONTACT_FIELDS: [&str; 4] = ["call", "grid", "name", "report"];
/// UTC as four digits, filled in by the app.
pub const TIME_FIELD: &str = "time";

/// A macro could not be saved or filled in.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum MacroError {
    #[error("there is no macro {0}")]
    Unknown(String),
    #[error(
        "{{{0}}} is not a field; use mycall, mygrid, myname, myexchange, call, grid, name, report or time"
    )]
    Field(String),
    #[error("{0} is not a saved station field; use mycall, mygrid, myname or myexchange")]
    Station(String),
    #[error("a {{ has no matching }}")]
    Brace,
    #[error("{{{0}}} has no value")]
    Missing(String),
    #[error("a macro needs a name and a text")]
    Empty,
}

/// Saved macros and the station's own fields.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Macros {
    pub station: BTreeMap<String, String>,
    pub texts: BTreeMap<String, String>,
}

impl Macros {
    /// Save `text` as `name`, replacing what had that name.
    ///
    /// # Errors
    ///
    /// Something is empty, or `text` names a field that does not exist.
    pub fn save(&mut self, name: &str, text: &str) -> Result<(), MacroError> {
        if name.trim().is_empty() || text.trim().is_empty() {
            return Err(MacroError::Empty);
        }
        parts(text)?;
        self.texts.insert(name.into(), text.into());
        Ok(())
    }

    /// Save a station field.
    ///
    /// # Errors
    ///
    /// `field` is not one of [`STATION_FIELDS`], or `value` is empty.
    pub fn set(&mut self, field: &str, value: &str) -> Result<(), MacroError> {
        if !STATION_FIELDS.contains(&field) {
            return Err(MacroError::Station(field.into()));
        }
        if value.trim().is_empty() {
            return Err(MacroError::Empty);
        }
        self.station.insert(field.into(), value.trim().into());
        Ok(())
    }

    /// Macro `name` with every field filled in from `given`, then from the
    /// saved station fields. `utc_minutes` is minutes since midnight UTC.
    ///
    /// # Errors
    ///
    /// There is no such macro, or a field has no value. Nothing is sent with
    /// a hole in it.
    pub fn fill(
        &self,
        name: &str,
        given: &BTreeMap<String, String>,
        utc_minutes: u32,
    ) -> Result<String, MacroError> {
        for field in given.keys() {
            known(field)?;
        }
        let text = self
            .texts
            .get(name)
            .ok_or_else(|| MacroError::Unknown(name.into()))?;
        let mut out = String::new();
        for part in parts(text)? {
            match part {
                Part::Text(text) => out.push_str(text),
                Part::Field(TIME_FIELD) if !given.contains_key(TIME_FIELD) => {
                    let minutes = utc_minutes % (24 * 60);
                    out.push_str(&format!("{:02}{:02}", minutes / 60, minutes % 60));
                }
                Part::Field(field) => {
                    let value = given
                        .get(field)
                        .or_else(|| self.station.get(field))
                        .map(|value| value.trim())
                        .filter(|value| !value.is_empty())
                        .ok_or_else(|| MacroError::Missing(field.into()))?;
                    out.push_str(value);
                }
            }
        }
        Ok(out)
    }
}

enum Part<'a> {
    Text(&'a str),
    Field(&'a str),
}

fn known(field: &str) -> Result<(), MacroError> {
    if STATION_FIELDS.contains(&field) || CONTACT_FIELDS.contains(&field) || field == TIME_FIELD {
        Ok(())
    } else {
        Err(MacroError::Field(field.into()))
    }
}

fn parts(text: &str) -> Result<Vec<Part<'_>>, MacroError> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        let (field, after) = after.split_once('}').ok_or(MacroError::Brace)?;
        known(field)?;
        out.extend([Part::Text(before), Part::Field(field)]);
        rest = after;
    }
    out.push(Part::Text(rest));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn given(fields: &[(&str, &str)]) -> BTreeMap<String, String> {
        fields
            .iter()
            .map(|(field, value)| ((*field).into(), (*value).into()))
            .collect()
    }

    #[test]
    fn fields_are_filled_from_the_contact_the_station_and_the_clock() {
        let mut macros = Macros::default();
        macros.set("mycall", "N0CALL").unwrap();
        let text = "{call} DE {mycall} UR {report} {report} AT {time}Z {mycall} K";
        macros.save("report", text).unwrap();
        let contact = given(&[("call", "N0CALL"), ("report", " 599 ")]);
        assert_eq!(
            macros.fill("report", &contact, 7 * 60 + 5).unwrap(),
            "N0CALL DE N0CALL UR 599 599 AT 0705Z N0CALL K"
        );
        // The contact is not remembered.
        assert_eq!(
            macros.fill("report", &given(&[("call", "N0CALL")]), 0),
            Err(MacroError::Missing("report".into()))
        );
    }

    #[test]
    fn a_macro_with_a_hole_or_a_wrong_field_is_refused() {
        let mut macros = Macros::default();
        macros.save("cq", "CQ DE {mycall}").unwrap();
        let none = BTreeMap::new();
        let missing = Err(MacroError::Missing("mycall".into()));
        assert_eq!(macros.fill("cq", &none, 0), missing);
        assert_eq!(macros.fill("cq", &given(&[("mycall", " ")]), 0), missing);
        assert_eq!(
            macros.fill("73", &none, 0),
            Err(MacroError::Unknown("73".into()))
        );
        assert_eq!(
            macros.fill("cq", &given(&[("rst", "599")]), 0),
            Err(MacroError::Field("rst".into()))
        );
        assert_eq!(
            macros.save("a", "{rst}"),
            Err(MacroError::Field("rst".into()))
        );
        assert_eq!(macros.save("a", "{call"), Err(MacroError::Brace));
        assert_eq!(macros.save("a", " "), Err(MacroError::Empty));
        assert_eq!(
            macros.set("report", "599"),
            Err(MacroError::Station("report".into()))
        );
        assert_eq!(macros.texts.len(), 1);
    }

    #[test]
    fn a_value_is_never_read_as_a_field() {
        let mut macros = Macros::default();
        macros.save("name", "HI {name}").unwrap();
        let odd = given(&[("name", "{mycall}")]);
        assert_eq!(macros.fill("name", &odd, 0).unwrap(), "HI {mycall}");
    }
}
