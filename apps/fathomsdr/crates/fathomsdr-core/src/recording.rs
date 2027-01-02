//! SigMF recording metadata.
//!
//! FathomSDR records and replays I/Q in [SigMF](https://sigmf.org): a
//! `.sigmf-meta` JSON file beside a `.sigmf-data` file of interleaved I then
//! Q samples. Each entry in `captures` starts a segment with its own RF
//! centre and UTC anchor, so a retune or a restart is a new segment rather
//! than a silent jump. Two optional `fathom:` keys extend a capture:
//! `fathom:gain_db` (receiver gain) and `fathom:discontinuity` (samples were
//! lost before this segment even if the times look continuous).

use std::fmt;

use fathom_receivers::Native;

/// Complex sample encodings FathomSDR reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Datatype {
    /// Unsigned 8-bit, offset binary (RTL-SDR native).
    Cu8,
    /// Signed 8-bit.
    Ci8,
    Ci16Le,
    Ci16Be,
    Cf32Le,
    Cf32Be,
}

impl From<Native> for Datatype {
    fn from(native: Native) -> Self {
        match native {
            Native::U8 => Self::Cu8,
            Native::I8 => Self::Ci8,
            Native::I16 => Self::Ci16Le,
            Native::F32 => Self::Cf32Le,
        }
    }
}

impl Datatype {
    /// Parse a SigMF `core:datatype`. Real-valued data is rejected.
    pub fn parse(text: &str) -> Result<Self, MetaError> {
        Ok(match text {
            "cu8" => Self::Cu8,
            "ci8" => Self::Ci8,
            "ci16_le" => Self::Ci16Le,
            "ci16_be" => Self::Ci16Be,
            "cf32_le" => Self::Cf32Le,
            "cf32_be" => Self::Cf32Be,
            other if other.starts_with('r') => {
                return Err(MetaError::new(format!(
                    "{other} is real-valued; FathomSDR needs complex I/Q"
                )))
            }
            other => return Err(MetaError::new(format!("unsupported datatype {other}"))),
        })
    }

    /// Bytes per complex sample (I and Q).
    pub fn sample_bytes(self) -> usize {
        match self {
            Self::Cu8 | Self::Ci8 => 2,
            Self::Ci16Le | Self::Ci16Be => 4,
            Self::Cf32Le | Self::Cf32Be => 8,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Cu8 => "cu8",
            Self::Ci8 => "ci8",
            Self::Ci16Le => "ci16_le",
            Self::Ci16Be => "ci16_be",
            Self::Cf32Le => "cf32_le",
            Self::Cf32Be => "cf32_be",
        }
    }
}

/// One capture segment.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    /// First sample of the segment, counted from the start of the data file.
    pub sample_start: u64,
    /// RF centre, Hz, when recorded.
    pub frequency_hz: Option<f64>,
    /// UTC of the first sample, nanoseconds since 1970, when recorded.
    pub utc_ns: Option<i128>,
    /// Receiver gain, dB, when recorded.
    pub gain_db: Option<f64>,
    /// Set when the recording says samples were lost before this segment.
    pub marked_discontinuity: bool,
}

/// Parsed and validated metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    pub datatype: Datatype,
    /// Complex samples per second.
    pub sample_rate: f64,
    /// Segments in sample order. Never empty; the first starts at 0.
    pub segments: Vec<Segment>,
}

impl Recording {
    /// Parse `.sigmf-meta` JSON.
    pub fn from_sigmf_meta(text: &str) -> Result<Self, MetaError> {
        let root: serde_json::Value =
            serde_json::from_str(text).map_err(|err| MetaError::new(err.to_string()))?;
        let global = root
            .get("global")
            .and_then(|g| g.as_object())
            .ok_or_else(|| MetaError::new("missing global object"))?;
        let datatype = Datatype::parse(
            global
                .get("core:datatype")
                .and_then(|v| v.as_str())
                .ok_or_else(|| MetaError::new("missing core:datatype"))?,
        )?;
        let sample_rate = global
            .get("core:sample_rate")
            .and_then(|v| v.as_f64())
            .filter(|r| r.is_finite() && *r > 0.0)
            .ok_or_else(|| MetaError::new("core:sample_rate must be a positive number"))?;

        let captures = root
            .get("captures")
            .and_then(|c| c.as_array())
            .ok_or_else(|| MetaError::new("missing captures array"))?;
        if captures.is_empty() {
            return Err(MetaError::new("captures is empty"));
        }
        let mut segments = Vec::with_capacity(captures.len());
        for (index, capture) in captures.iter().enumerate() {
            let at = |reason: &str| MetaError::new(format!("capture {index}: {reason}"));
            let sample_start = capture
                .get("core:sample_start")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| at("core:sample_start must be a non-negative integer"))?;
            let frequency_hz = match capture.get("core:frequency") {
                None => None,
                Some(v) => Some(
                    v.as_f64()
                        .filter(|f| f.is_finite() && *f >= 0.0)
                        .ok_or_else(|| at("core:frequency must be a non-negative number"))?,
                ),
            };
            let utc_ns = match capture.get("core:datetime") {
                None => None,
                Some(v) => Some(
                    v.as_str()
                        .and_then(parse_utc)
                        .ok_or_else(|| at("core:datetime must be ISO 8601 UTC"))?,
                ),
            };
            let gain_db = match capture.get("fathom:gain_db") {
                None => None,
                Some(v) => Some(
                    v.as_f64()
                        .filter(|g| g.is_finite())
                        .ok_or_else(|| at("fathom:gain_db must be a number"))?,
                ),
            };
            let marked_discontinuity = match capture.get("fathom:discontinuity") {
                None => false,
                Some(v) => v
                    .as_bool()
                    .ok_or_else(|| at("fathom:discontinuity must be true or false"))?,
            };
            if let Some(previous) = segments.last().map(|s: &Segment| s.sample_start) {
                if sample_start <= previous {
                    return Err(at("captures must be in increasing sample_start order"));
                }
            } else if sample_start != 0 {
                return Err(at("the first capture must start at sample 0"));
            }
            segments.push(Segment {
                sample_start,
                frequency_hz,
                utc_ns,
                gain_db,
                marked_discontinuity,
            });
        }
        Ok(Self {
            datatype,
            sample_rate,
            segments,
        })
    }

    /// True when `segments[index]` does not continue the previous segment:
    /// the first segment, a recorded discontinuity, or a UTC anchor that
    /// differs from the previous anchor plus elapsed samples by more than one
    /// sample period. Missing times count as a discontinuity, because
    /// continuity cannot be shown.
    pub fn starts_discontinuity(&self, index: usize) -> bool {
        let Some(segment) = self.segments.get(index) else {
            return false;
        };
        if index == 0 || segment.marked_discontinuity {
            return true;
        }
        let previous = &self.segments[index - 1];
        match (previous.utc_ns, segment.utc_ns) {
            (Some(a), Some(b)) => {
                let elapsed =
                    (segment.sample_start - previous.sample_start) as f64 / self.sample_rate * 1e9;
                let expected = a as f64 + elapsed;
                (b as f64 - expected).abs() > 1e9 / self.sample_rate
            }
            _ => true,
        }
    }
}

impl Recording {
    /// Write `.sigmf-meta` JSON that [`Recording::from_sigmf_meta`] reads
    /// back unchanged. Optional fields that are `None` or `false` are left
    /// out. Times are written in UTC with `Z`, to the nanosecond.
    ///
    /// Fails when a time falls outside years 0000 to 9999, which ISO 8601
    /// without an expanded year cannot express.
    pub fn to_sigmf_meta(&self) -> Result<String, MetaError> {
        use serde_json::{json, Map, Value};
        let mut captures = Vec::with_capacity(self.segments.len());
        for (index, segment) in self.segments.iter().enumerate() {
            let mut capture = Map::new();
            capture.insert("core:sample_start".into(), json!(segment.sample_start));
            if let Some(f) = segment.frequency_hz {
                capture.insert("core:frequency".into(), json!(f));
            }
            if let Some(t) = segment.utc_ns {
                let text = format_utc(t).ok_or_else(|| {
                    MetaError::new(format!("capture {index}: time outside years 0000-9999"))
                })?;
                capture.insert("core:datetime".into(), json!(text));
            }
            if let Some(g) = segment.gain_db {
                capture.insert("fathom:gain_db".into(), json!(g));
            }
            if segment.marked_discontinuity {
                capture.insert("fathom:discontinuity".into(), json!(true));
            }
            captures.push(Value::Object(capture));
        }
        let root = json!({
            "global": {
                "core:datatype": self.datatype.name(),
                "core:sample_rate": self.sample_rate,
                "core:version": "1.2.0",
                "core:extensions": [
                    {"name": "fathom", "version": "0.1.0", "optional": true}
                ],
            },
            "captures": captures,
            "annotations": [],
        });
        let mut text =
            serde_json::to_string_pretty(&root).map_err(|err| MetaError::new(err.to_string()))?;
        text.push('\n');
        Ok(text)
    }
}

/// Invalid metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaError(String);

impl MetaError {
    pub(crate) fn new(reason: impl Into<String>) -> Self {
        Self(reason.into())
    }
}

impl fmt::Display for MetaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for MetaError {}

/// Parse `YYYY-MM-DDTHH:MM:SS[.fraction](Z|±HH:MM)` to nanoseconds since
/// 1970 UTC. A time without a zone is rejected so local time is never
/// assumed.
pub fn parse_utc(text: &str) -> Option<i128> {
    let b = text.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't') {
        return None;
    }
    if b[13] != b':' || b[16] != b':' {
        return None;
    }
    let num = |s: &[u8]| -> Option<i64> {
        if s.is_empty() || !s.iter().all(u8::is_ascii_digit) {
            return None;
        }
        std::str::from_utf8(s).ok()?.parse().ok()
    };
    let (year, month, day) = (num(&b[0..4])?, num(&b[5..7])?, num(&b[8..10])?);
    let (hour, minute, second) = (num(&b[11..13])?, num(&b[14..16])?, num(&b[17..19])?);
    let mut i = 19;
    let mut nanos: i128 = 0;
    if b.get(i) == Some(&b'.') {
        i += 1;
        let start = i;
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        let digits = &b[start..i];
        if digits.is_empty() {
            return None;
        }
        for (k, d) in digits.iter().take(9).enumerate() {
            nanos += i128::from(d - b'0') * 10i128.pow(8 - k as u32);
        }
    }
    let offset_s: i64 = match &b[i..] {
        [b'Z' | b'z'] => 0,
        [sign @ (b'+' | b'-'), h1, h2, b':', m1, m2] => {
            let h = num(&[*h1, *h2])?;
            let m = num(&[*m1, *m2])?;
            if h > 23 || m > 59 {
                return None;
            }
            let s = h * 3600 + m * 60;
            if *sign == b'+' {
                s
            } else {
                -s
            }
        }
        _ => return None,
    };
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let month_days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if !(1..=12).contains(&month)
        || day < 1
        || day > month_days[(month - 1) as usize]
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    // Days from civil (H. Hinnant, "chrono-Compatible Low-Level Date Algorithms").
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let seconds = days * 86_400 + hour * 3600 + minute * 60 + second - offset_s;
    Some(i128::from(seconds) * 1_000_000_000 + nanos)
}

/// Format nanoseconds since 1970 as `YYYY-MM-DDTHH:MM:SS[.fffffffff]Z`, the
/// inverse of [`parse_utc`]. The fraction is left out when it is zero.
/// Returns `None` outside years 0000 to 9999.
pub fn format_utc(ns: i128) -> Option<String> {
    let seconds = i64::try_from(ns.div_euclid(1_000_000_000)).ok()?;
    let nanos = ns.rem_euclid(1_000_000_000);
    let days = seconds.div_euclid(86_400);
    let of_day = seconds.rem_euclid(86_400);
    // Civil from days (H. Hinnant, "chrono-Compatible Low-Level Date Algorithms").
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    if !(0..=9999).contains(&year) {
        return None;
    }
    let (hour, minute, second) = (of_day / 3600, of_day / 60 % 60, of_day % 60);
    let mut text = format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}");
    if nanos != 0 {
        text.push_str(&format!(".{nanos:09}"));
    }
    text.push('Z');
    Some(text)
}
