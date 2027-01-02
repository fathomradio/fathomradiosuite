//! In-memory spot list shared by the cluster, RBN, park, summit, and PSK Reporter feeds.
//!
//! Network clients are not in this crate. They decode a line or a datagram and call
//! [`Aggregator::ingest`]. Two spots of the same call inside the frequency and time
//! window collapse into one row that remembers every source.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

mod hunt;
mod trust;

use fathomlogger_core::{says_qrt, Activation, Callsign, Grid, Mode, ModeFamily};

pub use hunt::{
    needs_for, needs_from, Feed, Homes, Hunt, HuntScope, Hunted, Need, NeedKind, OwnHunt, Part,
    PartMode, Sure, Why,
};

pub use trust::{standings, Standing, Trust};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SpotSource {
    /// Another suite app on the station bus, such as the CW skimmer.
    Suite,
    TelnetDxCluster,
    Rbn,
    Pota,
    Sota,
    Wwff,
    PskReporter,
}

/// A station's home, by its license or a callbook. It says nothing about
/// where the station is on the air today.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Home {
    /// Two letters, for a US station.
    pub state: Option<String>,
    /// Only to draw it on a map, as an estimate.
    pub grid: Option<Grid>,
    /// `MA,Hampden`. More than one when the address could be in any of them.
    pub counties: Vec<String>,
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
    /// The entity's name and continent, from the operator's country file.
    pub entity: Option<String>,
    pub continent: Option<String>,
    pub state: Option<String>,
    /// Where the station is at home. The spot itself did not say so.
    pub home: Option<Home>,
    pub grid: Option<Grid>,
    pub cqz: Option<u8>,
    pub ituz: Option<u8>,
    /// The prefix of a country only the CQ list has.
    pub cq_country: Option<String>,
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

/// The last time one station reported a row, through one source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub source: SpotSource,
    /// Its call, without what a skimmer or node adds.
    pub by: String,
    pub skimmer: bool,
    pub at_ms: i64,
}

/// A row keeps this many reporters, the newest.
const MAX_REPORTS: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AggregatedSpot {
    pub spot: Spot,
    pub sources: BTreeSet<SpotSource>,
    pub count: u32,
    pub reports: Vec<Report>,
    /// When the row was first reported.
    pub first_ms: i64,
    pub needs: Vec<Need>,
}

impl AggregatedSpot {
    /// When this source last reported it.
    pub fn last_from(&self, source: SpotSource) -> Option<i64> {
        let of = self.reports.iter().filter(|r| r.source == source);
        of.map(|r| r.at_ms).max()
    }

    /// How many stations reported it, through any source.
    pub fn reporters(&self) -> usize {
        let by: BTreeSet<&str> = self.reports.iter().map(|r| r.by.as_str()).collect();
        by.len()
    }

    /// Cluster spotters who reported it since then. A spot signed as a skimmer
    /// does is left out.
    pub fn people(&self, since_ms: i64) -> usize {
        let of = |r: &&Report| r.source == SpotSource::TelnetDxCluster && r.at_ms >= since_ms;
        self.reports
            .iter()
            .filter(of)
            .filter(|r| !r.skimmer)
            .count()
    }

    fn note(&mut self, report: Report) {
        self.first_ms = self.first_ms.min(report.at_ms);
        let same = |r: &&mut Report| r.source == report.source && r.by == report.by;
        if let Some(old) = self.reports.iter_mut().find(same) {
            old.at_ms = old.at_ms.max(report.at_ms);
            return;
        }
        self.reports.push(report);
        if self.reports.len() > MAX_REPORTS {
            // The last one from each source stays, for its age.
            let newest = |r: &Report| self.last_from(r.source) == Some(r.at_ms);
            let spare = self.reports.iter().enumerate().filter(|(_, r)| !newest(r));
            if let Some((i, _)) = spare.min_by_key(|(_, r)| r.at_ms) {
                self.reports.remove(i);
            }
        }
    }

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

    /// Drop what was last reported more than the window before `now_ms`: rows,
    /// and in the others each source that has been silent for so long. Returns
    /// how many rows went or lost a source.
    pub fn expire(&mut self, now_ms: i64) -> usize {
        let window = self.window_ms;
        let mut changed = 0;
        self.spots.retain_mut(|row| {
            if now_ms - row.spot.spotted_at_ms > window {
                changed += 1;
                return false;
            }
            row.reports.retain(|r| now_ms - r.at_ms <= window);
            let left: BTreeSet<_> = row.reports.iter().map(|r| r.source).collect();
            changed += usize::from(left != row.sources);
            row.sources = left;
            true
        });
        changed
    }

    /// Keep reports from other feeds when one source is turned off.
    pub fn remove_source(&mut self, source: SpotSource) {
        self.spots.retain_mut(|row| {
            row.sources.remove(&source);
            row.reports.retain(|r| r.source != source);
            row.spot.source != source
        });
    }

    /// Drop a feed's rows for stations it no longer lists.
    pub fn keep_listed(&mut self, source: SpotSource, listed: impl Fn(&Callsign) -> bool) {
        self.spots
            .retain(|row| row.spot.source != source || listed(&row.spot.call));
    }

    /// Bound a live feed even when every incoming call is different.
    pub fn keep_latest(&mut self, limit: usize) {
        if self.spots.len() > limit {
            self.spots
                .select_nth_unstable_by_key(limit, |row| std::cmp::Reverse(row.spot.spotted_at_ms));
            self.spots.truncate(limit);
        }
    }

    /// The same for the rows that only one source has.
    pub fn keep_latest_only(&mut self, source: SpotSource, limit: usize) {
        let alone = |row: &AggregatedSpot| row.sources.len() == 1 && row.sources.contains(&source);
        let mut times: Vec<i64> = self.spots.iter().filter(|r| alone(r)).map(at).collect();
        if times.len() <= limit {
            return;
        }
        times.sort_unstable();
        let mut extra = times.len() - limit;
        let oldest_kept = times[extra];
        self.spots.retain(|row| {
            let goes = extra > 0 && alone(row) && at(row) <= oldest_kept;
            extra -= usize::from(goes);
            !goes
        });
    }

    /// Take in a report. An activator is at one place at a time, so a report
    /// that names a park or summit replaces the same call's older activation
    /// on another frequency.
    pub fn ingest(&mut self, mut spot: Spot, hunted: &Hunted) -> usize {
        if spot.activations.iter().any(|a| a.reference.is_some()) {
            let tolerance = self.tolerance_hz;
            self.spots.retain(|row| {
                row.spot.call != spot.call
                    || row.spot.activations.is_empty()
                    || row.spot.spotted_at_ms > spot.spotted_at_ms
                    || freq_close(row.spot.freq_hz, spot.freq_hz, tolerance)
                    || same_channel(&row.spot, &spot)
            });
        }
        let report = Report {
            source: spot.source,
            by: trust::plain(&spot.spotter),
            skimmer: spot.spotter.ends_with("-#"),
            at_ms: spot.spotted_at_ms,
        };
        if let Some(index) = self.find_match(&spot) {
            let row = &mut self.spots[index];
            row.note(report);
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
            row.needs = needs_from(&row.spot, &row.sources, hunted);
            index
        } else {
            let needs = needs_for(&spot, hunted);
            let source = spot.source;
            self.spots.push(AggregatedSpot {
                first_ms: report.at_ms,
                reports: vec![report],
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
    pub fn renew_needs(&mut self, hunted: &Hunted) {
        for row in &mut self.spots {
            row.needs = needs_from(&row.spot, &row.sources, hunted);
        }
    }

    /// One feed gives a digital station's dial frequency and another the
    /// frequency of the signal itself.
    fn reach(&self, left: &Spot, right: &Spot) -> u64 {
        if same_channel(left, right) {
            DIGITAL_CHANNEL_HZ
        } else {
            self.tolerance_hz
        }
    }

    fn find_match(&self, spot: &Spot) -> Option<usize> {
        self.spots.iter().position(|row| {
            row.spot.call == spot.call
                && freq_close(row.spot.freq_hz, spot.freq_hz, self.reach(&row.spot, spot))
                && (spot.spotted_at_ms - row.spot.spotted_at_ms).abs() <= self.window_ms
        })
    }
}

/// The audio above a dial frequency that digital signals share.
const DIGITAL_CHANNEL_HZ: u64 = 3_500;

/// Both in the same digital mode, and within one channel.
fn same_channel(left: &Spot, right: &Spot) -> bool {
    left.mode == right.mode
        && left
            .mode
            .as_ref()
            .is_some_and(|m| m.family() == ModeFamily::Digital)
        && freq_close(left.freq_hz, right.freq_hz, DIGITAL_CHANNEL_HZ)
}

fn at(row: &AggregatedSpot) -> i64 {
    row.spot.spotted_at_ms
}

fn freq_close(left: u64, right: u64, tolerance: u64) -> bool {
    left.abs_diff(right) <= tolerance
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathomlogger_core::{Band, Qso, UtcDate, UtcTime, WorkedSet};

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
            entity: None,
            continent: None,
            state: Some("MA".into()),
            home: None,
            grid: Some(Grid::parse("FN31").unwrap()),
            cqz: Some(5),
            ituz: Some(8),
            cq_country: None,
            iota: None,
            activations: Activation::in_comment("US-9998"),
        }
    }

    #[test]
    fn each_source_has_its_own_age() {
        let mut agg = Aggregator::new(600_000, 1_000);
        let nothing = Hunted::default();
        agg.ingest(spot(SpotSource::Pota, 14_044_000, 1_000), &nothing);
        agg.ingest(spot(SpotSource::Rbn, 14_044_100, 500_000), &nothing);
        // A late report of an old spot does not make it younger.
        agg.ingest(spot(SpotSource::Rbn, 14_044_100, 400_000), &nothing);
        let row = &agg.spots()[0];
        assert_eq!(row.last_from(SpotSource::Pota), Some(1_000));
        assert_eq!(row.last_from(SpotSource::Rbn), Some(500_000));
        assert_eq!((row.first_ms, row.reporters()), (1_000, 1));
        assert_eq!(agg.expire(601_000), 0);
        assert_eq!(agg.expire(601_001), 1, "the park site is silent");
        assert_eq!(agg.spots()[0].sources, BTreeSet::from([SpotSource::Rbn]));

        // The last report of each source stays, however many others come.
        agg.ingest(spot(SpotSource::Pota, 14_044_000, 600_000), &nothing);
        for n in 0..60 {
            let one = Spot {
                spotter: format!("W1AMX{n}-#"),
                ..spot(SpotSource::Rbn, 14_044_000, 610_000 + n)
            };
            agg.ingest(one, &nothing);
        }
        assert_eq!(agg.spots()[0].people(0), 0, "none of them is a person");
        for (by, at) in [("K1ABD", 611_000), ("K1AMXT-#", 612_000)] {
            let one = Spot {
                spotter: by.into(),
                ..spot(SpotSource::TelnetDxCluster, 14_044_000, at)
            };
            agg.ingest(one, &nothing);
        }
        assert_eq!(agg.spots()[0].people(611_000), 1);
        assert_eq!(agg.spots()[0].people(611_001), 0);
        let row = &agg.spots()[0];
        assert_eq!(row.reports.len(), MAX_REPORTS);
        assert_eq!(row.last_from(SpotSource::Pota), Some(600_000));
    }

    #[test]
    fn a_busy_feed_keeps_to_its_own_room() {
        let mut agg = Aggregator::new(600_000, 1_000);
        let nothing = Hunted::default();
        let calls = ["K1ABC", "K1ABD", "W1AMXY", "K1AMXT"];
        let at = |source, n: usize, ms| Spot {
            call: Callsign::parse(calls[n]).unwrap(),
            ..spot(source, 14_000_000 + 10_000 * n as u64, ms)
        };
        agg.ingest(at(SpotSource::TelnetDxCluster, 0, 1), &nothing);
        for n in 1..4 {
            agg.ingest(at(SpotSource::Rbn, n, 10 * n as i64), &nothing);
        }
        // Another source has it too, so it is not only the feed's.
        agg.ingest(at(SpotSource::TelnetDxCluster, 1, 5), &nothing);
        agg.keep_latest_only(SpotSource::Rbn, 1);
        let left: Vec<&str> = agg.spots().iter().map(|r| r.spot.call.as_str()).collect();
        assert_eq!(left, ["K1ABC", "K1ABD", "K1AMXT"]);
        agg.keep_latest_only(SpotSource::Rbn, 1);
        assert_eq!(agg.spots().len(), 3);
    }

    fn wants(needs: &[Need], kind: NeedKind) -> bool {
        needs.iter().any(|need| need.kind == kind)
    }

    #[test]
    fn a_spot_without_a_grid_is_placed_by_the_newest_contact_made_at_home() {
        let contact = |call: &str, date: &str, grid: &str| {
            let mut qso = Qso::new(
                Callsign::parse(call).unwrap(),
                UtcDate::parse_adif(date).unwrap(),
                UtcTime::parse_adif("1200").unwrap(),
            );
            qso.grid = Grid::parse(grid).ok();
            qso
        };
        let mut homes = Homes::default();
        homes.observe(&contact("N0CALL", "20260102", "FN42"));
        homes.observe(&contact("N0CALL", "20260101", "FN31"));
        homes.observe(&contact("N0CALL/P", "20260103", "FN31"));
        let mut park = contact("N0CALL", "20260104", "FN31");
        park.sig_info = Some("US-9998".into());
        homes.observe(&park);

        let mut heard = spot(SpotSource::Suite, 14_025_000, 0);
        assert_eq!(homes.of(&heard), None, "it reported a grid itself");
        heard.grid = None;
        assert_eq!(homes.of(&heard), None, "it is at a park");
        heard.activations.clear();
        assert_eq!(homes.of(&heard), Grid::parse("FN42").ok().as_ref());
        heard.call = Callsign::parse("N0CALL/P").unwrap();
        assert_eq!(homes.of(&heard), None);
    }

    #[test]
    fn a_decode_takes_the_park_from_a_report_of_the_same_station() {
        let at = |source, freq, ms, mode| {
            let mut s = spot(source, freq, ms);
            s.mode = Some(mode);
            if source == SpotSource::Suite {
                s.activations.clear();
            }
            s
        };
        let hunted = Hunted::default();
        let mut all = Aggregator::default();
        all.ingest(at(SpotSource::Pota, 14_074_000, 0, Mode::Ft8), &hunted);
        all.ingest(at(SpotSource::Suite, 14_075_800, 10, Mode::Ft8), &hunted);
        assert_eq!(all.spots().len(), 1);
        let row = &all.spots()[0];
        assert_eq!((row.sources.len(), row.spot.freq_hz), (2, 14_075_800));
        assert_eq!(
            row.spot.activations[0].reference.as_deref(),
            Some("US-9998")
        );
        // Heard here since, so it stays when the site drops it.
        all.keep_listed(SpotSource::Pota, |_| false);
        assert_eq!(all.spots().len(), 1);
        // Another mode, or CW that far away, is another signal.
        all.ingest(at(SpotSource::Suite, 14_075_800, 20, Mode::Ft4), &hunted);
        let mut cw = Aggregator::default();
        cw.ingest(at(SpotSource::Pota, 14_030_000, 0, Mode::Cw), &hunted);
        cw.ingest(at(SpotSource::Suite, 14_031_800, 10, Mode::Cw), &hunted);
        assert_eq!(cw.spots().len(), 2);
        cw.keep_listed(SpotSource::Pota, |_| false);
        assert_eq!(cw.spots().len(), 1);
    }

    #[test]
    fn a_hunt_covers_regions_prefixes_and_the_marathon_year() {
        let mut hunted = Hunted {
            hunt: Hunt {
                kinds: [
                    NeedKind::Itu,
                    NeedKind::Continent,
                    NeedKind::Prefix,
                    NeedKind::MarathonCountry,
                    NeedKind::MarathonZone,
                ]
                .into(),
                ..Hunt::default()
            },
            ..Hunted::default()
        };
        let said = |spot: &Spot, hunted: &Hunted| -> Vec<String> {
            let needs = needs_for(spot, hunted);
            needs.iter().map(|n| n.to_string()).collect()
        };
        // The last minute of 2026.
        let mut heard = spot(SpotSource::Suite, 14_025_000, 1_798_761_540_000);
        heard.continent = Some("NA".into());
        assert_eq!(
            said(&heard, &hunted),
            [
                "new ITU zone",
                "new continent",
                "new prefix",
                "marathon country",
                "marathon zone"
            ]
        );
        let mut qso = Qso::new(
            Callsign::parse("N0CALL").unwrap(),
            UtcDate::parse_adif("20260102").unwrap(),
            UtcTime::parse_adif("1200").unwrap(),
        );
        qso.ituz = Some(8);
        qso.set_adif_value("CONT", Some("NA"));
        hunted.log.add_region(&qso);
        let year = (["291".to_string()].into(), [5].into());
        hunted.marathon.insert(2026, year);
        assert!(said(&heard, &hunted).is_empty());
        // A minute later it is 2027, on 2 m it never counts, and a place of
        // its own on the CQ list is another country.
        heard.spotted_at_ms += 60_000;
        assert_eq!(said(&heard, &hunted), ["marathon country", "marathon zone"]);
        heard.freq_hz = 144_050_000;
        assert!(said(&heard, &hunted).is_empty());
        heard.freq_hz = 14_025_000;
        heard.spotted_at_ms -= 60_000;
        heard.cq_country = Some("XX".into());
        assert_eq!(said(&heard, &hunted), ["marathon country"]);
    }

    #[test]
    fn some_spots_can_have_a_hunt_of_their_own() {
        let own = |band, feed, modes: &[ModeFamily], kinds: &[NeedKind]| OwnHunt {
            band,
            feed,
            modes: modes.iter().copied().collect(),
            hunt: Hunt {
                kinds: kinds.iter().copied().collect(),
                ..Hunt::default()
            },
        };
        let both = [ModeFamily::Cw, ModeFamily::Phone];
        let hunted = Hunted {
            own: vec![
                own(
                    Some(Band::M20),
                    Some(Feed::Cluster),
                    &[],
                    &[NeedKind::Prefix],
                ),
                own(None, None, &both, &[]),
            ],
            ..Hunted::default()
        };
        let mut heard = spot(SpotSource::TelnetDxCluster, 14_025_000, 1_000);
        heard.mode = Some(Mode::Cw);
        let said = |spot: &Spot, sources: &[SpotSource]| -> Vec<String> {
            let needs = needs_from(spot, &sources.iter().copied().collect(), &hunted);
            needs.iter().map(|n| n.to_string()).collect()
        };
        let (cluster, suite) = (SpotSource::TelnetDxCluster, SpotSource::Suite);
        assert_eq!(said(&heard, &[cluster]), ["new prefix"]);
        assert_eq!(said(&heard, &[suite, cluster]), ["new prefix"]);
        assert!(said(&heard, &[suite]).is_empty());
        for (feed, source) in [
            (Feed::Pota, SpotSource::Pota),
            (Feed::Wwff, SpotSource::Wwff),
        ] {
            let hunted = Hunted {
                own: vec![own(None, Some(feed), &[], &[NeedKind::Prefix])],
                ..Hunted::default()
            };
            assert_eq!(needs_from(&heard, &[source].into(), &hunted).len(), 1);
            assert_ne!(needs_from(&heard, &[suite].into(), &hunted).len(), 1);
        }
        heard.mode = Some(Mode::Ft8);
        assert!(!said(&heard, &[suite]).contains(&"new prefix".to_string()));
        assert!(!said(&heard, &[suite]).is_empty(), "the usual hunt");
        heard.mode = None;
        assert!(!said(&heard, &[suite]).is_empty(), "the mode is not known");
    }

    #[test]
    fn one_mode_can_count_apart_from_its_group() {
        let part = |scope: HuntScope, mode: Mode| scope.part(Some(Band::M20), Some(&mode)).unwrap();
        assert_ne!(
            part(HuntScope::OneMode, Mode::Ft8),
            part(HuntScope::OneMode, Mode::Rtty)
        );
        assert_eq!(
            part(HuntScope::Mode, Mode::Ft8),
            part(HuntScope::Mode, Mode::Rtty)
        );
        assert_eq!(
            part(HuntScope::BandOneMode, Mode::Usb),
            part(HuntScope::BandOneMode, Mode::Ssb)
        );
        let need = Need {
            kind: NeedKind::Dxcc,
            why: Why::Here(part(HuntScope::BandOneMode, Mode::Ft8)),
            by: Sure::Said,
        };
        assert_eq!(need.to_string(), "new entity on 20M FT8");
    }

    #[test]
    fn a_hunt_tells_new_from_new_here_and_unconfirmed() {
        let set = |grid: &str, park: &str| WorkedSet {
            grids: [grid.to_string()].into(),
            parks: [park.to_string()].into(),
            ..WorkedSet::default()
        };
        let mut hunted = Hunted {
            hunt: Hunt {
                scope: HuntScope::BandMode,
                confirmed: true,
                kinds: [NeedKind::Vucc, NeedKind::Pota].into(),
            },
            log: set("FN31", ""),
            ..Hunted::default()
        };
        let mut heard = spot(SpotSource::Suite, 14_025_000, 0);
        let said = |spot: &Spot, hunted: &Hunted| -> Vec<String> {
            needs_for(spot, hunted)
                .iter()
                .map(|n| n.to_string())
                .collect()
        };
        assert_eq!(said(&heard, &hunted), ["new grid on 20M CW", "new park"]);
        let here = (Some(Band::M20), Some(PartMode::Group(ModeFamily::Cw)));
        hunted.log.parks.insert("US-9998".into());
        hunted.worked.insert(here.clone(), set("FN31", "US-9998"));
        assert_eq!(
            said(&heard, &hunted),
            ["unconfirmed grid on 20M CW", "unconfirmed park on 20M CW"]
        );
        hunted.confirmed.insert(here, set("FN31", "US-9998"));
        assert!(said(&heard, &hunted).is_empty());
        // Another band counts apart. An unknown mode cannot be judged.
        heard.freq_hz = 7_030_000;
        assert_eq!(
            said(&heard, &hunted),
            ["new grid on 40M CW", "new park on 40M CW"]
        );
        heard.mode = None;
        assert!(said(&heard, &hunted).is_empty());
        hunted.hunt.scope = HuntScope::Log;
        hunted.confirmed.clear();
        assert_eq!(
            said(&heard, &hunted),
            ["unconfirmed grid", "unconfirmed park"]
        );
        hunted.hunt.confirmed = false;
        assert!(said(&heard, &hunted).is_empty());
    }

    #[test]
    fn duplicates_collapse_and_a_new_entity_is_marked() {
        let mut agg = Aggregator::default();
        let worked = Hunted::default();
        agg.ingest(spot(SpotSource::TelnetDxCluster, 14_025_000, 0), &worked);
        let index = agg.ingest(spot(SpotSource::Rbn, 14_025_400, 1_000), &worked);
        assert_eq!(agg.spots().len(), 1);
        assert_eq!(agg.spots()[index].count, 2);
        assert!(agg.spots()[index].sources.contains(&SpotSource::Rbn));
        assert!(wants(&agg.spots()[index].needs, NeedKind::Dxcc));
        assert!(wants(&agg.spots()[index].needs, NeedKind::Pota));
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
        let worked = Hunted::default();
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
        assert!(wants(&agg.spots()[0].needs, NeedKind::Sota));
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
            agg.ingest(spot(source, hz, at), &Hunted::default());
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
        let worked = Hunted::default();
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
        let mut worked = Hunted::default();
        worked.log.dxcc.insert(291);
        worked.log.states.insert("MA".into());
        worked.log.grids.insert("FN31".into());
        worked.log.zones.insert(5);
        worked.log.parks.insert("US-9998".into());
        let needs = needs_for(&spot(SpotSource::PskReporter, 14_025_000, 0), &worked);
        assert!(needs.is_empty());
    }

    #[test]
    fn a_home_state_or_county_is_needed_but_said_to_be_home() {
        let mut heard = spot(SpotSource::Suite, 14_025_000, 0);
        heard.state = None;
        heard.home = Some(Home {
            state: Some("MA".into()),
            grid: None,
            counties: vec!["MA,Hampden".into(), "MA,Hampshire".into()],
        });
        let texts = |spot: &Spot, worked: &Hunted| -> Vec<String> {
            needs_for(spot, worked)
                .iter()
                .filter(|n| matches!(n.kind, NeedKind::Was | NeedKind::County))
                .map(ToString::to_string)
                .collect()
        };
        let mut worked = Hunted::default();
        worked.hunt.kinds.insert(NeedKind::County);
        assert_eq!(
            texts(&heard, &worked),
            ["new state, at home", "new county, at home"]
        );
        worked.log.states.insert("MA".into());
        worked
            .log
            .counties
            .extend(fathomlogger_core::county_key("ma, HAMPDEN"));
        assert_eq!(texts(&heard, &worked), ["new county, perhaps"]);
        worked
            .log
            .counties
            .extend(fathomlogger_core::county_key("MA,Hampshire"));
        assert!(texts(&heard, &worked).is_empty());
        // What the station says itself needs no such word.
        heard.state = Some("CT".into());
        assert_eq!(texts(&heard, &worked), ["new state"]);
    }

    #[test]
    fn needs_follow_the_log() {
        let mut agg = Aggregator::new(60_000, 500);
        agg.ingest(spot(SpotSource::Suite, 14_025_000, 0), &Hunted::default());
        assert!(wants(&agg.spots()[0].needs, NeedKind::Vucc));
        // The grid is logged: the row is no longer needed for it.
        let mut worked = Hunted::default();
        worked.log.grids.insert("FN31".into());
        agg.renew_needs(&worked);
        assert!(!wants(&agg.spots()[0].needs, NeedKind::Vucc));
    }
}
