//! Who sat at this computer, when, at which radio position, and who typed for
//! them. A contact keeps its own copy, so a later change of seat never touches
//! it.

use crate::callsign::Callsign;
use crate::qso::Qso;

/// The radio position a contact was made at, such as `R01`.
pub const POSITION_FIELD: &str = "APP_FATHOMLOGGER_POSITION";
/// Who typed a contact in, when that is not who made it.
pub const ENTERED_BY_FIELD: &str = "APP_FATHOMLOGGER_ENTERED_BY";
/// Who last corrected a contact, when that is not who made it.
pub const CORRECTED_BY_FIELD: &str = "APP_FATHOMLOGGER_CORRECTED_BY";

/// Which of the entry's transmitters made a contest contact: `0` or `1`, as
/// in the last column of a Cabrillo line. Categories that log the run and the
/// multiplier station give the run station 0.
pub const TRANSMITTER_FIELD: &str = "APP_FATHOMLOGGER_TRANSMITTER";

/// `Y` on a contact the entrant leaves out of the contest. It stays in the log
/// and in Cabrillo, as an `X-QSO` line, and brings no points.
pub const LEFT_OUT_FIELD: &str = "APP_FATHOMLOGGER_XQSO";

const LONGEST_POSITION: usize = 16;

/// One person's time in the seat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shift {
    pub station_call: Callsign,
    /// `None` is the station call itself.
    pub operator: Option<Callsign>,
    /// Who types for the operator.
    pub helper: Option<Callsign>,
    pub position: Option<String>,
    pub start_ms: i64,
    /// `None` while they are still there.
    pub end_ms: Option<i64>,
}

/// True for the fields a shift or a contest station adds. They are for the club, so they stay out
/// of what is uploaded.
pub fn is_shift_field(name: &str) -> bool {
    [
        POSITION_FIELD,
        ENTERED_BY_FIELD,
        CORRECTED_BY_FIELD,
        TRANSMITTER_FIELD,
        LEFT_OUT_FIELD,
    ]
    .iter()
    .any(|f| f.eq_ignore_ascii_case(name))
}

/// A position's name as it is kept, or `None` when empty.
pub fn position_name(text: &str) -> Result<Option<String>, String> {
    let text = text.trim();
    if text.chars().count() > LONGEST_POSITION {
        return Err(format!("a position has at most {LONGEST_POSITION} letters"));
    }
    // Spaces would split a search.
    if !text
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '/')
    {
        return Err("a position is letters, digits, - and /".into());
    }
    Ok((!text.is_empty()).then(|| text.to_ascii_uppercase()))
}

impl Shift {
    /// Who is at the keyboard.
    pub fn typist(&self) -> &Callsign {
        self.helper
            .as_ref()
            .or(self.operator.as_ref())
            .unwrap_or(&self.station_call)
    }

    pub fn covers(&self, at_ms: i64) -> bool {
        self.start_ms <= at_ms && self.end_ms.is_none_or(|end| at_ms < end)
    }

    /// Mark a contact typed in here.
    pub fn mark_entry(&self, qso: &mut Qso) {
        qso.set_adif_value(POSITION_FIELD, self.position.as_deref());
        let made_by = qso.operator.as_ref().or(qso.station_call.as_ref());
        let typed = (made_by != Some(self.typist())).then(|| self.typist().as_str().to_string());
        qso.set_adif_value(ENTERED_BY_FIELD, typed.as_deref());
    }

    /// Mark a contact another program made during this shift. What the
    /// program says wins. One under another station call is left alone.
    pub fn mark_import(&self, qso: &mut Qso) {
        if qso
            .station_call
            .as_ref()
            .is_some_and(|c| *c != self.station_call)
        {
            return;
        }
        qso.station_call = Some(self.station_call.clone());
        if qso.operator.is_none() {
            qso.operator = self.operator.clone();
        }
        if qso.adif_value(POSITION_FIELD).is_none() {
            qso.set_adif_value(POSITION_FIELD, self.position.as_deref());
        }
    }

    /// What `stored` becomes when its program names other people after all,
    /// where this shift had filled them in. `None` when nothing differs.
    pub fn unmark_import(&self, stored: &Qso, offered: &Qso) -> Option<Qso> {
        let mut next = stored.clone();
        if let Some(call) = &offered.station_call {
            if *call != self.station_call
                && stored.station_call.as_ref() == Some(&self.station_call)
            {
                next.station_call = Some(call.clone());
                next.set_adif_value(POSITION_FIELD, None);
                if stored.operator == self.operator {
                    next.operator = None;
                }
            }
        }
        if offered.operator.is_some() && stored.operator == self.operator {
            next.operator = offered.operator.clone();
        }
        (next != *stored).then_some(next)
    }

    /// Name who corrected a contact that someone else made. A station with
    /// one person has nobody to name.
    pub fn mark_correction(&self, qso: &mut Qso) {
        let made_by = qso.operator.as_ref().or(qso.station_call.as_ref());
        if (self.operator.is_some() || self.helper.is_some()) && made_by != Some(self.typist()) {
            qso.set_adif_value(CORRECTED_BY_FIELD, Some(self.typist().as_str()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::{UtcDate, UtcTime};

    fn call(c: &str) -> Callsign {
        Callsign::parse(c).unwrap()
    }

    fn shift(operator: Option<&str>, helper: Option<&str>) -> Shift {
        Shift {
            station_call: call("N0CALL"),
            operator: operator.map(call),
            helper: helper.map(call),
            position: Some("R01".into()),
            start_ms: 1_000,
            end_ms: Some(2_000),
        }
    }

    fn contact(operator: Option<&str>) -> Qso {
        let mut qso = Qso::new(
            call("K1AMXT"),
            UtcDate::parse_adif("20261217").unwrap(),
            UtcTime::parse_adif("194400").unwrap(),
        );
        qso.station_call = Some(call("N0CALL"));
        qso.operator = operator.map(call);
        qso
    }

    #[test]
    fn only_someone_else_at_the_keyboard_is_named() {
        let mut own = contact(Some("K1ABC"));
        shift(Some("K1ABC"), None).mark_entry(&mut own);
        assert_eq!(own.adif_value(POSITION_FIELD), Some("R01"));
        assert_eq!(own.adif_value(ENTERED_BY_FIELD), None);
        let mut helped = contact(Some("K1ABC"));
        shift(Some("K1ABC"), Some("K1ABD")).mark_entry(&mut helped);
        assert_eq!(helped.adif_value(ENTERED_BY_FIELD), Some("K1ABD"));
        // A parked contact finished by the next operator.
        let mut parked = contact(Some("K1ABC"));
        shift(Some("W1AMXY"), None).mark_entry(&mut parked);
        assert_eq!(parked.operator, Some(call("K1ABC")));
        assert_eq!(parked.adif_value(ENTERED_BY_FIELD), Some("W1AMXY"));
        // Nobody is named at a station with one person.
        let mut alone = contact(Some("K1ABC"));
        shift(None, None).mark_correction(&mut alone);
        assert_eq!(alone.adif_value(CORRECTED_BY_FIELD), None);
        shift(Some("K1ABD"), None).mark_correction(&mut alone);
        assert_eq!(alone.adif_value(CORRECTED_BY_FIELD), Some("K1ABD"));
    }

    #[test]
    fn a_programs_contact_keeps_what_the_program_says() {
        let seat = shift(Some("K1ABC"), None);
        let mut bare = contact(None);
        seat.mark_import(&mut bare);
        assert_eq!(bare.operator, Some(call("K1ABC")));
        assert_eq!(bare.adif_value(POSITION_FIELD), Some("R01"));
        let mut named = contact(Some("K1ABD"));
        seat.mark_import(&mut named);
        assert_eq!(named.operator, Some(call("K1ABD")));
        // Its full record came later and names someone else.
        let next = seat.unmark_import(&bare, &named).unwrap();
        assert_eq!(next.operator, Some(call("K1ABD")));
        assert_eq!(next.adif_value(POSITION_FIELD), Some("R01"));
        assert_eq!(seat.unmark_import(&bare, &contact(None)), None);
        let mut own = contact(None);
        own.station_call = Some(call("K1ABD"));
        let next = seat.unmark_import(&bare, &own).unwrap();
        assert_eq!(
            (next.station_call, next.operator),
            (Some(call("K1ABD")), None)
        );
        let mut other = contact(None);
        other.station_call = Some(call("W1AMXY"));
        seat.mark_import(&mut other);
        assert_eq!((other.operator, other.adif_fields.len()), (None, 0));
        assert!(seat.covers(1_000) && !seat.covers(2_000) && !seat.covers(999));
    }

    #[test]
    fn a_position_is_one_short_word() {
        assert_eq!(position_name(" r01 "), Ok(Some("R01".into())));
        assert_eq!(position_name(""), Ok(None));
        assert!(position_name("two words").is_err());
        assert!(position_name(&"A".repeat(17)).is_err());
    }
}
