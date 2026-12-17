//! Award progress computed from QSOs already in the log.
//!
//! Confirmation is a flag the caller sets from a QSL, LoTW, or an equivalent
//! match. A later unconfirmed copy of the same slot does not clear a confirmation.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use fathomlogger_core::{iota_ok, is_us_state, Qso, WorkedSet, USA_DXCC, US_STATES};

/// Basic VUCC grid count on the lower VHF bands. Higher bands use a smaller
/// number; the tracker reports the basic total and the caller can relabel it.
pub const VUCC_BASIC: usize = 100;
pub const WAZ_ZONES: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AwardId {
    Dxcc,
    Was,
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

#[derive(Clone, Debug, Default)]
pub struct AwardTracker {
    dxcc: BTreeMap<u16, bool>,
    states: BTreeMap<String, bool>,
    grids: BTreeMap<String, bool>,
    zones: BTreeMap<u8, bool>,
    iota: BTreeMap<String, bool>,
    hunter_parks: BTreeMap<String, bool>,
    activator_parks: BTreeMap<String, bool>,
}

impl AwardTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn observe(&mut self, qso: &Qso, confirmed: bool) {
        if let Some(entity) = qso.dxcc {
            mark(&mut self.dxcc, entity, confirmed);
        }
        if let Some(state) = qso.state.as_deref() {
            let us = qso.dxcc.is_none() || qso.dxcc == Some(USA_DXCC);
            if us && is_us_state(state) {
                mark(&mut self.states, state.to_ascii_uppercase(), confirmed);
            }
        }
        if let Some(grid) = &qso.grid {
            mark(&mut self.grids, grid.square().to_string(), confirmed);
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

    pub fn progress(&self, award: AwardId) -> AwardProgress {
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

    /// Slots that have been worked, confirmed or not. Spot highlighting uses this.
    pub fn worked_set(&self) -> WorkedSet {
        WorkedSet {
            dxcc: self.dxcc.keys().copied().collect(),
            states: self.states.keys().cloned().collect(),
            grids: self.grids.keys().cloned().collect(),
            zones: self.zones.keys().copied().collect(),
            iota: self.iota.keys().cloned().collect(),
            parks: self.hunter_parks.keys().cloned().collect(),
        }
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
    use fathomlogger_core::{Band, Callsign, Grid, Mode, UtcDate, UtcTime};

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
}
