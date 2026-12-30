//! What the operator is hunting, and what the log holds toward it.

use std::collections::{BTreeMap, BTreeSet};

use fathomlogger_core::{
    county_key, is_us_state, utc_from_ms, wpx_prefix, Activation, Band, Chase, Grid, Mode,
    ModeFamily, Program, Qso, UtcDate, UtcTime, WorkedSet,
};
use serde::Deserialize;

use crate::{Spot, SpotSource};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NeedKind {
    Dxcc,
    Was,
    Vucc,
    Waz,
    Iota,
    Pota,
    Sota,
    /// World Wide Flora and Fauna areas.
    Wwff,
    Itu,
    Continent,
    Prefix,
    /// US counties, by where stations are at home.
    County,
    /// Countries and zones not worked this UTC year. Every band and mode
    /// counts together, whatever the scope.
    MarathonCountry,
    MarathonZone,
}

impl NeedKind {
    /// What a new operator hunts.
    pub const USUAL: [Self; 8] = [
        Self::Dxcc,
        Self::Was,
        Self::Vucc,
        Self::Waz,
        Self::Iota,
        Self::Pota,
        Self::Sota,
        Self::Wwff,
    ];

    fn noun(self) -> &'static str {
        match self {
            Self::Dxcc => "entity",
            Self::Was => "state",
            Self::Vucc => "grid",
            Self::Waz => "zone",
            Self::Iota => "island",
            Self::Pota => "park",
            Self::Sota => "summit",
            Self::Wwff => "WWFF area",
            Self::Itu => "ITU zone",
            Self::Continent => "continent",
            Self::Prefix => "prefix",
            Self::County => "county",
            Self::MarathonCountry => "marathon country",
            Self::MarathonZone => "marathon zone",
        }
    }
}

/// Whether each band, each mode group, or both count apart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HuntScope {
    #[default]
    Log,
    Band,
    Mode,
    BandMode,
    /// Each mode by itself, so FT8 and RTTY count apart.
    OneMode,
    BandOneMode,
}

/// A mode group, or one mode.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PartMode {
    Group(ModeFamily),
    One(String),
}

impl PartMode {
    /// The sidebands are one mode.
    fn one(mode: &Mode) -> Self {
        Self::One(match mode {
            Mode::Usb | Mode::Lsb => "SSB".into(),
            mode => mode.as_adif().into(),
        })
    }

    fn label(&self) -> &str {
        match self {
            Self::Group(family) => family.label(),
            Self::One(mode) => mode,
        }
    }
}

/// The part of the log a contact counts in.
pub type Part = (Option<Band>, Option<PartMode>);

impl HuntScope {
    /// None when the band or mode this scope needs is not known.
    pub fn part(self, band: Option<Band>, mode: Option<&Mode>) -> Option<Part> {
        let family = mode.map(|mode| PartMode::Group(mode.family()));
        let one = mode.map(PartMode::one);
        Some(match self {
            Self::Log => (None, None),
            Self::Band => (Some(band?), None),
            Self::Mode => (None, Some(family?)),
            Self::BandMode => (Some(band?), Some(family?)),
            Self::OneMode => (None, Some(one?)),
            Self::BandOneMode => (Some(band?), Some(one?)),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Hunt {
    pub scope: HuntScope,
    /// Go on hunting until a contact is confirmed.
    pub confirmed: bool,
    pub kinds: BTreeSet<NeedKind>,
}

impl Default for Hunt {
    fn default() -> Self {
        Self {
            scope: HuntScope::Log,
            confirmed: false,
            kinds: NeedKind::USUAL.into(),
        }
    }
}

/// A hunt of its own for some spots. What it leaves out is any.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnHunt {
    pub band: Option<Band>,
    pub feed: Option<Feed>,
    /// Kinds of mode, or none for every mode.
    pub modes: BTreeSet<ModeFamily>,
    pub hunt: Hunt,
}

/// Where spots come from, as the operator chooses rules for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Feed {
    Cluster,
    Rbn,
    Suite,
    Pota,
    Wwff,
}

impl Feed {
    fn has(self, source: SpotSource) -> bool {
        match self {
            Self::Cluster => source == SpotSource::TelnetDxCluster,
            Self::Rbn => source == SpotSource::Rbn,
            Self::Suite => source == SpotSource::Suite,
            Self::Pota => source == SpotSource::Pota,
            Self::Wwff => source == SpotSource::Wwff,
        }
    }
}

impl OwnHunt {
    fn covers(&self, spot: &Spot, sources: &BTreeSet<SpotSource>) -> bool {
        self.band
            .is_none_or(|b| Band::from_hz(spot.freq_hz) == Some(b))
            && self
                .feed
                .is_none_or(|feed| sources.iter().any(|source| feed.has(*source)))
            && (self.modes.is_empty()
                || spot
                    .mode
                    .as_ref()
                    .is_some_and(|mode| self.modes.contains(&mode.family())))
    }
}

/// What the log holds toward a [`Hunt`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hunted {
    pub hunt: Hunt,
    /// Hunts for some spots. The first that covers a spot is used for it.
    pub own: Vec<OwnHunt>,
    /// Everything ever worked.
    pub log: WorkedSet,
    /// Worked in each part of the log. Empty when the scope is the whole log.
    pub worked: BTreeMap<Part, WorkedSet>,
    /// Confirmed in each part. Empty unless the hunt asks for confirmation.
    pub confirmed: BTreeMap<Part, WorkedSet>,
    /// The grid each station gave in its newest contact that has one. See
    /// [`Homes`].
    pub homes: Homes,
    /// Marathon countries and CQ zones worked in each UTC year.
    pub marathon: BTreeMap<i32, (BTreeSet<String>, BTreeSet<u8>)>,
    /// Every call in the log.
    pub calls: BTreeSet<String>,
}

/// Where stations said they were when they were worked, by call. It places a
/// spot without a grid on the map, marked as coming from the log. It never
/// counts as a grid the spot reported.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Homes(BTreeMap<String, (UtcDate, UtcTime, Grid)>);

impl Homes {
    /// Take in a contact. One from a park or summit, or with a call such as
    /// `N0CALL/P`, says nothing about where the station is another day.
    pub fn observe(&mut self, qso: &Qso) {
        let Some(grid) = &qso.grid else { return };
        let call = qso.call.as_str();
        if call.contains('/') || away(qso) {
            return;
        }
        let new = (qso.qso_date, qso.time_on, grid.clone());
        match self.0.get(call) {
            Some(old) if (old.0, old.1) >= (new.0, new.1) => {}
            _ => {
                self.0.insert(call.into(), new);
            }
        }
    }

    /// The grid for a spot, unless it reported one or is at a park or summit.
    pub fn of(&self, spot: &Spot) -> Option<&Grid> {
        if spot.grid.is_some() || !spot.activations.is_empty() {
            return None;
        }
        self.0.get(spot.call.as_str()).map(|home| &home.2)
    }
}

fn away(qso: &Qso) -> bool {
    qso.sig_info.is_some() || !Chase::of(qso).is_empty()
}

impl From<WorkedSet> for Hunted {
    fn from(log: WorkedSet) -> Self {
        Self {
            log,
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// Never worked at all.
    Ever,
    /// Worked, but not on this band or mode.
    Here(Part),
    /// Worked here and not confirmed yet.
    Unconfirmed(Part),
    /// Not worked yet this UTC year.
    Year,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Need {
    pub kind: NeedKind,
    pub why: Why,
    pub by: Sure,
}

/// How well the place is known.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sure {
    /// The spot said it.
    #[default]
    Said,
    /// It is where the station is at home.
    Home,
    /// The home could also be in a place already worked.
    Maybe,
}

impl std::fmt::Display for Need {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let noun = self.kind.noun();
        let by = match self.by {
            Sure::Said => "",
            Sure::Home => ", at home",
            Sure::Maybe => ", perhaps",
        };
        let (band, mode) = match &self.why {
            Why::Ever => return write!(f, "new {noun}{by}"),
            Why::Year => return write!(f, "{noun}{by}"),
            Why::Here(part) => {
                write!(f, "new {noun}")?;
                part
            }
            Why::Unconfirmed(part) => {
                write!(f, "unconfirmed {noun}")?;
                part
            }
        };
        if band.is_some() || mode.is_some() {
            write!(f, " on")?;
        }
        if let Some(band) = band {
            write!(f, " {}", band.as_adif())?;
        }
        if let Some(mode) = mode {
            write!(f, " {}", mode.label())?;
        }
        write!(f, "{by}")
    }
}

/// What working `spot` would add to the hunt.
pub fn needs_for(spot: &Spot, hunted: &Hunted) -> Vec<Need> {
    needs_from(spot, &[spot.source].into(), hunted)
}

/// [`needs_for`] a spot that several sources reported.
pub fn needs_from(spot: &Spot, sources: &BTreeSet<SpotSource>, hunted: &Hunted) -> Vec<Need> {
    let own = hunted.own.iter().find(|own| own.covers(spot, sources));
    let hunt = own.map_or(&hunted.hunt, |own| &own.hunt);
    let part = hunt
        .scope
        .part(Band::from_hz(spot.freq_hz), spot.mode.as_ref());
    let nothing = WorkedSet::default();
    let mut needs = Vec::new();
    for kind in hunt.kinds.iter().copied() {
        if matches!(kind, NeedKind::MarathonCountry | NeedKind::MarathonZone) {
            if lacks_this_year(kind, spot, hunted) {
                let why = Why::Year;
                let by = Sure::Said;
                needs.push(Need { kind, why, by });
            }
            continue;
        }
        let mut set = &hunted.log;
        let why = if lacks(kind, spot, &hunted.log) {
            Why::Ever
        } else {
            // The spot's band or mode is not known, so nothing more can be said.
            let Some(part) = part.clone() else { continue };
            let here = match hunt.scope {
                HuntScope::Log => &hunted.log,
                _ => hunted.worked.get(&part).unwrap_or(&nothing),
            };
            let confirmed = hunted.confirmed.get(&part).unwrap_or(&nothing);
            if lacks(kind, spot, here) {
                set = here;
                Why::Here(part)
            } else if hunt.confirmed && lacks(kind, spot, confirmed) {
                set = confirmed;
                Why::Unconfirmed(part)
            } else {
                continue;
            }
        };
        let by = sure(kind, spot, set);
        needs.push(Need { kind, why, by });
    }
    needs
}

fn sure(kind: NeedKind, spot: &Spot, set: &WorkedSet) -> Sure {
    match (kind, &spot.home) {
        (NeedKind::Was, _) if spot.state.is_none() => Sure::Home,
        (NeedKind::County, Some(home)) => {
            let worked = |c: &String| county_key(c).is_some_and(|c| set.counties.contains(&c));
            if home.counties.iter().any(worked) {
                Sure::Maybe
            } else {
                Sure::Home
            }
        }
        _ => Sure::Said,
    }
}

/// The marathon counts 160 to 6 m, and starts again every UTC year.
fn lacks_this_year(kind: NeedKind, spot: &Spot, hunted: &Hunted) -> bool {
    let Ok((day, _)) = utc_from_ms(spot.spotted_at_ms) else {
        return false;
    };
    if !Band::from_hz(spot.freq_hz).is_some_and(|band| band <= Band::M6) {
        return false;
    }
    let worked = hunted.marathon.get(&day.year());
    if kind == NeedKind::MarathonZone {
        let zone = spot.cqz.filter(|zone| (1..=40).contains(zone));
        return zone.is_some_and(|zone| !worked.is_some_and(|w| w.1.contains(&zone)));
    }
    let number = spot.dxcc.map(|number| number.to_string());
    let country = spot.cq_country.clone().or(number);
    country.is_some_and(|c| !worked.is_some_and(|w| w.0.contains(&c)))
}

/// The state the spot gave, or else the one the station is at home in.
fn state_of(spot: &Spot) -> Option<&str> {
    let home = || spot.home.as_ref()?.state.as_deref();
    spot.state.as_deref().or_else(home)
}

/// Whether the spot has something of this kind that `set` does not.
fn lacks(kind: NeedKind, spot: &Spot, set: &WorkedSet) -> bool {
    let place = |program, known: &BTreeSet<String>| {
        spot.activations.iter().any(|a: &Activation| {
            a.program == program && a.reference.as_ref().is_some_and(|r| !known.contains(r))
        })
    };
    match kind {
        NeedKind::Dxcc => spot.dxcc.is_some_and(|entity| !set.dxcc.contains(&entity)),
        NeedKind::Was => state_of(spot).is_some_and(|state| {
            let state = state.to_ascii_uppercase();
            is_us_state(&state) && !set.states.contains(&state)
        }),
        NeedKind::Vucc => spot
            .grid
            .as_ref()
            .is_some_and(|grid| !set.grids.contains(grid.square())),
        NeedKind::Waz => spot
            .cqz
            .is_some_and(|zone| (1..=40).contains(&zone) && !set.zones.contains(&zone)),
        NeedKind::Iota => spot
            .iota
            .as_deref()
            .is_some_and(|iota| !set.iota.contains(&iota.to_ascii_uppercase())),
        NeedKind::Pota => place(Program::Pota, &set.parks),
        NeedKind::Sota => place(Program::Sota, &set.summits),
        NeedKind::Wwff => place(Program::Wwff, &set.flora),
        NeedKind::Itu => spot
            .ituz
            .is_some_and(|zone| (1..=90).contains(&zone) && !set.itu_zones.contains(&zone)),
        NeedKind::Continent => spot
            .continent
            .as_deref()
            .is_some_and(|c| !set.continents.contains(c)),
        NeedKind::Prefix => {
            wpx_prefix(spot.call.as_str()).is_some_and(|p| !set.prefixes.contains(&p))
        }
        NeedKind::County => {
            spot.home.iter().flat_map(|h| &h.counties).any(|county| {
                county_key(county).is_some_and(|county| !set.counties.contains(&county))
            })
        }
        // These start again every year. See `lacks_this_year`.
        NeedKind::MarathonCountry | NeedKind::MarathonZone => false,
    }
}
