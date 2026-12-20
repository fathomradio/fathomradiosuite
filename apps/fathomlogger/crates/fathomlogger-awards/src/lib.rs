//! Award progress computed from QSOs already in the log.
//!
//! Confirmation is a flag the caller sets from a QSL, LoTW, or an equivalent
//! match. A later unconfirmed copy of the same slot does not clear a confirmation.
//!
//! Every award is counted over the whole log, and again per band and per mode
//! group (CW, phone, digital) for endorsements. VUCC is counted per band from
//! 6 m up, with satellite contacts counted on their own.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use fathomlogger_core::{
    iota_ok, is_us_state, Band, Grid, ModeFamily, Qso, WorkedSet, USA_DXCC, US_STATES,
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VuccProgress {
    pub band: VuccBand,
    pub worked: usize,
    pub confirmed: usize,
    pub total: usize,
}

/// The slots of every award, for one scope.
#[derive(Clone, Debug, Default)]
struct Slots {
    dxcc: BTreeMap<u16, bool>,
    states: BTreeMap<String, bool>,
    grids: BTreeMap<String, bool>,
    zones: BTreeMap<u8, bool>,
    iota: BTreeMap<String, bool>,
    hunter_parks: BTreeMap<String, bool>,
    activator_parks: BTreeMap<String, bool>,
}

impl Slots {
    fn observe(&mut self, qso: &Qso, squares: &[String], confirmed: bool) {
        if let Some(entity) = qso.dxcc {
            mark(&mut self.dxcc, entity, confirmed);
        }
        if let Some(state) = qso.state.as_deref() {
            let us = qso.dxcc.is_none() || qso.dxcc == Some(USA_DXCC);
            if us && is_us_state(state) {
                mark(&mut self.states, state.to_ascii_uppercase(), confirmed);
            }
        }
        for square in squares {
            mark(&mut self.grids, square.clone(), confirmed);
        }
        if let Some(zone) = qso.cqz {
            if (1..=40).contains(&zone) {
                mark(&mut self.zones, zone, confirmed);
            }
        }
        if let Some(iota) = qso.iota.as_deref() {
            if iota_ok(iota) {
                mark(&mut self.iota, iota.to_ascii_uppercase(), confirmed);
            }
        }
        if let Ok(activity) = qso.activity() {
            if let Some(pota) = activity.pota {
                for park in pota.their_parks {
                    mark(&mut self.hunter_parks, park.as_str().to_string(), confirmed);
                }
                for park in pota.my_parks {
                    mark(
                        &mut self.activator_parks,
                        park.as_str().to_string(),
                        confirmed,
                    );
                }
            }
        }
    }

    fn progress(&self, award: AwardId) -> AwardProgress {
        let ((worked, confirmed), total) = match award {
            AwardId::Dxcc => (counts(&self.dxcc), None),
            AwardId::Was => (counts(&self.states), Some(US_STATES.len())),
            AwardId::Vucc => (counts(&self.grids), Some(VUCC_BASIC)),
            AwardId::Waz => (counts(&self.zones), Some(WAZ_ZONES)),
            AwardId::Iota => (counts(&self.iota), None),
            AwardId::PotaHunter => (counts(&self.hunter_parks), None),
            AwardId::PotaActivator => (counts(&self.activator_parks), None),
        };
        AwardProgress {
            award,
            worked,
            confirmed,
            total,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct AwardTracker {
    all: Slots,
    bands: BTreeMap<Band, Slots>,
    modes: BTreeMap<ModeFamily, Slots>,
    vucc: BTreeMap<VuccBand, BTreeMap<String, bool>>,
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
                .or_default()
                .observe(qso, &squares, confirmed);
        }
        if let Some(mode) = &qso.mode {
            self.modes
                .entry(mode.family())
                .or_default()
                .observe(qso, &squares, confirmed);
        }
        if let Some(vucc) = vucc_band(qso) {
            let slots = self.vucc.entry(vucc).or_default();
            for square in &squares {
                mark(slots, square.clone(), confirmed);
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
        slots.map_or_else(|| Slots::default().progress(award), |s| s.progress(award))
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
                let (worked, confirmed) = counts(slots);
                VuccProgress {
                    band: *band,
                    worked,
                    confirmed,
                    total: band.total(),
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

fn mark<K: Ord>(map: &mut BTreeMap<K, bool>, key: K, confirmed: bool) {
    let slot = map.entry(key).or_insert(false);
    if confirmed {
        *slot = true;
    }
}

fn counts<K: Ord>(map: &BTreeMap<K, bool>) -> (usize, usize) {
    let confirmed = map.values().filter(|flag| **flag).count();
    (map.len(), confirmed)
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
}
