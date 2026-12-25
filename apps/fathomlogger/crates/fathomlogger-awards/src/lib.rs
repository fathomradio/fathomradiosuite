//! Award progress computed from QSOs already in the log.
//!
//! Confirmation is a flag the caller sets from a QSL, LoTW, or an equivalent
//! match. A later unconfirmed copy of the same slot does not clear a confirmation.
//!
//! A slot is also counted granted when a contact for it carries the award's
//! credit in `CREDIT_GRANTED`, as a sponsor's credit report writes it. The
//! credit names are the ADIF Credit enumeration for each award and scope;
//! where ADIF names none, there is no granted count.
//!
//! Every award is counted over the whole log, and again per band and per mode
//! group (CW, phone, digital) for endorsements. VUCC is counted per band from
//! 6 m up, with satellite contacts counted on their own.

#![forbid(unsafe_code)]

mod lists;
mod marathon;
mod outings;
mod scorecard;

pub use lists::{ListId, ListTracker};
pub use marathon::{Marathon, MarathonGroup, MarathonScore};
pub use outings::{outing_contacts, outings, Outing, OutingKey};
pub use scorecard::{Reach, Scorecard, Tally};

use std::collections::BTreeMap;

use fathomlogger_core::{
    iota_ok, is_us_state, Band, Grid, ModeFamily, Qso, WorkedSet, ALASKA_DXCC, HAWAII_DXCC,
    USA_DXCC, US_STATES,
};

/// Basic VUCC grid count on 6 m, 2 m and via satellite. The 70 cm award
/// needs [`VUCC_70CM`].
pub const VUCC_BASIC: usize = 100;
/// Basic VUCC grid count on 70 cm.
pub const VUCC_70CM: usize = 50;
pub const WAZ_ZONES: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AwardId {
    Dxcc,
    Was,
    /// Grid squares on every band together. [`AwardTracker::vucc`] gives the
    /// per-band VUCC counts.
    Vucc,
    Waz,
    Iota,
    PotaHunter,
    PotaActivator,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AwardProgress {
    pub award: AwardId,
    pub worked: usize,
    pub confirmed: usize,
    /// Slots a sponsor granted credit for. None where ADIF names no credit
    /// for this award and scope.
    pub granted: Option<usize>,
    pub total: Option<usize>,
}

/// Which contacts a count covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    All,
    Band(Band),
    Mode(ModeFamily),
}

/// A VUCC award: one band from 6 m up, or contacts made via satellite.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VuccBand {
    Band(Band),
    Satellite,
}

impl VuccBand {
    /// What the basic award on this band needs.
    pub fn total(self) -> usize {
        match self {
            Self::Band(Band::Cm70) => VUCC_70CM,
            _ => VUCC_BASIC,
        }
    }

    /// `6 m`, `70 cm`, `Satellite`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Band(Band::M6) => "6 m",
            Self::Band(Band::M2) => "2 m",
            Self::Band(Band::Cm70) => "70 cm",
            Self::Band(band) => band.as_adif(),
            Self::Satellite => "Satellite",
        }
    }
}

/// One entity, state or zone of an award.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    /// The DXCC number, state or zone.
    pub key: String,
    pub worked: bool,
    pub confirmed: bool,
    pub granted: bool,
    /// The bands it was worked on, lowest first, and whether that contact
    /// was confirmed.
    pub bands: Vec<(Band, bool)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VuccProgress {
    pub band: VuccBand,
    pub worked: usize,
    pub confirmed: usize,
    /// `VUCC_BAND`, or `VUCC_SAT` for satellite, in `CREDIT_GRANTED`.
    pub granted: usize,
    pub total: usize,
}

/// The ADIF credits that grant `award` in `scope`.
pub fn credits(award: AwardId, scope: Scope) -> &'static [&'static str] {
    use fathomlogger_core::ModeFamily as F;
    match (award, scope) {
        (AwardId::Dxcc, Scope::All) => &["DXCC"],
        (AwardId::Dxcc, Scope::Band(_)) => &["DXCC_BAND"],
        (AwardId::Dxcc, Scope::Mode(_)) => &["DXCC_MODE"],
        (AwardId::Was, Scope::All) => &["WAS"],
        (AwardId::Was, Scope::Band(_)) => &["WAS_BAND"],
        (AwardId::Was, Scope::Mode(_)) => &["WAS_MODE"],
        (AwardId::Waz, Scope::All) => &["CQWAZ_MIXED"],
        (AwardId::Waz, Scope::Band(Band::M160)) => &["CQWAZ_160M"],
        (AwardId::Waz, Scope::Mode(F::Cw)) => &["CQWAZ_CW"],
        (AwardId::Waz, Scope::Mode(F::Phone)) => &["CQWAZ_PHONE"],
        (AwardId::Iota, Scope::All) => &["IOTA"],
        _ => &[],
    }
}

/// Whether `qso` carries any of `names` in `CREDIT_GRANTED`, a list such
/// as `DXCC:card&lotw,WAS`. The medium after the colon does not matter.
fn granted(qso: &Qso, names: &[&str]) -> bool {
    !names.is_empty()
        && qso.adif_value("CREDIT_GRANTED").is_some_and(|list| {
            list.split(',').any(|credit| {
                let name = credit.split(':').next().unwrap_or("").trim();
                names.iter().any(|n| n.eq_ignore_ascii_case(name))
            })
        })
}

/// One slot: confirmed by a chosen source, granted by a sponsor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Mark {
    confirmed: bool,
    granted: bool,
}

/// The slots of every award, for one scope.
#[derive(Clone, Debug, Default)]
struct Slots {
    scope: Option<Scope>,
    dxcc: BTreeMap<u16, Mark>,
    states: BTreeMap<String, Mark>,
    grids: BTreeMap<String, Mark>,
    zones: BTreeMap<u8, Mark>,
    iota: BTreeMap<String, Mark>,
    hunter_parks: BTreeMap<String, Mark>,
    activator_parks: BTreeMap<String, Mark>,
    chased_summits: BTreeMap<String, Mark>,
}

impl Slots {
    fn with_scope(scope: Scope) -> Self {
        Self {
            scope: Some(scope),
            ..Self::default()
        }
    }

    fn observe(&mut self, qso: &Qso, squares: &[String], confirmed: bool) {
        let scope = self.scope.unwrap_or(Scope::All);
        let at = |award| Mark {
            confirmed,
            granted: granted(qso, credits(award, scope)),
        };
        let none = Mark {
            confirmed,
            granted: false,
        };
        if let Some(entity) = qso.dxcc {
            mark(&mut self.dxcc, entity, at(AwardId::Dxcc));
        }
        if let Some(state) = us_state(qso) {
            mark(&mut self.states, state, at(AwardId::Was));
        }
        for square in squares {
            mark(&mut self.grids, square.clone(), none);
        }
        if let Some(zone) = qso.cqz {
            if (1..=40).contains(&zone) {
                mark(&mut self.zones, zone, at(AwardId::Waz));
            }
        }
        if let Some(iota) = qso.iota.as_deref() {
            if iota_ok(iota) {
                mark(&mut self.iota, iota.to_ascii_uppercase(), at(AwardId::Iota));
            }
        }
        if let Ok(activity) = qso.activity() {
            if let Some(pota) = activity.pota {
                for park in pota.their_parks {
                    mark(&mut self.hunter_parks, park.as_str().to_string(), none);
                }
                for park in pota.my_parks {
                    mark(&mut self.activator_parks, park.as_str().to_string(), none);
                }
            }
            if let Some(summit) = activity.sota.and_then(|s| s.their_summit) {
                mark(&mut self.chased_summits, summit.as_str().to_string(), none);
            }
        }
    }

    fn progress(&self, award: AwardId) -> AwardProgress {
        let ((worked, confirmed, granted), total) = match award {
            AwardId::Dxcc => (counts(&self.dxcc), None),
            AwardId::Was => (counts(&self.states), Some(US_STATES.len())),
            AwardId::Vucc => (counts(&self.grids), Some(VUCC_BASIC)),
            AwardId::Waz => (counts(&self.zones), Some(WAZ_ZONES)),
            AwardId::Iota => (counts(&self.iota), None),
            AwardId::PotaHunter => (counts(&self.hunter_parks), None),
            AwardId::PotaActivator => (counts(&self.activator_parks), None),
        };
        let scope = self.scope.unwrap_or(Scope::All);
        AwardProgress {
            award,
            worked,
            confirmed,
            granted: (!credits(award, scope).is_empty()).then_some(granted),
            total,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct AwardTracker {
    all: Slots,
    bands: BTreeMap<Band, Slots>,
    modes: BTreeMap<ModeFamily, Slots>,
    vucc: BTreeMap<VuccBand, BTreeMap<String, Mark>>,
}

/// The US state a contact counts for toward Worked All States.
pub fn us_state(qso: &Qso) -> Option<String> {
    let state = qso.state.as_deref()?;
    let us = match qso.dxcc {
        None | Some(USA_DXCC) => true,
        Some(ALASKA_DXCC) => state.eq_ignore_ascii_case("AK"),
        Some(HAWAII_DXCC) => state.eq_ignore_ascii_case("HI"),
        Some(_) => false,
    };
    (us && is_us_state(state)).then(|| state.to_ascii_uppercase())
}

impl AwardTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn observe(&mut self, qso: &Qso, confirmed: bool) {
        let squares = squares(qso);
        self.all.observe(qso, &squares, confirmed);
        if let Some(band) = qso.band {
            self.bands
                .entry(band)
                .or_insert_with(|| Slots::with_scope(Scope::Band(band)))
                .observe(qso, &squares, confirmed);
        }
        if let Some(mode) = &qso.mode {
            self.modes
                .entry(mode.family())
                .or_insert_with(|| Slots::with_scope(Scope::Mode(mode.family())))
                .observe(qso, &squares, confirmed);
        }
        if let Some(vucc) = vucc_band(qso) {
            let credit: &[&str] = match vucc {
                VuccBand::Satellite => &["VUCC_SAT"],
                VuccBand::Band(_) => &["VUCC_BAND"],
            };
            let here = Mark {
                confirmed,
                granted: granted(qso, credit),
            };
            let slots = self.vucc.entry(vucc).or_default();
            for square in &squares {
                mark(slots, square.clone(), here);
            }
        }
    }

    /// Progress over the whole log.
    pub fn progress(&self, award: AwardId) -> AwardProgress {
        self.all.progress(award)
    }

    /// Progress counting only the contacts in `scope`. A band or mode group
    /// with no contacts counts zero.
    pub fn progress_in(&self, award: AwardId, scope: Scope) -> AwardProgress {
        let slots = match scope {
            Scope::All => Some(&self.all),
            Scope::Band(band) => self.bands.get(&band),
            Scope::Mode(mode) => self.modes.get(&mode),
        };
        slots.map_or_else(
            || Slots::with_scope(scope).progress(award),
            |s| s.progress(award),
        )
    }

    /// Bands with at least one contact, lowest first.
    pub fn bands(&self) -> Vec<Band> {
        self.bands.keys().copied().collect()
    }

    /// Mode groups with at least one contact, in CW, phone, digital order.
    pub fn modes(&self) -> Vec<ModeFamily> {
        self.modes.keys().copied().collect()
    }

    /// VUCC grid squares for each band from 6 m up that has a contact with a
    /// grid, then satellite. Satellite contacts (`PROP_MODE` `SAT`) count
    /// only toward the satellite award. A contact on a grid line or corner
    /// counts every square in `VUCC_GRIDS`.
    pub fn vucc(&self) -> Vec<VuccProgress> {
        self.vucc
            .iter()
            .map(|(band, slots)| {
                let (worked, confirmed, granted) = counts(slots);
                VuccProgress {
                    band: *band,
                    worked,
                    confirmed,
                    granted,
                    total: band.total(),
                }
            })
            .collect()
    }

    /// Each part of `award`, worked or not, where the award has a fixed list:
    /// every state for WAS and every zone for WAZ. For DXCC, the entities
    /// worked, and so for grids, islands and hunted parks. Empty for the others.
    pub fn slots(&self, award: AwardId) -> Vec<Slot> {
        match award {
            AwardId::Dxcc => self.list(self.all.dxcc.keys().copied(), |s| &s.dxcc),
            AwardId::Was => {
                let mut states: Vec<String> = US_STATES.iter().map(|s| s.to_string()).collect();
                states.sort_unstable();
                self.list(states, |s| &s.states)
            }
            AwardId::Waz => self.list(1..=WAZ_ZONES as u8, |s| &s.zones),
            AwardId::Vucc => self.list(self.all.grids.keys().cloned(), |s| &s.grids),
            AwardId::Iota => self.list(self.all.iota.keys().cloned(), |s| &s.iota),
            AwardId::PotaHunter => {
                self.list(self.all.hunter_parks.keys().cloned(), |s| &s.hunter_parks)
            }
            AwardId::PotaActivator => Vec::new(),
        }
    }

    /// Each summit chased.
    pub fn summits(&self) -> Vec<Slot> {
        self.list(self.all.chased_summits.keys().cloned(), |s| {
            &s.chased_summits
        })
    }

    fn list<K: Ord + ToString>(
        &self,
        keys: impl IntoIterator<Item = K>,
        of: impl Fn(&Slots) -> &BTreeMap<K, Mark>,
    ) -> Vec<Slot> {
        keys.into_iter()
            .map(|key| {
                let mark = of(&self.all).get(&key).copied();
                Slot {
                    worked: mark.is_some(),
                    confirmed: mark.is_some_and(|m| m.confirmed),
                    granted: mark.is_some_and(|m| m.granted),
                    bands: self
                        .bands
                        .iter()
                        .filter_map(|(band, slots)| Some((*band, of(slots).get(&key)?.confirmed)))
                        .collect(),
                    key: key.to_string(),
                }
            })
            .collect()
    }

    /// Slots that have been worked, confirmed or not. Spot highlighting uses this.
    pub fn worked_set(&self) -> WorkedSet {
        let all = &self.all;
        WorkedSet {
            dxcc: all.dxcc.keys().copied().collect(),
            states: all.states.keys().cloned().collect(),
            grids: all.grids.keys().cloned().collect(),
            zones: all.zones.keys().copied().collect(),
            iota: all.iota.keys().cloned().collect(),
            parks: all.hunter_parks.keys().cloned().collect(),
            summits: all.chased_summits.keys().cloned().collect(),
            ..WorkedSet::default()
        }
    }
}

/// The four-character squares a contact counts for: every square in
/// `VUCC_GRIDS` when the record has them, otherwise the square of `GRIDSQUARE`.
fn squares(qso: &Qso) -> Vec<String> {
    let mut out: Vec<String> = qso
        .adif_value("VUCC_GRIDS")
        .into_iter()
        .flat_map(|list| list.split(','))
        .filter_map(|g| Grid::parse(g).ok())
        .map(|g| g.square().to_string())
        .collect();
    if out.is_empty() {
        out.extend(qso.grid.as_ref().map(|g| g.square().to_string()));
    }
    out.sort();
    out.dedup();
    out
}

/// The VUCC award a contact counts toward, if any.
fn vucc_band(qso: &Qso) -> Option<VuccBand> {
    let satellite = qso
        .adif_value("PROP_MODE")
        .is_some_and(|p| p.eq_ignore_ascii_case("SAT"));
    if satellite {
        return Some(VuccBand::Satellite);
    }
    match qso.band? {
        band @ (Band::M6 | Band::M2 | Band::Cm70) => Some(VuccBand::Band(band)),
        _ => None,
    }
}

/// A later contact can confirm or grant a slot, never undo either.
fn mark<K: Ord>(map: &mut BTreeMap<K, Mark>, key: K, seen: Mark) {
    let slot = map.entry(key).or_default();
    slot.confirmed |= seen.confirmed;
    slot.granted |= seen.granted;
}

/// Worked, confirmed and granted slots.
fn counts<K: Ord>(map: &BTreeMap<K, Mark>) -> (usize, usize, usize) {
    let confirmed = map.values().filter(|m| m.confirmed).count();
    let granted = map.values().filter(|m| m.granted).count();
    (map.len(), confirmed, granted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathomlogger_core::{AdifField, Band, Callsign, Grid, Mode, UtcDate, UtcTime};

    fn qso() -> Qso {
        let mut qso = Qso::new(
            Callsign::parse("N0CALL").unwrap(),
            UtcDate::parse_adif("20261217").unwrap(),
            UtcTime::parse_adif("194400").unwrap(),
        );
        qso.band = Some(Band::M20);
        qso.mode = Some(Mode::Cw);
        qso.freq_hz = Some(14_025_000);
        qso
    }

    #[test]
    fn was_confirmation_upgrades_and_vucc_counts_squares() {
        let mut tracker = AwardTracker::new();
        let mut mass = qso();
        mass.dxcc = Some(USA_DXCC);
        mass.state = Some("MA".into());
        mass.grid = Some(Grid::parse("FN31").unwrap());
        tracker.observe(&mass, false);
        tracker.observe(&mass, true);
        let mut york = qso();
        york.call = Callsign::parse("W1AMXY").unwrap();
        york.dxcc = Some(USA_DXCC);
        york.state = Some("NY".into());
        york.grid = Some(Grid::parse("FN22").unwrap());
        tracker.observe(&york, false);
        let was = tracker.progress(AwardId::Was);
        assert_eq!(was.worked, 2);
        assert_eq!(was.confirmed, 1);
        assert_eq!(was.total, Some(50));
        let vucc = tracker.progress(AwardId::Vucc);
        assert_eq!(vucc.worked, 2);
        assert_eq!(vucc.total, Some(100));
    }

    #[test]
    fn slots_list_what_is_needed_and_each_band() {
        let mut tracker = AwardTracker::new();
        let mut first = qso();
        first.dxcc = Some(USA_DXCC);
        first.state = Some("MA".into());
        first.cqz = Some(5);
        tracker.observe(&first, true);
        let mut second = first.clone();
        second.band = Some(Band::M40);
        second.freq_hz = Some(7_025_000);
        tracker.observe(&second, false);

        let states = tracker.slots(AwardId::Was);
        assert_eq!(states.len(), 50);
        let ma = states.iter().find(|s| s.key == "MA").unwrap();
        assert!(ma.worked && ma.confirmed && !ma.granted);
        assert_eq!(ma.bands, [(Band::M40, false), (Band::M20, true)]);
        assert_eq!(states.iter().filter(|s| !s.worked).count(), 49);

        let zones = tracker.slots(AwardId::Waz);
        assert_eq!((zones.len(), zones[4].key.as_str()), (40, "5"));
        assert!(zones[4].confirmed && !zones[5].worked);
        let entities = tracker.slots(AwardId::Dxcc);
        assert_eq!((entities.len(), entities[0].key.as_str()), (1, "291"));
        assert!(tracker.slots(AwardId::Iota).is_empty());
    }

    #[test]
    fn pota_hunter_and_activator_are_separate() {
        let mut tracker = AwardTracker::new();
        let mut qso = qso();
        qso.my_sig = Some("POTA".into());
        qso.my_sig_info = Some("US-9998,US-9999".into());
        qso.sig = Some("POTA".into());
        qso.sig_info = Some("US-9997".into());
        tracker.observe(&qso, true);
        assert_eq!(tracker.progress(AwardId::PotaActivator).worked, 2);
        assert_eq!(tracker.progress(AwardId::PotaHunter).confirmed, 1);
        assert!(tracker.worked_set().parks.contains("US-9997"));
        assert!(!tracker.worked_set().parks.contains("US-9998"));
    }

    fn at(band: Band, mode: Mode, entity: u16) -> Qso {
        let mut q = qso();
        q.band = Some(band);
        q.mode = Some(mode);
        q.dxcc = Some(entity);
        q
    }

    #[test]
    fn counts_each_band_and_mode_group_on_its_own() {
        let mut tracker = AwardTracker::new();
        tracker.observe(&at(Band::M20, Mode::Cw, 291), true);
        tracker.observe(&at(Band::M20, Mode::Ft8, 1), false);
        tracker.observe(&at(Band::M40, Mode::Usb, 291), false);

        let dxcc = |scope| tracker.progress_in(AwardId::Dxcc, scope);
        assert_eq!(
            (dxcc(Scope::All).worked, dxcc(Scope::All).confirmed),
            (2, 1)
        );
        let twenty = dxcc(Scope::Band(Band::M20));
        assert_eq!((twenty.worked, twenty.confirmed), (2, 1));
        // The confirmed 20 m CW contact does not confirm the entity on 40 m.
        let forty = dxcc(Scope::Band(Band::M40));
        assert_eq!((forty.worked, forty.confirmed), (1, 0));
        assert_eq!(dxcc(Scope::Band(Band::M10)).worked, 0);
        assert_eq!(dxcc(Scope::Mode(ModeFamily::Cw)).confirmed, 1);
        assert_eq!(dxcc(Scope::Mode(ModeFamily::Phone)).worked, 1);
        assert_eq!(dxcc(Scope::Mode(ModeFamily::Digital)).worked, 1);
        assert_eq!(tracker.bands(), vec![Band::M40, Band::M20]);
        assert_eq!(
            tracker.modes(),
            vec![ModeFamily::Cw, ModeFamily::Phone, ModeFamily::Digital]
        );
    }

    #[test]
    fn vucc_counts_each_band_from_six_meters_and_satellite_apart() {
        let mut tracker = AwardTracker::new();
        let mut hf = at(Band::M20, Mode::Cw, 291);
        hf.grid = Some(Grid::parse("FN31").unwrap());
        tracker.observe(&hf, true);

        let mut six = at(Band::M6, Mode::Ft8, 291);
        six.grid = Some(Grid::parse("FN31pr").unwrap());
        tracker.observe(&six, true);
        // A grid-corner contact counts all four squares.
        let mut corner = at(Band::M6, Mode::Ssb, 291);
        corner.grid = Some(Grid::parse("FN20").unwrap());
        corner.adif_fields = vec![AdifField::new("VUCC_GRIDS", "FN20,FN21,FN30,FN31")];
        tracker.observe(&corner, false);

        let mut sat = at(Band::Cm70, Mode::Fm, 291);
        sat.grid = Some(Grid::parse("FN22").unwrap());
        sat.adif_fields = vec![AdifField::new("PROP_MODE", "sat")];
        tracker.observe(&sat, false);
        let mut seventy = at(Band::Cm70, Mode::Fm, 291);
        seventy.grid = Some(Grid::parse("FN32").unwrap());
        tracker.observe(&seventy, false);

        let vucc = tracker.vucc();
        let six_m = &vucc[0];
        assert_eq!(six_m.band, VuccBand::Band(Band::M6));
        assert_eq!((six_m.worked, six_m.confirmed, six_m.total), (4, 1, 100));
        assert_eq!(vucc[1].band, VuccBand::Band(Band::Cm70));
        assert_eq!((vucc[1].worked, vucc[1].total), (1, 50));
        assert_eq!(vucc[2].band, VuccBand::Satellite);
        assert_eq!(vucc[2].worked, 1);
        assert_eq!(vucc.len(), 3, "HF contacts are not VUCC: {vucc:?}");

        // The all-band grid count takes the corner squares as well.
        assert_eq!(tracker.progress(AwardId::Vucc).worked, 6);
    }

    #[test]
    fn a_credit_report_marks_slots_granted_per_award_and_scope() {
        let mut tracker = AwardTracker::new();
        let mut granted_dxcc = qso();
        granted_dxcc.dxcc = Some(USA_DXCC);
        granted_dxcc.state = Some("MA".into());
        granted_dxcc.cqz = Some(5);
        granted_dxcc.adif_fields = vec![AdifField::new(
            "CREDIT_GRANTED",
            "dxcc:lotw, DXCC_BAND:card,WAS_MODE",
        )];
        tracker.observe(&granted_dxcc, true);
        let mut later = qso();
        later.dxcc = Some(USA_DXCC);
        later.state = Some("NH".into());
        tracker.observe(&later, false);

        let dxcc = tracker.progress(AwardId::Dxcc);
        assert_eq!((dxcc.worked, dxcc.confirmed, dxcc.granted), (1, 1, Some(1)));
        let was = tracker.progress(AwardId::Was);
        assert_eq!(
            (was.worked, was.granted),
            (2, Some(0)),
            "WAS_MODE is not mixed WAS"
        );
        let was_cw = tracker.progress_in(AwardId::Was, Scope::Mode(ModeFamily::Cw));
        assert_eq!(was_cw.granted, Some(1));
        assert_eq!(
            tracker
                .progress_in(AwardId::Dxcc, Scope::Band(Band::M20))
                .granted,
            Some(1)
        );
        assert_eq!(
            tracker
                .progress_in(AwardId::Dxcc, Scope::Mode(ModeFamily::Cw))
                .granted,
            Some(0)
        );
        // ADIF names no grid or POTA credit, and no WAZ credit for 20 m.
        assert_eq!(tracker.progress(AwardId::Vucc).granted, None);
        assert_eq!(tracker.progress(AwardId::PotaHunter).granted, None);
        assert_eq!(
            tracker
                .progress_in(AwardId::Waz, Scope::Band(Band::M20))
                .granted,
            None
        );
        assert_eq!(tracker.progress(AwardId::Waz).granted, Some(0));
    }

    #[test]
    fn alaska_and_hawaii_are_states_with_entities_of_their_own() {
        let mut tracker = AwardTracker::new();
        for (state, entity) in [("AK", 6), ("HI", 110), ("MA", 291), ("WA", 150), ("MA", 6)] {
            let mut q = qso();
            q.state = Some(state.into());
            q.dxcc = Some(entity);
            tracker.observe(&q, false);
        }
        assert_eq!(tracker.progress(AwardId::Was).worked, 3);
    }
}
