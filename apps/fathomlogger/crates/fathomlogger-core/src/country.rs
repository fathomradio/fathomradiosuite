//! Entity and zones of a call, from a country file the operator supplies.
//!
//! What the file says is used only while counting and showing. It is never
//! written into a contact: the record keeps what the operator or the other
//! log put there.

use fathom_callsign::{mobile, Cty, CtyError, Dxcc, Mobile};

use crate::{is_us_state, Callsign, Qso, ALASKA_DXCC, HAWAII_DXCC, USA_DXCC};

/// A `cty.csv` or `cty.dat` file. Only `cty.csv` has the DXCC numbers.
#[derive(Clone, Debug)]
pub struct Countries(Cty);

impl Countries {
    pub fn parse(text: &str) -> Result<Self, CtyError> {
        Cty::parse(text).map(Self)
    }

    /// Prefixes in the file.
    pub fn prefixes(&self) -> usize {
        self.0.prefix_count()
    }

    /// Whether the file has DXCC numbers, which awards and new-entity marks
    /// need.
    pub fn has_numbers(&self) -> bool {
        self.0.has_numbers()
    }

    /// The number, prefix and name of every entity on the DXCC list.
    pub fn entities(&self) -> Vec<(u16, &str, &str)> {
        let listed = self.0.entities().iter().filter(|entity| !entity.cq_only);
        listed
            .filter_map(|e| Some((e.number?, e.prefix.as_str(), e.entity.as_str())))
            .collect()
    }

    /// Where `call` is, or `None` when the file does not know or the station
    /// is at sea or in the air.
    pub fn place(&self, call: &Callsign) -> Option<Dxcc> {
        self.0.lookup(call.as_str())
    }

    /// Give this copy of a contact the continent and ITU zone its call
    /// implies, where the record has none and does not disagree about the
    /// entity.
    pub fn fill_region(&self, qso: &mut Qso) {
        if qso.in_no_entity() {
            return;
        }
        let Some(place) = self.place(&qso.call) else {
            return;
        };
        if qso.dxcc.is_some() && qso.dxcc != place.number {
            return;
        }
        if qso.ituz.is_none() {
            qso.ituz = u8::try_from(place.itu).ok().filter(|zone| *zone > 0);
        }
        if qso.adif_value("CONT").is_none() {
            qso.set_adif_value("CONT", Some(&place.continent));
        }
    }

    /// Give this copy of a contact the country prefix and continent its call
    /// implies, for scoring a contest. Nothing is added when the record names
    /// another entity.
    pub fn fill_contest(&self, qso: &mut Qso) {
        if qso.in_no_entity() || mobile(qso.call.as_str()).is_some() {
            return;
        }
        let Some(place) = self.place(&qso.call) else {
            return;
        };
        if qso.dxcc.is_some() && place.number.is_some() && qso.dxcc != place.number {
            return;
        }
        qso.set_adif_value(crate::contest::PREFIX_FIELD, Some(&place.prefix));
        if qso.adif_value("CONT").is_none() {
            qso.set_adif_value("CONT", Some(&place.continent));
        }
    }

    /// Where the entrant is, for a contest.
    pub fn home(&self, call: &Callsign) -> Option<crate::contest::Home> {
        let place = self.place(call)?;
        Some(crate::contest::Home {
            call: call.as_str().to_string(),
            prefix: place.prefix,
            continent: place.continent,
        })
    }

    /// Give this copy of a contact the entity and CQ zone its call implies,
    /// where the record has none. Returns whether anything was added.
    ///
    /// The record wins: when its entity or US state disagrees with the call,
    /// the call says nothing about the zone.
    pub fn fill(&self, qso: &mut Qso) -> bool {
        if qso.in_no_entity() || (qso.dxcc.is_some() && qso.cqz.is_some()) {
            return false;
        }
        let Some(place) = self.place(&qso.call) else {
            return false;
        };
        let state = qso.state.as_deref().filter(|state| is_us_state(state));
        let entity = match (qso.dxcc, place.number, state) {
            (Some(recorded), _, _) => Some(recorded),
            // A Hawaiian call in Ohio is in the United States.
            (None, Some(USA_DXCC | ALASKA_DXCC | HAWAII_DXCC), Some(state)) => {
                Some(match state.to_ascii_uppercase().as_str() {
                    "AK" => ALASKA_DXCC,
                    "HI" => HAWAII_DXCC,
                    _ => USA_DXCC,
                })
            }
            (None, number, _) => number,
        };
        let zone = u8::try_from(place.cq)
            .ok()
            .filter(|zone| entity == place.number && (1..=40).contains(zone));
        let added =
            (qso.dxcc.is_none() && entity.is_some()) || (qso.cqz.is_none() && zone.is_some());
        qso.dxcc = entity;
        qso.cqz = qso.cqz.or(zone);
        added
    }
}

/// What to say about a call signed from the water or the air.
pub fn mobile_note(call: &str) -> Option<&'static str> {
    Some(match mobile(call)? {
        Mobile::Maritime => "Maritime mobile, in no DXCC entity",
        Mobile::Aeronautical => "Aeronautical mobile, in no DXCC entity",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UtcDate, UtcTime};

    const CSV: &str = "\
K,United States,291,NA,5,8,37.60,91.87,5.0,K N W W6(3)[6];
KH6,Hawaii,110,OC,31,61,21.12,157.48,10.0,KH6;
VE,Canada,1,NA,5,9,44.35,78.75,5.0,VE;
";

    fn filled(call: &str, set: impl FnOnce(&mut Qso)) -> (Option<u16>, Option<u8>, bool) {
        let mut qso = Qso::new(
            Callsign::parse(call).unwrap(),
            UtcDate::parse_adif("20261222").unwrap(),
            UtcTime::parse_adif("1200").unwrap(),
        );
        set(&mut qso);
        let added = Countries::parse(CSV).unwrap().fill(&mut qso);
        (qso.dxcc, qso.cqz, added)
    }

    #[test]
    fn a_call_fills_only_what_the_record_lacks() {
        assert_eq!(filled("K1ABC", |_| {}), (Some(291), Some(5), true));
        assert_eq!(filled("VE/K1ABC", |_| {}), (Some(1), Some(5), true));
        assert_eq!(
            filled("K1ABC", |q| q.dxcc = Some(291)),
            (Some(291), Some(5), true)
        );
        assert_eq!(
            filled("K1ABC", |q| q.cqz = Some(4)),
            (Some(291), Some(4), true)
        );
        // The record puts the station in Canada, so the call's zone is not used.
        assert_eq!(
            filled("K1ABC", |q| q.dxcc = Some(1)),
            (Some(1), None, false)
        );
    }

    #[test]
    fn a_state_decides_between_the_united_states_alaska_and_hawaii() {
        let state = |call, state: &str| filled(call, |q| q.state = Some(state.into()));
        assert_eq!(state("KH6/N0CALL", "OH"), (Some(291), None, true));
        assert_eq!(state("K1ABC", "hi"), (Some(110), None, true));
        assert_eq!(state("K1ABC", "MA"), (Some(291), Some(5), true));
        // Not a US state, and a province that shares no code with one.
        assert_eq!(state("VE3/N0CALL", "ON"), (Some(1), Some(5), true));
    }

    #[test]
    fn a_station_at_sea_or_known_to_be_in_no_entity_gets_nothing() {
        assert_eq!(filled("K1ABC/MM", |_| {}), (None, None, false));
        assert_eq!(filled("K1ABC/AM", |_| {}), (None, None, false));
        let zero = |q: &mut Qso| {
            q.adif_fields = vec![fathom_adif_field("DXCC", "0")];
        };
        assert_eq!(filled("K1ABC", zero), (None, None, false));
        assert_eq!(filled("Q0ABC", |_| {}), (None, None, false));
        assert_eq!(
            mobile_note("n0call/mm"),
            Some("Maritime mobile, in no DXCC entity")
        );
        assert_eq!(mobile_note("MM/N0CALL"), None);
    }

    fn fathom_adif_field(name: &str, value: &str) -> crate::AdifField {
        crate::AdifField::new(name, value)
    }

    #[test]
    fn a_file_without_numbers_gives_zones_only() {
        let dat = "Canada: 05: 09: NA: 44.35: 78.75: 5.0: VE:\n    VE;\n";
        let countries = Countries::parse(dat).unwrap();
        assert!(!countries.has_numbers());
        let mut qso = Qso::new(
            Callsign::parse("VE3/N0CALL").unwrap(),
            UtcDate::parse_adif("20261222").unwrap(),
            UtcTime::parse_adif("1200").unwrap(),
        );
        assert!(countries.fill(&mut qso));
        assert_eq!((qso.dxcc, qso.cqz), (None, Some(5)));
        assert!(Countries::parse("hello").is_err());
    }
}
