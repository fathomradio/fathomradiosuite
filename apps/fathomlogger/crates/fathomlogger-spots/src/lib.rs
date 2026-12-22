//! In-memory spot list shared by the cluster, RBN, park, summit, and PSK Reporter feeds.
//!
//! Network clients are not in this crate. They decode a line or a datagram and call
//! [`Aggregator::ingest`]. Two spots of the same call inside the frequency and time
//! window collapse into one row that remembers every source.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use fathomlogger_core::{is_us_state, Callsign, Grid, Mode, WorkedSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SpotSource {
    /// Another suite app on the station bus, such as the CW skimmer.
    Suite,
    TelnetDxCluster,
    Rbn,
    Pota,
    Sota,
    PskReporter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NeedKind {
    Dxcc,
    Was,
    Vucc,
    Waz,
    Iota,
    Pota,
}

impl NeedKind {
    /// What the spot would add, in words for a badge.
    pub fn label(self) -> &'static str {
        match self {
            Self::Dxcc => "new entity",
            Self::Was => "new state",
            Self::Vucc => "new grid",
            Self::Waz => "new zone",
            Self::Iota => "new island",
            Self::Pota => "new park",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spot {
    pub source: SpotSource,
    pub spotter: String,
    pub call: Callsign,
    pub freq_hz: u64,
    pub mode: Option<Mode>,
    pub comment: String,
    pub spotted_at_ms: i64,
    pub dxcc: Option<u16>,
    pub state: Option<String>,
    pub grid: Option<Grid>,
    pub cqz: Option<u8>,
    pub iota: Option<String>,
    pub park: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QsyRequest {
    pub freq_hz: u64,
    pub mode: Option<Mode>,
    pub call: Callsign,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AggregatedSpot {
    pub spot: Spot,
    pub sources: BTreeSet<SpotSource>,
    pub count: u32,
    pub needs: Vec<NeedKind>,
}

impl AggregatedSpot {
    pub fn qsy(&self) -> QsyRequest {
        QsyRequest {
            freq_hz: self.spot.freq_hz,
            mode: self.spot.mode.clone(),
            call: self.spot.call.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Aggregator {
    window_ms: i64,
    tolerance_hz: u64,
    spots: Vec<AggregatedSpot>,
}

impl Default for Aggregator {
    fn default() -> Self {
        Self::new(600_000, 1_000)
    }
}

impl Aggregator {
    pub fn new(window_ms: i64, tolerance_hz: u64) -> Self {
        Self {
            window_ms,
            tolerance_hz,
            spots: Vec::new(),
        }
    }

    pub fn spots(&self) -> &[AggregatedSpot] {
        &self.spots
    }

    /// Drop rows last spotted more than the window before `now_ms`. Returns
    /// how many went.
    pub fn expire(&mut self, now_ms: i64) -> usize {
        let before = self.spots.len();
        self.spots
            .retain(|row| now_ms - row.spot.spotted_at_ms <= self.window_ms);
        before - self.spots.len()
    }

    /// Keep reports from other feeds when one source is turned off.
    pub fn remove_source(&mut self, source: SpotSource) {
        self.spots.retain_mut(|row| {
            row.sources.remove(&source);
            row.spot.source != source
        });
    }

    /// Bound a live feed even when every incoming call is different.
    pub fn keep_latest(&mut self, limit: usize) {
        if self.spots.len() > limit {
            self.spots
                .select_nth_unstable_by_key(limit, |row| std::cmp::Reverse(row.spot.spotted_at_ms));
            self.spots.truncate(limit);
        }
    }

    pub fn ingest(&mut self, spot: Spot, worked: &WorkedSet) -> usize {
        if let Some(index) = self.find_match(&spot) {
            let row = &mut self.spots[index];
            row.sources.insert(spot.source);
            row.count = row.count.saturating_add(1);
            if spot.spotted_at_ms >= row.spot.spotted_at_ms {
                let sources = std::mem::take(&mut row.sources);
                let count = row.count;
                row.spot = spot;
                row.sources = sources;
                row.count = count;
            }
            row.needs = needs_for(&row.spot, worked);
            index
        } else {
            let needs = needs_for(&spot, worked);
            let source = spot.source;
            self.spots.push(AggregatedSpot {
                spot,
                sources: BTreeSet::from([source]),
                count: 1,
                needs,
            });
            self.spots.len() - 1
        }
    }

    /// Change what is known about every row's station. Call
    /// [`Self::renew_needs`] afterwards.
    pub fn update(&mut self, mut change: impl FnMut(&mut Spot)) {
        for row in &mut self.spots {
            change(&mut row.spot);
        }
    }

    /// Recompute every row's needs, after the log changed.
    pub fn renew_needs(&mut self, worked: &WorkedSet) {
        for row in &mut self.spots {
            row.needs = needs_for(&row.spot, worked);
        }
    }

    fn find_match(&self, spot: &Spot) -> Option<usize> {
        self.spots.iter().position(|row| {
            row.spot.call == spot.call
                && freq_close(row.spot.freq_hz, spot.freq_hz, self.tolerance_hz)
                && (spot.spotted_at_ms - row.spot.spotted_at_ms).abs() <= self.window_ms
        })
    }
}

pub fn needs_for(spot: &Spot, worked: &WorkedSet) -> Vec<NeedKind> {
    let mut needs = Vec::new();
    if let Some(entity) = spot.dxcc {
        if !worked.dxcc.contains(&entity) {
            needs.push(NeedKind::Dxcc);
        }
    }
    if let Some(state) = spot.state.as_deref() {
        let state = state.to_ascii_uppercase();
        if is_us_state(&state) && !worked.states.contains(&state) {
            needs.push(NeedKind::Was);
        }
    }
    if let Some(grid) = &spot.grid {
        if !worked.grids.contains(grid.square()) {
            needs.push(NeedKind::Vucc);
        }
    }
    if let Some(zone) = spot.cqz {
        if (1..=40).contains(&zone) && !worked.zones.contains(&zone) {
            needs.push(NeedKind::Waz);
        }
    }
    if let Some(iota) = spot.iota.as_deref() {
        let iota = iota.to_ascii_uppercase();
        if !worked.iota.contains(&iota) {
            needs.push(NeedKind::Iota);
        }
    }
    if let Some(park) = spot.park.as_deref() {
        if !worked.parks.contains(park) {
            needs.push(NeedKind::Pota);
        }
    }
    needs
}

fn freq_close(left: u64, right: u64, tolerance: u64) -> bool {
    left.abs_diff(right) <= tolerance
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot(source: SpotSource, freq: u64, at: i64) -> Spot {
        Spot {
            source,
            spotter: "K1ABC".into(),
            call: Callsign::parse("N0CALL").unwrap(),
            freq_hz: freq,
            mode: Some(Mode::Cw),
            comment: "CQ".into(),
            spotted_at_ms: at,
            dxcc: Some(291),
            state: Some("MA".into()),
            grid: Some(Grid::parse("FN31").unwrap()),
            cqz: Some(5),
            iota: None,
            park: Some("US-9998".into()),
        }
    }

    #[test]
    fn duplicates_collapse_and_a_new_entity_is_marked() {
        let mut agg = Aggregator::default();
        let worked = WorkedSet::default();
        agg.ingest(spot(SpotSource::TelnetDxCluster, 14_025_000, 0), &worked);
        let index = agg.ingest(spot(SpotSource::Rbn, 14_025_400, 1_000), &worked);
        assert_eq!(agg.spots().len(), 1);
        assert_eq!(agg.spots()[index].count, 2);
        assert!(agg.spots()[index].sources.contains(&SpotSource::Rbn));
        assert!(agg.spots()[index].needs.contains(&NeedKind::Dxcc));
        assert!(agg.spots()[index].needs.contains(&NeedKind::Pota));
        let qsy = agg.spots()[index].qsy();
        assert_eq!(qsy.freq_hz, 14_025_400);
        assert_eq!(qsy.call.as_str(), "N0CALL");

        agg.ingest(spot(SpotSource::Pota, 14_040_000, 2_000), &worked);
        assert_eq!(agg.spots().len(), 2);
    }

    #[test]
    fn feed_limits_keep_the_newest_reports() {
        let mut agg = Aggregator::default();
        for (source, hz, at) in [
            (SpotSource::Suite, 14_025_000, 3),
            (SpotSource::TelnetDxCluster, 14_040_000, 2),
            (SpotSource::Suite, 14_030_000, 1),
        ] {
            agg.ingest(spot(source, hz, at), &WorkedSet::default());
        }
        agg.keep_latest(2);
        assert_eq!(agg.spots().len(), 2);
        agg.remove_source(SpotSource::TelnetDxCluster);
        assert_eq!(agg.spots().len(), 1);
        assert_eq!(agg.spots()[0].spot.spotted_at_ms, 3);
    }

    #[test]
    fn old_rows_expire() {
        let mut agg = Aggregator::new(60_000, 1_000);
        let worked = WorkedSet::default();
        agg.ingest(spot(SpotSource::Suite, 14_025_000, 0), &worked);
        agg.ingest(spot(SpotSource::Suite, 7_030_000, 50_000), &worked);
        assert_eq!(agg.expire(60_000), 0);
        assert_eq!(agg.expire(60_001), 1);
        assert_eq!(agg.spots()[0].spot.freq_hz, 7_030_000);
    }

    #[test]
    fn a_worked_entity_is_not_needed() {
        let mut worked = WorkedSet::default();
        worked.dxcc.insert(291);
        worked.states.insert("MA".into());
        worked.grids.insert("FN31".into());
        worked.zones.insert(5);
        worked.parks.insert("US-9998".into());
        let needs = needs_for(&spot(SpotSource::PskReporter, 14_025_000, 0), &worked);
        assert!(needs.is_empty());
    }

    #[test]
    fn needs_follow_the_log() {
        let mut agg = Aggregator::new(60_000, 500);
        agg.ingest(
            spot(SpotSource::Suite, 14_025_000, 0),
            &WorkedSet::default(),
        );
        assert!(agg.spots()[0].needs.contains(&NeedKind::Vucc));
        // The grid is logged: the row is no longer needed for it.
        let mut worked = WorkedSet::default();
        worked.grids.insert("FN31".into());
        agg.renew_needs(&worked);
        assert!(!agg.spots()[0].needs.contains(&NeedKind::Vucc));
        assert_eq!(NeedKind::Vucc.label(), "new grid");
    }
}
