//! The entry line: what the operator typed, checked before Enter and turned
//! into a [`Qso`] on Enter.
//!
//! [`check_entry`] runs on every keystroke. It finds the band from the
//! frequency, reports each field that would stop the contact from logging,
//! and finds a dupe: the same call, band and mode inside the operator's dupe
//! window. [`build_qso`] makes the contact. The station fields come from the
//! profile; the operator's typing wins where both exist.
//!
//! Neither function touches storage. The shell reads recent contacts through
//! the logbook thread and passes them in.

use crate::adif_field::AdifField;
use crate::band::Band;
use crate::callsign::Callsign;
use crate::edit::{check_text, MAX_COMMENT, MAX_EXCHANGE, MAX_REPORT};
use crate::handoff::utc_from_ms;
use crate::mode::Mode;
use crate::qso::{Qso, QsoId};
use crate::refs::{parse_park_list, FloraRef, SummitRef};
use crate::satellite::satellite_name;
use crate::station::StationProfile;
use crate::time::{UtcDate, UtcTime};

/// Dupe window for a general log, in minutes, unless the operator sets one.
pub const DEFAULT_DUPE_MINUTES: u32 = 30;

/// The fields of the entry line, as typed.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EntryLine {
    pub call: String,
    /// The other station’s grid, only when reviewed by the operator.
    pub grid: Option<crate::Grid>,
    pub rst_sent: String,
    pub rst_rcvd: String,
    pub exchange_sent: String,
    pub exchange_rcvd: String,
    pub comment: String,
    /// The other station's park list (`K-0001,K-0002`) or summit.
    pub their_ref: String,
    /// The operator's own park list or summit, when it differs from the profile.
    pub my_ref: String,
    /// From the rig when a suite app owns it, else typed.
    pub freq_hz: Option<u64>,
    pub mode: String,
    /// Who made the contact, when that is not the profile's operator: a draft
    /// parked before the operator changed. Empty is the station call itself.
    pub operator: Option<String>,
    /// The satellite the contact went through. `freq_hz` is then the uplink.
    /// `None` for a contact without one, and empty when it is not named yet.
    pub satellite: Option<String>,
    /// The downlink the other station was heard on, with a satellite only.
    pub down_hz: Option<u64>,
    /// When the contact began, in milliseconds since 1970, if that is not
    /// when it is logged.
    pub start_ms: Option<i64>,
    /// When it ended. Without one, a contact with a start ended when logged.
    pub end_ms: Option<i64>,
    /// The band, when the frequency is not known.
    pub band: Option<Band>,
    /// `USB` with `SSB`, or `DMR` with `DIGITALVOICE`.
    pub submode: Option<String>,
}

impl EntryLine {
    /// When the contact began, given the time now.
    fn began(&self, now: (UtcDate, UtcTime)) -> Result<(UtcDate, UtcTime), String> {
        let Some(ms) = self.start_ms else {
            return Ok(now);
        };
        let began = utc_from_ms(ms).map_err(|e| e.to_string())?;
        // A radio's or another app's clock can be a little ahead.
        if minutes(began) - minutes(now) > 5 {
            return Err("the contact starts in the future".into());
        }
        Ok(began)
    }

    /// When it ended, for a contact with a start of its own.
    fn ended(&self, now: (UtcDate, UtcTime)) -> Result<Option<(UtcDate, UtcTime)>, String> {
        let began = self.began(now)?;
        let ended = match self.end_ms {
            Some(ms) => utc_from_ms(ms).map_err(|e| e.to_string())?,
            None if self.start_ms.is_some() => now.max(began),
            None => return Ok(None),
        };
        if ended < began {
            return Err("the contact ends before it starts".into());
        }
        if minutes(ended) - minutes(now) > 5 {
            return Err("the contact ends in the future".into());
        }
        Ok(Some(ended))
    }
}

/// A field that stops the contact from logging.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryProblem {
    /// `call`, `freqHz`, `mode`, `started`, `theirRef`, `myRef`, `operator` or `satellite`.
    pub field: &'static str,
    pub message: String,
}

/// What the readouts show before Enter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntryCheck {
    pub band: Option<Band>,
    /// The earlier contact this one would duplicate.
    pub dupe_of: Option<QsoId>,
    pub problems: Vec<EntryProblem>,
}

impl EntryCheck {
    /// True when Enter would log the contact without asking.
    pub fn ready(&self) -> bool {
        self.problems.is_empty() && self.dupe_of.is_none()
    }
}

/// An activation reference: POTA parks, a SOTA summit or WWFF areas.
pub(crate) enum Reference {
    Parks(String),
    Summit(String),
    Flora(String),
}

pub(crate) fn reference(raw: &str) -> Result<Option<Reference>, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    if let Ok(summit) = SummitRef::parse(raw) {
        return Ok(Some(Reference::Summit(summit.as_str().to_string())));
    }
    if let Some(areas) = FloraRef::list(raw) {
        let areas: Vec<&str> = areas.iter().map(|a| a.as_str()).collect();
        return Ok(Some(Reference::Flora(areas.join(","))));
    }
    parse_park_list(raw)
        .map(|parks| {
            Some(Reference::Parks(
                parks
                    .iter()
                    .map(|p| p.as_str())
                    .collect::<Vec<_>>()
                    .join(","),
            ))
        })
        .map_err(|_| format!("{raw} is not a park list, a summit or a WWFF area"))
}

/// Check the entry line against `recent` contacts, newest first or in any
/// order. `at` is the time the contact would be logged.
pub fn check_entry(
    line: &EntryLine,
    recent: &[Qso],
    at: (UtcDate, UtcTime),
    dupe_minutes: u32,
) -> EntryCheck {
    let mut check = EntryCheck::default();
    let call = match Callsign::parse(line.call.trim()) {
        Ok(call) => Some(call),
        Err(err) => {
            if !line.call.trim().is_empty() {
                check.problems.push(EntryProblem {
                    field: "call",
                    message: err.to_string(),
                });
            } else {
                check.problems.push(EntryProblem {
                    field: "call",
                    message: "type a call".into(),
                });
            }
            None
        }
    };
    match line.freq_hz {
        Some(hz) => match Band::from_hz(hz) {
            Some(band) => check.band = Some(band),
            None => check.problems.push(EntryProblem {
                field: "freqHz",
                message: format!("{hz} Hz is outside the amateur bands"),
            }),
        },
        None if line.band.is_some() => check.band = line.band,
        None => check.problems.push(EntryProblem {
            field: "freqHz",
            message: "no frequency".into(),
        }),
    }
    if line.mode.trim().is_empty() {
        check.problems.push(EntryProblem {
            field: "mode",
            message: "no mode".into(),
        });
    }
    for (field, raw, max) in [
        ("rstSent", &line.rst_sent, MAX_REPORT),
        ("rstRcvd", &line.rst_rcvd, MAX_REPORT),
        ("exchangeSent", &line.exchange_sent, MAX_EXCHANGE),
        ("exchangeRcvd", &line.exchange_rcvd, MAX_EXCHANGE),
        ("comment", &line.comment, MAX_COMMENT),
    ] {
        if let Err(message) = check_text(raw, max) {
            check.problems.push(EntryProblem { field, message });
        }
    }
    if let Err(message) = line.ended(at) {
        check.problems.push(EntryProblem {
            field: "started",
            message,
        });
    }
    for (field, raw) in [("theirRef", &line.their_ref), ("myRef", &line.my_ref)] {
        if let Err(message) = reference(raw) {
            check.problems.push(EntryProblem { field, message });
        }
    }
    if let Err(message) = named_operator(line) {
        check.problems.push(EntryProblem {
            field: "operator",
            message,
        });
    }
    let satellite = match line.satellite.as_deref().map(satellite_name).transpose() {
        Ok(name) => name,
        Err(message) => {
            check.problems.push(EntryProblem {
                field: "satellite",
                message,
            });
            None
        }
    };
    if let (Some(call), Some(band)) = (call, check.band) {
        let mode = Mode::parse(line.mode.trim());
        let now = minutes(line.began(at).unwrap_or(at));
        check.dupe_of = recent
            .iter()
            .filter(|q| q.call == call && q.band == Some(band) && q.mode.as_ref() == Some(&mode))
            .filter(|q| {
                let name = q.satellite().map(str::to_ascii_uppercase);
                q.via_satellite() == satellite.is_some() && name == satellite
            })
            .filter(|q| {
                let then = minutes((q.qso_date, q.time_on));
                // A contact logged late can come before one already in the log.
                (now >= then || line.start_ms.is_some())
                    && (now - then).abs() < i64::from(dupe_minutes)
            })
            .find_map(|q| q.id);
    }
    check
}

/// The operator the line names. `None` leaves it to the profile, `Some(None)`
/// is a contact with no separate operator.
fn named_operator(line: &EntryLine) -> Result<Option<Option<Callsign>>, String> {
    match line.operator.as_deref().map(str::trim) {
        None => Ok(None),
        Some("") => Ok(Some(None)),
        Some(call) => Callsign::parse(call)
            .map(|call| Some(Some(call)))
            .map_err(|e| format!("operator: {e}")),
    }
}

/// Minutes on a continuous scale, enough to compare two UTC times.
fn minutes((date, time): (UtcDate, UtcTime)) -> i64 {
    date.julian_day() * 1440 + i64::from(time.hour()) * 60 + i64::from(time.minute())
}

/// Make the contact. Fails with the first problem [`check_entry`] would
/// report; a dupe is not a failure here, because the operator confirmed it.
pub fn build_qso(
    line: &EntryLine,
    profile: Option<&StationProfile>,
    at: (UtcDate, UtcTime),
) -> Result<Qso, EntryProblem> {
    if let Some(problem) = check_entry(line, &[], at, 0).problems.into_iter().next() {
        return Err(problem);
    }
    let problem = |field, message: String| EntryProblem { field, message };
    let call = Callsign::parse(line.call.trim()).map_err(|e| problem("call", e.to_string()))?;
    let began = line.began(at).map_err(|m| problem("started", m))?;
    let ended = line.ended(at).map_err(|m| problem("started", m))?;
    let mut qso = Qso::new(call, began.0, began.1);
    qso.time_off = ended.map(|(_, time)| time);
    qso.grid = line.grid.clone();
    qso.freq_hz = line.freq_hz;
    qso.band = line.freq_hz.and_then(Band::from_hz).or(line.band);
    qso.mode = Some(Mode::parse(line.mode.trim()));
    let text = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_string());
    qso.submode = line
        .submode
        .as_deref()
        .and_then(text)
        .map(|s| s.to_ascii_uppercase());
    qso.rst_sent = text(&line.rst_sent);
    qso.rst_rcvd = text(&line.rst_rcvd);
    qso.stx = text(&line.exchange_sent);
    qso.srx = text(&line.exchange_rcvd);
    qso.comment = text(&line.comment);
    match reference(&line.their_ref).map_err(|m| problem("theirRef", m))? {
        Some(Reference::Parks(parks)) => {
            qso.sig = Some("POTA".into());
            qso.sig_info = Some(parks);
        }
        Some(Reference::Summit(summit)) => {
            qso.sig = Some("SOTA".into());
            qso.sig_info = Some(summit);
        }
        Some(Reference::Flora(areas)) => {
            qso.sig = Some("WWFF".into());
            qso.sig_info = Some(areas);
        }
        None => {}
    }
    if let Some(profile) = profile {
        qso.station_call = Some(profile.call.clone());
        qso.operator = profile.operator.clone();
        qso.my_sig = profile.my_sig.clone();
        qso.my_sig_info = profile.my_sig_info.clone();
        qso.tx_pwr = profile.power_w.map(|w| format!("{w}"));
        let mut extra = Vec::new();
        if let Some(grid) = &profile.grid {
            extra.push(AdifField::new("MY_GRIDSQUARE", grid.as_str()));
        }
        if let Some(antenna) = &profile.antenna {
            extra.push(AdifField::new("MY_ANTENNA", antenna));
        }
        if let Some(rig) = &profile.rig {
            extra.push(AdifField::new("MY_RIG", rig));
        }
        qso.adif_fields = extra;
    }
    if let Some((day, _)) = ended.filter(|(day, _)| *day != began.0) {
        qso.set_adif_value("QSO_DATE_OFF", Some(&day.to_adif()));
    }
    if let Some(name) = &line.satellite {
        let name = satellite_name(name).map_err(|m| problem("satellite", m))?;
        qso.set_satellite(&name);
        qso.set_downlink(line.down_hz.filter(|hz| *hz > 0));
    }
    match reference(&line.my_ref).map_err(|m| problem("myRef", m))? {
        Some(Reference::Parks(parks)) => {
            qso.my_sig = Some("POTA".into());
            qso.my_sig_info = Some(parks);
        }
        Some(Reference::Summit(summit)) => {
            qso.my_sig = Some("SOTA".into());
            qso.my_sig_info = Some(summit);
        }
        Some(Reference::Flora(areas)) => {
            qso.my_sig = Some("WWFF".into());
            qso.my_sig_info = Some(areas);
        }
        None => {}
    }
    qso.validate().map_err(|e| problem("call", e.to_string()))?;
    if let Some(operator) = named_operator(line).map_err(|m| problem("operator", m))? {
        qso.operator = operator;
    }
    Ok(qso)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::Grid;

    fn at(date: &str, time: &str) -> (UtcDate, UtcTime) {
        (
            UtcDate::parse_adif(date).unwrap(),
            UtcTime::parse_adif(time).unwrap(),
        )
    }

    #[test]
    fn a_text_too_long_for_its_box_is_named() {
        let mut long = line("K1ABC");
        long.rst_sent = "599599599".into();
        long.comment = "a\tb".into();
        let problems = check_entry(&long, &[], at("20261217", "1944"), 0).problems;
        let fields: Vec<_> = problems.iter().map(|p| p.field).collect();
        assert_eq!(fields, ["rstSent", "comment"]);
        assert_eq!(problems[0].message, "at most 8 characters");
    }

    /// 2026-12-17 23:50 UTC.
    const LATE: i64 = 1_797_551_400_000;

    #[test]
    fn a_contact_keeps_the_time_it_was_captured() {
        let mut phone = line("K1ABC");
        phone.mode = "SSB".into();
        phone.submode = Some("lsb".into());
        phone.start_ms = Some(LATE);
        let qso = build_qso(&phone, None, at("20261218", "0005")).unwrap();
        assert_eq!(
            (qso.qso_date, qso.time_on),
            at("20261217", "2350"),
            "not when it is logged"
        );
        assert_eq!(qso.time_off, Some(at("20261218", "0005").1));
        assert_eq!(qso.adif_value("QSO_DATE_OFF"), Some("20261218"));
        assert_eq!(qso.submode.as_deref(), Some("LSB"));
        phone.end_ms = Some(LATE + 60_000);
        let qso = build_qso(&phone, None, at("20261218", "0005")).unwrap();
        assert_eq!(qso.time_off, Some(at("20261217", "2351").1));
        assert_eq!(qso.adif_value("QSO_DATE_OFF"), None);

        for (began, ended) in [(LATE + 3_600_000, None), (LATE, Some(LATE - 60_000))] {
            phone.start_ms = Some(began);
            phone.end_ms = ended;
            let problems = check_entry(&phone, &[], at("20261217", "2355"), 30).problems;
            assert_eq!(problems.len(), 1);
            assert_eq!(problems[0].field, "started");
            assert!(build_qso(&phone, None, at("20261217", "2355")).is_err());
        }
        // An ordinary contact has no end, as before.
        let plain = build_qso(&line("K1ABC"), None, at("20261217", "2355")).unwrap();
        assert_eq!(plain.time_off, None);
    }

    #[test]
    fn a_contact_logged_late_is_checked_at_its_own_time() {
        let mut late = line("K1ABC");
        late.start_ms = Some(LATE);
        let after = [logged("K1ABC", 1, "2355")];
        let now = at("20261218", "0100");
        assert_eq!(check_entry(&late, &after, now, 30).dupe_of, Some(QsoId(1)));
        late.start_ms = Some(LATE - 7_200_000);
        assert_eq!(check_entry(&late, &after, now, 30).dupe_of, None);
    }

    #[test]
    fn a_band_stands_in_for_an_unknown_frequency() {
        let mut banded = line("K1ABC");
        banded.freq_hz = None;
        assert!(!check_entry(&banded, &[], at("20261217", "1944"), 0)
            .problems
            .is_empty());
        banded.band = Some(Band::parse("40m").unwrap());
        let qso = build_qso(&banded, None, at("20261217", "1944")).unwrap();
        assert_eq!((qso.band, qso.freq_hz), (banded.band, None));
        // A frequency always says more.
        banded.freq_hz = Some(14_025_000);
        let qso = build_qso(&banded, None, at("20261217", "1944")).unwrap();
        assert_eq!(qso.band.map(|b| b.as_adif()), Some("20M"));
    }

    fn line(call: &str) -> EntryLine {
        EntryLine {
            call: call.into(),
            rst_sent: "599".into(),
            rst_rcvd: "579".into(),
            freq_hz: Some(14_025_000),
            mode: "CW".into(),
            ..EntryLine::default()
        }
    }

    fn logged(call: &str, id: i64, time: &str) -> Qso {
        let mut qso = build_qso(&line(call), None, at("20261217", time)).unwrap();
        qso.id = Some(QsoId(id));
        qso
    }

    #[test]
    fn a_complete_line_is_ready_and_finds_its_band() {
        let check = check_entry(&line("N0CALL"), &[], at("20261217", "194400"), 30);
        assert_eq!(check.band, Some(Band::parse("20M").unwrap()));
        assert!(check.ready(), "{check:?}");
    }

    #[test]
    fn a_satellite_contact_keeps_its_name_and_both_frequencies() {
        let mut up = line("N0CALL");
        up.freq_hz = Some(145_950_000);
        up.satellite = Some(" ao-7 ".into());
        up.down_hz = Some(29_450_000);
        let time = at("20261217", "194400");
        let mut qso = build_qso(&up, None, time).unwrap();
        for (name, value) in [
            ("PROP_MODE", "SAT"),
            ("SAT_NAME", "AO-7"),
            ("FREQ_RX", "29.45"),
            ("BAND_RX", "10M"),
        ] {
            assert_eq!(qso.adif_value(name), Some(value), "{name}");
        }
        assert_eq!(qso.band.unwrap().as_adif(), "2M");
        let written = Qso::from_fields(&qso.to_fields()).unwrap();
        assert_eq!(written.freq_hz, qso.freq_hz);
        assert_eq!(written.satellite(), Some("AO-7"));
        // Another satellite, or none, is another contact.
        qso.id = Some(QsoId(1));
        let dupe = |line: &EntryLine| check_entry(line, &[qso.clone()], time, 30).dupe_of;
        assert_eq!(dupe(&up), Some(QsoId(1)));
        up.satellite = Some("SO-50".into());
        assert_eq!(dupe(&up), None);
        up.satellite = None;
        assert_eq!(dupe(&up), None);
        let direct = build_qso(&up, None, time).unwrap();
        assert_eq!(direct.adif_value("FREQ_RX"), None);
        // Turned on and not named: refused, never logged as a direct contact.
        up.satellite = Some(" ".into());
        assert_eq!(build_qso(&up, None, time).unwrap_err().field, "satellite");
    }

    #[test]
    fn each_missing_or_bad_field_is_named() {
        let mut bad = line("");
        bad.freq_hz = Some(13_000_000);
        bad.mode = " ".into();
        bad.their_ref = "nowhere".into();
        let fields: Vec<_> = check_entry(&bad, &[], at("20261217", "194400"), 30)
            .problems
            .iter()
            .map(|p| p.field)
            .collect();
        assert_eq!(fields, ["call", "freqHz", "mode", "theirRef"]);
        assert_eq!(
            build_qso(&bad, None, at("20261217", "194400"))
                .unwrap_err()
                .field,
            "call"
        );
    }

    #[test]
    fn a_line_can_name_who_made_the_contact() {
        let mut profile = StationProfile::new(Callsign::parse("N0CALL").unwrap());
        profile.operator = Some(Callsign::parse("W1AMXY").unwrap());
        let now = at("20261217", "194400");
        let by = |operator: Option<&str>| {
            let mut draft = line("K1AMXT");
            draft.operator = operator.map(Into::into);
            build_qso(&draft, Some(&profile), now)
                .map(|q| q.operator.map(|c| c.as_str().to_string()))
        };
        assert_eq!(by(None).unwrap().as_deref(), Some("W1AMXY"));
        assert_eq!(by(Some("k1abc")).unwrap().as_deref(), Some("K1ABC"));
        assert_eq!(by(Some(" ")).unwrap(), None);
        assert_eq!(by(Some("nobody")).unwrap_err().field, "operator");
    }

    #[test]
    fn a_dupe_is_same_call_band_and_mode_inside_the_window() {
        let recent = [logged("K1ABC", 7, "193000")];
        let now = at("20261217", "195000");
        assert_eq!(
            check_entry(&line("K1ABC"), &recent, now, 30).dupe_of,
            Some(QsoId(7))
        );
        // Outside the window, another band, another mode or another call: not a dupe.
        assert_eq!(check_entry(&line("K1ABC"), &recent, now, 15).dupe_of, None);
        let mut other_band = line("K1ABC");
        other_band.freq_hz = Some(7_030_000);
        assert_eq!(check_entry(&other_band, &recent, now, 30).dupe_of, None);
        let mut other_mode = line("K1ABC");
        other_mode.mode = "SSB".into();
        assert_eq!(check_entry(&other_mode, &recent, now, 30).dupe_of, None);
        assert_eq!(check_entry(&line("W1AMXY"), &recent, now, 30).dupe_of, None);
        // The window spans midnight.
        let late = [logged("K1ABC", 8, "235500")];
        assert_eq!(
            check_entry(&line("K1ABC"), &late, at("20261218", "000500"), 30).dupe_of,
            Some(QsoId(8))
        );
    }

    #[test]
    fn the_profile_fills_station_fields_and_typing_wins() {
        let mut profile = StationProfile::new(Callsign::parse("N0CALL").unwrap());
        profile.grid = Some(Grid::parse("FN31").unwrap());
        profile.power_w = Some(5.0);
        profile.antenna = Some("End-fed wire".into());
        profile.my_sig = Some("POTA".into());
        profile.my_sig_info = Some("K-0001".into());
        let mut typed = line("K1ABC");
        typed.their_ref = "k-0002,K-0003".into();
        typed.comment = "  good signal ".into();
        let qso = build_qso(&typed, Some(&profile), at("20261217", "194400")).unwrap();
        assert_eq!(qso.station_call.as_ref().unwrap().as_str(), "N0CALL");
        assert_eq!(qso.sig_info.as_deref(), Some("K-0002,K-0003"));
        assert_eq!(qso.my_sig_info.as_deref(), Some("K-0001"));
        assert_eq!(qso.tx_pwr.as_deref(), Some("5"));
        assert_eq!(qso.comment.as_deref(), Some("good signal"));
        let fields = qso.to_fields();
        let get = |name: &str| {
            fields
                .iter()
                .find(|f| f.name == name)
                .map(|f| f.value.clone())
        };
        assert_eq!(get("MY_GRIDSQUARE").as_deref(), Some("FN31"));
        assert_eq!(get("MY_ANTENNA").as_deref(), Some("End-fed wire"));
        assert_eq!(get("CALL").as_deref(), Some("K1ABC"));

        typed.my_ref = "W1/HA-001".into();
        let qso = build_qso(&typed, Some(&profile), at("20261217", "194400")).unwrap();
        assert_eq!(
            (qso.my_sig.as_deref(), qso.my_sig_info.as_deref()),
            (Some("SOTA"), Some("W1/HA-001"))
        );
    }
}
