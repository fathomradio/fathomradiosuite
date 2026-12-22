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
use crate::satellite::{downlink_hz, satellite_name};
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
}

/// The ADIF propagation modes.
const PROPAGATION: &[&str] = &[
    "AS", "AUE", "AUR", "BS", "ECH", "EME", "ES", "F2", "FAI", "GWAVE", "INTERNET", "ION", "IRL",
    "LOS", "MS", "RPT", "RS", "SAT", "TEP", "TR",
];

/// The longest text kept for an antenna or radio.
const MAX_TEXT: usize = 100;

/// A park list or summit for the form: the `SIG_INFO` of a POTA or SOTA
/// contact, or nothing when `SIG` names another program.
fn shown_ref(sig: &Option<String>, info: &Option<String>) -> String {
    match sig.as_deref() {
        Some(s) if s.eq_ignore_ascii_case("POTA") || s.eq_ignore_ascii_case("SOTA") => {
            info.clone().unwrap_or_default()
        }
        _ => String::new(),
    }
}

fn is_park_or_summit(sig: &Option<String>) -> bool {
    sig.as_deref()
        .is_some_and(|s| s.eq_ignore_ascii_case("POTA") || s.eq_ignore_ascii_case("SOTA"))
}

/// Set a contact's park list or summit from `raw`. Empty clears a POTA or
/// SOTA reference and leaves another program's `SIG` alone.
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
        None if is_park_or_summit(sig) => {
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
        }
    }

    /// `stored` with this form's values. Refuses, naming the field, a value
    /// the entry line would refuse. A reference left empty on a contact whose
    /// `SIG` names another program leaves that program's fields alone.
    pub fn apply(&self, stored: &Qso) -> Result<Qso, EntryProblem> {
        let problem = |field: &'static str, message: String| EntryProblem { field, message };
        let text = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_string());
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
        let shown = Self::from_qso(stored);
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
        for (now, was, name, form) in [
            (
                &self.my_antenna,
                &shown.my_antenna,
                "MY_ANTENNA",
                "myAntenna",
            ),
            (&self.my_rig, &shown.my_rig, "MY_RIG", "myRig"),
        ] {
            if now.trim() != was {
                if now.trim().chars().count() > MAX_TEXT {
                    return Err(problem(form, format!("at most {MAX_TEXT} characters")));
                }
                qso.set_adif_value(name, text(now).as_deref());
            }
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
        assert_eq!(field(|f| f.state = "MAS".into()), "state");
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
        qso.sig = Some("WWFF".into());
        qso.sig_info = Some("KFF-9998".into());
        let form = ContactEdit::from_qso(&qso);
        assert_eq!(form.their_ref, "");
        let edited = form.apply(&qso).unwrap();
        assert_eq!(edited.sig_info.as_deref(), Some("KFF-9998"));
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
}
