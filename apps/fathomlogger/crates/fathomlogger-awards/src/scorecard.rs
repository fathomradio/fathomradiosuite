//! The log at a glance: contacts, stations and distances by band and mode.

use std::collections::{BTreeMap, BTreeSet};

use fathomlogger_core::{Band, Grid, ModeFamily, Qso, QsoId};

/// One contact and how far it reached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reach {
    pub id: Option<QsoId>,
    pub call: String,
    /// Between the centres of both grids. Zero in the same square.
    pub km: u32,
}

/// The contacts on one band or in one mode group.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub contacts: usize,
    pub confirmed: usize,
    /// Different calls.
    pub stations: usize,
    pub farthest: Option<Reach>,
    pub nearest: Option<Reach>,
    /// Contacts with both grids, which the distances come from.
    pub measured: usize,
}

#[derive(Clone, Debug, Default)]
struct Count {
    tally: Tally,
    calls: BTreeSet<String>,
}

impl Count {
    fn observe(&mut self, qso: &Qso, confirmed: bool, km: Option<u32>) {
        self.tally.contacts += 1;
        self.tally.confirmed += usize::from(confirmed);
        self.calls.insert(qso.call.as_str().to_string());
        let Some(km) = km else {
            return;
        };
        self.tally.measured += 1;
        let here = || {
            Some(Reach {
                id: qso.id,
                call: qso.call.as_str().to_string(),
                km,
            })
        };
        // The first contact at a distance keeps its place.
        if self.tally.farthest.as_ref().is_none_or(|far| km > far.km) {
            self.tally.farthest = here();
        }
        if self.tally.nearest.as_ref().is_none_or(|near| km < near.km) {
            self.tally.nearest = here();
        }
    }

    fn tally(&self) -> Tally {
        Tally {
            stations: self.calls.len(),
            ..self.tally.clone()
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Scorecard {
    all: Count,
    bands: BTreeMap<Band, Count>,
    modes: BTreeMap<ModeFamily, Count>,
}

impl Scorecard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn observe(&mut self, qso: &Qso, confirmed: bool) {
        // Only the operator's grid in the record: they may have moved since.
        let home = qso
            .adif_value("MY_GRIDSQUARE")
            .and_then(|g| Grid::parse(g).ok());
        let km = home
            .zip(qso.grid.as_ref())
            .map(|(home, there)| home.km_to(there).round() as u32);
        self.all.observe(qso, confirmed, km);
        if let Some(band) = qso.band {
            let count = self.bands.entry(band).or_default();
            count.observe(qso, confirmed, km);
        }
        if let Some(mode) = &qso.mode {
            let count = self.modes.entry(mode.family()).or_default();
            count.observe(qso, confirmed, km);
        }
    }

    pub fn total(&self) -> Tally {
        self.all.tally()
    }

    /// Each band with a contact, lowest first.
    pub fn bands(&self) -> Vec<(Band, Tally)> {
        self.bands.iter().map(|(b, c)| (*b, c.tally())).collect()
    }

    /// Each mode group with a contact, in CW, phone, digital order.
    pub fn modes(&self) -> Vec<(ModeFamily, Tally)> {
        self.modes.iter().map(|(m, c)| (*m, c.tally())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathomlogger_core::{AdifField, Callsign, Mode, UtcDate, UtcTime};

    #[test]
    fn a_scorecard_counts_stations_and_measures_only_with_both_grids() {
        let mut card = Scorecard::new();
        let mut log =
            |call: &str, band, mode, mine: Option<&str>, grid: Option<&str>, confirmed| {
                let mut qso = Qso::new(
                    Callsign::parse(call).unwrap(),
                    UtcDate::parse_adif("20261217").unwrap(),
                    UtcTime::parse_adif("1944").unwrap(),
                );
                qso.band = Some(band);
                qso.mode = Some(mode);
                qso.grid = grid.map(|g| Grid::parse(g).unwrap());
                qso.adif_fields
                    .extend(mine.map(|g| AdifField::new("MY_GRIDSQUARE", g)));
                card.observe(&qso, confirmed);
            };
        let home = Some("FN31");
        log("K1ABC", Band::M20, Mode::Cw, home, Some("FN31"), true);
        log("K1ABC", Band::M40, Mode::Cw, home, Some("FN42"), false);
        log("K1ABD", Band::M20, Mode::Ssb, home, Some("JJ00"), false);
        log("W1AMXY", Band::M20, Mode::Ssb, None, Some("JJ00"), false);
        log("W1AMXT", Band::M20, Mode::Ssb, home, None, false);

        let total = card.total();
        assert_eq!((total.contacts, total.confirmed, total.stations), (5, 1, 4));
        assert_eq!(total.measured, 3);
        assert_eq!(total.farthest.as_ref().unwrap().call, "K1ABD");
        assert_eq!(total.nearest.as_ref().unwrap().km, 0);
        let bands = card.bands();
        assert_eq!(
            bands
                .iter()
                .map(|(b, t)| (*b, t.contacts))
                .collect::<Vec<_>>(),
            [(Band::M40, 1), (Band::M20, 4)]
        );
        assert_eq!(bands[0].1.farthest, bands[0].1.nearest);
        let modes = card.modes();
        assert_eq!((modes[0].0, modes[0].1.stations), (ModeFamily::Cw, 1));
        assert_eq!((modes[1].0, modes[1].1.contacts), (ModeFamily::Phone, 3));
    }
}
