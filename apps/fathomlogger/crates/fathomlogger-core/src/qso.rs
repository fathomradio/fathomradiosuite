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
use crate::refs::iota_ok;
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

    fn field(self) -> &'static str {
        match self {
            Self::Card => "QSL_RCVD",
            Self::Lotw => "LOTW_QSL_RCVD",
            Self::Eqsl => "EQSL_QSL_RCVD",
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

    pub fn from_fields(fields: &[AdifField]) -> Result<Self, DomainError> {
        let call = required_call(fields, "CALL")?;
        let qso_date = UtcDate::parse_adif(required(fields, "QSO_DATE")?)?;
        let time_on = UtcTime::parse_adif(required(fields, "TIME_ON")?)?;
        let mut qso = Self::new(call, qso_date, time_on);
        qso.station_call = optional_call(fields, "STATION_CALLSIGN")?;
        qso.operator = optional_call(fields, "OPERATOR")?;
        qso.time_off = optional(fields, "TIME_OFF")
            .map(UtcTime::parse_adif)
            .transpose()?;
        qso.band = optional(fields, "BAND").map(Band::parse).transpose()?;
        qso.mode = optional(fields, "MODE").map(Mode::parse);
        qso.submode = optional(fields, "SUBMODE").map(str::to_string);
        qso.freq_hz = optional(fields, "FREQ").map(parse_mhz_to_hz).transpose()?;
        if qso.band.is_none() {
            if let Some(hz) = qso.freq_hz {
                qso.band = Band::from_hz(hz);
            }
        }
        qso.rst_sent = optional(fields, "RST_SENT").map(str::to_string);
        qso.rst_rcvd = optional(fields, "RST_RCVD").map(str::to_string);
        qso.grid = optional(fields, "GRIDSQUARE")
            .map(Grid::parse)
            .transpose()?;
        qso.dxcc = optional_u16(fields, "DXCC")?;
        qso.state = optional(fields, "STATE").map(|s| s.trim().to_ascii_uppercase());
        qso.cqz = optional_u8(fields, "CQZ")?;
        qso.ituz = optional_u8(fields, "ITUZ")?;
        qso.iota = optional(fields, "IOTA").map(|s| s.trim().to_ascii_uppercase());
        qso.sig = optional(fields, "SIG").map(|s| s.trim().to_ascii_uppercase());
        qso.sig_info = optional(fields, "SIG_INFO").map(str::to_string);
        qso.my_sig = optional(fields, "MY_SIG").map(|s| s.trim().to_ascii_uppercase());
        qso.my_sig_info = optional(fields, "MY_SIG_INFO").map(str::to_string);
        qso.comment = optional(fields, "COMMENT").map(str::to_string);
        qso.name = optional(fields, "NAME").map(str::to_string);
        qso.contest_id = optional(fields, "CONTEST_ID").map(str::to_string);
        qso.stx = optional(fields, "STX").map(str::to_string);
        qso.srx = optional(fields, "SRX").map(str::to_string);
        qso.tx_pwr = optional(fields, "TX_PWR").map(str::to_string);
        qso.adif_fields = fields.to_vec();
        qso.validate()?;
        Ok(qso)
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
            if dxcc == 0 || dxcc > 2000 {
                return Err(DomainError::Message(format!("dxcc entity {dxcc}")));
            }
        }
        if let Some(zone) = self.cqz {
            if !(1..=40).contains(&zone) {
                return Err(DomainError::Message(format!("cq zone {zone}")));
            }
        }
        if let Some(zone) = self.ituz {
            if !(1..=90).contains(&zone) {
                return Err(DomainError::Message(format!("itu zone {zone}")));
            }
        }
        if let Some(iota) = &self.iota {
            if !iota_ok(iota) {
                return Err(DomainError::Message(format!("invalid iota `{iota}`")));
            }
        }
        if let Some(state) = &self.state {
            if state.len() != 2 || !state.chars().all(|c| c.is_ascii_alphabetic()) {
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
    /// A value the operator edited is rewritten. Fields that were never part of
    /// the ADIF vocabulary stay in their original order.
    pub fn to_fields(&self) -> Vec<AdifField> {
        if self.adif_fields.is_empty() {
            return KNOWN
                .iter()
                .filter_map(|name| self.synthesized(name))
                .collect();
        }
        let mut out = Vec::with_capacity(self.adif_fields.len());
        let mut seen = BTreeSet::new();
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
                None => {}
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
            "DXCC" => self.dxcc.map(|n| n.to_string()),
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
            "STX" => self.stx.clone(),
            "SRX" => self.srx.clone(),
            "TX_PWR" => self.tx_pwr.clone(),
            _ => None,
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
    "SRX",
    "TX_PWR",
    "SIG",
    "SIG_INFO",
    "MY_SIG",
    "MY_SIG_INFO",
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
        "CALL" | "STATION_CALLSIGN" | "OPERATOR" | "GRIDSQUARE" | "MODE" | "BAND" | "SIG"
        | "MY_SIG" | "STATE" | "IOTA" => original.trim().eq_ignore_ascii_case(canonical),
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

fn optional_call(fields: &[AdifField], name: &str) -> Result<Option<Callsign>, DomainError> {
    optional(fields, name).map(Callsign::parse).transpose()
}

fn optional_u16(fields: &[AdifField], name: &'static str) -> Result<Option<u16>, DomainError> {
    match optional(fields, name) {
        None => Ok(None),
        Some(value) => value
            .trim()
            .parse()
            .map(Some)
            .map_err(|_| DomainError::Message(format!("invalid {name} `{value}`"))),
    }
}

fn optional_u8(fields: &[AdifField], name: &'static str) -> Result<Option<u8>, DomainError> {
    match optional(fields, name) {
        None => Ok(None),
        Some(value) => value
            .trim()
            .parse()
            .map(Some)
            .map_err(|_| DomainError::Message(format!("invalid {name} `{value}`"))),
    }
}

fn check_report(report: &str) -> Result<(), DomainError> {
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
}
