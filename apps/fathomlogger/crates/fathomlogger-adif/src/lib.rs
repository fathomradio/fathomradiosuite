//! ADIF 3.1.x import and export, and Cabrillo 3.0 and EDI contest logs.
//!
//! Field length is a byte count, which is what ADIF specifies for both ASCII
//! and `I` (IntlString) fields. Text between fields is ignored. Export writes
//! every field it was given, including names that are not in the ADIF specification.

#![forbid(unsafe_code)]

mod cabrillo;
mod cabrillo_read;
mod edi;

use fathomlogger_core::{AdifField, DomainError, Qso, UserDef};
use thiserror::Error;

pub use cabrillo::{category_mode, write_cabrillo, CabrilloLog, LineShape};
pub use cabrillo_read::{read_cabrillo, CabrilloImport};
pub use edi::{band_name, write_edi, EdiLog, EDI_FIELDS};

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

    /// The `USERDEFn` declarations in the header, in file order.
    pub fn user_defs(&self) -> Vec<UserDef> {
        self.header
            .iter()
            .filter_map(UserDef::from_header_field)
            .collect()
    }

    /// A file of `qsos` as FathomLogger exports them: an `ADIF_VER`,
    /// `PROGRAMID` and `PROGRAMVERSION` header and one `USERDEFn` for each of
    /// `user_defs`, numbered from 1, then each contact with the fields it was
    /// stored with.
    pub fn export(qsos: &[Qso], program_version: &str, user_defs: &[UserDef]) -> Self {
        let mut header = vec![
            AdifField::new("ADIF_VER", "3.1.4"),
            AdifField::new("PROGRAMID", "FathomLogger"),
            AdifField::new("PROGRAMVERSION", program_version),
        ];
        header.extend(
            user_defs
                .iter()
                .enumerate()
                .map(|(index, def)| def.to_header_field(index + 1)),
        );
        Self {
            header,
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

/// The text of a file another program wrote, in UTF-8 or the older Windows
/// code page.
pub fn read_text(file: &std::path::Path) -> std::io::Result<String> {
    std::fs::read(file).map(fathom_adif::text)
}

/// The same for an answer from the network.
pub fn text(bytes: Vec<u8>) -> String {
    fathom_adif::text(bytes)
}

pub fn parse(input: &str) -> Result<AdifFile, AdifError> {
    let file = fathom_adif::parse(without_end_mark(input))?;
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

/// LoTW ends its reports with a tag of its own that has no length, which is
/// not ADIF. Only that one is left out, and only at the very end.
fn without_end_mark(input: &str) -> &str {
    const MARK: &str = "<APP_LoTW_EOF>";
    let text = input.trim_end();
    match text.len().checked_sub(MARK.len()) {
        Some(at) if text.get(at..).is_some_and(|e| e.eq_ignore_ascii_case(MARK)) => &text[..at],
        _ => input,
    }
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
    fn the_mark_at_the_end_of_a_lotw_report_is_no_field() {
        let report = format!("{}\n<APP_LoTW_EOF>\n", sample());
        assert_eq!(parse(&report).unwrap(), parse(&sample()).unwrap());
        // Anywhere else it is as wrong as any other field without a length.
        assert!(parse(&format!("<EOH><APP_LoTW_EOF>{}", "<CALL:6>N0CALL<EOR>")).is_err());
        assert!(parse("é<APP_LoTW_EOF>").unwrap().records.is_empty());
    }

    #[test]
    fn export_declares_user_fields_again() {
        let text = "<ADIF_VER:5>3.1.4<USERDEF3:3:N>EPC<USERDEF7:19:E>SweaterSize,{S,M,L}<EOH>\n\
                    <CALL:6>N0CALL<QSO_DATE:8>20261217<TIME_ON:4>1944<BAND:3>20M<MODE:2>CW\
                    <EPC:2>42<SWEATERSIZE:1>M<EOR>\n";
        let parsed = parse(text).unwrap();
        let defs = parsed.user_defs();
        assert_eq!(defs.len(), 2);
        assert_eq!(defs[0].name, "EPC");
        assert_eq!(defs[1].values.as_deref(), Some("{S,M,L}"));

        let qsos = parsed.valid_qsos().unwrap();
        let written = write(&AdifFile::export(&qsos, "0.0.0", &defs));
        assert!(written.contains("<USERDEF1:3:N>EPC"), "{written}");
        assert!(
            written.contains("<USERDEF2:19:E>SWEATERSIZE,{S,M,L}"),
            "{written}"
        );
        let again = parse(&written).unwrap();
        assert_eq!(again.user_defs(), defs);
        assert!(again.records[0]
            .iter()
            .any(|field| field.name == "SWEATERSIZE" && field.value == "M"));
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
