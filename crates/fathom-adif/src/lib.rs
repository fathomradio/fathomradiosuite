// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! Lossless ADIF 3.1.8 import and export.
//!
//! Field length is a byte count, which is what ADIF specifies. Some programs
//! count characters instead, which is a different number for a name such as
//! `Jürgen`. [`parse`] takes such a length where only that one leads to the next
//! field. Text between fields is ignored. Export writes every field it was given, including names
//! that are not in the ADIF specification, and dual-writes POTA park
//! references: `POTA_REF` with `SIG` / `SIG_INFO`, and `MY_POTA_REF` with
//! `MY_SIG` / `MY_SIG_INFO`.

use thiserror::Error;

/// ADIF version this writer puts in a new header.
pub const ADIF_VERSION: &str = "3.1.8";

/// Program id written when a new file is created here.
pub const PROGRAM_ID: &str = "FATHOM";

/// One ADIF field. `value` is kept as text; its encoded length is its byte length.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// Uppercase field name.
    pub name: String,
    /// The optional type indicator, such as `D`, `T`, `N`, or `I`.
    pub type_indicator: Option<String>,
    /// Field value, unchanged.
    pub value: String,
}

impl Field {
    /// A field with no type indicator.
    #[must_use]
    pub fn new(name: &str, value: impl Into<String>) -> Self {
        Self {
            name: name.to_ascii_uppercase(),
            type_indicator: None,
            value: value.into(),
        }
    }
}

/// An ADIF file. Header fields are everything before `<EOH>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdifFile {
    /// Fields before `<EOH>`.
    pub header: Vec<Field>,
    /// One vector per `<EOR>` record.
    pub records: Vec<Vec<Field>>,
}

/// The text was not a complete ADIF file.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum AdifError {
    /// A `<` was never closed.
    #[error("unterminated ADIF field at byte {0}")]
    Unterminated(usize),
    /// A field name was empty or not an ADIF token.
    #[error("bad ADIF field name at byte {0}")]
    Name(usize),
    /// A length was missing or not a number.
    #[error("bad ADIF length at byte {0}")]
    Length(usize),
    /// A field's length ended inside a character.
    #[error("ADIF field `{name}` is not valid UTF-8")]
    Utf8 {
        /// Field name, when it could be read.
        name: String,
    },
    /// A record started and never ended with `<EOR>`.
    #[error("record is missing <EOR>")]
    MissingEor,
}

impl AdifFile {
    /// A file with an ADIF 3.1.8 header and no records.
    #[must_use]
    pub fn new() -> Self {
        Self {
            header: vec![
                Field::new("ADIF_VER", ADIF_VERSION),
                Field::new("PROGRAMID", PROGRAM_ID),
            ],
            records: Vec::new(),
        }
    }

    /// Append a QSO record. POTA fields are filled in on export.
    pub fn push_record(&mut self, record: Vec<Field>) {
        self.records.push(record);
    }
}

impl Default for AdifFile {
    fn default() -> Self {
        Self::new()
    }
}

/// The text of an ADIF file as `bytes` hold it: UTF-8, or the Windows code page
/// 1252 that older programs write names and comments in. Every file can be
/// read as one of them.
#[must_use]
pub fn text(bytes: Vec<u8>) -> String {
    /// What 0x80 to 0x9F are. Five of them are not in use.
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    String::from_utf8(bytes).unwrap_or_else(|e| {
        e.as_bytes()
            .iter()
            .map(|&b| match b {
                0x80..=0x9f => HIGH[usize::from(b - 0x80)],
                b => char::from(b),
            })
            .collect()
    })
}

/// Parse `input`. Unknown fields, application-defined fields, and type indicators are kept.
///
/// # Errors
///
/// See [`AdifError`].
pub fn parse(input: &str) -> Result<AdifFile, AdifError> {
    let mut i = 0;
    let mut header = Vec::new();
    let mut current = Vec::new();
    let mut records = Vec::new();
    let mut saw_eoh = false;
    while let Some(marker) = next_marker(input, &mut i)? {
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

/// Write `file`. Each record is dual-written for POTA before it is encoded.
/// A second write of the parsed result does not add further fields.
#[must_use]
pub fn write(file: &AdifFile) -> String {
    let mut out = String::new();
    for field in &file.header {
        push_field(&mut out, field);
    }
    out.push_str("<EOH>\n");
    for record in &file.records {
        let mut fields = record.clone();
        dual_write_pota(&mut fields);
        for field in &fields {
            push_field(&mut out, field);
        }
        out.push_str("<EOR>\n");
    }
    out
}

/// Fill the missing half of each POTA pair.
///
/// `POTA_REF` is mirrored to `SIG=POTA` and `SIG_INFO`. `MY_POTA_REF` is
/// mirrored to `MY_SIG=POTA` and `MY_SIG_INFO`. When `SIG` is already `POTA`
/// and `SIG_INFO` is set, `POTA_REF` is filled the same way. Existing fields
/// are left as they are.
pub fn dual_write_pota(record: &mut Vec<Field>) {
    mirror_ref(record, "POTA_REF", "SIG", "SIG_INFO");
    mirror_ref(record, "MY_POTA_REF", "MY_SIG", "MY_SIG_INFO");
    mirror_sig(record, "SIG", "SIG_INFO", "POTA_REF");
    mirror_sig(record, "MY_SIG", "MY_SIG_INFO", "MY_POTA_REF");
}

fn mirror_ref(record: &mut Vec<Field>, reference: &str, sig: &str, info: &str) {
    let Some(value) = field_value(record, reference).map(str::to_string) else {
        return;
    };
    if value.is_empty() {
        return;
    }
    ensure(record, sig, "POTA");
    ensure(record, info, &value);
}

fn mirror_sig(record: &mut Vec<Field>, sig: &str, info: &str, reference: &str) {
    let Some(kind) = field_value(record, sig) else {
        return;
    };
    if !kind.eq_ignore_ascii_case("POTA") {
        return;
    }
    let Some(value) = field_value(record, info).map(str::to_string) else {
        return;
    };
    if value.is_empty() {
        return;
    }
    ensure(record, reference, &value);
}

fn field_value<'a>(record: &'a [Field], name: &str) -> Option<&'a str> {
    record
        .iter()
        .find(|field| field.name.eq_ignore_ascii_case(name))
        .map(|field| field.value.as_str())
}

fn ensure(record: &mut Vec<Field>, name: &str, value: &str) {
    if field_value(record, name).is_none() {
        record.push(Field::new(name, value));
    }
}

enum Marker {
    Field(Field),
    Eoh,
    Eor,
}

/// Where a value of `length` from `start` ends: after that many bytes, or
/// after that many characters when a field follows there and not after the
/// bytes.
fn value_end(input: &str, start: usize, length: usize) -> Option<usize> {
    let bytes = start.checked_add(length).filter(|end| *end <= input.len());
    let rest = input.get(start..)?;
    if bytes.is_some_and(|end| input.as_bytes()[start..end].is_ascii()) {
        return bytes;
    }
    let chars = rest
        .char_indices()
        .map(|(at, _)| at)
        .chain([rest.len()])
        .nth(length)
        .map(|at| start + at);
    let goes_on = |end: &usize| {
        input.get(*end..).is_some_and(|after| {
            let after = after.trim_start();
            after.is_empty() || after.starts_with('<')
        })
    };
    bytes.filter(goes_on).or(chars.filter(goes_on)).or(bytes)
}

/// ADIF leaves a user-defined name free but for the characters that would end
/// it.
fn name_char(c: char) -> bool {
    !c.is_control() && !matches!(c, ',' | '<' | '>' | ':' | '{' | '}')
}

fn next_marker(input: &str, i: &mut usize) -> Result<Option<Marker>, AdifError> {
    let bytes = input.as_bytes();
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
    if name.is_empty() || !name.chars().all(name_char) {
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
    let end = value_end(input, *i, length).ok_or(AdifError::Unterminated(start))?;
    let value = std::str::from_utf8(&bytes[*i..end])
        .map_err(|_| AdifError::Utf8 { name: name.clone() })?
        .to_string();
    *i = end;
    Ok(Some(Marker::Field(Field {
        name,
        type_indicator,
        value,
    })))
}

fn push_field(out: &mut String, field: &Field) {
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

    #[test]
    fn round_trip_keeps_unknown_fields_and_byte_lengths() {
        let sample = "Exported for a test\n<ADIF_VER:5>3.1.8<PROGRAMID:6>FATHOM<EOH>\n\
             <CALL:6>N0CALL<QSO_DATE:8:D>20261217<TIME_ON:6:T>194400<BAND:3>20M<MODE:3>SSB\
             <FREQ:8:N>14.02500<GRIDSQUARE:4>FN31<COMMENT:11>ridge trail\
             <APP_FATHOM_NOTE:5:I>caf\u{e9}<USER_TAG:5>ridge<EOR>\n";
        let parsed = parse(sample).unwrap();
        assert_eq!(parsed.header[0].value, "3.1.8");
        assert_eq!(parsed.header[1].value, "FATHOM");
        let note = parsed.records[0]
            .iter()
            .find(|field| field.name == "APP_FATHOM_NOTE")
            .unwrap();
        assert_eq!(note.value, "café");
        assert_eq!(note.type_indicator.as_deref(), Some("I"));
        let again = parse(&write(&parsed)).unwrap();
        assert_eq!(again.records, parsed.records);
        assert_eq!(again.header, parsed.header);
    }

    #[test]
    fn files_of_programs_that_count_or_write_differently_are_read() {
        let values = |file: &AdifFile| -> Vec<String> {
            file.records[0].iter().map(|f| f.value.clone()).collect()
        };
        // Six characters, seven bytes, then a field, a line end or the end.
        for after in ["<QTH:4>Köln<EOR>", "\r\n<QTH:4>Köln\n<eor>"] {
            let parsed = parse(&format!("<EOH><NAME:6>Jürgen{after}")).unwrap();
            assert_eq!(values(&parsed), ["Jürgen", "Köln"]);
            assert_eq!(parse(&write(&parsed)).unwrap().records, parsed.records);
        }
        // A right byte count wins, also before text that belongs to nothing.
        let parsed = parse("<EOH><NAME:7>Jürgen !<EOR>").unwrap();
        assert_eq!(values(&parsed), ["Jürgen"]);
        // The old Windows code page counts one byte for each character.
        let old = text(b"<EOH><NAME:6>J\xfcrgen<QTH:5>\x80 caf\xe9<EOR>".to_vec());
        assert!(old.contains("€ caf"), "{old}");
        let old = text(b"<EOH><NAME:6>J\xfcrgen<QTH:6>\x80 caf\xe9<EOR>".to_vec());
        assert_eq!(values(&parse(&old).unwrap()), ["Jürgen", "€ café"]);
        assert_eq!(text("Jürgen".into()), "Jürgen");
        // A name that a user gave.
        let parsed = parse("<EOH><CALL:6>N0CALL<my rig-no.:1>2<EOR>").unwrap();
        assert_eq!(parsed.records[0][1].name, "MY RIG-NO.");
        assert_eq!(
            parse("<EOH><NAME:60>Jürgen<EOR>"),
            Err(AdifError::Unterminated(5))
        );
    }

    #[test]
    fn pota_references_are_written_both_ways() {
        let mut file = AdifFile::new();
        file.push_record(vec![
            Field::new("CALL", "K1ABC"),
            Field::new("POTA_REF", "K-1234"),
            Field::new("MY_POTA_REF", "K-5678"),
        ]);
        let text = write(&file);
        assert!(text.contains("<SIG:4>POTA"));
        assert!(text.contains("<SIG_INFO:6>K-1234"));
        assert!(text.contains("<POTA_REF:6>K-1234"));
        assert!(text.contains("<MY_SIG:4>POTA"));
        assert!(text.contains("<MY_SIG_INFO:6>K-5678"));
        assert!(text.contains("<MY_POTA_REF:6>K-5678"));
        let parsed = parse(&text).unwrap();
        let again = write(&parsed);
        assert_eq!(parse(&again).unwrap().records, parsed.records);

        let mut from_sig = vec![
            Field::new("CALL", "N0CALL"),
            Field::new("SIG", "POTA"),
            Field::new("SIG_INFO", "K-0042"),
        ];
        dual_write_pota(&mut from_sig);
        assert_eq!(field_value(&from_sig, "POTA_REF"), Some("K-0042"));
    }

    #[test]
    fn a_record_without_eor_is_an_error() {
        assert_eq!(parse("<CALL:6>N0CALL"), Err(AdifError::MissingEor));
    }
}
