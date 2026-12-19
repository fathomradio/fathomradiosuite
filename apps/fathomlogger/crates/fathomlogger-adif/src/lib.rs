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
    #[error(transparent)]
    Codec(#[from] fathom_adif::AdifError),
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
    /// Every record as a validated contact, or the problem with each record
    /// that is not one (`record N: reason`, counted from 1). An import uses
    /// this so one bad record leaves the logbook as it was.
    pub fn valid_qsos(&self) -> Result<Vec<Qso>, Vec<String>> {
        let mut qsos = Vec::with_capacity(self.records.len());
        let mut errors = Vec::new();
        for (index, fields) in self.records.iter().enumerate() {
            match Qso::from_fields(fields).and_then(|qso| qso.validate().map(|()| qso)) {
                Ok(qso) => qsos.push(qso),
                Err(err) => errors.push(format!("record {}: {err}", index + 1)),
            }
        }
        if errors.is_empty() {
            Ok(qsos)
        } else {
            Err(errors)
        }
    }

    /// A file of `qsos` as FathomLogger exports them: an `ADIF_VER`,
    /// `PROGRAMID` and `PROGRAMVERSION` header, then each contact with the
    /// fields it was stored with.
    pub fn export(qsos: &[Qso], program_version: &str) -> Self {
        Self {
            header: vec![
                AdifField::new("ADIF_VER", "3.1.4"),
                AdifField::new("PROGRAMID", "FathomLogger"),
                AdifField::new("PROGRAMVERSION", program_version),
            ],
            records: qsos.iter().map(Qso::to_fields).collect(),
        }
    }

    pub fn qsos(&self) -> Result<Vec<Qso>, AdifError> {
        self.records
            .iter()
            .map(|fields| Qso::from_fields(fields).map_err(AdifError::from))
            .collect()
    }
}

pub fn parse(input: &str) -> Result<AdifFile, AdifError> {
    let file = fathom_adif::parse(input)?;
    let convert = |fields: Vec<fathom_adif::Field>| {
        fields
            .into_iter()
            .map(|f| AdifField {
                name: f.name,
                value: f.value,
                type_indicator: f.type_indicator,
            })
            .collect()
    };
    Ok(AdifFile {
        header: convert(file.header),
        records: file.records.into_iter().map(convert).collect(),
    })
}

pub fn write(file: &AdifFile) -> String {
    let convert = |fields: &Vec<AdifField>| {
        fields
            .iter()
            .map(|f| fathom_adif::Field {
                name: f.name.clone(),
                value: f.value.clone(),
                type_indicator: f.type_indicator.clone(),
            })
            .collect()
    };
    fathom_adif::write(&fathom_adif::AdifFile {
        header: convert(&file.header),
        records: file.records.iter().map(convert).collect(),
    })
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
