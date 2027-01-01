use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::activity::{classify, Activity};
use crate::adif_field::AdifField;
use crate::band::Band;
use crate::callsign::Callsign;
use crate::error::DomainError;
use crate::freq::{mhz_string, parse_mhz_to_hz};
use crate::grid::Grid;
use crate::mode::Mode;
use crate::refs::{iota_ok, parse_park_list, SummitRef};
use crate::time::{UtcDate, UtcTime};

/// Stable primary key assigned by a [`crate::LogbookStore`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct QsoId(pub i64);

/// One logged contact.
///
/// Columns are the fields the logger queries. `adif_fields` is the original ADIF
/// record in file order, including application-defined and user-defined fields.
/// A hand-entered QSO leaves `adif_fields` empty; [`Qso::to_fields`] synthesizes them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Qso {
    pub id: Option<QsoId>,
    pub call: Callsign,
    pub station_call: Option<Callsign>,
    pub operator: Option<Callsign>,
    pub qso_date: UtcDate,
    pub time_on: UtcTime,
    pub time_off: Option<UtcTime>,
    pub band: Option<Band>,
    pub mode: Option<Mode>,
    pub submode: Option<String>,
    pub freq_hz: Option<u64>,
    pub rst_sent: Option<String>,
    pub rst_rcvd: Option<String>,
    pub grid: Option<Grid>,
    pub dxcc: Option<u16>,
    pub state: Option<String>,
    pub cqz: Option<u8>,
    pub ituz: Option<u8>,
    pub iota: Option<String>,
    pub sig: Option<String>,
    pub sig_info: Option<String>,
    pub my_sig: Option<String>,
    pub my_sig_info: Option<String>,
    pub comment: Option<String>,
    pub name: Option<String>,
    pub contest_id: Option<String>,
    pub stx: Option<String>,
    pub srx: Option<String>,
    pub tx_pwr: Option<String>,
    pub adif_fields: Vec<AdifField>,
}

/// Where a confirmation came from, read from the ADIF record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QslSource {
    /// `QSL_RCVD`: a paper card.
    Card,
    /// `LOTW_QSL_RCVD`.
    Lotw,
    /// `EQSL_QSL_RCVD`.
    Eqsl,
}

impl QslSource {
    pub const ALL: [QslSource; 3] = [Self::Card, Self::Lotw, Self::Eqsl];

    pub(crate) fn field(self) -> &'static str {
        match self {
            Self::Card => "QSL_RCVD",
            Self::Lotw => "LOTW_QSL_RCVD",
            Self::Eqsl => "EQSL_QSL_RCVD",
        }
    }

    pub(crate) fn date_field(self) -> Option<&'static str> {
        match self {
            Self::Card => Some("QSLRDATE"),
            Self::Lotw => Some("LOTW_QSLRDATE"),
            Self::Eqsl => Some("EQSL_QSLRDATE"),
        }
    }
}

impl Qso {
    /// Whether the record says this source confirmed the contact: `Y`, or
    /// `V` (verified), in its `*_QSL_RCVD` field. Anything else, including
    /// `R` (requested), is not a confirmation.
    pub fn confirmed_by(&self, source: QslSource) -> bool {
        self.adif_fields.iter().any(|f| {
            f.name.eq_ignore_ascii_case(source.field())
                && matches!(f.value.trim().to_ascii_uppercase().as_str(), "Y" | "V")
        })
    }

    /// The value of a field kept in the lossless record, by ADIF name in any
    /// case. Blank values read as absent.
    pub fn adif_value(&self, name: &str) -> Option<&str> {
        self.adif_fields
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(name))
            .map(|f| f.value.trim())
            .filter(|v| !v.is_empty())
    }

    /// Confirmed by any of `sources`.
    pub fn confirmed_by_any(&self, sources: &[QslSource]) -> bool {
        sources.iter().any(|s| self.confirmed_by(*s))
    }

    pub fn new(call: Callsign, qso_date: UtcDate, time_on: UtcTime) -> Self {
        Self {
            id: None,
            call,
            station_call: None,
            operator: None,
            qso_date,
            time_on,
            time_off: None,
            band: None,
            mode: None,
            submode: None,
            freq_hz: None,
            rst_sent: None,
            rst_rcvd: None,
            grid: None,
            dxcc: None,
            state: None,
            cqz: None,
            ituz: None,
            iota: None,
            sig: None,
            sig_info: None,
            my_sig: None,
            my_sig_info: None,
            comment: None,
            name: None,
            contest_id: None,
            stx: None,
            srx: None,
            tx_pwr: None,
            adif_fields: Vec::new(),
        }
    }

    /// A contact from an ADIF record. The call, the date and the time must be
    /// right. Any other value that has no place here, such as a band this log
    /// does not know, is left out of its column and stays in `adif_fields` as
    /// it was written, so one odd field never costs the contact.
    pub fn from_fields(fields: &[AdifField]) -> Result<Self, DomainError> {
        let call = required_call(fields, "CALL")?;
        let qso_date = UtcDate::parse_adif(required(fields, "QSO_DATE")?)?;
        let time_on = UtcTime::parse_adif(required(fields, "TIME_ON")?)?;
        let mut qso = Self::new(call, qso_date, time_on);
        qso.station_call = readable(fields, "STATION_CALLSIGN", Callsign::parse);
        qso.operator = readable(fields, "OPERATOR", Callsign::parse);
        qso.time_off = readable(fields, "TIME_OFF", UtcTime::parse_adif);
        qso.band = readable(fields, "BAND", Band::parse);
        qso.mode = optional(fields, "MODE").map(Mode::parse);
        qso.submode = optional(fields, "SUBMODE").map(str::to_string);
        qso.freq_hz = readable(fields, "FREQ", parse_mhz_to_hz);
        match (qso.band, qso.freq_hz) {
            (None, Some(hz)) => qso.band = Band::from_hz(hz),
            (Some(band), Some(hz)) if !band.contains_hz(hz) => qso.freq_hz = None,
            _ => {}
        }
        let report = |name| {
            optional(fields, name)
                .filter(|r| check_report(r).is_ok())
                .map(str::to_string)
        };
        qso.rst_sent = report("RST_SENT");
        qso.rst_rcvd = report("RST_RCVD");
        qso.grid = readable(fields, "GRIDSQUARE", Grid::parse);
        // 0 says the station is in no entity. See `in_no_entity`.
        qso.dxcc = number(fields, "DXCC").filter(|n| dxcc_ok(*n));
        qso.state = upper(fields, "STATE").filter(|s| state_ok(s));
        qso.cqz = number(fields, "CQZ").filter(|n| CQ_ZONES.contains(n));
        qso.ituz = number(fields, "ITUZ").filter(|n| ITU_ZONES.contains(n));
        qso.iota = upper(fields, "IOTA").filter(|s| iota_ok(s));
        qso.sig = upper(fields, "SIG");
        qso.sig_info = optional(fields, "SIG_INFO").map(str::to_string);
        qso.my_sig = upper(fields, "MY_SIG");
        qso.my_sig_info = optional(fields, "MY_SIG_INFO").map(str::to_string);
        // A file with only the POTA-, SOTA- or WWFF-specific field still names
        // the place. The first of these wins when a record carries several.
        for (program, their, mine) in [
            ("POTA", "POTA_REF", "MY_POTA_REF"),
            ("SOTA", "SOTA_REF", "MY_SOTA_REF"),
            ("WWFF", "WWFF_REF", "MY_WWFF_REF"),
        ] {
            if qso.sig.is_none() {
                if let Some(reference) = optional(fields, their) {
                    qso.sig = Some(program.into());
                    qso.sig_info = Some(reference.to_string());
                }
            }
            if qso.my_sig.is_none() {
                if let Some(reference) = optional(fields, mine) {
                    qso.my_sig = Some(program.into());
                    qso.my_sig_info = Some(reference.to_string());
                }
            }
        }
        // A park or summit in no known form names no place.
        for (sig, info) in [
            (&mut qso.sig, &mut qso.sig_info),
            (&mut qso.my_sig, &mut qso.my_sig_info),
        ] {
            if !place_ok(sig.as_deref(), info.as_deref()) {
                (*sig, *info) = (None, None);
            }
        }
        qso.comment = optional(fields, "COMMENT").map(str::to_string);
        qso.name = optional(fields, "NAME").map(str::to_string);
        qso.contest_id = optional(fields, "CONTEST_ID").map(str::to_string);
        qso.stx = exchange_read(fields, "STX", "STX_STRING");
        qso.srx = exchange_read(fields, "SRX", "SRX_STRING");
        qso.tx_pwr = optional(fields, "TX_PWR").map(str::to_string);
        qso.adif_fields = fields.to_vec();
        qso.validate()?;
        Ok(qso)
    }

    /// Whether the record says the station was in no DXCC entity, as ADIF
    /// writes for one at sea, rather than leaving it out.
    pub fn in_no_entity(&self) -> bool {
        self.dxcc.is_none()
            && field(&self.adif_fields, "DXCC").is_some_and(|v| v.trim().parse() == Ok(0_u16))
    }

    pub fn validate(&self) -> Result<(), DomainError> {
        if let (Some(band), Some(hz)) = (self.band, self.freq_hz) {
            if !band.contains_hz(hz) {
                return Err(DomainError::FrequencyOffBand);
            }
        }
        if let Some(report) = &self.rst_sent {
            check_report(report)?;
        }
        if let Some(report) = &self.rst_rcvd {
            check_report(report)?;
        }
        if let Some(dxcc) = self.dxcc {
            if !dxcc_ok(dxcc) {
                return Err(DomainError::Message(format!("dxcc entity {dxcc}")));
            }
        }
        if let Some(zone) = self.cqz {
            if !CQ_ZONES.contains(&zone) {
                return Err(DomainError::Message(format!("cq zone {zone}")));
            }
        }
        if let Some(zone) = self.ituz {
            if !ITU_ZONES.contains(&zone) {
                return Err(DomainError::Message(format!("itu zone {zone}")));
            }
        }
        if let Some(iota) = &self.iota {
            if !iota_ok(iota) {
                return Err(DomainError::Message(format!("invalid iota `{iota}`")));
            }
        }
        if let Some(state) = &self.state {
            if !state_ok(state) {
                return Err(DomainError::Message(format!("invalid state `{state}`")));
            }
        }
        classify(self)?;
        Ok(())
    }

    pub fn activity(&self) -> Result<Activity, DomainError> {
        classify(self)
    }

    /// ADIF fields for export.
    ///
    /// An unchanged imported field keeps its original text and type indicator.
    /// A value the operator edited is rewritten, and one that has no place in
    /// a column stays as it came. Fields that were never part of the ADIF
    /// vocabulary stay in their original order.
    pub fn to_fields(&self) -> Vec<AdifField> {
        if self.adif_fields.is_empty() {
            return KNOWN
                .iter()
                .filter_map(|name| self.synthesized(name))
                .collect();
        }
        let mut out = Vec::with_capacity(self.adif_fields.len());
        let mut seen = BTreeSet::new();
        // The record as it was read, to tell a value that never had a place in
        // a column from one the operator took out.
        let as_read = std::cell::OnceCell::new();
        for existing in &self.adif_fields {
            if !is_known(&existing.name) {
                out.push(existing.clone());
                continue;
            }
            seen.insert(existing.name.clone());
            match self.canonical(&existing.name) {
                Some(value) if equivalent(&existing.name, &existing.value, &value) => {
                    out.push(existing.clone());
                }
                Some(value) => out.push(AdifField {
                    name: existing.name.clone(),
                    type_indicator: existing
                        .type_indicator
                        .clone()
                        .or_else(|| type_for(&existing.name).map(str::to_string)),
                    value,
                }),
                None if existing.value.trim().is_empty() => {}
                // Read in any form. Its words may have gone to the other field.
                None if is_exchange(&existing.name) => {}
                None => {
                    let as_read = as_read.get_or_init(|| Self::from_fields(&self.adif_fields).ok());
                    if as_read
                        .as_ref()
                        .is_some_and(|q| q.canonical(&existing.name).is_none())
                    {
                        out.push(existing.clone());
                    }
                }
            }
        }
        for name in KNOWN {
            if seen.contains(*name) {
                continue;
            }
            if let Some(field) = self.synthesized(name) {
                out.push(field);
            }
        }
        out
    }

    fn synthesized(&self, name: &str) -> Option<AdifField> {
        let value = self.canonical(name)?;
        Some(AdifField {
            name: name.to_string(),
            type_indicator: type_for(name).map(str::to_string),
            value,
        })
    }

    fn canonical(&self, name: &str) -> Option<String> {
        match name {
            "CALL" => Some(self.call.as_str().to_string()),
            "STATION_CALLSIGN" => self.station_call.as_ref().map(|c| c.as_str().to_string()),
            "OPERATOR" => self.operator.as_ref().map(|c| c.as_str().to_string()),
            "QSO_DATE" => Some(self.qso_date.to_adif()),
            "TIME_ON" => Some(self.time_on.to_adif()),
            "TIME_OFF" => self.time_off.map(|t| t.to_adif()),
            "BAND" => self.band.map(|b| b.as_adif().to_string()),
            "MODE" => self.mode.as_ref().map(|m| m.as_adif().to_string()),
            "SUBMODE" => self.submode.clone(),
            "FREQ" => self.freq_hz.map(mhz_string),
            "RST_SENT" => self.rst_sent.clone(),
            "RST_RCVD" => self.rst_rcvd.clone(),
            "GRIDSQUARE" => self.grid.as_ref().map(|g| g.as_str().to_string()),
            "DXCC" => self
                .dxcc
                .map(|n| n.to_string())
                .or_else(|| self.in_no_entity().then(|| "0".to_string())),
            "STATE" => self.state.clone(),
            "CQZ" => self.cqz.map(|n| n.to_string()),
            "ITUZ" => self.ituz.map(|n| n.to_string()),
            "IOTA" => self.iota.clone(),
            "SIG" => self.sig.clone(),
            "SIG_INFO" => self.sig_info.clone(),
            "MY_SIG" => self.my_sig.clone(),
            "MY_SIG_INFO" => self.my_sig_info.clone(),
            "COMMENT" => self.comment.clone(),
            "NAME" => self.name.clone(),
            "CONTEST_ID" => self.contest_id.clone(),
            "STX" => self.exchange_serial(&self.stx, name),
            "SRX" => self.exchange_serial(&self.srx, name),
            "STX_STRING" => self.exchange_words(&self.stx, "STX", name),
            "SRX_STRING" => self.exchange_words(&self.srx, "SRX", name),
            "TX_PWR" => self.tx_pwr.clone(),
            "POTA_REF" | "SOTA_REF" | "WWFF_REF" => {
                self.program_ref(&name[..4], &self.sig, &self.sig_info, "SIG", name)
            }
            "MY_POTA_REF" | "MY_SOTA_REF" | "MY_WWFF_REF" => {
                self.program_ref(&name[3..7], &self.my_sig, &self.my_sig_info, "MY_SIG", name)
            }
            _ => None,
        }
    }
}

impl Qso {
    /// `POTA_REF`, `SOTA_REF` and `WWFF_REF` (and their `MY_` forms) follow `SIG_INFO`
    /// while `SIG` names their `program`, so both field sets always name the
    /// same parks or summit. When the file used `SIG` for another program,
    /// its own program field is kept as read.
    fn program_ref(
        &self,
        program: &str,
        sig: &Option<String>,
        info: &Option<String>,
        sig_name: &str,
        ref_name: &str,
    ) -> Option<String> {
        if sig
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case(program))
        {
            return info.clone();
        }
        let other = field(&self.adif_fields, sig_name)
            .map(str::trim)
            .is_some_and(|s| !s.is_empty() && !s.eq_ignore_ascii_case(program));
        other
            .then(|| field(&self.adif_fields, ref_name).map(str::to_string))
            .flatten()
    }
}

fn is_exchange(name: &str) -> bool {
    matches!(name, "STX" | "STX_STRING" | "SRX" | "SRX_STRING")
}

/// Whether an exchange is a number alone, which ADIF keeps in `STX` and
/// `SRX`. Any other goes in `STX_STRING` and `SRX_STRING`.
fn is_number(exchange: &str) -> bool {
    !exchange.is_empty() && exchange.chars().all(|c| c.is_ascii_digit())
}

/// Whether one of the words of `exchange` is the serial number `serial`.
fn has_serial(exchange: &str, serial: &str) -> bool {
    let bare = |s: &str| is_number(s).then(|| s.trim_start_matches('0').to_string());
    bare(serial).is_some_and(|n| {
        exchange
            .split_whitespace()
            .any(|w| bare(w).as_ref() == Some(&n))
    })
}

/// One side's exchange from the two ADIF fields that may hold it. Where the
/// words leave out the serial number kept beside them, it goes in front.
fn exchange_read(fields: &[AdifField], number: &str, words: &str) -> Option<String> {
    let number = optional(fields, number);
    let Some(words) = optional(fields, words) else {
        return number.map(str::to_string);
    };
    Some(match number {
        Some(n) if is_number(n) && !has_serial(words, n) => format!("{n} {words}"),
        _ => words.to_string(),
    })
}

impl Qso {
    /// The serial number field: the exchange when it is a number alone, or
    /// the number the record came with while the exchange still has it.
    fn exchange_serial(&self, exchange: &Option<String>, name: &str) -> Option<String> {
        let exchange = exchange.as_deref().map(str::trim)?;
        if is_number(exchange) {
            return Some(exchange.to_string());
        }
        field(&self.adif_fields, name)
            .map(str::trim)
            .filter(|n| has_serial(exchange, n))
            .map(str::to_string)
    }

    /// The field for an exchange in words. The words a record came with stay
    /// beside a number that has not changed since.
    fn exchange_words(
        &self,
        exchange: &Option<String>,
        number: &str,
        name: &str,
    ) -> Option<String> {
        let exchange = exchange.as_deref().map(str::trim)?;
        if exchange.is_empty() {
            return None;
        }
        let words = field(&self.adif_fields, name);
        // The record as read, unless the operator has changed the exchange.
        let unchanged = exchange_read(&self.adif_fields, number, name).as_deref() == Some(exchange)
            || field(&self.adif_fields, number).map(str::trim) == Some(exchange);
        match words {
            Some(words) if unchanged => Some(words.to_string()),
            _ => (!is_number(exchange)).then(|| exchange.to_string()),
        }
    }
}

const KNOWN: &[&str] = &[
    "CALL",
    "STATION_CALLSIGN",
    "OPERATOR",
    "QSO_DATE",
    "TIME_ON",
    "TIME_OFF",
    "BAND",
    "FREQ",
    "MODE",
    "SUBMODE",
    "RST_SENT",
    "RST_RCVD",
    "GRIDSQUARE",
    "DXCC",
    "STATE",
    "CQZ",
    "ITUZ",
    "IOTA",
    "CONTEST_ID",
    "STX",
    "STX_STRING",
    "SRX",
    "SRX_STRING",
    "TX_PWR",
    "SIG",
    "SIG_INFO",
    "POTA_REF",
    "SOTA_REF",
    "WWFF_REF",
    "MY_SIG",
    "MY_SIG_INFO",
    "MY_POTA_REF",
    "MY_SOTA_REF",
    "MY_WWFF_REF",
    "NAME",
    "COMMENT",
];

pub(crate) fn is_known(name: &str) -> bool {
    KNOWN.contains(&name)
}

fn type_for(name: &str) -> Option<&'static str> {
    Some(match name {
        "QSO_DATE" => "D",
        "TIME_ON" | "TIME_OFF" => "T",
        "FREQ" | "DXCC" | "CQZ" | "ITUZ" => "N",
        _ => return None,
    })
}

fn equivalent(name: &str, original: &str, canonical: &str) -> bool {
    if original == canonical {
        return true;
    }
    match name {
        // A longer locator than is kept here.
        "GRIDSQUARE" => Grid::parse(original).is_ok_and(|g| g.as_str() == canonical),
        "CALL" | "STATION_CALLSIGN" | "OPERATOR" | "MODE" | "BAND" | "SIG" | "MY_SIG" | "STATE"
        | "IOTA" => original.trim().eq_ignore_ascii_case(canonical),
        "QSO_DATE" => {
            UtcDate::parse_adif(original)
                .ok()
                .map(|d| d.to_adif())
                .as_deref()
                == Some(canonical)
        }
        "TIME_ON" | "TIME_OFF" => {
            UtcTime::parse_adif(original)
                .ok()
                .map(|t| t.to_adif())
                .as_deref()
                == Some(canonical)
        }
        "FREQ" => parse_mhz_to_hz(original).ok() == parse_mhz_to_hz(canonical).ok(),
        "SIG_INFO" | "MY_SIG_INFO" | "POTA_REF" | "MY_POTA_REF" | "SOTA_REF" | "MY_SOTA_REF"
        | "WWFF_REF" | "MY_WWFF_REF" => {
            let squash = |s: &str| {
                s.chars()
                    .filter(|c| !c.is_whitespace())
                    .collect::<String>()
                    .to_ascii_uppercase()
            };
            squash(original) == squash(canonical)
        }
        "DXCC" | "CQZ" | "ITUZ" => {
            original.trim().parse::<u32>().ok() == canonical.parse::<u32>().ok()
        }
        _ => false,
    }
}

fn field<'a>(fields: &'a [AdifField], name: &str) -> Option<&'a str> {
    fields
        .iter()
        .find(|field| field.name.eq_ignore_ascii_case(name))
        .map(|field| field.value.as_str())
}

fn required<'a>(fields: &'a [AdifField], name: &'static str) -> Result<&'a str, DomainError> {
    field(fields, name).ok_or(DomainError::Missing(name))
}

fn optional<'a>(fields: &'a [AdifField], name: &str) -> Option<&'a str> {
    field(fields, name).filter(|value| !value.is_empty())
}

fn required_call(fields: &[AdifField], name: &'static str) -> Result<Callsign, DomainError> {
    Callsign::parse(required(fields, name)?)
}

/// The value when it can be read as what the field is for.
fn readable<T>(
    fields: &[AdifField],
    name: &str,
    read: impl Fn(&str) -> Result<T, DomainError>,
) -> Option<T> {
    optional(fields, name).and_then(|value| read(value).ok())
}

fn number<T: std::str::FromStr>(fields: &[AdifField], name: &str) -> Option<T> {
    optional(fields, name)?.trim().parse().ok()
}

fn upper(fields: &[AdifField], name: &str) -> Option<String> {
    optional(fields, name)
        .map(|value| value.trim().to_ascii_uppercase())
        .filter(|value| !value.is_empty())
}

const CQ_ZONES: std::ops::RangeInclusive<u8> = 1..=40;
const ITU_ZONES: std::ops::RangeInclusive<u8> = 1..=90;

fn dxcc_ok(entity: u16) -> bool {
    (1..=2000).contains(&entity)
}

/// ADIF's code of a state, province or other part of a country, such as `NH`,
/// `13` in Japan or `NSW` in Australia.
fn state_ok(state: &str) -> bool {
    (1..=3).contains(&state.len()) && state.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Whether a program's reference has the form that program uses.
fn place_ok(sig: Option<&str>, info: Option<&str>) -> bool {
    let info = info.unwrap_or("");
    match sig {
        Some("POTA") => parse_park_list(info).is_ok(),
        Some("SOTA") => SummitRef::parse(info).is_ok(),
        _ => true,
    }
}

/// Whether a signal report can be kept: 1 to 8 characters.
pub fn check_report(report: &str) -> Result<(), DomainError> {
    if (1..=8).contains(&report.len()) && !report.chars().any(|c| c.is_control()) {
        Ok(())
    } else {
        Err(DomainError::Message(format!("invalid report `{report}`")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::PotaRole;
    use crate::adif_field::app_field;

    fn sample() -> Qso {
        let mut qso = Qso::new(
            Callsign::parse("N0CALL").unwrap(),
            UtcDate::parse_adif("20261217").unwrap(),
            UtcTime::parse_adif("194400").unwrap(),
        );
        qso.station_call = Some(Callsign::parse("K1AMXT").unwrap());
        qso.band = Some(Band::M20);
        qso.mode = Some(Mode::Cw);
        qso.freq_hz = Some(14_025_000);
        qso.rst_sent = Some("599".into());
        qso.rst_rcvd = Some("599".into());
        qso.grid = Some(Grid::parse("FN31").unwrap());
        qso.comment = Some("ridge trail".into());
        qso
    }

    #[test]
    fn confirmations_come_from_the_record() {
        let mut qso = sample();
        assert!(!qso.confirmed_by_any(&QslSource::ALL));
        qso.adif_fields = vec![
            AdifField::new("qsl_rcvd", "R"),
            AdifField::new("LOTW_QSL_RCVD", " y "),
            AdifField::new("EQSL_QSL_RCVD", "V"),
        ];
        // A request is not a confirmation; case and spaces do not matter.
        assert!(!qso.confirmed_by(QslSource::Card));
        assert!(qso.confirmed_by(QslSource::Lotw));
        assert!(qso.confirmed_by(QslSource::Eqsl));
        assert!(!qso.confirmed_by_any(&[QslSource::Card]));
        assert!(qso.confirmed_by_any(&[QslSource::Card, QslSource::Lotw]));
    }

    #[test]
    fn an_exchange_goes_to_the_field_adif_has_for_it() {
        let texts = |q: &Qso| {
            let fields = q.to_fields();
            ["STX", "STX_STRING", "SRX", "SRX_STRING"]
                .map(|n| field(&fields, n).unwrap_or("-").to_string())
        };
        let mut qso = sample();
        qso.stx = Some("045".into());
        qso.srx = Some("12 A 65 CT".into());
        assert_eq!(texts(&qso), ["045", "-", "-", "12 A 65 CT"]);
        let back = Qso::from_fields(&qso.to_fields()).unwrap();
        assert_eq!((&back.stx, &back.srx), (&qso.stx, &qso.srx));

        // Another program's number and words are one exchange, and go back as
        // they came.
        let read = |stx: &str, words: &str| {
            let mut fields = sample().to_fields();
            fields.push(AdifField::new("STX", stx));
            fields.push(AdifField::new("STX_STRING", words));
            Qso::from_fields(&fields).unwrap()
        };
        let split = read("45", "NH");
        assert_eq!(split.stx.as_deref(), Some("45 NH"));
        assert_eq!(texts(&split)[..2], ["45", "NH"]);
        let whole = read("45", "045 A 65 EMA");
        assert_eq!(whole.stx.as_deref(), Some("045 A 65 EMA"));
        assert_eq!(texts(&whole)[..2], ["45", "045 A 65 EMA"]);
        let mut edited = whole.clone();
        edited.stx = Some("46 A 65 EMA".into());
        assert_eq!(texts(&edited)[..2], ["-", "46 A 65 EMA"]);
        edited.stx = Some("46".into());
        assert_eq!(texts(&edited)[..2], ["46", "-"]);
        edited.stx = None;
        assert_eq!(texts(&edited)[..2], ["-", "-"]);

        // A log from before kept the words in the number's field.
        let mut fields = sample().to_fields();
        fields.push(AdifField::new("STX", "3O AL"));
        let old = Qso::from_fields(&fields).unwrap();
        assert_eq!(old.stx.as_deref(), Some("3O AL"));
        assert_eq!(texts(&old)[..2], ["-", "3O AL"]);
        // A row read before the words were understood holds the number alone.
        let mut row = read("45", "NH");
        row.stx = Some("45".into());
        assert_eq!(texts(&row)[..2], ["45", "NH"]);
    }

    #[test]
    fn accepts_a_complete_cw_qso_and_rejects_the_wrong_band() {
        let qso = sample();
        assert!(qso.validate().is_ok());
        let mut off = qso.clone();
        off.band = Some(Band::M40);
        assert_eq!(off.validate(), Err(DomainError::FrequencyOffBand));
    }

    #[test]
    fn pota_two_fer_and_park_to_park() {
        let mut qso = sample();
        qso.my_sig = Some("POTA".into());
        qso.my_sig_info = Some("US-9998,US-9999".into());
        qso.sig = Some("POTA".into());
        qso.sig_info = Some("US-9997".into());
        let activity = qso.activity().unwrap();
        let pota = activity.pota.unwrap();
        assert_eq!(pota.role, PotaRole::ParkToPark);
        assert!(pota.is_n_fer());
        assert_eq!(pota.their_parks.len(), 1);
    }

    #[test]
    fn keeps_an_application_field_and_the_original_frequency_text() {
        let fields = vec![
            AdifField::new("CALL", "N0CALL"),
            AdifField::new("QSO_DATE", "20261217").with_type("D"),
            AdifField::new("TIME_ON", "1944").with_type("T"),
            AdifField::new("BAND", "20M"),
            AdifField::new("MODE", "CW"),
            AdifField::new("FREQ", "14.02500").with_type("N"),
            AdifField::new(app_field("rig"), "home"),
            AdifField::new("USER_TAG", "ridge"),
        ];
        let qso = Qso::from_fields(&fields).unwrap();
        let exported = qso.to_fields();
        let freq = exported.iter().find(|f| f.name == "FREQ").unwrap();
        assert_eq!(freq.value, "14.02500");
        let rig = exported
            .iter()
            .find(|f| f.name == "APP_FATHOMLOGGER_RIG")
            .unwrap();
        assert_eq!(rig.value, "home");
        assert!(exported.iter().any(|f| f.name == "USER_TAG"));
        let time_on = exported.iter().find(|f| f.name == "TIME_ON").unwrap();
        assert_eq!(time_on.value, "1944");
    }

    #[test]
    fn hand_entered_qso_synthesizes_fields() {
        let fields = sample().to_fields();
        assert_eq!(fields[0].name, "CALL");
        assert!(fields
            .iter()
            .any(|f| f.name == "COMMENT" && f.value == "ridge trail"));
        let again = Qso::from_fields(&fields).unwrap();
        assert_eq!(again.call.as_str(), "N0CALL");
        assert_eq!(again.freq_hz, Some(14_025_000));
    }

    fn get(fields: &[AdifField], name: &str) -> Option<String> {
        fields
            .iter()
            .find(|f| f.name == name)
            .map(|f| f.value.clone())
    }

    fn record(extra: &[(&str, &str)]) -> Vec<AdifField> {
        let mut fields = vec![
            AdifField::new("CALL", "K1ABC"),
            AdifField::new("QSO_DATE", "20261217"),
            AdifField::new("TIME_ON", "194400"),
        ];
        fields.extend(extra.iter().map(|(n, v)| AdifField::new(*n, *v)));
        fields
    }

    #[test]
    fn writes_both_pota_field_sets_and_keeps_them_in_step() {
        let mut qso = Qso::new(
            Callsign::parse("K1ABC").unwrap(),
            UtcDate::parse_adif("20261217").unwrap(),
            UtcTime::parse_adif("194400").unwrap(),
        );
        qso.sig = Some("POTA".into());
        qso.sig_info = Some("US-9998".into());
        qso.my_sig = Some("POTA".into());
        qso.my_sig_info = Some("US-9997,US-9996".into());
        let fields = qso.to_fields();
        assert_eq!(get(&fields, "POTA_REF").as_deref(), Some("US-9998"));
        assert_eq!(
            get(&fields, "MY_POTA_REF").as_deref(),
            Some("US-9997,US-9996")
        );

        // An edit to the park list moves both fields; clearing it removes both.
        let mut stored = Qso::from_fields(&fields).unwrap();
        stored.sig_info = Some("US-9995".into());
        let edited = stored.to_fields();
        assert_eq!(get(&edited, "SIG_INFO").as_deref(), Some("US-9995"));
        assert_eq!(get(&edited, "POTA_REF").as_deref(), Some("US-9995"));
        stored.sig = None;
        stored.sig_info = None;
        let cleared = stored.to_fields();
        assert_eq!(get(&cleared, "SIG"), None);
        assert_eq!(get(&cleared, "POTA_REF"), None);
    }

    #[test]
    fn reads_a_park_from_pota_ref_alone_and_keeps_another_programs_sig() {
        let only = Qso::from_fields(&record(&[
            ("POTA_REF", "US-9998"),
            ("MY_POTA_REF", "US-9997"),
        ]))
        .unwrap();
        assert_eq!(only.sig.as_deref(), Some("POTA"));
        assert_eq!(only.sig_info.as_deref(), Some("US-9998"));
        assert_eq!(only.my_sig_info.as_deref(), Some("US-9997"));
        let fields = only.to_fields();
        assert_eq!(get(&fields, "SIG").as_deref(), Some("POTA"));
        assert_eq!(get(&fields, "POTA_REF").as_deref(), Some("US-9998"));

        // SIG names another program: its POTA_REF stays exactly as read.
        let both = Qso::from_fields(&record(&[
            ("SIG", "WWFF"),
            ("SIG_INFO", "KFF-9998"),
            ("POTA_REF", "US-9998"),
        ]))
        .unwrap();
        assert_eq!(both.sig.as_deref(), Some("WWFF"));
        let fields = both.to_fields();
        assert_eq!(get(&fields, "SIG_INFO").as_deref(), Some("KFF-9998"));
        assert_eq!(get(&fields, "POTA_REF").as_deref(), Some("US-9998"));
    }

    #[test]
    fn a_wwff_area_is_in_both_field_sets_or_beside_a_park() {
        let only = Qso::from_fields(&record(&[("WWFF_REF", "KFF-9998")])).unwrap();
        let fields = only.to_fields();
        assert_eq!(get(&fields, "SIG").as_deref(), Some("WWFF"));
        assert_eq!(get(&fields, "SIG_INFO").as_deref(), Some("KFF-9998"));
        assert_eq!(get(&fields, "WWFF_REF").as_deref(), Some("KFF-9998"));

        let both = Qso::from_fields(&record(&[
            ("SIG", "POTA"),
            ("SIG_INFO", "US-9998"),
            ("WWFF_REF", "kff-9998"),
        ]))
        .unwrap();
        let fields = both.to_fields();
        assert_eq!(get(&fields, "SIG_INFO").as_deref(), Some("US-9998"));
        assert_eq!(get(&fields, "WWFF_REF").as_deref(), Some("kff-9998"));
        let at: Vec<_> = crate::Chase::of(&both)
            .into_iter()
            .map(|c| c.reference)
            .collect();
        assert_eq!(at, ["US-9998", "KFF-9998"]);
        // A value in another form is kept, and names nothing.
        let odd = Qso::from_fields(&record(&[("WWFF_REF", "near KFF")])).unwrap();
        assert_eq!(
            get(&odd.to_fields(), "WWFF_REF").as_deref(),
            Some("near KFF")
        );
        assert!(crate::Chase::of(&odd).is_empty());
    }

    #[test]
    fn an_unchanged_park_list_keeps_its_original_spacing() {
        let qso = Qso::from_fields(&record(&[
            ("SIG", "POTA"),
            ("SIG_INFO", "US-9998, US-9997"),
            ("POTA_REF", "us-9998,us-9997"),
        ]))
        .unwrap();
        let fields = qso.to_fields();
        assert_eq!(
            get(&fields, "SIG_INFO").as_deref(),
            Some("US-9998, US-9997")
        );
        assert_eq!(get(&fields, "POTA_REF").as_deref(), Some("us-9998,us-9997"));
    }

    #[test]
    fn writes_both_sota_field_sets_and_reads_a_summit_from_sota_ref_alone() {
        let mut qso = Qso::new(
            Callsign::parse("K1ABC").unwrap(),
            UtcDate::parse_adif("20261217").unwrap(),
            UtcTime::parse_adif("194400").unwrap(),
        );
        qso.sig = Some("SOTA".into());
        qso.sig_info = Some("W1/HA-001".into());
        qso.my_sig = Some("POTA".into());
        qso.my_sig_info = Some("US-9998".into());
        let fields = qso.to_fields();
        assert_eq!(get(&fields, "SOTA_REF").as_deref(), Some("W1/HA-001"));
        assert_eq!(get(&fields, "POTA_REF"), None);
        assert_eq!(get(&fields, "MY_POTA_REF").as_deref(), Some("US-9998"));
        assert_eq!(get(&fields, "MY_SOTA_REF"), None);

        let only = Qso::from_fields(&record(&[("MY_SOTA_REF", "W1/HA-002")])).unwrap();
        assert_eq!(only.my_sig.as_deref(), Some("SOTA"));
        assert_eq!(only.my_sig_info.as_deref(), Some("W1/HA-002"));
        let fields = only.to_fields();
        assert_eq!(get(&fields, "MY_SIG").as_deref(), Some("SOTA"));
        assert_eq!(get(&fields, "MY_SOTA_REF").as_deref(), Some("W1/HA-002"));

        // A park-to-summit record keeps the summit's field as read: SIG
        // names the park, so SOTA_REF is another program's.
        let both = Qso::from_fields(&record(&[
            ("SIG", "POTA"),
            ("SIG_INFO", "US-9998"),
            ("POTA_REF", "US-9998"),
            ("SOTA_REF", "W1/HA-001"),
        ]))
        .unwrap();
        let fields = both.to_fields();
        assert_eq!(get(&fields, "POTA_REF").as_deref(), Some("US-9998"));
        assert_eq!(get(&fields, "SOTA_REF").as_deref(), Some("W1/HA-001"));
    }

    #[test]
    fn a_value_with_no_place_here_stays_in_the_record_and_costs_nothing() {
        let odd = [
            ("BAND", "630M"),
            ("FREQ", "0.4742"),
            ("STATION_CALLSIGN", "club station"),
            ("OPERATOR", "Sam"),
            ("TIME_OFF", "2460"),
            ("RST_SENT", "599 001 NH"),
            ("RST_RCVD", "579"),
            ("GRIDSQUARE", "FN"),
            ("DXCC", "none"),
            ("STATE", "Ontario"),
            ("CQZ", "0"),
            ("ITUZ", "99"),
            ("IOTA", "NA-5"),
            ("SIG", "POTA"),
            ("SIG_INFO", "some park"),
            ("MY_SOTA_REF", "a hill"),
        ];
        let fields = record(&odd);
        let mut qso = Qso::from_fields(&fields).unwrap();
        qso.validate().unwrap();
        assert_eq!((qso.band, qso.freq_hz), (None, Some(474_200)));
        assert_eq!(qso.rst_rcvd.as_deref(), Some("579"));
        assert!(qso.operator.is_none() && qso.sig.is_none() && qso.my_sig.is_none());
        assert_eq!(qso.to_fields(), fields);

        // What the operator puts in goes in its place, and a value that was
        // read and is taken out is gone.
        qso.band = Some(Band::M20);
        qso.freq_hz = None;
        qso.rst_rcvd = None;
        let now = qso.to_fields();
        assert_eq!(get(&now, "BAND").as_deref(), Some("20M"));
        assert_eq!(get(&now, "FREQ"), None);
        assert_eq!(get(&now, "RST_RCVD"), None);
        assert_eq!(get(&now, "STATE").as_deref(), Some("Ontario"));
    }

    #[test]
    fn values_of_other_countries_and_finer_places_are_read() {
        for state in ["13", "NSW", "M", "108"] {
            let qso = Qso::from_fields(&record(&[("STATE", state)])).unwrap();
            assert_eq!(qso.state.as_deref(), Some(state));
        }
        // The band and the frequency disagree: the band counts.
        let fields = record(&[("BAND", "20M"), ("FREQ", "7.03")]);
        let qso = Qso::from_fields(&fields).unwrap();
        assert_eq!((qso.band, qso.freq_hz), (Some(Band::M20), None));
        assert_eq!(qso.to_fields(), fields);
        // 60 m is wider in some countries than in the ITU table.
        let uk = Qso::from_fields(&record(&[("BAND", "60M"), ("FREQ", "5.2625")])).unwrap();
        assert_eq!(uk.freq_hz, Some(5_262_500));

        let fields = record(&[
            ("GRIDSQUARE", "FN31pr12"),
            ("SIG", "POTA"),
            ("SIG_INFO", "US-9998@US-NH,US-9999"),
        ]);
        let qso = Qso::from_fields(&fields).unwrap();
        assert_eq!(qso.grid.as_ref().unwrap().as_str(), "FN31PR");
        let parks = qso.activity().unwrap().pota.unwrap().their_parks;
        assert_eq!(parks.len(), 2);
        assert_eq!(parks[0].as_str(), "US-9998");
        assert_eq!(
            get(&qso.to_fields(), "GRIDSQUARE").as_deref(),
            Some("FN31pr12")
        );
    }

    /// ADIF writes `DXCC` 0 for a station in no entity, such as one at sea.
    #[test]
    fn a_contact_in_no_entity_is_kept_that_way() {
        let field = |name: &str, value: &str| AdifField::new(name, value);
        let fields = [
            field("CALL", "N0CALL/MM"),
            field("QSO_DATE", "20261222"),
            field("TIME_ON", "120000"),
            field("BAND", "20M"),
            field("MODE", "CW"),
            field("DXCC", "0"),
        ];
        let qso = Qso::from_fields(&fields).unwrap();
        assert_eq!(qso.dxcc, None);
        assert!(qso.in_no_entity());
        assert_eq!(qso.to_fields(), fields);
        assert!(!Qso::from_fields(&fields[..5]).unwrap().in_no_entity());
    }
}
