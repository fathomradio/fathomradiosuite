//! Lists that are not counted on the award board: zones, continents,
//! provinces, counties and prefixes, one by one with their bands.
//!
//! A credit report's grants are not read here. They show on the board.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::OnceLock;

use fathomlogger_core::{
    county_form, is_us_state, wpx_prefix, Band, Qso, ALASKA_DXCC, CANADA_DXCC, HAWAII_DXCC,
    USA_DXCC,
};

use crate::Slot;

/// Zones above this lie at sea.
const LAND_ITU_ZONES: u8 = 75;
const ITU_ZONES: u8 = 90;

const CONTINENTS: &[(&str, &str)] = &[
    ("AF", "Africa"),
    ("AS", "Asia"),
    ("EU", "Europe"),
    ("NA", "North America"),
    ("OC", "Oceania"),
    ("SA", "South America"),
];

const PROVINCES: &[(&str, &str)] = &[
    ("AB", "Alberta"),
    ("BC", "British Columbia"),
    ("MB", "Manitoba"),
    ("NB", "New Brunswick"),
    ("NL", "Newfoundland and Labrador"),
    ("NS", "Nova Scotia"),
    ("NT", "Northwest Territories"),
    ("NU", "Nunavut"),
    ("ON", "Ontario"),
    ("PE", "Prince Edward Island"),
    ("QC", "Quebec"),
    ("SK", "Saskatchewan"),
    ("YT", "Yukon"),
];

/// The counties of 49 states, one line for each state. From the US Census
/// Bureau's 2017 county boundaries, without the independent cities. Alaska
/// has none: county awards go by its judicial districts.
const COUNTIES: &str = include_str!("../data/us-counties.txt");

/// The 488 grids that touch the contiguous United States, as ARRL lists them
/// for the Fred Fish Memorial Award: a field, then the first and last square.
const US_GRIDS: &str = "\
CM 79 79 86 89 93 99
CN 70 78 80 88 90 98
DL 79 79 88 89 98 99
DM 02 09 12 19 22 29 31 39 41 49 51 59 61 99
DN 00 08 10 18 20 28 30 38 40 48 50 58 60 68 70 78 80 88 90 98
EL 06 09 15 19 28 29 39 39 49 49 58 59 79 79 84 84 86 89 94 99
EM 00 99
EN 00 08 10 18 20 29 30 38 40 48 50 58 60 67 70 76 80 86 90 92
FM 02 09 13 19 25 29
FN 00 03 10 14 20 25 30 35 41 46 51 51 53 57 64 67
";

fn us_grids() -> &'static BTreeSet<String> {
    static GRIDS: OnceLock<BTreeSet<String>> = OnceLock::new();
    GRIDS.get_or_init(|| {
        let mut grids = BTreeSet::new();
        for line in US_GRIDS.lines() {
            let mut parts = line.split(' ');
            let field = parts.next().unwrap_or_default();
            let ends: Vec<u8> = parts.filter_map(|n| n.parse().ok()).collect();
            for range in ends.chunks_exact(2) {
                grids.extend((range[0]..=range[1]).map(|n| format!("{field}{n:02}")));
            }
        }
        grids
    })
}

/// Each county by state and [`county_form`], with its name, `CT, New Haven`.
fn counties() -> &'static HashMap<(String, String), String> {
    static COUNTY: OnceLock<HashMap<(String, String), String>> = OnceLock::new();
    COUNTY.get_or_init(|| {
        COUNTIES
            .lines()
            .filter_map(|line| line.split_once(' '))
            .flat_map(|(state, names)| names.split(',').map(move |name| (state, name)))
            .map(|(state, name)| {
                let key = (state.to_string(), county_form(name));
                (key, format!("{state}, {name}"))
            })
            .collect()
    })
}

fn listed_county(state: &str, name: &str) -> Option<&'static String> {
    counties().get(&(state.to_string(), county_form(name)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListId {
    ItuZones,
    /// The six that the Worked All Continents award asks for, and Antarctica
    /// once worked.
    Continents,
    /// Canadian provinces and territories.
    Provinces,
    /// US counties, as `CNTY` names them. See [`COUNTIES`] for what is not
    /// listed until it is worked.
    Counties,
    /// The grids of the 48 contiguous states. See [`US_GRIDS`].
    UsGrids,
    /// Prefixes worked, by the CQ WPX rules.
    Prefixes,
}

impl ListId {
    /// Whether the list also holds the parts not worked yet.
    pub fn complete(self) -> bool {
        matches!(
            self,
            Self::ItuZones | Self::Continents | Self::Provinces | Self::UsGrids
        )
    }

    /// The parts `qso` counts for. Only a grid line gives several.
    fn keys(self, qso: &Qso) -> Vec<String> {
        if self == Self::UsGrids {
            let mut squares = crate::squares(qso);
            squares.retain(|square| us_grids().contains(square));
            return squares;
        }
        self.key(qso).into_iter().collect()
    }

    fn key(self, qso: &Qso) -> Option<String> {
        let us = || matches!(qso.dxcc, None | Some(USA_DXCC | ALASKA_DXCC | HAWAII_DXCC));
        match self {
            Self::ItuZones => {
                let zone = qso.ituz.filter(|z| (1..=ITU_ZONES).contains(z))?;
                Some(zone.to_string())
            }
            Self::Continents => {
                let continent = qso.adif_value("CONT")?.to_ascii_uppercase();
                let known = continent == "AN" || CONTINENTS.iter().any(|(c, _)| *c == continent);
                known.then_some(continent)
            }
            Self::Provinces => {
                let state = qso.state.as_deref()?.trim().to_ascii_uppercase();
                let known = PROVINCES.iter().any(|(p, _)| *p == state);
                (qso.dxcc == Some(CANADA_DXCC) && known).then_some(state)
            }
            Self::Counties => {
                let county = qso.adif_value("CNTY")?.to_ascii_uppercase();
                let (state, name) = county.split_once(',')?;
                let (state, name) = (state.trim(), name.trim());
                (us() && is_us_state(state) && !name.is_empty()).then(|| {
                    match listed_county(state, name) {
                        Some(listed) => listed.to_ascii_uppercase(),
                        None => format!("{state}, {name}"),
                    }
                })
            }
            Self::Prefixes => wpx_prefix(qso.call.as_str()),
            Self::UsGrids => None,
        }
    }

    fn fixed(self) -> Vec<String> {
        let codes = |list: &[(&str, &str)]| list.iter().map(|(c, _)| c.to_string()).collect();
        match self {
            Self::ItuZones => (1..=LAND_ITU_ZONES).map(|z| z.to_string()).collect(),
            Self::Continents => codes(CONTINENTS),
            Self::Provinces => codes(PROVINCES),
            Self::Counties => {
                let mut names: Vec<_> = counties()
                    .values()
                    .map(|n| n.to_ascii_uppercase())
                    .collect();
                names.sort_unstable();
                names
            }
            Self::UsGrids => us_grids().iter().cloned().collect(),
            Self::Prefixes => Vec::new(),
        }
    }

    /// What to call one part, such as `ON Ontario`.
    pub fn name(self, key: &str) -> String {
        let named = |list: &[(&str, &str)]| {
            let found = list.iter().find(|(code, _)| *code == key);
            found.map_or_else(|| key.to_string(), |(code, name)| format!("{code} {name}"))
        };
        match self {
            Self::ItuZones => format!("Zone {key}"),
            Self::Continents if key == "AN" => "AN Antarctica".into(),
            Self::Continents => named(CONTINENTS),
            Self::Provinces => named(PROVINCES),
            Self::Counties => key
                .split_once(", ")
                .and_then(|(state, name)| listed_county(state, name).cloned())
                .unwrap_or_else(|| key.to_string()),
            Self::Prefixes | Self::UsGrids => key.to_string(),
        }
    }
}

/// Counts one [`ListId`] contact by contact.
#[derive(Clone, Debug)]
pub struct ListTracker {
    id: ListId,
    /// Bands with a contact of any kind, so every list has the same columns.
    bands: BTreeMap<Band, ()>,
    slots: BTreeMap<String, (bool, BTreeMap<Band, bool>)>,
}

impl ListTracker {
    pub fn new(id: ListId) -> Self {
        Self {
            id,
            bands: BTreeMap::new(),
            slots: BTreeMap::new(),
        }
    }

    pub fn observe(&mut self, qso: &Qso, confirmed: bool) {
        if let Some(band) = qso.band {
            self.bands.insert(band, ());
        }
        for key in self.id.keys(qso) {
            let slot = self.slots.entry(key).or_default();
            slot.0 |= confirmed;
            if let Some(band) = qso.band {
                *slot.1.entry(band).or_default() |= confirmed;
            }
        }
    }

    /// Bands with at least one contact, lowest first.
    pub fn bands(&self) -> Vec<Band> {
        self.bands.keys().copied().collect()
    }

    /// The parts of the award in order, then any others worked.
    pub fn slots(&self) -> Vec<Slot> {
        let mut keys = self.id.fixed();
        let listed: BTreeSet<&String> = keys.iter().collect();
        let mut others: Vec<&String> = self.slots.keys().filter(|k| !listed.contains(k)).collect();
        others.sort_by_key(|k| (k.parse::<u8>().unwrap_or(0), *k));
        let others: Vec<String> = others.into_iter().cloned().collect();
        keys.extend(others);
        keys.into_iter()
            .map(|key| {
                let seen = self.slots.get(&key);
                Slot {
                    worked: seen.is_some(),
                    confirmed: seen.is_some_and(|s| s.0),
                    granted: false,
                    bands: seen
                        .into_iter()
                        .flat_map(|s| s.1.iter().map(|(b, c)| (*b, *c)))
                        .collect(),
                    key,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathomlogger_core::{AdifField, Callsign, UtcDate, UtcTime};

    fn qso(call: &str, dxcc: Option<u16>, fields: &[(&str, &str)]) -> Qso {
        let mut qso = Qso::new(
            Callsign::parse(call).unwrap(),
            UtcDate::parse_adif("20261217").unwrap(),
            UtcTime::parse_adif("1944").unwrap(),
        );
        qso.band = Some(Band::M20);
        qso.dxcc = dxcc;
        qso.adif_fields = fields.iter().map(|(n, v)| AdifField::new(*n, *v)).collect();
        qso
    }

    fn worked(id: ListId, contacts: &[Qso]) -> Vec<String> {
        let mut list = ListTracker::new(id);
        for qso in contacts {
            list.observe(qso, false);
        }
        let slots = list.slots().into_iter().filter(|s| s.worked);
        slots.map(|s| id.name(&s.key)).collect()
    }

    #[test]
    fn lists_hold_what_is_needed_and_what_else_was_worked() {
        let mut list = ListTracker::new(ListId::ItuZones);
        let mut land = qso("N0CALL", None, &[]);
        land.ituz = Some(8);
        list.observe(&land, false);
        land.band = Some(Band::M40);
        list.observe(&land, true);
        land.ituz = Some(80);
        list.observe(&land, false);
        land.ituz = Some(91);
        list.observe(&land, false);
        let slots = list.slots();
        assert_eq!(slots.len(), 76);
        assert_eq!((slots[1].key.as_str(), slots[1].worked), ("2", false));
        assert!(slots[7].confirmed);
        assert_eq!(slots[7].bands, [(Band::M40, true), (Band::M20, false)]);
        assert_eq!(slots[75].key, "80");
        assert_eq!(list.bands(), [Band::M40, Band::M20]);
    }

    #[test]
    fn continents_provinces_counties_and_prefixes_come_from_the_record() {
        let contacts = [
            qso(
                "K1ABC",
                Some(291),
                &[("CONT", "na"), ("CNTY", "MA,Middlesex")],
            ),
            qso(
                "KH6/N0CALL",
                Some(110),
                &[("CONT", "OC"), ("CNTY", "MA, middlesex")],
            ),
            qso("N0CALL", Some(150), &[("CONT", "XX"), ("CNTY", "NY,Kings")]),
            qso("K1ABD", None, &[("CONT", "AN"), ("CNTY", "Kings")]),
        ];
        assert_eq!(
            worked(ListId::Continents, &contacts),
            ["NA North America", "OC Oceania", "AN Antarctica"]
        );
        assert_eq!(worked(ListId::Counties, &contacts), ["MA, Middlesex"]);
        assert_eq!(worked(ListId::Prefixes, &contacts), ["K1", "KH6", "N0"]);

        // However it is spelled it is one county, and an independent city is
        // listed once it is worked.
        let spelled = [
            "mo,st. louis",
            "MO,SAINT LOUIS",
            "MO, St Louis",
            "VA,Norfolk",
        ]
        .map(|county| qso("K1ABC", Some(USA_DXCC), &[("CNTY", county)]));
        assert_eq!(
            worked(ListId::Counties, &spelled),
            ["MO, St. Louis", "VA, NORFOLK"]
        );
        assert_eq!(ListTracker::new(ListId::Counties).slots().len(), 3072);

        // On a corner of grids, one of them wholly in Canada.
        let line = qso("K1ABC", None, &[("VUCC_GRIDS", "FN41,FN42,FN97")]);
        assert_eq!(worked(ListId::UsGrids, &[line]), ["FN41", "FN42"]);
        assert_eq!(ListTracker::new(ListId::UsGrids).slots().len(), 488);

        // NT is also a part of Australia, so the entity has to be Canada.
        let mut there = qso("VE3/N0CALL", Some(1), &[]);
        there.state = Some("on".into());
        let mut elsewhere = qso("N0CALL", Some(150), &[]);
        elsewhere.state = Some("NT".into());
        assert_eq!(
            worked(ListId::Provinces, &[there, elsewhere]),
            ["ON Ontario"]
        );
    }
}
