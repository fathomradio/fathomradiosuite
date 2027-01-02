//! The CQ DX Marathon: one point for each country and one for each CQ zone
//! worked in a UTC year, from the published 2026 rules.
//!
//! 160 to 6 m count. Contacts through satellites and repeaters do not, nor do
//! stations signing `/MM` or `/AM`. The country list is the DXCC list plus
//! the few places only the CQ list has.

use std::collections::{BTreeMap, BTreeSet};

use fathomlogger_core::{mobile_note, Band, Mode, ModeFamily, Qso};

/// What a contact counts as. Every contact also counts in the mixed total.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MarathonGroup {
    Cw,
    Phone,
    Digital,
    /// Slow-scan and fast-scan television, and facsimile. The rules name no
    /// image class, so these count in the mixed total only.
    Image,
    /// No mode in the record.
    Other,
}

impl MarathonGroup {
    pub const ALL: [Self; 5] = [
        Self::Cw,
        Self::Phone,
        Self::Digital,
        Self::Image,
        Self::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Cw => "CW",
            Self::Phone => "Phone",
            Self::Digital => "Digital",
            Self::Image => "Image",
            Self::Other => "No mode",
        }
    }

    fn of(mode: Option<&Mode>) -> Self {
        match mode {
            None => Self::Other,
            Some(Mode::Other(token)) if matches!(token.as_str(), "SSTV" | "ATV" | "FAX") => {
                Self::Image
            }
            Some(mode) => match mode.family() {
                ModeFamily::Cw => Self::Cw,
                ModeFamily::Phone => Self::Phone,
                ModeFamily::Digital => Self::Digital,
            },
        }
    }
}

/// Countries and zones worked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarathonScore {
    pub countries: usize,
    pub zones: usize,
}

impl MarathonScore {
    pub fn total(self) -> usize {
        self.countries + self.zones
    }
}

#[derive(Clone, Debug, Default)]
struct Worked {
    countries: BTreeSet<String>,
    zones: BTreeSet<u8>,
}

impl Worked {
    fn score(&self) -> MarathonScore {
        MarathonScore {
            countries: self.countries.len(),
            zones: self.zones.len(),
        }
    }
}

/// Marathon progress for every year in the log.
#[derive(Clone, Debug, Default)]
pub struct Marathon {
    mixed: BTreeMap<i32, Worked>,
    groups: BTreeMap<(i32, MarathonGroup), Worked>,
}

impl Marathon {
    pub fn new() -> Self {
        Self::default()
    }

    /// Count a contact. `cq_country` names the place when only the CQ list
    /// has it as a country of its own.
    pub fn observe(&mut self, qso: &Qso, cq_country: Option<&str>) {
        if !eligible(qso) {
            return;
        }
        let country = cq_country
            .map(str::to_string)
            .or_else(|| qso.dxcc.map(|number| number.to_string()));
        let zone = qso.cqz.filter(|zone| (1..=40).contains(zone));
        let year = qso.qso_date.year();
        let group = MarathonGroup::of(qso.mode.as_ref());
        for worked in [
            self.mixed.entry(year).or_default(),
            self.groups.entry((year, group)).or_default(),
        ] {
            worked.countries.extend(country.clone());
            worked.zones.extend(zone);
        }
    }

    /// The countries and zones worked in each year, over all modes. A country
    /// is named as [`Self::observe`] was told, or by its DXCC number.
    pub fn years(self) -> BTreeMap<i32, (BTreeSet<String>, BTreeSet<u8>)> {
        let years = self.mixed.into_iter();
        years.map(|(y, w)| (y, (w.countries, w.zones))).collect()
    }

    /// The year's score over all modes.
    pub fn mixed(&self, year: i32) -> MarathonScore {
        self.mixed
            .get(&year)
            .map_or_else(Default::default, Worked::score)
    }

    pub fn group(&self, year: i32, group: MarathonGroup) -> MarathonScore {
        self.groups
            .get(&(year, group))
            .map_or_else(Default::default, Worked::score)
    }
}

fn eligible(qso: &Qso) -> bool {
    let relayed = qso.adif_value("PROP_MODE").is_some_and(|mode| {
        ["SAT", "RPT", "ECH", "IRL", "INTERNET"]
            .iter()
            .any(|relay| mode.trim().eq_ignore_ascii_case(relay))
    });
    let band = qso.band.is_some_and(|band| band <= Band::M6);
    band && !relayed && mobile_note(qso.call.as_str()).is_none()
}

#[cfg(test)]
mod tests {
    use fathomlogger_core::{AdifField, Callsign, UtcDate, UtcTime};

    use super::*;

    fn qso(call: &str, date: &str, band: Band, mode: &str, dxcc: u16, zone: u8) -> Qso {
        let mut q = Qso::new(
            Callsign::parse(call).unwrap(),
            UtcDate::parse_adif(date).unwrap(),
            UtcTime::parse_adif("1200").unwrap(),
        );
        q.band = Some(band);
        q.mode = Some(Mode::parse(mode));
        q.dxcc = Some(dxcc);
        q.cqz = Some(zone);
        q
    }

    fn score(countries: usize, zones: usize) -> MarathonScore {
        MarathonScore { countries, zones }
    }

    #[test]
    fn a_country_and_a_zone_count_once_a_year() {
        let mut m = Marathon::new();
        for q in [
            qso("K1ABC", "20261231", Band::M20, "CW", 291, 5),
            qso("W1AMXY", "20260101", Band::M160, "SSB", 291, 5),
            qso("K1AMXT", "20260601", Band::M6, "FT8", 1, 4),
            qso("K1ABC", "20250601", Band::M20, "CW", 291, 5),
            qso("K1ABC", "20260601", Band::M20, "SSTV", 248, 15),
        ] {
            m.observe(&q, None);
        }
        assert_eq!(m.mixed(2026), score(3, 3));
        assert_eq!(m.mixed(2026).total(), 6);
        assert_eq!(m.mixed(2025), score(1, 1));
        assert_eq!(m.mixed(2024), score(0, 0));
        for (group, want) in MarathonGroup::ALL.into_iter().zip([1, 1, 1, 1, 0]) {
            assert_eq!(m.group(2026, group), score(want, want), "{group:?}");
        }
    }

    #[test]
    fn a_place_only_on_the_cq_list_is_a_country_of_its_own() {
        let mut m = Marathon::new();
        let sicily = qso("K1ABC", "20260601", Band::M20, "CW", 248, 15);
        m.observe(&sicily, Some("IT9"));
        m.observe(&sicily, None);
        assert_eq!(m.mixed(2026), score(2, 1));
    }

    #[test]
    fn relays_other_bands_and_mobiles_at_sea_or_in_the_air_do_not_count() {
        let mut m = Marathon::new();
        m.observe(&qso("K1ABC", "20260601", Band::M2, "FM", 291, 5), None);
        m.observe(&qso("K1ABC/MM", "20260601", Band::M20, "CW", 291, 5), None);
        m.observe(&qso("K1ABC/AM", "20260601", Band::M20, "CW", 291, 5), None);
        for relay in ["SAT", "rpt", "INTERNET"] {
            let mut q = qso("K1ABC", "20260601", Band::M10, "FM", 291, 5);
            q.adif_fields = vec![AdifField::new("PROP_MODE", relay)];
            m.observe(&q, None);
        }
        assert_eq!(m.mixed(2026), score(0, 0));
    }
}
