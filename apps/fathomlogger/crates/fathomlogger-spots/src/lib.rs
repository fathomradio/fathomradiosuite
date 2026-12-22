//! In-memory spot list shared by the cluster, RBN, park, summit, and PSK Reporter feeds.
//!
//! Network clients are not in this crate. They decode a line or a datagram and call
//! [`Aggregator::ingest`]. Two spots of the same call inside the frequency and time
//! window collapse into one row that remembers every source.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use fathomlogger_core::{
    is_us_state, says_qrt, Activation, Callsign, Grid, Mode, Program, WorkedSet,
};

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
    Sota,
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
            Self::Sota => "new summit",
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
    /// The parks and summit in the comment.
    pub activations: Vec<Activation>,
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

    /// Take in a report. An activator is at one place at a time, so a report
    /// that names a park or summit replaces the same call's older activation
    /// on another frequency.
    pub fn ingest(&mut self, mut spot: Spot, worked: &WorkedSet) -> usize {
        if spot.activations.iter().any(|a| a.reference.is_some()) {
            let tolerance = self.tolerance_hz;
            self.spots.retain(|row| {
                row.spot.call != spot.call
                    || row.spot.activations.is_empty()
                    || row.spot.spotted_at_ms > spot.spotted_at_ms
                    || freq_close(row.spot.freq_hz, spot.freq_hz, tolerance)
            });
        }
        if let Some(index) = self.find_match(&spot) {
            let row = &mut self.spots[index];
            row.sources.insert(spot.source);
            row.count = row.count.saturating_add(1);
            if spot.spotted_at_ms >= row.spot.spotted_at_ms {
                let old = &row.spot;
                spot.activations =
                    Activation::keep_known(&old.activations, std::mem::take(&mut spot.activations));
                spot.grid = spot.grid.or_else(|| old.grid.clone());
                spot.mode = spot.mode.or_else(|| old.mode.clone());
                row.spot = spot;
            } else {
                row.spot.activations = Activation::keep_known(
                    &spot.activations,
                    std::mem::take(&mut row.spot.activations),
                );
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

    /// Drop a station that says it has closed down: its row near that
    /// frequency, and its activation on any. True when the report said so.
    pub fn close(&mut self, spot: &Spot) -> bool {
        if !says_qrt(&spot.comment) {
            return false;
        }
        let tolerance = self.tolerance_hz;
        self.spots.retain(|row| {
            row.spot.call != spot.call
                || row.spot.spotted_at_ms > spot.spotted_at_ms
                || (row.spot.activations.is_empty()
                    && !freq_close(row.spot.freq_hz, spot.freq_hz, tolerance))
        });
        true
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
    for (program, known, need) in [
        (Program::Pota, &worked.parks, NeedKind::Pota),
        (Program::Sota, &worked.summits, NeedKind::Sota),
    ] {
        let new = |a: &Activation| {
            a.program == program && a.reference.as_ref().is_some_and(|r| !known.contains(r))
        };
        if spot.activations.iter().any(new) {
            needs.push(need);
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
            activations: Activation::in_comment("US-9998"),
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

        // Another frequency is another row, unless the station is at a park.
        let elsewhere = Spot {
            activations: Vec::new(),
            ..spot(SpotSource::Pota, 14_040_000, 2_000)
        };
        agg.ingest(elsewhere, &worked);
        assert_eq!(agg.spots().len(), 2);
    }

    #[test]
    fn an_activation_follows_its_station() {
        let mut agg = Aggregator::default();
        let worked = WorkedSet::default();
        let at = |comment: &str, freq, at| Spot {
            comment: comment.into(),
            activations: Activation::in_comment(comment),
            grid: None,
            mode: None,
            ..spot(SpotSource::TelnetDxCluster, freq, at)
        };
        let refs = |agg: &Aggregator| -> Vec<(u64, Vec<String>)> {
            agg.spots()
                .iter()
                .map(|row| {
                    let known = row
                        .spot
                        .activations
                        .iter()
                        .filter_map(|a| a.reference.clone());
                    (row.spot.freq_hz, known.collect())
                })
                .collect()
        };
        agg.ingest(spot(SpotSource::Suite, 14_060_000, 0), &worked);
        // A later report without the reference, mode or grid loses none of them.
        agg.ingest(at("599", 14_060_100, 1_000), &worked);
        assert_eq!(refs(&agg), [(14_060_100, vec!["US-9998".to_string()])]);
        assert_eq!(agg.spots()[0].spot.mode, Some(Mode::Cw));
        assert!(agg.spots()[0].spot.grid.is_some());
        // A new frequency and a new reference replace the old ones.
        agg.ingest(at("POTA US-9998", 7_030_000, 2_000), &worked);
        assert_eq!(refs(&agg), [(7_030_000, vec!["US-9998".to_string()])]);
        agg.ingest(at("W1/XX-001", 10_110_000, 3_000), &worked);
        assert_eq!(refs(&agg), [(10_110_000, vec!["W1/XX-001".to_string()])]);
        assert!(agg.spots()[0].needs.contains(&NeedKind::Sota));
        // An old report arriving late does not move it back.
        agg.ingest(at("POTA US-9999", 7_030_000, 500), &worked);
        assert_eq!(refs(&agg).len(), 2);
        // Closing down removes the activation wherever it was heard.
        assert!(!agg.close(&at("QRT soon", 7_030_000, 4_000)));
        assert!(agg.close(&at("QRT tnx", 14_250_000, 5_000)));
        assert!(agg.spots().is_empty());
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
        for (freq, at) in [(14_025_000, 0), (7_030_000, 50_000)] {
            let mut heard = spot(SpotSource::Suite, freq, at);
            heard.activations.clear();
            agg.ingest(heard, &worked);
        }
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
