//! Orbital element import with explicit provenance and freshness.
//!
//! Elements arrive as text the operator supplies: two-line or three-line TLE
//! sets, or CCSDS OMM in the JSON layout published by element providers.
//! Nothing here fetches data. Each set records where it came from and when it
//! was imported, so a stale or unexpected set can be explained later.

use std::fmt;

/// One imported element set and where it came from.
#[derive(Debug, Clone)]
pub struct ElementSet {
    elements: sgp4::Elements,
    source: String,
    imported_at: i64,
    epoch_unix: f64,
}

impl ElementSet {
    fn new(elements: sgp4::Elements, source: &str, imported_at: i64) -> Self {
        let epoch = elements.datetime.and_utc();
        let epoch_unix = epoch.timestamp() as f64 + f64::from(epoch.timestamp_subsec_nanos()) / 1e9;
        Self {
            elements,
            source: source.to_owned(),
            imported_at,
            epoch_unix,
        }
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
        match sgp4::Elements::from_tle(name, first.as_bytes(), second.as_bytes()) {
            Ok(elements) => {
                match sgp4::Constants::from_elements_afspc_compatibility_mode(&elements) {
                    Ok(_) => out
                        .sets
                        .push(ElementSet::new(elements, source, imported_at)),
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
        match serde_json::from_value::<sgp4::Elements>(value) {
            Ok(elements) => {
                match sgp4::Constants::from_elements_afspc_compatibility_mode(&elements) {
                    Ok(_) => out
                        .sets
                        .push(ElementSet::new(elements, source, imported_at)),
                    Err(err) => out.rejected.push(ImportError {
                        line: index + 1,
                        reason: format!("record {}: unsupported elements: {err}", index + 1),
                    }),
                }
            }
            Err(err) => out.rejected.push(ImportError {
                line: index + 1,
                reason: format!("record {}: {err}", index + 1),
            }),
        }
    }
    out
}
