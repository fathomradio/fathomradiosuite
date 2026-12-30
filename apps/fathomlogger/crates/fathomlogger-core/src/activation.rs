use std::collections::BTreeSet;

use crate::activity::Activity;
use crate::band::Band;
use crate::mode::{Mode, ModeFamily};
use crate::qso::Qso;
use crate::refs::{FloraRef, ParkRef, SummitRef};
use crate::time::UtcDate;
use crate::worked::WorkedSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Program {
    Pota,
    Sota,
    /// World Wide Flora and Fauna.
    Wwff,
}

impl Program {
    pub fn as_sig(self) -> &'static str {
        match self {
            Self::Pota => "POTA",
            Self::Sota => "SOTA",
            Self::Wwff => "WWFF",
        }
    }
}

/// A park, summit or nature area a spotted station says it is at. Without a reference,
/// the spot named only the program.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Activation {
    pub program: Program,
    pub reference: Option<String>,
}

/// What the log holds for an activation, by the UTC day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivationStatus {
    /// The spot gave no reference.
    Unknown,
    /// This park or summit was never worked.
    New,
    /// Worked on an earlier day.
    Before,
    /// Worked today, but not on this band and mode. A park counts again.
    /// The others do not.
    TodayElsewhere,
    /// Working it again today would add nothing.
    Today,
}

impl ActivationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::New => "new",
            Self::Before => "before",
            Self::TodayElsewhere => "elsewhere",
            Self::Today => "today",
        }
    }
}

/// One contact with an activator.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Chase {
    pub reference: String,
    pub call: String,
    pub band: Option<Band>,
    pub mode: Option<ModeFamily>,
    pub date: UtcDate,
}

impl Chase {
    /// The WWFF areas the other station was in. A contact can name them
    /// beside a park, in a field of their own.
    pub fn flora(qso: &Qso) -> Vec<FloraRef> {
        let sig = qso.sig.as_deref();
        let named = sig.is_some_and(|s| s.eq_ignore_ascii_case("WWFF"));
        let info = qso.sig_info.as_deref().filter(|_| named);
        info.or_else(|| qso.adif_value("WWFF_REF"))
            .and_then(FloraRef::list)
            .unwrap_or_default()
    }

    /// The parks, summit and WWFF areas the other station was at.
    pub fn of(qso: &Qso) -> Vec<Self> {
        let Ok(Activity { pota, sota, .. }) = qso.activity() else {
            return Vec::new();
        };
        let flora = Self::flora(qso);
        let parks = pota.map(|p| p.their_parks).unwrap_or_default();
        let summit = sota.and_then(|s| s.their_summit);
        parks
            .iter()
            .map(|p| p.as_str())
            .chain(summit.iter().map(|s| s.as_str()))
            .chain(flora.iter().map(|f| f.as_str()))
            .map(|reference| Self {
                reference: reference.to_string(),
                call: qso.call.as_str().to_string(),
                band: qso.band,
                mode: qso.mode.as_ref().map(Mode::family),
                date: qso.qso_date,
            })
            .collect()
    }
}

impl Activation {
    /// The parks, summit and WWFF areas named in a spot's comment.
    ///
    /// Radios such as the TS-2000 have the shape of a park. So a park needs
    /// the word POTA beside it, or the prefix US or CA, which no radio uses.
    pub fn in_comment(comment: &str) -> Vec<Self> {
        let upper = comment.to_ascii_uppercase();
        let words: Vec<&str> = upper
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '/'))
            .map(|word| word.trim_matches(|c| c == '-' || c == '/'))
            .filter(|word| !word.is_empty())
            .collect();
        let pota = words.contains(&"POTA");
        let mut found = BTreeSet::new();
        for word in &words {
            if let Ok(summit) = SummitRef::parse(word) {
                found.insert((Program::Sota, summit.as_str().to_string()));
                continue;
            }
            if let Some(area) = FloraRef::parse(word) {
                found.insert((Program::Wwff, area.as_str().to_string()));
                continue;
            }
            for park in word.split('/').filter_map(|part| ParkRef::parse(part).ok()) {
                let park = park.as_str();
                if pota || park.starts_with("US-") || park.starts_with("CA-") {
                    found.insert((Program::Pota, park.to_string()));
                }
            }
        }
        let mut out: Vec<Self> = found
            .into_iter()
            .map(|(program, reference)| Self {
                program,
                reference: Some(reference),
            })
            .collect();
        for (program, named) in [
            (Program::Pota, pota),
            (Program::Sota, words.contains(&"SOTA")),
            (Program::Wwff, words.contains(&"WWFF")),
        ] {
            if named && !out.iter().any(|a| a.program == program) {
                out.push(Self {
                    program,
                    reference: None,
                });
            }
        }
        out
    }

    /// `now` with each reference it leaves out filled from an `earlier`
    /// report of the same station.
    pub fn keep_known(earlier: &[Self], now: Vec<Self>) -> Vec<Self> {
        let known = |list: &[Self], program| {
            list.iter()
                .any(|a| a.program == program && a.reference.is_some())
        };
        let mut out = Vec::new();
        for program in [Program::Pota, Program::Sota, Program::Wwff] {
            let from = if known(earlier, program) && !known(&now, program) {
                earlier
            } else {
                &now
            };
            out.extend(from.iter().filter(|a| a.program == program).cloned());
        }
        out
    }

    /// What `worked` says about this activation of `call` on `date`.
    ///
    /// A park counts once for each activator, band, mode group and day. A
    /// summit counts once a day, whoever activates it. For a WWFF area it only
    /// says that this activator was worked there today.
    pub fn status(
        &self,
        worked: &WorkedSet,
        call: &str,
        band: Option<Band>,
        mode: Option<&Mode>,
        date: UtcDate,
    ) -> ActivationStatus {
        let Some(reference) = &self.reference else {
            return ActivationStatus::Unknown;
        };
        let known = match self.program {
            Program::Pota => &worked.parks,
            Program::Sota => &worked.summits,
            Program::Wwff => &worked.flora,
        };
        if !known.contains(reference) {
            return ActivationStatus::New;
        }
        let mut today = worked
            .chases
            .iter()
            .filter(|c| c.reference == *reference && c.date == date)
            .filter(|c| self.program == Program::Sota || c.call == call)
            .peekable();
        if today.peek().is_none() {
            return ActivationStatus::Before;
        }
        let mode = mode.map(Mode::family);
        let same = |c: &Chase| mode.is_some() && c.mode == mode && c.band == band;
        if self.program != Program::Pota || today.any(same) {
            ActivationStatus::Today
        } else {
            ActivationStatus::TodayElsewhere
        }
    }
}

/// Whether a comment says the station has closed down, rather than when it will.
pub fn says_qrt(comment: &str) -> bool {
    let upper = comment.to_ascii_uppercase();
    let words: Vec<&str> = upper
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    words.iter().enumerate().any(|(i, word)| {
        let later = words.get(i + 1).is_some_and(|next| {
            ["IN", "AT", "SOON", "SHORTLY", "BY"].contains(next)
                || next.starts_with(|c: char| c.is_ascii_digit())
        });
        let not_yet =
            i > 0 && ["NOT", "SOON", "NEAR", "BEFORE", "TIL", "UNTIL"].contains(&words[i - 1]);
        *word == "QRT" && !later && !not_yet
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::callsign::Callsign;
    use crate::time::UtcTime;

    fn shown(comment: &str) -> Vec<String> {
        Activation::in_comment(comment)
            .iter()
            .map(|a| {
                let reference = a.reference.as_deref().unwrap_or("?");
                format!("{} {reference}", a.program.as_sig())
            })
            .collect()
    }

    #[test]
    fn references_are_read_from_comments() {
        assert_eq!(shown("POTA us-9998"), ["POTA US-9998"]);
        assert_eq!(
            shown("CW US-9998, US-9999 2fer"),
            ["POTA US-9998", "POTA US-9999"]
        );
        assert_eq!(shown("[SOTA] W1/XX-001 599"), ["SOTA W1/XX-001"]);
        assert_eq!(
            shown("W1/XX-001 POTA K-9998"),
            ["POTA K-9998", "SOTA W1/XX-001"]
        );
        assert_eq!(shown("cq pota"), ["POTA ?"]);
        assert_eq!(
            shown("kff-9998 US-9998 tnx"),
            ["POTA US-9998", "WWFF KFF-9998"]
        );
        assert_eq!(shown("WWFF"), ["WWFF ?"]);
        assert_eq!(shown("US-9998/US-9999"), ["POTA US-9998", "POTA US-9999"]);
        // A radio is not a park.
        for comment in ["TS-2000 100W", "FT-1000 tnx", "599 FN31", "POTATO", ""] {
            assert_eq!(shown(comment), Vec::<String>::new(), "{comment}");
        }
    }

    #[test]
    fn a_later_report_keeps_the_reference_it_leaves_out() {
        let earlier = Activation::in_comment("POTA US-9998 W1/XX-001");
        let kept = |now: &str| Activation::keep_known(&earlier, Activation::in_comment(now));
        assert_eq!(kept("599 tu"), earlier);
        assert_eq!(kept("POTA"), earlier);
        assert_eq!(
            kept("POTA US-9999 W1/XX-001"),
            Activation::in_comment("POTA US-9999 W1/XX-001")
        );
        assert_eq!(
            kept("W1/XX-002"),
            Activation::in_comment("POTA US-9998 W1/XX-002")
        );
        assert_eq!(Activation::keep_known(&[], Vec::new()), []);
    }

    #[test]
    fn qrt_now_is_told_from_qrt_later() {
        for now in ["QRT", "qrt tnx all", "US-9998 QRT."] {
            assert!(says_qrt(now), "{now}");
        }
        for later in ["QRT in 10", "qrt soon", "QRT 1530Z", "not QRT", "QRTX", ""] {
            assert!(!says_qrt(later), "{later}");
        }
    }

    #[test]
    fn an_activation_counts_by_the_utc_day() {
        let today = UtcDate::new(2026, 12, 22).unwrap();
        let mut qso = Qso::new(
            Callsign::parse("K1ABC").unwrap(),
            today,
            UtcTime::parse_adif("194400").unwrap(),
        );
        qso.band = Some(Band::M20);
        qso.mode = Some(Mode::Cw);
        qso.sig = Some("POTA".into());
        qso.sig_info = Some("US-9998".into());
        let mut worked = WorkedSet::default();
        let park = &Activation::in_comment("US-9998")[0];
        let ask = |worked: &WorkedSet, call: &str, band, mode: Option<Mode>, date| {
            park.status(worked, call, Some(band), mode.as_ref(), date)
        };
        use ActivationStatus::*;
        assert_eq!(ask(&worked, "K1ABC", Band::M20, Some(Mode::Cw), today), New);
        worked.parks.insert("US-9998".into());
        worked.chases.extend(Chase::of(&qso));
        let cw = Some(Mode::Cw);
        assert_eq!(ask(&worked, "K1ABC", Band::M20, cw.clone(), today), Today);
        assert_eq!(
            ask(&worked, "K1ABC", Band::M40, cw.clone(), today),
            TodayElsewhere
        );
        assert_eq!(
            ask(&worked, "K1ABC", Band::M20, Some(Mode::Usb), today),
            TodayElsewhere
        );
        // The mode is not known, so it may count again.
        assert_eq!(
            ask(&worked, "K1ABC", Band::M20, None, today),
            TodayElsewhere
        );
        // Another activator at the same park counts again.
        assert_eq!(ask(&worked, "K1AMXT", Band::M20, cw.clone(), today), Before);
        let tomorrow = UtcDate::new(2026, 12, 23).unwrap();
        assert_eq!(
            ask(&worked, "K1ABC", Band::M20, cw.clone(), tomorrow),
            Before
        );

        // A summit counts once a day on any band, whoever is there.
        qso.sig = Some("SOTA".into());
        qso.sig_info = Some("W1/XX-001".into());
        worked.summits.insert("W1/XX-001".into());
        worked.chases.extend(Chase::of(&qso));
        let summit = &Activation::in_comment("W1/XX-001")[0];
        let on40 = |date| summit.status(&worked, "K1AMXT", Some(Band::M40), None, date);
        assert_eq!((on40(today), on40(tomorrow)), (Today, Before));
        let unknown = &Activation::in_comment("SOTA")[0];
        assert_eq!(unknown.status(&worked, "K1ABC", None, None, today), Unknown);
    }
}
