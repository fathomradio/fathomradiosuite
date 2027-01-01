//! Correcting a saved contact. [`ContactEdit`] is the form the window shows
//! for a stored [`Qso`]. [`ContactEdit::apply`] checks it by the entry line's
//! rules and changes only what the form shows. Every other field stays,
//! including application-defined and user-defined ADIF fields.

use serde::{Deserialize, Serialize};

use crate::band::Band;
use crate::callsign::Callsign;
use crate::entry::{reference, EntryProblem, Reference};
use crate::freq::{mhz_string, parse_mhz_to_hz};
use crate::grid::Grid;
use crate::mode::Mode;
use crate::qso::Qso;
use crate::refs::{iota_ok, FloraRef};
use crate::satellite::{downlink_hz, satellite_name};
use crate::shift::LEFT_OUT_FIELD;
use crate::time::{UtcDate, UtcTime};

/// The editable values of a contact, as text. Empty clears a value.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ContactEdit {
    pub call: String,
    /// `2026-12-17` or `20261217`.
    pub date: String,
    /// `1944` or `194400`, UTC.
    pub time: String,
    /// Megahertz. When empty, `band` gives the band.
    pub mhz: String,
    pub band: String,
    pub mode: String,
    pub rst_sent: String,
    pub rst_rcvd: String,
    pub exchange_sent: String,
    pub exchange_rcvd: String,
    pub name: String,
    pub grid: String,
    pub state: String,
    pub comment: String,
    /// The other station's park list or summit.
    pub their_ref: String,
    /// The operator's own park list or summit.
    pub my_ref: String,
    /// `SAT_NAME`. Naming one marks the contact as through a satellite.
    pub satellite: String,
    /// Megahertz received on, when that differs.
    pub mhz_rx: String,
    /// `PROP_MODE`, such as `ES`. A satellite sets it to `SAT`.
    pub propagation: String,
    /// The operator's own grid, power in watts, antenna and radio.
    pub my_grid: String,
    pub power: String,
    pub my_antenna: String,
    pub my_rig: String,
    /// `TIME_OFF`, as `1944` or `194400`, UTC.
    pub time_off: String,
    pub qth: String,
    /// `CNTY`, such as `MA,Middlesex`.
    pub county: String,
    pub cq_zone: String,
    pub itu_zone: String,
    pub iota: String,
    /// The call used on the air, and who used it.
    pub station_call: String,
    pub operator: String,
    pub my_name: String,
    pub my_city: String,
    pub my_state: String,
    pub my_county: String,
    pub my_cq_zone: String,
    pub my_itu_zone: String,
    pub my_iota: String,
    /// Left out of its contest by the entrant.
    pub left_out: bool,
}

/// The ADIF propagation modes.
const PROPAGATION: &[&str] = &[
    "AS", "AUE", "AUR", "BS", "ECH", "EME", "ES", "F2", "FAI", "GWAVE", "INTERNET", "ION", "IRL",
    "LOS", "MS", "RPT", "RS", "SAT", "TEP", "TR",
];

/// The longest text taken for a name, place, antenna or radio, and for an
/// exchange and a comment. ADIF sets no limits. These keep a paste that went
/// wrong out of the log.
const MAX_TEXT: usize = 100;
pub(crate) const MAX_REPORT: usize = 8;
pub(crate) const MAX_EXCHANGE: usize = 60;
pub(crate) const MAX_COMMENT: usize = 500;

/// Whether `raw` fits a text field: one line of at most `max` characters.
pub(crate) fn check_text(raw: &str, max: usize) -> Result<(), String> {
    if raw.trim().chars().any(char::is_control) {
        Err("one line of text only".into())
    } else if raw.trim().chars().count() > max {
        Err(format!("at most {max} characters"))
    } else {
        Ok(())
    }
}

/// How an own-station or place field is checked.
#[derive(Clone, Copy)]
enum Kind {
    Text,
    /// ADIF's code for a state or province, of up to 3 letters or digits.
    State,
    Zone(u8),
    Iota,
}

/// The value to store for `raw`, which is not empty.
fn checked(kind: Kind, raw: &str) -> Result<String, String> {
    let upper = raw.to_ascii_uppercase();
    match kind {
        Kind::Text => check_text(raw, MAX_TEXT).map(|()| raw.to_string()),
        Kind::State if raw.len() <= 3 && raw.chars().all(|c| c.is_ascii_alphanumeric()) => {
            Ok(upper)
        }
        Kind::State => Err(format!("{raw} is not a state or province code")),
        Kind::Zone(most) => match raw.parse::<u8>() {
            Ok(zone) if (1..=most).contains(&zone) => Ok(zone.to_string()),
            _ => Err(format!("a zone is 1 to {most}")),
        },
        Kind::Iota if iota_ok(raw) => Ok(upper),
        Kind::Iota => Err(format!("{raw} is not an island group, such as NA-001")),
    }
}

/// Parks, a summit or WWFF areas for the form: the `SIG_INFO` of the
/// contact, or nothing when `SIG` names another program.
fn shown_ref(sig: &Option<String>, info: &Option<String>) -> String {
    match sig.as_deref() {
        Some(_) if is_shown(sig, info) => info.clone().unwrap_or_default(),
        _ => String::new(),
    }
}

/// A WWFF contact only counts when its areas can be read, so the form never
/// refuses or clears what another program wrote.
fn is_shown(sig: &Option<String>, info: &Option<String>) -> bool {
    let is = |s: &str| {
        sig.as_deref()
            .is_some_and(|sig| sig.eq_ignore_ascii_case(s))
    };
    let areas = || info.as_deref().and_then(FloraRef::list).is_some();
    is("POTA") || is("SOTA") || (is("WWFF") && areas())
}

/// Set a contact's parks, summit or WWFF areas from `raw`. Empty clears one
/// of these and leaves another program's `SIG` alone.
pub(crate) fn set_reference(
    raw: &str,
    field: &'static str,
    sig: &mut Option<String>,
    info: &mut Option<String>,
) -> Result<(), EntryProblem> {
    match reference(raw).map_err(|message| EntryProblem { field, message })? {
        Some(Reference::Parks(parks)) => {
            *sig = Some("POTA".into());
            *info = Some(parks);
        }
        Some(Reference::Summit(summit)) => {
            *sig = Some("SOTA".into());
            *info = Some(summit);
        }
        Some(Reference::Flora(areas)) => {
            *sig = Some("WWFF".into());
            *info = Some(areas);
        }
        None if is_shown(sig, info) => {
            *sig = None;
            *info = None;
        }
        None => {}
    }
    Ok(())
}

impl ContactEdit {
    pub fn from_qso(qso: &Qso) -> Self {
        let text = |v: &Option<String>| v.clone().unwrap_or_default();
        let field = |name: &str| qso.adif_value(name).unwrap_or_default().to_string();
        let date = qso.qso_date.to_adif();
        Self {
            call: qso.call.as_str().to_string(),
            date: format!("{}-{}-{}", &date[..4], &date[4..6], &date[6..]),
            time: qso.time_on.to_adif(),
            mhz: qso.freq_hz.map(mhz_string).unwrap_or_default(),
            band: qso
                .band
                .map(|b| b.as_adif().to_string())
                .unwrap_or_default(),
            mode: qso
                .mode
                .as_ref()
                .map(|m| m.as_adif().to_string())
                .unwrap_or_default(),
            rst_sent: text(&qso.rst_sent),
            rst_rcvd: text(&qso.rst_rcvd),
            exchange_sent: text(&qso.stx),
            exchange_rcvd: text(&qso.srx),
            name: text(&qso.name),
            grid: qso
                .grid
                .as_ref()
                .map(|g| g.as_str().to_string())
                .unwrap_or_default(),
            state: text(&qso.state),
            comment: text(&qso.comment),
            their_ref: shown_ref(&qso.sig, &qso.sig_info),
            my_ref: shown_ref(&qso.my_sig, &qso.my_sig_info),
            satellite: qso.satellite().unwrap_or_default().to_string(),
            mhz_rx: qso.adif_value("FREQ_RX").unwrap_or_default().to_string(),
            propagation: field("PROP_MODE"),
            my_grid: field("MY_GRIDSQUARE"),
            power: text(&qso.tx_pwr),
            my_antenna: field("MY_ANTENNA"),
            my_rig: field("MY_RIG"),
            time_off: qso.time_off.map(|t| t.to_adif()).unwrap_or_default(),
            qth: field("QTH"),
            county: field("CNTY"),
            cq_zone: qso.cqz.map(|z| z.to_string()).unwrap_or_default(),
            itu_zone: qso.ituz.map(|z| z.to_string()).unwrap_or_default(),
            iota: text(&qso.iota),
            station_call: qso
                .station_call
                .as_ref()
                .map(|c| c.as_str().to_string())
                .unwrap_or_default(),
            operator: qso
                .operator
                .as_ref()
                .map(|c| c.as_str().to_string())
                .unwrap_or_default(),
            my_name: field("MY_NAME"),
            my_city: field("MY_CITY"),
            my_state: field("MY_STATE"),
            my_county: field("MY_CNTY"),
            my_cq_zone: field("MY_CQ_ZONE"),
            my_itu_zone: field("MY_ITU_ZONE"),
            my_iota: field("MY_IOTA"),
            left_out: qso.adif_value(LEFT_OUT_FIELD) == Some("Y"),
        }
    }

    /// `stored` with this form's values. Refuses, naming the field, a value
    /// the entry line would refuse. A reference left empty on a contact whose
    /// `SIG` names another program leaves that program's fields alone.
    pub fn apply(&self, stored: &Qso) -> Result<Qso, EntryProblem> {
        let problem = |field: &'static str, message: String| EntryProblem { field, message };
        let text = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_string());
        let shown = Self::from_qso(stored);
        let mut qso = stored.clone();

        qso.call = Callsign::parse(self.call.trim()).map_err(|e| problem("call", e.to_string()))?;
        qso.qso_date = UtcDate::parse_adif(&self.date.trim().replace('-', "")).map_err(|_| {
            problem(
                "date",
                format!("{} is not a date (YYYY-MM-DD)", self.date.trim()),
            )
        })?;
        qso.time_on = UtcTime::parse_adif(&self.time.trim().replace(':', "")).map_err(|_| {
            problem(
                "time",
                format!("{} is not a UTC time (HHMM)", self.time.trim()),
            )
        })?;

        match text(&self.mhz) {
            Some(mhz) => {
                let hz = parse_mhz_to_hz(&mhz).map_err(|e| problem("mhz", e.to_string()))?;
                qso.band = Some(Band::from_hz(hz).ok_or_else(|| {
                    problem("mhz", format!("{mhz} MHz is outside the amateur bands"))
                })?);
                qso.freq_hz = Some(hz);
            }
            None => {
                qso.freq_hz = None;
                qso.band = text(&self.band)
                    .map(|b| Band::parse(&b))
                    .transpose()
                    .map_err(|e| problem("band", e.to_string()))?;
            }
        }

        // Only what changed: a longer text from an import is not refused when
        // the operator corrects something else.
        for (now, was, form, max) in [
            (&self.rst_sent, &shown.rst_sent, "rstSent", MAX_REPORT),
            (&self.rst_rcvd, &shown.rst_rcvd, "rstRcvd", MAX_REPORT),
            (
                &self.exchange_sent,
                &shown.exchange_sent,
                "exchangeSent",
                MAX_EXCHANGE,
            ),
            (
                &self.exchange_rcvd,
                &shown.exchange_rcvd,
                "exchangeRcvd",
                MAX_EXCHANGE,
            ),
            (&self.name, &shown.name, "name", MAX_TEXT),
            (&self.comment, &shown.comment, "comment", MAX_COMMENT),
            (&self.mode, &shown.mode, "mode", 20),
        ] {
            if now != was {
                check_text(now, max).map_err(|m| problem(form, m))?;
            }
        }
        let mode = text(&self.mode).map(|m| Mode::parse(&m));
        if mode != stored.mode {
            // A submode belongs to the mode it was logged with.
            qso.submode = None;
        }
        qso.mode = mode;
        qso.rst_sent = text(&self.rst_sent);
        qso.rst_rcvd = text(&self.rst_rcvd);
        qso.stx = text(&self.exchange_sent);
        qso.srx = text(&self.exchange_rcvd);
        qso.name = text(&self.name);
        qso.comment = text(&self.comment);
        qso.grid = text(&self.grid)
            .map(|g| Grid::parse(&g))
            .transpose()
            .map_err(|e| problem("grid", e.to_string()))?;
        qso.state = text(&self.state).map(|s| s.to_ascii_uppercase());

        set_reference(&self.their_ref, "theirRef", &mut qso.sig, &mut qso.sig_info)?;
        set_reference(&self.my_ref, "myRef", &mut qso.my_sig, &mut qso.my_sig_info)?;

        // Only what changed, so a record written another way stays as it is.
        if self.satellite.trim() != shown.satellite {
            if self.satellite.trim().is_empty() {
                qso.set_adif_value("SAT_NAME", None);
                if qso.via_satellite() {
                    qso.set_adif_value("PROP_MODE", None);
                }
            } else {
                let name = satellite_name(&self.satellite).map_err(|m| problem("satellite", m))?;
                qso.set_satellite(&name);
            }
        }
        if self.propagation.trim() != shown.propagation {
            let code = self.propagation.trim().to_ascii_uppercase();
            if !code.is_empty() && !PROPAGATION.contains(&code.as_str()) {
                let message = format!("{code} is not an ADIF propagation mode");
                return Err(problem("propagation", message));
            }
            if code != "SAT" && qso.satellite().is_some() {
                let message = "clear the satellite first, or choose SAT".to_string();
                return Err(problem("propagation", message));
            }
            qso.set_adif_value("PROP_MODE", text(&code).as_deref());
        }
        if self.my_grid.trim() != shown.my_grid {
            let grid = text(&self.my_grid)
                .map(|g| Grid::parse(&g))
                .transpose()
                .map_err(|e| problem("myGrid", e.to_string()))?;
            qso.set_adif_value("MY_GRIDSQUARE", grid.as_ref().map(Grid::as_str));
        }
        if self.power.trim() != shown.power {
            let watts = |p: &String| p.parse::<f64>().is_ok_and(|w| w.is_finite() && w >= 0.0);
            let power = text(&self.power);
            if power.as_ref().is_some_and(|p| !watts(p)) {
                let message = format!("{} is not a power in watts", self.power.trim());
                return Err(problem("power", message));
            }
            qso.tx_pwr = power;
        }
        for (now, was, name, form, kind) in [
            (
                &self.my_antenna,
                &shown.my_antenna,
                "MY_ANTENNA",
                "myAntenna",
                Kind::Text,
            ),
            (&self.my_rig, &shown.my_rig, "MY_RIG", "myRig", Kind::Text),
            (&self.qth, &shown.qth, "QTH", "qth", Kind::Text),
            (&self.county, &shown.county, "CNTY", "county", Kind::Text),
            (
                &self.my_name,
                &shown.my_name,
                "MY_NAME",
                "myName",
                Kind::Text,
            ),
            (
                &self.my_city,
                &shown.my_city,
                "MY_CITY",
                "myCity",
                Kind::Text,
            ),
            (
                &self.my_state,
                &shown.my_state,
                "MY_STATE",
                "myState",
                Kind::State,
            ),
            (
                &self.my_county,
                &shown.my_county,
                "MY_CNTY",
                "myCounty",
                Kind::Text,
            ),
            (
                &self.my_cq_zone,
                &shown.my_cq_zone,
                "MY_CQ_ZONE",
                "myCqZone",
                Kind::Zone(40),
            ),
            (
                &self.my_itu_zone,
                &shown.my_itu_zone,
                "MY_ITU_ZONE",
                "myItuZone",
                Kind::Zone(90),
            ),
            (
                &self.my_iota,
                &shown.my_iota,
                "MY_IOTA",
                "myIota",
                Kind::Iota,
            ),
        ] {
            if now.trim() != was {
                let value = text(now)
                    .map(|raw| checked(kind, &raw))
                    .transpose()
                    .map_err(|m| problem(form, m))?;
                qso.set_adif_value(name, value.as_deref());
            }
        }
        for (now, was, form, most, zone) in [
            (&self.cq_zone, &shown.cq_zone, "cqZone", 40, &mut qso.cqz),
            (
                &self.itu_zone,
                &shown.itu_zone,
                "ituZone",
                90,
                &mut qso.ituz,
            ),
        ] {
            if now.trim() != was {
                *zone = text(now)
                    .map(|raw| checked(Kind::Zone(most), &raw))
                    .transpose()
                    .map_err(|m| problem(form, m))?
                    .and_then(|z| z.parse().ok());
            }
        }
        if self.left_out != shown.left_out {
            qso.set_adif_value(LEFT_OUT_FIELD, self.left_out.then_some("Y"));
        }
        if self.iota.trim() != shown.iota {
            qso.iota = text(&self.iota)
                .map(|raw| checked(Kind::Iota, &raw))
                .transpose()
                .map_err(|m| problem("iota", m))?;
        }
        for (now, was, form, call) in [
            (
                &self.station_call,
                &shown.station_call,
                "stationCall",
                &mut qso.station_call,
            ),
            (
                &self.operator,
                &shown.operator,
                "operator",
                &mut qso.operator,
            ),
        ] {
            if now.trim() != was {
                *call = text(now)
                    .map(|raw| Callsign::parse(&raw))
                    .transpose()
                    .map_err(|e| problem(form, e.to_string()))?;
            }
        }
        if self.time_off.trim() != shown.time_off {
            qso.time_off = text(&self.time_off)
                .map(|raw| UtcTime::parse_adif(&raw.replace(':', "")))
                .transpose()
                .map_err(|_| {
                    let raw = self.time_off.trim();
                    problem("timeOff", format!("{raw} is not a UTC time (HHMM)"))
                })?;
        }
        if self.mhz_rx.trim() != shown.mhz_rx {
            qso.set_downlink(downlink_hz(&self.mhz_rx).map_err(|m| problem("mhzRx", m))?);
        }

        qso.validate().map_err(|e| {
            let message = e.to_string();
            let field = if message.contains("state") {
                "state"
            } else if message.contains("report") {
                "rstSent"
            } else {
                "call"
            };
            problem(field, message)
        })?;
        Ok(qso)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adif_field::AdifField;

    fn stored() -> Qso {
        let fields = [
            ("CALL", "K1ABC"),
            ("QSO_DATE", "20261217"),
            ("TIME_ON", "194412"),
            ("FREQ", "14.025"),
            ("MODE", "SSB"),
            ("SUBMODE", "USB"),
            ("RST_SENT", "59"),
            ("SIG", "POTA"),
            ("SIG_INFO", "US-9998"),
            ("POTA_REF", "US-9998"),
            ("APP_EXAMPLE_NOTE", "kept"),
            ("QSL_RCVD", "Y"),
        ]
        .map(|(n, v)| AdifField::new(n, v));
        Qso::from_fields(&fields).unwrap()
    }

    fn value(qso: &Qso, name: &str) -> Option<String> {
        qso.to_fields()
            .into_iter()
            .find(|f| f.name == name)
            .map(|f| f.value)
    }

    #[test]
    fn a_contact_can_be_left_out_of_its_contest_and_put_back() {
        let stored = stored();
        let mut form = ContactEdit::from_qso(&stored);
        form.left_out = true;
        let out = form.apply(&stored).unwrap();
        assert_eq!(out.adif_value(LEFT_OUT_FIELD), Some("Y"));
        let mut form = ContactEdit::from_qso(&out);
        assert!(form.left_out);
        form.left_out = false;
        assert_eq!(form.apply(&out).unwrap(), stored);
    }

    #[test]
    fn an_untouched_form_changes_nothing() {
        let qso = stored();
        let form = ContactEdit::from_qso(&qso);
        assert_eq!(form.date, "2026-12-17");
        assert_eq!(form.their_ref, "US-9998");
        assert_eq!(form.apply(&qso).unwrap(), qso);
    }

    #[test]
    fn an_edit_changes_what_it_shows_and_keeps_every_other_field() {
        let qso = stored();
        let mut form = ContactEdit::from_qso(&qso);
        form.call = "w1amxy".into();
        form.mhz = "7.030".into();
        form.mode = "CW".into();
        form.their_ref = "US-9997".into();
        form.comment = "corrected".into();
        let edited = form.apply(&qso).unwrap();
        assert_eq!(edited.call.as_str(), "W1AMXY");
        assert_eq!(edited.band, Some(Band::M40));
        assert_eq!(
            edited.submode, None,
            "the old submode went with the old mode"
        );
        assert_eq!(value(&edited, "POTA_REF").as_deref(), Some("US-9997"));
        assert_eq!(value(&edited, "APP_EXAMPLE_NOTE").as_deref(), Some("kept"));
        assert!(edited.confirmed_by(crate::QslSource::Card));
        assert_eq!(value(&edited, "TIME_ON").as_deref(), Some("194412"));

        // Clearing the park clears both POTA field sets.
        form.their_ref = String::new();
        let cleared = form.apply(&qso).unwrap();
        assert_eq!(
            (value(&cleared, "SIG"), value(&cleared, "POTA_REF")),
            (None, None)
        );
    }

    #[test]
    fn a_bad_value_is_refused_by_field() {
        let qso = stored();
        let field = |edit: fn(&mut ContactEdit)| {
            let mut form = ContactEdit::from_qso(&qso);
            edit(&mut form);
            form.apply(&qso).unwrap_err().field
        };
        assert_eq!(field(|f| f.call = "not a call".into()), "call");
        assert_eq!(field(|f| f.date = "2026-13-40".into()), "date");
        assert_eq!(field(|f| f.time = "2561".into()), "time");
        assert_eq!(field(|f| f.mhz = "13.000".into()), "mhz");
        assert_eq!(field(|f| f.grid = "ZZ99".into()), "grid");
        assert_eq!(field(|f| f.their_ref = "nowhere".into()), "theirRef");
        assert_eq!(field(|f| f.state = "Mass".into()), "state");
    }

    #[test]
    fn without_a_frequency_the_band_field_gives_the_band() {
        let qso = stored();
        let mut form = ContactEdit::from_qso(&qso);
        form.mhz = String::new();
        form.band = "6m".into();
        let edited = form.apply(&qso).unwrap();
        assert_eq!((edited.freq_hz, edited.band), (None, Some(Band::M6)));
        form.band = "11m".into();
        assert_eq!(form.apply(&qso).unwrap_err().field, "band");
    }

    #[test]
    fn another_programs_reference_stays_when_the_form_leaves_it_empty() {
        let mut qso = stored();
        for (sig, info) in [("OTHER", "XX-1"), ("WWFF", "near KFF")] {
            qso.sig = Some(sig.into());
            qso.sig_info = Some(info.into());
            let form = ContactEdit::from_qso(&qso);
            assert_eq!(form.their_ref, "");
            let edited = form.apply(&qso).unwrap();
            assert_eq!(edited.sig_info.as_deref(), Some(info));
        }
        // A WWFF area can be corrected and taken out.
        qso.sig_info = Some("KFF-9998".into());
        let mut form = ContactEdit::from_qso(&qso);
        assert_eq!(form.their_ref, "KFF-9998");
        form.their_ref = "kff-9999".into();
        let edited = form.apply(&qso).unwrap();
        assert_eq!(value(&edited, "WWFF_REF").as_deref(), Some("KFF-9999"));
        form.their_ref = String::new();
        let cleared = form.apply(&qso).unwrap();
        assert_eq!(value(&cleared, "SIG"), None);
        assert_eq!(value(&cleared, "WWFF_REF"), None);
    }

    #[test]
    fn a_satellite_is_added_changed_and_removed() {
        let mut stored = Qso::new(
            Callsign::parse("N0CALL").unwrap(),
            UtcDate::parse_adif("20261217").unwrap(),
            UtcTime::parse_adif("194400").unwrap(),
        );
        let edited = |stored: &Qso, set: &dyn Fn(&mut ContactEdit)| {
            let mut edit = ContactEdit::from_qso(stored);
            set(&mut edit);
            edit.apply(stored)
        };
        let sat = edited(&stored, &|e| {
            e.satellite = "ao-7".into();
            e.mhz_rx = "29.45".into();
        })
        .unwrap();
        assert!(sat.via_satellite());
        assert_eq!(sat.satellite(), Some("AO-7"));
        assert_eq!(sat.adif_value("BAND_RX"), Some("10M"));
        let direct = edited(&sat, &|e| {
            e.satellite.clear();
            e.mhz_rx.clear();
        })
        .unwrap();
        assert_eq!(direct, stored);
        let bad = edited(&sat, &|e| e.mhz_rx = "high".into());
        assert_eq!(bad.unwrap_err().field, "mhzRx");

        // Editing something else leaves the record's own spelling, another
        // propagation mode and an unnamed satellite alone.
        for fields in [
            vec![("PROP_MODE", "TR")],
            vec![("PROP_MODE", "SAT")],
            vec![
                ("PROP_MODE", "sat"),
                ("SAT_NAME", "Ao-7"),
                ("FREQ_RX", "29.4500"),
            ],
        ] {
            stored.adif_fields = fields
                .into_iter()
                .map(|(name, value)| AdifField::new(name, value))
                .collect();
            let noted = edited(&stored, &|e| e.comment = "loud".into()).unwrap();
            assert_eq!(noted.adif_fields, stored.adif_fields);
        }
    }

    #[test]
    fn propagation_and_the_own_station_are_checked_only_when_changed() {
        let mut stored = stored();
        stored.adif_fields.push(AdifField::new("PROP_MODE", "odd"));
        let edited = |stored: &Qso, change: &dyn Fn(&mut ContactEdit)| {
            let mut edit = ContactEdit::from_qso(stored);
            change(&mut edit);
            edit.apply(stored)
        };
        let es = edited(&stored, &|e| {
            e.propagation = "es".into();
            e.my_grid = "fn31".into();
            e.power = "5".into();
            e.my_antenna = "Wire".into();
        })
        .unwrap();
        assert_eq!(es.adif_value("PROP_MODE"), Some("ES"));
        assert_eq!(es.adif_value("MY_GRIDSQUARE"), Some("FN31"));
        assert_eq!(value(&es, "TX_PWR").as_deref(), Some("5"));
        assert_eq!(es.adif_value("MY_ANTENNA"), Some("Wire"));
        let none = edited(&es, &|e| e.propagation.clear()).unwrap();
        assert_eq!(none.adif_value("PROP_MODE"), None);

        let field = |change: &dyn Fn(&mut ContactEdit)| edited(&stored, change).unwrap_err().field;
        assert_eq!(field(&|e| e.propagation = "XYZ".into()), "propagation");
        assert_eq!(field(&|e| e.power = "low".into()), "power");
        assert_eq!(field(&|e| e.my_grid = "here".into()), "myGrid");
        assert_eq!(field(&|e| e.my_rig = "x".repeat(101)), "myRig");
        // A named satellite and another way are not both true.
        let sat = edited(&stored, &|e| e.satellite = "AO-7".into()).unwrap();
        assert!(edited(&sat, &|e| e.propagation = "TR".into()).is_err());
        let direct = edited(&sat, &|e| {
            e.satellite.clear();
            e.propagation = "TR".into();
        });
        assert_eq!(direct.unwrap().adif_value("PROP_MODE"), Some("TR"));
    }

    #[test]
    fn places_and_the_own_station_take_only_what_adif_does() {
        let stored = stored();
        let edited = |stored: &Qso, change: &dyn Fn(&mut ContactEdit)| {
            let mut edit = ContactEdit::from_qso(stored);
            change(&mut edit);
            edit.apply(stored)
        };
        let full = edited(&stored, &|e| {
            e.time_off = "19:50".into();
            e.county = "MA,Middlesex".into();
            e.cq_zone = "05".into();
            e.iota = "na-001".into();
            e.station_call = "n0call".into();
            e.operator = "k1abd".into();
            e.my_state = "ct".into();
            e.my_itu_zone = "8".into();
        })
        .unwrap();
        for (name, want) in [
            ("TIME_OFF", "195000"),
            ("CNTY", "MA,Middlesex"),
            ("CQZ", "5"),
            ("IOTA", "NA-001"),
            ("STATION_CALLSIGN", "N0CALL"),
            ("OPERATOR", "K1ABD"),
            ("MY_STATE", "CT"),
            ("MY_ITU_ZONE", "8"),
            ("APP_EXAMPLE_NOTE", "kept"),
        ] {
            assert_eq!(value(&full, name).as_deref(), Some(want), "{name}");
        }
        assert_eq!(edited(&full, &|_| {}).unwrap(), full);

        let field = |change: &dyn Fn(&mut ContactEdit)| edited(&stored, change).unwrap_err().field;
        assert_eq!(field(&|e| e.cq_zone = "41".into()), "cqZone");
        assert_eq!(field(&|e| e.my_itu_zone = "0".into()), "myItuZone");
        assert_eq!(field(&|e| e.my_iota = "island".into()), "myIota");
        assert_eq!(field(&|e| e.my_state = "Maine".into()), "myState");
        assert_eq!(field(&|e| e.operator = "me".into()), "operator");
        assert_eq!(field(&|e| e.time_off = "2460".into()), "timeOff");
        assert_eq!(field(&|e| e.rst_rcvd = "599599599".into()), "rstRcvd");
        assert_eq!(field(&|e| e.comment = "two\nlines".into()), "comment");
        assert_eq!(field(&|e| e.exchange_sent = "x".repeat(61)), "exchangeSent");

        // A longer text that came with an import does not block a correction.
        let mut long = stored.clone();
        long.comment = Some("x".repeat(900));
        let named = edited(&long, &|e| e.name = "Sam".into()).unwrap();
        assert_eq!(named.comment, long.comment);
    }
}
