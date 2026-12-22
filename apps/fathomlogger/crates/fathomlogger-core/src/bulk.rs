//! Corrections across many contacts, and finding contacts logged twice.
//! A [`BulkFix`] changes one thing and keeps every other field, including
//! application-defined and user-defined ADIF fields.

use serde::{Deserialize, Serialize};

use crate::adif_field::AdifField;
use crate::band::Band;
use crate::callsign::Callsign;
use crate::edit::set_reference;
use crate::entry::EntryProblem;
use crate::mode::Mode;
use crate::qso::{Qso, QsoId};
use crate::time::{UtcDate, UtcTime};

/// One correction for a set of contacts. Empty text clears the value, except
/// for the band and mode, which every contact needs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum BulkFix {
    /// A frequency outside the new band is cleared: it was the wrong one.
    Band { band: String },
    /// Clears the submode, which belonged to the old mode.
    Mode { mode: String },
    /// `STATION_CALLSIGN`, the call used on the air.
    StationCall { call: String },
    /// `OPERATOR`, the person at the key.
    Operator { call: String },
    /// The operator's own park list or summit.
    MyRef { reference: String },
    /// Move the start, and the end when recorded, by whole minutes. For a
    /// computer clock or time zone that was off.
    ShiftTime { minutes: i64 },
}

const MINUTES_A_DAY: i64 = 24 * 60;

/// A day and minute moved by `minutes`, keeping the seconds.
fn shift(date: UtcDate, time: UtcTime, minutes: i64) -> Result<(UtcDate, UtcTime), EntryProblem> {
    let total = date.julian_day() * MINUTES_A_DAY
        + i64::from(time.hour()) * 60
        + i64::from(time.minute())
        + minutes;
    let refuse = |_| EntryProblem {
        field: "minutes",
        message: format!("moving by {minutes} minutes leaves the calendar"),
    };
    let day = UtcDate::from_julian_day(total.div_euclid(MINUTES_A_DAY)).map_err(refuse)?;
    let minute = total.rem_euclid(MINUTES_A_DAY);
    let time =
        UtcTime::new((minute / 60) as u8, (minute % 60) as u8, time.second()).map_err(refuse)?;
    Ok((day, time))
}

fn set_field(fields: &mut Vec<AdifField>, name: &str, value: String) {
    match fields
        .iter_mut()
        .find(|f| f.name.eq_ignore_ascii_case(name))
    {
        Some(f) => f.value = value,
        None => fields.push(AdifField::new(name, value)),
    }
}

impl BulkFix {
    /// `stored` with this correction. Refuses, naming the field, a value the
    /// entry line would refuse.
    pub fn apply(&self, stored: &Qso) -> Result<Qso, EntryProblem> {
        let problem = |field: &'static str, message: String| EntryProblem { field, message };
        let call = |raw: &str| -> Result<Option<Callsign>, EntryProblem> {
            let raw = raw.trim();
            (!raw.is_empty())
                .then(|| Callsign::parse(raw).map_err(|e| problem("call", e.to_string())))
                .transpose()
        };
        let mut qso = stored.clone();
        match self {
            BulkFix::Band { band } => {
                let band = Band::parse(band.trim()).map_err(|e| problem("band", e.to_string()))?;
                if qso.freq_hz.is_some_and(|hz| !band.contains_hz(hz)) {
                    qso.freq_hz = None;
                }
                qso.band = Some(band);
            }
            BulkFix::Mode { mode } => {
                let mode = mode.trim();
                if mode.is_empty() {
                    return Err(problem("mode", "type a mode".into()));
                }
                let mode = Mode::parse(mode);
                if Some(&mode) != stored.mode.as_ref() {
                    qso.submode = None;
                }
                qso.mode = Some(mode);
            }
            BulkFix::StationCall { call: raw } => qso.station_call = call(raw)?,
            BulkFix::Operator { call: raw } => qso.operator = call(raw)?,
            BulkFix::MyRef { reference } => set_reference(
                reference,
                "reference",
                &mut qso.my_sig,
                &mut qso.my_sig_info,
            )?,
            BulkFix::ShiftTime { minutes } => {
                (qso.qso_date, qso.time_on) = shift(stored.qso_date, stored.time_on, *minutes)?;
                if let Some(off) = stored.time_off {
                    let date_off = stored
                        .adif_value("QSO_DATE_OFF")
                        .and_then(|d| UtcDate::parse_adif(d).ok());
                    let (day, time) = shift(date_off.unwrap_or(stored.qso_date), off, *minutes)?;
                    qso.time_off = Some(time);
                    if date_off.is_some() {
                        set_field(&mut qso.adif_fields, "QSO_DATE_OFF", day.to_adif());
                    }
                }
            }
        }
        qso.validate().map_err(|e| problem("call", e.to_string()))?;
        Ok(qso)
    }
}

/// Contacts that look logged more than once: the same call, band and mode
/// within `minutes` of the one before, through the same satellite if any. Each group is oldest first, and the
/// groups are in log order. `qsos` may be in any order.
pub fn find_duplicates(qsos: &[Qso], minutes: u32) -> Vec<Vec<QsoId>> {
    let at = |q: &Qso| {
        q.qso_date.julian_day() * MINUTES_A_DAY * 60
            + i64::from(q.time_on.millis_since_midnight() / 1000)
    };
    let mut sorted: Vec<&Qso> = qsos.iter().filter(|q| q.id.is_some()).collect();
    sorted.sort_by_key(|q| {
        (
            q.call.as_str().to_string(),
            q.band,
            q.mode.as_ref().map(|m| m.as_adif().to_string()),
            q.via_satellite(),
            q.satellite().map(str::to_ascii_uppercase),
            at(q),
        )
    });
    let window = i64::from(minutes) * 60;
    let mut groups: Vec<(i64, Vec<QsoId>)> = Vec::new();
    let mut run: Vec<&Qso> = Vec::new();
    let mut close = |run: &mut Vec<&Qso>| {
        if run.len() > 1 {
            groups.push((at(run[0]), run.iter().filter_map(|q| q.id).collect()));
        }
        run.clear();
    };
    for q in sorted {
        let same = run.last().is_some_and(|p| {
            p.call == q.call
                && p.band == q.band
                && p.mode == q.mode
                && p.same_path(q)
                && at(q) - at(p) <= window
        });
        if !same {
            close(&mut run);
        }
        run.push(q);
    }
    close(&mut run);
    groups.sort_by_key(|(first, ids)| (*first, ids[0].0));
    groups.into_iter().map(|(_, ids)| ids).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn qso(id: i64, call: &str, date: &str, time: &str, extra: &[(&str, &str)]) -> Qso {
        let mut fields = vec![
            AdifField::new("CALL", call),
            AdifField::new("QSO_DATE", date),
            AdifField::new("TIME_ON", time),
            AdifField::new("FREQ", "14.025"),
            AdifField::new("MODE", "CW"),
            AdifField::new("APP_EXAMPLE_NOTE", "kept"),
        ];
        fields.extend(extra.iter().map(|(n, v)| AdifField::new(*n, *v)));
        let mut q = Qso::from_fields(&fields).unwrap();
        q.id = Some(QsoId(id));
        q
    }

    fn value(q: &Qso, name: &str) -> Option<String> {
        q.to_fields()
            .into_iter()
            .find(|f| f.name == name)
            .map(|f| f.value)
    }

    #[test]
    fn a_band_or_mode_fix_keeps_every_other_field() {
        let q = qso(1, "K1ABC", "20261217", "194400", &[("SUBMODE", "PCW")]);
        let fixed = BulkFix::Band { band: "40m".into() }.apply(&q).unwrap();
        assert_eq!(fixed.band, Some(Band::M40));
        assert_eq!(fixed.freq_hz, None, "14.025 MHz is not on 40 m");
        assert_eq!(value(&fixed, "APP_EXAMPLE_NOTE").as_deref(), Some("kept"));
        let same = BulkFix::Band { band: "20M".into() }.apply(&q).unwrap();
        assert_eq!(same, q);

        let fixed = BulkFix::Mode { mode: "ssb".into() }.apply(&q).unwrap();
        assert_eq!(fixed.mode.as_ref().map(|m| m.as_adif()), Some("SSB"));
        assert_eq!(fixed.submode, None);
        assert_eq!(
            BulkFix::Mode { mode: " ".into() }
                .apply(&q)
                .unwrap_err()
                .field,
            "mode"
        );
        assert_eq!(
            BulkFix::Band { band: "11M".into() }
                .apply(&q)
                .unwrap_err()
                .field,
            "band"
        );
    }

    #[test]
    fn station_operator_and_park_fixes_set_or_clear() {
        let q = qso(1, "K1ABC", "20261217", "194400", &[("OPERATOR", "K1AMXT")]);
        let fixed = BulkFix::StationCall {
            call: "n0call".into(),
        }
        .apply(&q)
        .unwrap();
        assert_eq!(value(&fixed, "STATION_CALLSIGN").as_deref(), Some("N0CALL"));
        let fixed = BulkFix::Operator {
            call: String::new(),
        }
        .apply(&q)
        .unwrap();
        assert_eq!(fixed.operator, None);
        assert_eq!(
            BulkFix::Operator {
                call: "not a call".into()
            }
            .apply(&q)
            .unwrap_err()
            .field,
            "call"
        );

        let fixed = BulkFix::MyRef {
            reference: "us-9998,us-9997".into(),
        }
        .apply(&q)
        .unwrap();
        assert_eq!(value(&fixed, "MY_SIG").as_deref(), Some("POTA"));
        assert_eq!(
            value(&fixed, "MY_POTA_REF").as_deref(),
            Some("US-9998,US-9997")
        );
        let cleared = BulkFix::MyRef {
            reference: String::new(),
        }
        .apply(&fixed)
        .unwrap();
        assert_eq!(
            (value(&cleared, "MY_SIG"), value(&cleared, "MY_POTA_REF")),
            (None, None)
        );
        assert_eq!(
            BulkFix::MyRef {
                reference: "nowhere".into()
            }
            .apply(&q)
            .unwrap_err()
            .field,
            "reference"
        );
    }

    #[test]
    fn a_time_shift_crosses_midnight_and_moves_the_end_too() {
        let q = qso(
            1,
            "K1ABC",
            "20261231",
            "233012",
            &[("TIME_OFF", "235500"), ("QSO_DATE_OFF", "20261231")],
        );
        let fixed = BulkFix::ShiftTime { minutes: 60 }.apply(&q).unwrap();
        assert_eq!(value(&fixed, "QSO_DATE").as_deref(), Some("20270101"));
        assert_eq!(value(&fixed, "TIME_ON").as_deref(), Some("003012"));
        assert_eq!(value(&fixed, "TIME_OFF").as_deref(), Some("005500"));
        assert_eq!(value(&fixed, "QSO_DATE_OFF").as_deref(), Some("20270101"));
        let back = BulkFix::ShiftTime { minutes: -60 }.apply(&fixed).unwrap();
        assert_eq!(back, q);
    }

    #[test]
    fn duplicates_are_the_same_call_band_and_mode_close_together() {
        let mut other_mode = qso(5, "K1ABC", "20261217", "194500", &[]);
        other_mode.mode = Some(Mode::parse("SSB"));
        let log = [
            qso(1, "K1ABC", "20261217", "194400", &[]),
            qso(2, "W1AMXY", "20261217", "194600", &[]),
            qso(3, "K1ABC", "20261217", "194700", &[]),
            qso(4, "K1ABC", "20261217", "210000", &[]),
            other_mode,
            qso(6, "W1AMXY", "20261217", "194600", &[]),
        ];
        let groups = find_duplicates(&log, 10);
        assert_eq!(
            groups,
            vec![vec![QsoId(1), QsoId(3)], vec![QsoId(2), QsoId(6)]]
        );
        assert_eq!(find_duplicates(&log, 0), vec![vec![QsoId(2), QsoId(6)]]);
    }
}
