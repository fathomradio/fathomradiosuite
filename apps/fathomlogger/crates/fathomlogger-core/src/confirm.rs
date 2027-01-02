//! Confirmation reports, and where a confirmed station says it was.
//!
//! A report from LoTW or eQSL is an ADIF file. Each record is matched to a
//! contact in the log. The contact keeps what the operator logged: the place
//! the other station gave goes into fields of the logger's own beside it, and
//! [`PlaceFrom`] says which of them counts.

use std::collections::HashMap;

use serde::Deserialize;

use crate::adif_field::AdifField;
use crate::band::Band;
use crate::callsign::Callsign;
use crate::edit::check_text;
use crate::freq::parse_mhz_to_hz;
use crate::grid::Grid;
use crate::mode::Mode;
use crate::qso::{QslSource, Qso};
use crate::refs::iota_ok;
use crate::time::{UtcDate, UtcTime};

/// Two logs of one contact can differ by this much, as LoTW has it.
const MINUTES_APART: i64 = 30;

/// Start of the fields that hold a reported place.
pub const PLACE_FIELDS: &str = "APP_FATHOMLOGGER_PLACE_";
/// The ADIF fields that say where a station is.
const PLACE: [&str; 7] = ["DXCC", "STATE", "CNTY", "GRIDSQUARE", "CQZ", "ITUZ", "IOTA"];

/// Whose word decides where a station was, when counting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlaceFrom {
    /// The logged contact. The newest report fills in what it lacks.
    #[default]
    Log,
    /// The logged contact alone.
    None,
    /// The newest report.
    Last,
    Lotw,
    Eqsl,
}

/// One confirmed contact from a report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirmation {
    pub call: Callsign,
    pub date: UtcDate,
    pub time: UtcTime,
    pub band: Band,
    pub mode: Mode,
    /// The day it was confirmed, when the report says.
    received: Option<String>,
    place: Vec<(&'static str, String)>,
}

fn field<'a>(record: &'a [AdifField], name: &str) -> Option<&'a str> {
    record
        .iter()
        .find(|f| f.name.eq_ignore_ascii_case(name))
        .map(|f| f.value.trim())
        .filter(|v| !v.is_empty())
}

/// `raw` as the log would store it, or `None` when it cannot be right.
fn place_value(name: &str, raw: &str) -> Option<String> {
    let upper = raw.to_ascii_uppercase();
    let number = |most: u16| {
        let n = raw.parse::<u16>().ok()?;
        (1..=most).contains(&n).then(|| n.to_string())
    };
    match name {
        "DXCC" => number(2000),
        "CQZ" => number(40),
        "ITUZ" => number(90),
        "STATE" => {
            (raw.len() == 2 && raw.bytes().all(|b| b.is_ascii_alphabetic())).then_some(upper)
        }
        "GRIDSQUARE" => Some(Grid::parse(raw).ok()?.as_str().to_string()),
        "IOTA" => iota_ok(raw).then_some(upper),
        _ => check_text(raw, 100).is_ok().then_some(upper),
    }
}

impl Confirmation {
    /// Read one record of a report from `source`. `None` when it is not a
    /// confirmation, `Some(Err)` when it cannot be read.
    pub fn read(record: &[AdifField], source: QslSource) -> Option<Result<Self, String>> {
        let own = source.field();
        let says = |name: &str| field(record, name).map(|v| matches!(v, "Y" | "y" | "V" | "v"));
        // LoTW lists unconfirmed contacts too. Everything in an eQSL inbox is
        // a card, unless it says otherwise.
        let confirmed = says(own)
            .or_else(|| says("QSL_RCVD"))
            .unwrap_or(source == QslSource::Eqsl);
        confirmed.then(|| Self::read_confirmed(record))
    }

    fn read_confirmed(record: &[AdifField]) -> Result<Self, String> {
        let need = |name: &str| field(record, name).ok_or(format!("a record without {name}"));
        let call = Callsign::parse(need("CALL")?).map_err(|e| e.to_string())?;
        let about = |e: crate::DomainError| format!("{}: {e}", call.as_str());
        let band = match field(record, "BAND") {
            Some(band) => Band::parse(band).map_err(about)?,
            None => parse_mhz_to_hz(need("FREQ")?)
                .ok()
                .and_then(Band::from_hz)
                .ok_or(format!("{}: no band", call.as_str()))?,
        };
        Ok(Self {
            date: UtcDate::parse_adif(need("QSO_DATE")?).map_err(about)?,
            time: UtcTime::parse_adif(need("TIME_ON")?).map_err(about)?,
            band,
            mode: Mode::parse(need("MODE")?),
            received: field(record, "QSLRDATE")
                .and_then(|d| UtcDate::parse_adif(d).ok())
                .map(UtcDate::to_adif),
            place: PLACE
                .into_iter()
                .filter_map(|name| Some((name, place_value(name, field(record, name)?)?)))
                .collect(),
            call,
        })
    }

    /// `qso` with this confirmation from `source`, read as number `load`.
    /// What the operator logged stays as it is.
    pub fn record_on(&self, qso: &Qso, source: QslSource, load: u32) -> Qso {
        let mut next = qso.clone();
        if !qso.confirmed_by(source) {
            next.set_adif_value(source.field(), Some("Y"));
            if let (Some(day), Some(name)) = (&self.received, source.date_field()) {
                next.set_adif_value(name, Some(day));
            }
        }
        for name in PLACE {
            let value = self.place.iter().find(|(n, _)| *n == name);
            // A shorter report does not take back what an earlier one said.
            if let Some((_, value)) = value {
                next.set_adif_value(&place_field(source, name), Some(value));
            }
        }
        if next != *qso {
            next.set_adif_value(&place_field(source, "LOAD"), Some(&load.to_string()));
        }
        next
    }

    /// Where the report and the logged contact disagree, as
    /// `STATE MA, logged CT`.
    pub fn differs(&self, qso: &Qso) -> Vec<String> {
        self.place
            .iter()
            .filter_map(|(name, said)| {
                let logged = logged(qso, name)?;
                // A longer grid or a county in other capitals is no conflict.
                let same = match *name {
                    "GRIDSQUARE" => {
                        let short = said.len().min(logged.len());
                        said.get(..short)?
                            .eq_ignore_ascii_case(logged.get(..short)?)
                    }
                    "CNTY" => county(said) == county(&logged),
                    _ => said.eq_ignore_ascii_case(&logged),
                };
                (!same).then(|| format!("{name} {said}, logged {logged}"))
            })
            .collect()
    }
}

/// `MA, Middlesex` and `MA,MIDDLESEX` are one county.
fn county(raw: &str) -> String {
    raw.split(',')
        .map(|part| part.trim().to_ascii_uppercase())
        .collect::<Vec<_>>()
        .join(",")
}

fn logged(qso: &Qso, name: &str) -> Option<String> {
    match name {
        "DXCC" => qso.dxcc.map(|v| v.to_string()),
        "STATE" => qso.state.clone(),
        "GRIDSQUARE" => qso.grid.as_ref().map(|g| g.as_str().to_string()),
        "CQZ" => qso.cqz.map(|v| v.to_string()),
        "ITUZ" => qso.ituz.map(|v| v.to_string()),
        "IOTA" => qso.iota.clone(),
        _ => qso.adif_value(name).map(str::to_string),
    }
}

fn place_field(source: QslSource, name: &str) -> String {
    let source = match source {
        QslSource::Card => "CARD",
        QslSource::Lotw => "LOTW",
        QslSource::Eqsl => "EQSL",
    };
    format!("{PLACE_FIELDS}{source}_{name}")
}

/// The number for the next report read into a log.
pub fn next_load(contacts: &[Qso]) -> u32 {
    let loads = contacts.iter().flat_map(|qso| {
        QslSource::ALL
            .into_iter()
            .filter_map(|source| load_of(qso, source))
    });
    loads.max().unwrap_or(0).saturating_add(1)
}

fn load_of(qso: &Qso, source: QslSource) -> Option<u32> {
    qso.adif_value(&place_field(source, "LOAD"))?.parse().ok()
}

/// Finds the logged contact a confirmation is for.
pub struct Matcher<'a>(HashMap<(&'a str, Band), Vec<&'a Qso>>);

impl<'a> Matcher<'a> {
    pub fn new(contacts: &'a [Qso]) -> Self {
        let mut by_call: HashMap<_, Vec<_>> = HashMap::new();
        for qso in contacts {
            if let Some(band) = qso.band {
                by_call
                    .entry((qso.call.as_str(), band))
                    .or_default()
                    .push(qso);
            }
        }
        Self(by_call)
    }

    /// The contact with the same call, band and kind of mode, nearest in time
    /// and at most half an hour away.
    pub fn find(&self, of: &Confirmation) -> Option<&'a Qso> {
        let minutes = |date: UtcDate, time: UtcTime| {
            date.julian_day() * 1440 + i64::from(time.hour()) * 60 + i64::from(time.minute())
        };
        let at = minutes(of.date, of.time);
        self.0
            .get(&(of.call.as_str(), of.band))?
            .iter()
            .filter(|qso| {
                let mode = qso.mode.as_ref();
                mode.is_some_and(|mode| mode.family() == of.mode.family())
            })
            .map(|qso| {
                let apart = (minutes(qso.qso_date, qso.time_on) - at).abs();
                (apart, qso.mode.as_ref() != Some(&of.mode), *qso)
            })
            .filter(|(apart, ..)| *apart <= MINUTES_APART)
            .min_by_key(|(apart, other_mode, qso)| (*apart, *other_mode, qso.id))
            .map(|(.., qso)| qso)
    }
}

impl PlaceFrom {
    /// Put the place that counts on this copy of a contact. Never save it.
    pub fn place(self, qso: &mut Qso) {
        let only = match self {
            Self::None => return,
            Self::Lotw => Some(QslSource::Lotw),
            Self::Eqsl => Some(QslSource::Eqsl),
            Self::Log | Self::Last => None,
        };
        let newest = QslSource::ALL
            .into_iter()
            .filter(|source| only.is_none_or(|only| only == *source))
            .filter_map(|source| Some((load_of(qso, source)?, source)))
            .max();
        let Some((_, source)) = newest else {
            return;
        };
        let said: Vec<(&str, String)> = PLACE
            .into_iter()
            .filter_map(|name| {
                let value = qso.adif_value(&place_field(source, name))?;
                // The file may have been edited by hand since.
                Some((name, place_value(name, value)?))
            })
            .collect();
        let get = |name: &str| {
            said.iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| v.as_str())
        };
        let clash = |name: &str, now: Option<String>| match (get(name), now) {
            (Some(said), Some(now)) => said != now,
            _ => false,
        };
        let other_entity = qso.in_no_entity() && get("DXCC").is_some()
            || clash("DXCC", qso.dxcc.map(|v| v.to_string()));
        let other_state = other_entity || clash("STATE", qso.state.clone());
        if self == Self::Log {
            // What is logged stays, and a report about somewhere else has
            // nothing to add to it.
            if !other_state {
                for (name, value) in &said {
                    if logged(qso, name).is_none() {
                        set(qso, name, Some(value));
                    }
                }
            }
            return;
        }
        // The rest of the old place does not belong to the new one.
        if other_entity {
            for name in PLACE {
                set(qso, name, None);
            }
        } else if other_state {
            for name in ["CNTY", "GRIDSQUARE", "CQZ", "ITUZ"] {
                set(qso, name, None);
            }
        }
        for (name, value) in &said {
            set(qso, name, Some(value));
        }
    }
}

fn set(qso: &mut Qso, name: &str, value: Option<&str>) {
    match name {
        "DXCC" => qso.dxcc = value.and_then(|v| v.parse().ok()),
        "STATE" => qso.state = value.map(str::to_string),
        "GRIDSQUARE" => qso.grid = value.and_then(|v| Grid::parse(v).ok()),
        "CQZ" => qso.cqz = value.and_then(|v| v.parse().ok()),
        "ITUZ" => qso.ituz = value.and_then(|v| v.parse().ok()),
        "IOTA" => qso.iota = value.map(str::to_string),
        _ => qso.set_adif_value(name, value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(fields: &[(&str, &str)]) -> Vec<AdifField> {
        let base = [
            ("CALL", "K1ABC"),
            ("BAND", "20M"),
            ("MODE", "CW"),
            ("QSO_DATE", "20261222"),
            ("TIME_ON", "1210"),
        ];
        let named = |name: &str| fields.iter().any(|(n, _)| *n == name);
        base.iter()
            .filter(|(name, _)| !named(name))
            .chain(fields)
            .map(|(n, v)| AdifField::new(*n, *v))
            .collect()
    }

    fn logged_at(id: i64, fields: &[(&str, &str)]) -> Qso {
        let mut qso = Qso::from_fields(&record(fields)).unwrap();
        qso.id = Some(crate::QsoId(id));
        qso
    }

    fn lotw(fields: &[(&str, &str)]) -> Confirmation {
        let mut all = vec![("QSL_RCVD", "Y")];
        all.extend(fields);
        Confirmation::read(&record(&all), QslSource::Lotw)
            .unwrap()
            .unwrap()
    }

    #[test]
    fn a_report_finds_its_contact() {
        let log = [
            logged_at(1, &[("TIME_ON", "1200")]),
            logged_at(2, &[("TIME_ON", "1215")]),
            logged_at(3, &[("MODE", "SSB")]),
            logged_at(4, &[("QSO_DATE", "20261221"), ("TIME_ON", "2350")]),
        ];
        let find =
            |fields: &[(&str, &str)]| Matcher::new(&log).find(&lotw(fields)).and_then(|q| q.id);
        let id = |id| Some(crate::QsoId(id));
        assert_eq!(find(&[]), id(2));
        assert_eq!(find(&[("MODE", "USB")]), id(3), "both are phone");
        assert_eq!(find(&[("TIME_ON", "0005")]), id(4), "across midnight");
        assert_eq!(find(&[("TIME_ON", "1246")]), None);
        assert_eq!(find(&[("BAND", "40M")]), None);
        assert_eq!(find(&[("CALL", "K1ABD")]), None);

        // LoTW lists what is not confirmed as well. An eQSL inbox does not.
        let read = |fields: &[(&str, &str)], source| Confirmation::read(&record(fields), source);
        assert!(read(&[("QSL_RCVD", "N")], QslSource::Lotw).is_none());
        assert!(read(&[], QslSource::Lotw).is_none());
        assert!(read(&[], QslSource::Eqsl).unwrap().is_ok());
        assert!(read(&[("BAND", "x")], QslSource::Eqsl).unwrap().is_err());
    }

    #[test]
    fn the_logged_place_stays_and_the_choice_decides_what_counts() {
        let stored = logged_at(
            1,
            &[("DXCC", "291"), ("STATE", "CT"), ("CNTY", "CT,Hartford")],
        );
        let from_lotw = lotw(&[
            ("DXCC", "291"),
            ("STATE", "ma"),
            ("CNTY", "MA,Middlesex"),
            ("CQZ", "99"),
            ("QSLRDATE", "20261223"),
        ]);
        assert_eq!(from_lotw.differs(&stored).len(), 2);
        let one = from_lotw.record_on(&stored, QslSource::Lotw, 1);
        assert!(one.confirmed_by(QslSource::Lotw));
        assert_eq!(one.adif_value("LOTW_QSLRDATE"), Some("20261223"));
        assert_eq!(
            (one.state.as_deref(), one.adif_value("CNTY")),
            (Some("CT"), Some("CT,Hartford"))
        );
        assert_eq!(
            from_lotw.record_on(&one, QslSource::Lotw, 2),
            one,
            "read again"
        );

        let eqsl = Confirmation::read(&record(&[("GRIDSQUARE", "FN31")]), QslSource::Eqsl);
        let two = eqsl.unwrap().unwrap().record_on(&one, QslSource::Eqsl, 2);
        assert_eq!(next_load(std::slice::from_ref(&two)), 3);
        let counts = |from: PlaceFrom| {
            let mut qso = two.clone();
            from.place(&mut qso);
            let text = |v: Option<&str>| v.unwrap_or("-").to_string();
            let grid = qso.grid.as_ref().map(Grid::as_str);
            [
                text(qso.state.as_deref()),
                text(qso.adif_value("CNTY")),
                text(grid),
            ]
            .join(" ")
        };
        assert_eq!(counts(PlaceFrom::None), "CT CT,Hartford -");
        assert_eq!(counts(PlaceFrom::Log), "CT CT,Hartford FN31");
        assert_eq!(counts(PlaceFrom::Last), "CT CT,Hartford FN31");
        assert_eq!(counts(PlaceFrom::Lotw), "MA MA,MIDDLESEX -");
        assert_eq!(counts(PlaceFrom::Eqsl), "CT CT,Hartford FN31");
    }

    #[test]
    fn another_entity_leaves_nothing_of_the_old_place() {
        let stored = logged_at(1, &[("DXCC", "291"), ("STATE", "CT"), ("CQZ", "5")]);
        let mut qso =
            lotw(&[("DXCC", "1"), ("GRIDSQUARE", "FN03")]).record_on(&stored, QslSource::Lotw, 1);
        let mut kept = qso.clone();
        PlaceFrom::Log.place(&mut kept);
        assert_eq!((kept.dxcc, kept.grid), (Some(291), None));
        PlaceFrom::Lotw.place(&mut qso);
        assert_eq!((qso.dxcc, qso.state, qso.cqz), (Some(1), None, None));
        assert_eq!(qso.grid.unwrap().as_str(), "FN03");
    }
}
