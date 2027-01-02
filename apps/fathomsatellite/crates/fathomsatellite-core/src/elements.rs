//! Orbital element import with explicit provenance and freshness.
//!
//! Elements arrive as text the operator supplies: two-line or three-line TLE
//! sets, or CCSDS OMM in the JSON layout published by element providers.
//! Nothing here fetches data. Each set records where it came from and when it
//! was imported, so a stale or unexpected set can be explained later.
//! Each set also carries a SHA-256 digest of its normalized source record,
//! so a store can recognize the same set arriving again under another label.

use std::fmt;

use sha2::{Digest, Sha256};

/// One imported element set and where it came from.
#[derive(Debug, Clone)]
pub struct ElementSet {
    elements: sgp4::Elements,
    source: String,
    imported_at: i64,
    epoch_unix: f64,
    digest: ContentDigest,
}

impl ElementSet {
    fn new(
        elements: sgp4::Elements,
        digest: ContentDigest,
        source: &str,
        imported_at: i64,
    ) -> Self {
        let epoch = elements.datetime.and_utc();
        let epoch_unix = epoch.timestamp() as f64 + f64::from(epoch.timestamp_subsec_nanos()) / 1e9;
        Self {
            elements,
            source: source.to_owned(),
            imported_at,
            epoch_unix,
            digest,
        }
    }

    /// Digest of the normalized source record. It ignores the source label
    /// and import time, so the same record imported twice has the same digest.
    pub fn digest(&self) -> ContentDigest {
        self.digest
    }

    /// The record as OMM JSON, for an operator to read or edit.
    pub fn to_omm_json(&self) -> String {
        serde_json::to_value(&self.elements)
            .and_then(|v| serde_json::to_string_pretty(&v))
            .unwrap_or_default()
    }

    /// Catalog number.
    pub fn catalog_id(&self) -> u64 {
        self.elements.norad_id
    }

    /// Object name, when the source gave one.
    pub fn name(&self) -> Option<&str> {
        self.elements.object_name.as_deref()
    }

    /// Element epoch, UTC Unix seconds.
    pub fn epoch_unix(&self) -> f64 {
        self.epoch_unix
    }

    /// Label the operator gave the source, such as a file name.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// UTC Unix seconds at import, as supplied by the caller.
    pub fn imported_at(&self) -> i64 {
        self.imported_at
    }

    /// The parsed mean elements.
    pub fn elements(&self) -> &sgp4::Elements {
        &self.elements
    }

    /// Age of the elements at `utc`, classified by `policy`.
    pub fn freshness(&self, utc: f64, policy: FreshnessPolicy) -> Freshness {
        let age_days = (utc - self.epoch_unix) / 86_400.0;
        if age_days < -policy.future_days {
            Freshness::Future { age_days }
        } else if age_days <= policy.fresh_days {
            Freshness::Fresh { age_days }
        } else if age_days <= policy.stale_days {
            Freshness::Aging { age_days }
        } else {
            Freshness::Stale { age_days }
        }
    }
}

/// SHA-256 of a normalized source record. Displays as lowercase hex.
///
/// A TLE record is hashed as `tle`, the name (when present, trimmed and
/// without a leading `0 `), line 1 and line 2 (without trailing whitespace),
/// joined by newlines. An OMM record is hashed as `omm` and a newline, followed by the
/// record as compact JSON with object keys sorted. Numbers are written in
/// serde_json's shortest round-trip form, so `0.0049645` and `4.9645e-3`
/// agree. The same orbit as TLE and as OMM gives two different digests,
/// because the records differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ContentDigest([u8; 32]);

impl ContentDigest {
    fn of(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }

    /// The raw digest bytes.
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Display for ContentDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

fn tle_digest(name: Option<&str>, first: &str, second: &str) -> ContentDigest {
    let mut text = String::from("tle\n");
    if let Some(name) = name {
        text.push_str(name);
        text.push('\n');
    }
    text.push_str(first);
    text.push('\n');
    text.push_str(second);
    ContentDigest::of(text.as_bytes())
}

fn omm_digest(value: &serde_json::Value) -> ContentDigest {
    let mut text = String::from("omm\n");
    write_canonical_json(value, &mut text);
    ContentDigest::of(text.as_bytes())
}

/// Compact JSON with keys sorted at every level, independent of the map
/// ordering serde_json was built with.
fn write_canonical_json(value: &serde_json::Value, out: &mut String) {
    use serde_json::Value;
    match value {
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical_json(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut entries: Vec<_> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            out.push('{');
            for (i, (key, item)) in entries.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(key.clone()).to_string());
                out.push(':');
                write_canonical_json(item, out);
            }
            out.push('}');
        }
        scalar => out.push_str(&scalar.to_string()),
    }
}

/// When elements count as fresh, aging or stale. Ages are in days from epoch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FreshnessPolicy {
    /// Up to this age the elements are fresh. Default 3 days.
    pub fresh_days: f64,
    /// Beyond this age the elements are stale. Default 14 days.
    pub stale_days: f64,
    /// An epoch further than this in the future points at a wrong clock or
    /// wrong data. Default 1 day.
    pub future_days: f64,
}

impl Default for FreshnessPolicy {
    fn default() -> Self {
        Self {
            fresh_days: 3.0,
            stale_days: 14.0,
            future_days: 1.0,
        }
    }
}

/// Element age at prediction time. Negative ages are epochs in the future.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Freshness {
    Fresh { age_days: f64 },
    Aging { age_days: f64 },
    Stale { age_days: f64 },
    Future { age_days: f64 },
}

impl Freshness {
    /// True when predictions should carry a warning.
    pub fn needs_warning(self) -> bool {
        !matches!(self, Self::Fresh { .. })
    }
}

/// Why a record was rejected. `line` is 1-based in the supplied text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportError {
    pub line: usize,
    pub reason: String,
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.reason)
    }
}

impl std::error::Error for ImportError {}

/// Result of an import: accepted sets and rejected records. One bad record
/// does not discard the rest.
#[derive(Debug, Default)]
pub struct Import {
    pub sets: Vec<ElementSet>,
    pub rejected: Vec<ImportError>,
}

/// Parse TLE text: pairs of lines 1 and 2, each optionally preceded by a name
/// line (with or without a leading `0 `). Checksums are verified.
pub fn import_tle(text: &str, source: &str, imported_at: i64) -> Import {
    let mut out = Import::default();
    let lines: Vec<(usize, &str)> = text
        .lines()
        .enumerate()
        .map(|(i, l)| (i + 1, l.trim_end()))
        .filter(|(_, l)| !l.trim().is_empty())
        .collect();
    let mut i = 0;
    while i < lines.len() {
        let (n, line) = lines[i];
        let mut name = None;
        let (first_no, first) = if line.starts_with("1 ") {
            (n, line)
        } else if lines.get(i + 1).is_some_and(|(_, l)| l.starts_with("1 ")) {
            let trimmed = line.strip_prefix("0 ").unwrap_or(line).trim();
            name = Some(trimmed.to_owned());
            i += 1;
            lines[i]
        } else {
            out.rejected.push(ImportError {
                line: n,
                reason: "expected a name or TLE line 1".into(),
            });
            i += 1;
            continue;
        };
        let Some(&(second_no, second)) = lines.get(i + 1).filter(|(_, l)| l.starts_with("2 "))
        else {
            out.rejected.push(ImportError {
                line: first_no,
                reason: "TLE line 1 without line 2".into(),
            });
            i += 1;
            continue;
        };
        let plain = |l: &str| l.is_ascii() && l.ends_with(|c: char| c.is_ascii_digit());
        if !plain(first) || !plain(second) {
            out.rejected.push(ImportError {
                line: first_no,
                reason: "a TLE line does not end in its checksum".into(),
            });
            i += 2;
            continue;
        }
        let digest = tle_digest(name.as_deref(), first, second);
        match sgp4::Elements::from_tle(name, first.as_bytes(), second.as_bytes()) {
            Ok(elements) => {
                match sgp4::Constants::from_elements_afspc_compatibility_mode(&elements) {
                    Ok(_) => out
                        .sets
                        .push(ElementSet::new(elements, digest, source, imported_at)),
                    Err(err) => out.rejected.push(ImportError {
                        line: first_no,
                        reason: format!("unsupported elements: {err}"),
                    }),
                }
            }
            Err(err) => out.rejected.push(ImportError {
                line: second_no.min(first_no),
                reason: err.to_string(),
            }),
        }
        i += 2;
    }
    out
}

/// Parse elements in any form read here, told by how the text begins: TLE,
/// OMM as JSON, OMM as CSV, or a JSON list of TLE sets with `tle0`, `tle1` and
/// `tle2`.
pub fn import_elements(text: &str, source: &str, imported_at: i64) -> Import {
    let text = text.trim_start_matches('\u{feff}');
    let start = text.trim_start();
    if start.starts_with(['[', '{']) {
        return match tle_list(start) {
            Some(tle) => import_tle(&tle, source, imported_at),
            None => import_omm_json(text, source, imported_at),
        };
    }
    let header = start.lines().next().unwrap_or_default();
    if header.contains(',') && header.contains("NORAD_CAT_ID") {
        return import_omm_csv(text, source, imported_at);
    }
    import_tle(text, source, imported_at)
}

/// The sets of a JSON list as TLE text. None when it is not such a list.
fn tle_list(text: &str) -> Option<String> {
    let serde_json::Value::Array(items) = serde_json::from_str(text).ok()? else {
        return None;
    };
    items.first()?.get("tle1")?;
    let mut out = String::new();
    for item in &items {
        for key in ["tle0", "tle1", "tle2"] {
            let line = item.get(key).and_then(|v| v.as_str()).unwrap_or_default();
            // One set cannot run into the next.
            out.push_str(line.lines().next().unwrap_or_default());
            out.push('\n');
        }
    }
    Some(out)
}

/// The fields of one CSV line. A quoted field may hold commas and `""`.
fn csv_fields(line: &str) -> Vec<String> {
    let mut fields = vec![String::new()];
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        let field = fields.last_mut().expect("never empty");
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => fields.push(String::new()),
            c => field.push(c),
        }
    }
    fields
}

/// Parse OMM CSV: a line of CCSDS keys, then one line for each object. A
/// record has the same digest as the same record in JSON.
pub fn import_omm_csv(text: &str, source: &str, imported_at: i64) -> Import {
    const TEXT: [&str; 4] = ["OBJECT_NAME", "OBJECT_ID", "EPOCH", "CLASSIFICATION_TYPE"];
    let mut out = Import::default();
    let mut lines = text
        .lines()
        .enumerate()
        .map(|(i, l)| (i + 1, l.trim()))
        .filter(|(_, l)| !l.is_empty());
    let Some((_, header)) = lines.next() else {
        return out;
    };
    let keys = csv_fields(header);
    for (line, record) in lines {
        let fields = csv_fields(record);
        if fields.len() != keys.len() {
            out.rejected.push(ImportError {
                line,
                reason: format!("expected {} fields, found {}", keys.len(), fields.len()),
            });
            continue;
        }
        let mut object = serde_json::Map::new();
        for (key, field) in keys.iter().zip(fields) {
            // JSON has no leading point: `.0001` and `-.0001` are numbers here.
            let number = match field.strip_prefix('-').unwrap_or(&field) {
                rest if rest.starts_with('.') => field.replacen('.', "0.", 1),
                _ => field.clone(),
            };
            let value = if TEXT.contains(&key.as_str()) {
                field.into()
            } else {
                serde_json::from_str::<serde_json::Number>(&number)
                    .map_or_else(|_| field.into(), serde_json::Value::Number)
            };
            object.insert(key.clone(), value);
        }
        match omm_record(serde_json::Value::Object(object), source, imported_at) {
            Ok(set) => out.sets.push(set),
            Err(reason) => out.rejected.push(ImportError { line, reason }),
        }
    }
    out
}

fn omm_record(
    value: serde_json::Value,
    source: &str,
    imported_at: i64,
) -> Result<ElementSet, String> {
    let digest = omm_digest(&value);
    let elements = serde_json::from_value::<sgp4::Elements>(value).map_err(|e| e.to_string())?;
    sgp4::Constants::from_elements_afspc_compatibility_mode(&elements)
        .map_err(|err| format!("unsupported elements: {err}"))?;
    Ok(ElementSet::new(elements, digest, source, imported_at))
}

/// Parse OMM JSON: one object or a list of objects with the CCSDS keys
/// (`EPOCH`, `MEAN_MOTION`, `NORAD_CAT_ID`, ...). Epochs are UTC.
pub fn import_omm_json(text: &str, source: &str, imported_at: i64) -> Import {
    let mut out = Import::default();
    let values: Vec<serde_json::Value> = match serde_json::from_str::<serde_json::Value>(text) {
        Ok(serde_json::Value::Array(items)) => items,
        Ok(value @ serde_json::Value::Object(_)) => vec![value],
        Ok(_) => {
            out.rejected.push(ImportError {
                line: 1,
                reason: "expected an OMM object or a list of them".into(),
            });
            return out;
        }
        Err(err) => {
            out.rejected.push(ImportError {
                line: err.line(),
                reason: err.to_string(),
            });
            return out;
        }
    };
    for (index, value) in values.into_iter().enumerate() {
        match omm_record(value, source, imported_at) {
            Ok(set) => out.sets.push(set),
            Err(reason) => out.rejected.push(ImportError {
                line: index + 1,
                reason: format!("record {}: {reason}", index + 1),
            }),
        }
    }
    out
}
