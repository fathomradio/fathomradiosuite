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
}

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

impl ContactEdit {
    pub fn from_qso(qso: &Qso) -> Self {
        let text = |v: &Option<String>| v.clone().unwrap_or_default();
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

        let set_ref = |raw: &str,
                       field: &'static str,
                       sig: &mut Option<String>,
                       info: &mut Option<String>|
         -> Result<(), EntryProblem> {
            match reference(raw).map_err(|m| problem(field, m))? {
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
        };
        set_ref(&self.their_ref, "theirRef", &mut qso.sig, &mut qso.sig_info)?;
        set_ref(&self.my_ref, "myRef", &mut qso.my_sig, &mut qso.my_sig_info)?;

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
}
