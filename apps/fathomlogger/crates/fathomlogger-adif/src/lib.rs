//! ADIF 3.1.x import and export, and Cabrillo 3.0 contest logs.
//!
//! Field length is a byte count, which is what ADIF specifies for both ASCII
//! and `I` (IntlString) fields. Text between fields is ignored. Export writes
//! every field it was given, including names that are not in the ADIF specification.

#![forbid(unsafe_code)]

mod cabrillo;

use fathomlogger_core::{AdifField, DomainError, Qso};
use thiserror::Error;

pub use cabrillo::{write_cabrillo, CabrilloLog};

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum AdifError {
    #[error("unterminated ADIF field at byte {0}")]
    Unterminated(usize),
    #[error("bad ADIF field name at byte {0}")]
    Name(usize),
    #[error("bad ADIF length at byte {0}")]
    Length(usize),
    #[error("ADIF field `{name}` is not valid UTF-8")]
    Utf8 { name: String },
    #[error("record is missing <EOR>")]
    MissingEor,
    #[error(transparent)]
    Domain(#[from] DomainError),
}

/// An ADIF file. Header fields are everything before `<EOH>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdifFile {
    pub header: Vec<AdifField>,
    pub records: Vec<Vec<AdifField>>,
}

impl AdifFile {
    pub fn qsos(&self) -> Result<Vec<Qso>, AdifError> {
        self.records
            .iter()
            .map(|fields| Qso::from_fields(fields).map_err(AdifError::from))
            .collect()
    }
}

pub fn parse(input: &str) -> Result<AdifFile, AdifError> {
    let bytes = input.as_bytes();
    let mut i = 0;
    let mut header = Vec::new();
    let mut current = Vec::new();
    let mut records = Vec::new();
    let mut saw_eoh = false;
    while let Some(marker) = next_marker(bytes, &mut i)? {
        match marker {
            Marker::Field(field) if !saw_eoh => header.push(field),
            Marker::Field(field) => current.push(field),
            Marker::Eoh => {
                if saw_eoh {
                    return Err(AdifError::Unterminated(i));
                }
                saw_eoh = true;
            }
            Marker::Eor => {
                if saw_eoh {
                    records.push(std::mem::take(&mut current));
                } else {
                    records.push(std::mem::take(&mut header));
                    saw_eoh = true;
                }
            }
        }
    }
    if !current.is_empty() || (!saw_eoh && !header.is_empty()) {
        return Err(AdifError::MissingEor);
    }
    Ok(AdifFile { header, records })
}

pub fn write(file: &AdifFile) -> String {
    let mut out = String::new();
    for field in &file.header {
        push_field(&mut out, field);
    }
    out.push_str("<EOH>\n");
    for record in &file.records {
        for field in record {
            push_field(&mut out, field);
        }
        out.push_str("<EOR>\n");
    }
    out
}

enum Marker {
    Field(AdifField),
    Eoh,
    Eor,
}

fn next_marker(bytes: &[u8], i: &mut usize) -> Result<Option<Marker>, AdifError> {
    while *i < bytes.len() && bytes[*i] != b'<' {
        *i += 1;
    }
    if *i >= bytes.len() {
        return Ok(None);
    }
    let start = *i;
    *i += 1;
    let name_at = *i;
    while *i < bytes.len() && bytes[*i] != b':' && bytes[*i] != b'>' {
        *i += 1;
    }
    if *i >= bytes.len() {
        return Err(AdifError::Unterminated(start));
    }
    let name = std::str::from_utf8(&bytes[name_at..*i])
        .map_err(|_| AdifError::Name(start))?
        .trim()
        .to_ascii_uppercase();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(AdifError::Name(start));
    }
    if bytes[*i] == b'>' {
        *i += 1;
        return match name.as_str() {
            "EOH" => Ok(Some(Marker::Eoh)),
            "EOR" => Ok(Some(Marker::Eor)),
            _ => Err(AdifError::Name(start)),
        };
    }
    *i += 1;
    let len_at = *i;
    while *i < bytes.len() && bytes[*i].is_ascii_digit() {
        *i += 1;
    }
    if *i == len_at || *i >= bytes.len() {
        return Err(AdifError::Length(start));
    }
    let length: usize = std::str::from_utf8(&bytes[len_at..*i])
        .ok()
        .and_then(|text| text.parse().ok())
        .ok_or(AdifError::Length(start))?;
    let type_indicator = if bytes[*i] == b':' {
        *i += 1;
        let type_at = *i;
        while *i < bytes.len() && bytes[*i] != b'>' {
            *i += 1;
        }
        if *i >= bytes.len() {
            return Err(AdifError::Unterminated(start));
        }
        let text = std::str::from_utf8(&bytes[type_at..*i])
            .map_err(|_| AdifError::Name(start))?
            .trim()
            .to_string();
        if text.is_empty() {
            None
        } else {
            Some(text)
        }
    } else if bytes[*i] == b'>' {
        None
    } else {
        return Err(AdifError::Length(start));
    };
    *i += 1;
    let end = i.checked_add(length).ok_or(AdifError::Length(start))?;
    if end > bytes.len() {
        return Err(AdifError::Unterminated(start));
    }
    let value = std::str::from_utf8(&bytes[*i..end])
        .map_err(|_| AdifError::Utf8 { name: name.clone() })?
        .to_string();
    *i = end;
    Ok(Some(Marker::Field(AdifField {
        name,
        type_indicator,
        value,
    })))
}

fn push_field(out: &mut String, field: &AdifField) {
    out.push('<');
    out.push_str(&field.name);
    out.push(':');
    out.push_str(&field.value.len().to_string());
    if let Some(kind) = &field.type_indicator {
        out.push(':');
        out.push_str(kind);
    }
    out.push('>');
    out.push_str(&field.value);
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathomlogger_core::app_field;

    fn sample() -> String {
        format!(
            "Exported for a test\n<ADIF_VER:5>3.1.4<PROGRAMID:12>FATHOMLOGGER<EOH>\n\
             <CALL:6>N0CALL<QSO_DATE:8:D>20261217<TIME_ON:4:T>1944<BAND:3>20M<MODE:2>CW\
             <FREQ:8:N>14.02500<GRIDSQUARE:4>FN31<COMMENT:11>ridge trail\
             <{app}:5:I>caf\u{e9}<USER_TAG:5>ridge<EOR>\n",
            app = app_field("note")
        )
    }

    #[test]
    fn round_trip_keeps_header_app_and_user_fields() {
        let parsed = parse(&sample()).unwrap();
        assert_eq!(parsed.header.len(), 2);
        assert_eq!(parsed.header[1].value, "FATHOMLOGGER");
        assert_eq!(parsed.records.len(), 1);
        let note = parsed.records[0]
            .iter()
            .find(|field| field.name == "APP_FATHOMLOGGER_NOTE")
            .unwrap();
        assert_eq!(note.value, "café");
        assert_eq!(note.type_indicator.as_deref(), Some("I"));
        let again = parse(&write(&parsed)).unwrap();
        assert_eq!(again, parsed);

        let qso = parsed.qsos().unwrap().pop().unwrap();
        assert_eq!(qso.call.as_str(), "N0CALL");
        assert_eq!(qso.freq_hz, Some(14_025_000));
        let exported = qso.to_fields();
        assert!(exported
            .iter()
            .any(|field| field.name == "APP_FATHOMLOGGER_NOTE" && field.value == "café"));
        assert_eq!(
            exported
                .iter()
                .find(|field| field.name == "FREQ")
                .unwrap()
                .value,
            "14.02500"
        );
    }
}
