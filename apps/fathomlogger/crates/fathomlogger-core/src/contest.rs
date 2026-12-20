use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::grid::Grid;
use crate::mode::Mode;
use crate::qso::Qso;
use crate::was::is_us_state;

/// How a contest turns contacts into a score. The entry path runs this in memory
/// so a keystroke never waits on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContestRules {
    /// The ADIF `CONTEST_ID` the session's contacts carry.
    pub id: String,
    /// Points for a contact whose mode group has no entry in `points_by_mode`.
    pub points_per_qso: u32,
    /// Points by Cabrillo mode group: `CW`, `PH`, `FM`, `RY`, `DG`.
    pub points_by_mode: BTreeMap<String, u32>,
    /// Every multiplier the contest counts. The score is the points times
    /// the sum of their counts; with none, it is the points.
    pub multipliers: Vec<MultiplierRule>,
    pub dupe: DupeScope,
    /// A rover may work a station again from each new location: its own
    /// county (`MY_CNTY`) or, without one, its own grid square.
    pub rover: bool,
    /// The band-change limits for the entry's category.
    pub band_limits: Vec<BandChangeLimit>,
}

impl ContestRules {
    /// One point value and at most one multiplier, counted once per contest.
    pub fn simple(id: impl Into<String>, points_per_qso: u32, multiplier: Multiplier) -> Self {
        Self {
            id: id.into(),
            points_per_qso,
            points_by_mode: BTreeMap::new(),
            multipliers: match multiplier {
                Multiplier::None => Vec::new(),
                kind => vec![MultiplierRule {
                    kind,
                    per: MultiplierScope::Contest,
                }],
            },
            dupe: DupeScope::BandMode,
            rover: false,
            band_limits: Vec::new(),
        }
    }

    fn points(&self, qso: &Qso) -> u32 {
        qso.mode
            .as_ref()
            .and_then(|m| self.points_by_mode.get(m.cabrillo()))
            .copied()
            .unwrap_or(self.points_per_qso)
    }
}

/// What counts as a multiplier. A state or grid comes from the record, or
/// else from the received exchange when that is a US state or a Maidenhead
/// locator. A county comes from `CNTY`, or else from the received exchange.
/// `Exchange` counts each distinct received exchange, such as a section.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Multiplier {
    None,
    Dxcc,
    State,
    Grid,
    County,
    Exchange,
}

/// Where a multiplier counts again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MultiplierScope {
    /// Once in the whole contest.
    #[default]
    Contest,
    /// Once on each band.
    Band,
    /// Once in each mode group.
    Mode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultiplierRule {
    pub kind: Multiplier,
    #[serde(default)]
    pub per: MultiplierScope,
}

/// Which repeat of a call is a dupe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DupeScope {
    /// The same call, band and mode.
    #[default]
    BandMode,
    /// The same call and band, in any mode.
    Band,
    /// The same call anywhere in the contest.
    Contest,
}

/// A limit on band changes, such as a multi-operator category's changes per
/// clock hour or a single operator's minutes on a band before changing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BandChangeLimit {
    /// The Cabrillo `CATEGORY-OPERATOR` values it binds, such as `MULTI-OP`.
    /// Empty binds every category.
    #[serde(default)]
    pub categories: Vec<String>,
    /// The most band changes in one UTC clock hour.
    #[serde(default)]
    pub per_hour: Option<u32>,
    /// Minutes the station stays on a band before it may change again.
    #[serde(default)]
    pub minutes_on_band: Option<u32>,
}

impl BandChangeLimit {
    /// Whether the limit binds an entry in `category`.
    pub fn binds(&self, category: Option<&str>) -> bool {
        self.categories.is_empty()
            || category.is_some_and(|c| {
                self.categories
                    .iter()
                    .any(|k| k.trim().eq_ignore_ascii_case(c.trim()))
            })
    }
}

/// A contest's rules as a file the operator loads, so a new contest needs
/// no release. Unknown keys are refused, so a misspelt rule is not ignored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContestDefinition {
    /// The ADIF `CONTEST_ID`.
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    /// What the contest exchanges, for the operator to read: `["RST", "county"]`.
    #[serde(default)]
    pub exchange: Vec<String>,
    /// Points for a contact in a mode group the `points` map lacks.
    #[serde(default = "one")]
    pub points_per_qso: u32,
    /// Points by Cabrillo mode group: `CW`, `PH`, `FM`, `RY`, `DG`.
    #[serde(default)]
    pub points: BTreeMap<String, u32>,
    #[serde(default)]
    pub multipliers: Vec<MultiplierRule>,
    #[serde(default)]
    pub dupe: DupeScope,
    #[serde(default)]
    pub rover: bool,
    /// The shortest off period, in minutes, for on time.
    #[serde(default)]
    pub off_minutes: Option<u32>,
    /// Band-change limits, each for some or every category.
    #[serde(default)]
    pub band_changes: Vec<BandChangeLimit>,
}

fn one() -> u32 {
    1
}

impl ContestDefinition {
    /// Refuses a definition the scorer could not use, naming the problem.
    pub fn check(&self) -> Result<(), String> {
        let id = self.id.trim();
        if id.is_empty() || id.contains(char::is_whitespace) {
            return Err(format!(
                "the contest id `{id}` must be one word, such as ARRL-SS-CW"
            ));
        }
        for group in self.points.keys() {
            if !["CW", "PH", "FM", "RY", "DG"].contains(&group.as_str()) {
                return Err(format!("points are by CW, PH, FM, RY or DG, not {group}"));
            }
        }
        if self.multipliers.iter().any(|m| m.kind == Multiplier::None) {
            return Err("leave out a multiplier of none".into());
        }
        if self.off_minutes == Some(0) {
            return Err("offMinutes must be at least 1".into());
        }
        for limit in &self.band_changes {
            if limit.per_hour.is_none() && limit.minutes_on_band.is_none() {
                return Err("a band-change limit needs perHour or minutesOnBand".into());
            }
            if limit.minutes_on_band == Some(0) {
                return Err("minutesOnBand must be at least 1".into());
            }
        }
        Ok(())
    }

    /// The rules for an entry in `category`, its Cabrillo `CATEGORY-OPERATOR`.
    pub fn rules_for(&self, category: Option<&str>) -> ContestRules {
        ContestRules {
            band_limits: self
                .band_changes
                .iter()
                .filter(|l| l.binds(category))
                .cloned()
                .collect(),
            ..self.rules()
        }
    }

    /// The rules with no band-change limit.
    pub fn rules(&self) -> ContestRules {
        ContestRules {
            id: self.id.trim().to_ascii_uppercase(),
            points_per_qso: self.points_per_qso,
            points_by_mode: self.points.clone(),
            multipliers: self.multipliers.clone(),
            dupe: self.dupe,
            rover: self.rover,
            band_limits: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryPreview {
    pub dupe: bool,
    pub points: u32,
    pub new_multiplier: bool,
    /// The band-change limit logging the contact would break, worded for
    /// the operator. The logbook still logs it; the sponsor judges.
    pub band_change: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContestScore {
    pub qsos: usize,
    pub dupes: usize,
    pub points: u64,
    pub multipliers: usize,
    pub total: u64,
}

#[derive(Clone, Debug)]
pub struct ContestSession {
    rules: ContestRules,
    qsos: Vec<Qso>,
}

impl ContestSession {
    pub fn new(rules: ContestRules) -> Self {
        Self {
            rules,
            qsos: Vec::new(),
        }
    }

    pub fn rules(&self) -> &ContestRules {
        &self.rules
    }

    pub fn qsos(&self) -> &[Qso] {
        &self.qsos
    }

    pub fn check(&self, qso: &Qso) -> EntryPreview {
        let dupe = self.dupe_of(qso).is_some();
        let new_multiplier = !dupe && self.multiplier_is_new(qso);
        EntryPreview {
            dupe,
            points: if dupe { 0 } else { self.rules.points(qso) },
            new_multiplier,
            band_change: self.band_change_warning(qso),
        }
    }

    /// The limit `qso` would break by changing band, if any. Dupes count:
    /// they were transmissions on the band.
    pub fn band_change_warning(&self, qso: &Qso) -> Option<String> {
        if self.rules.band_limits.is_empty() {
            return None;
        }
        let band = qso.band?;
        let at = minute_of(qso);
        let mut before: Vec<&Qso> = self
            .qsos
            .iter()
            .filter(|q| q.band.is_some() && minute_of(q) <= at)
            .collect();
        before.sort_by_key(|q| minute_of(q));
        let last = before.last()?;
        if last.band == Some(band) {
            return None;
        }
        for limit in &self.rules.band_limits {
            if let Some(stay) = limit.minutes_on_band {
                // When the station arrived on the band it is leaving.
                let arrived = before
                    .iter()
                    .rev()
                    .take_while(|q| q.band == last.band)
                    .last()
                    .map(|q| minute_of(q))
                    .unwrap_or(at);
                if at - arrived < i64::from(stay) {
                    let free = arrived + i64::from(stay);
                    return Some(format!(
                        "{stay}-minute rule: on {} since {}, so change band at {} or later",
                        last.band
                            .map(|b| b.as_adif().to_ascii_lowercase())
                            .unwrap_or_default(),
                        clock(arrived),
                        clock(free),
                    ));
                }
            }
            if let Some(most) = limit.per_hour {
                let hour = at.div_euclid(60);
                let earlier = before
                    .windows(2)
                    .filter(|w| w[0].band != w[1].band && minute_of(w[1]).div_euclid(60) == hour)
                    .count() as u32;
                if earlier >= most {
                    return Some(format!(
                        "band change {} in the {:02}00 hour; the limit is {most}",
                        earlier + 1,
                        hour.rem_euclid(24),
                    ));
                }
            }
        }
        None
    }

    pub fn log(&mut self, qso: Qso) -> EntryPreview {
        let preview = self.check(&qso);
        self.qsos.push(qso);
        preview
    }

    pub fn score(&self) -> ContestScore {
        let mut seen = BTreeSet::new();
        let mut mults = BTreeSet::new();
        let mut points = 0u64;
        let mut dupes = 0usize;
        for qso in &self.qsos {
            if !seen.insert(self.dupe_key(qso)) {
                dupes += 1;
                continue;
            }
            points += u64::from(self.rules.points(qso));
            mults.extend(self.multiplier_keys(qso));
        }
        let multipliers = mults.len();
        let total = if self.rules.multipliers.is_empty() {
            points
        } else {
            points.saturating_mul(multipliers as u64)
        };
        ContestScore {
            qsos: self.qsos.len() - dupes,
            dupes,
            points,
            multipliers,
            total,
        }
    }

    /// The earlier contact `qso` would repeat under the contest's dupe rule.
    pub fn dupe_of(&self, qso: &Qso) -> Option<&Qso> {
        let key = self.dupe_key(qso);
        self.qsos.iter().find(|logged| self.dupe_key(logged) == key)
    }

    fn dupe_key(&self, qso: &Qso) -> String {
        let band = qso.band.map(|b| b.as_adif()).unwrap_or("");
        let mode = qso.mode.as_ref().map(Mode::cabrillo).unwrap_or("");
        let slot = match self.rules.dupe {
            DupeScope::BandMode => format!("{band}|{mode}"),
            DupeScope::Band => band.to_string(),
            DupeScope::Contest => String::new(),
        };
        let place = if self.rules.rover {
            rover_place(qso)
        } else {
            String::new()
        };
        format!("{}|{slot}|{place}", qso.call.as_str())
    }

    /// Every multiplier `qso` counts toward, each tagged with its rule and scope.
    fn multiplier_keys(&self, qso: &Qso) -> Vec<String> {
        self.rules
            .multipliers
            .iter()
            .enumerate()
            .flat_map(|(i, rule)| {
                let scope = match rule.per {
                    MultiplierScope::Contest => String::new(),
                    MultiplierScope::Band => qso
                        .band
                        .map(|b| b.as_adif().to_string())
                        .unwrap_or_default(),
                    MultiplierScope::Mode => qso
                        .mode
                        .as_ref()
                        .map(|m| m.cabrillo().to_string())
                        .unwrap_or_default(),
                };
                multiplier_keys(qso, rule.kind)
                    .into_iter()
                    .map(move |key| format!("{i}|{scope}|{key}"))
            })
            .collect()
    }

    fn multiplier_is_new(&self, qso: &Qso) -> bool {
        let keys = self.multiplier_keys(qso);
        if keys.is_empty() {
            return false;
        }
        let mut counted = BTreeSet::new();
        let mut known = BTreeSet::new();
        for logged in &self.qsos {
            if counted.insert(self.dupe_key(logged)) {
                known.extend(self.multiplier_keys(logged));
            }
        }
        keys.iter().any(|k| !known.contains(k))
    }
}

fn minute_of(qso: &Qso) -> i64 {
    qso.qso_date.julian_day() * 24 * 60
        + i64::from(qso.time_on.hour()) * 60
        + i64::from(qso.time_on.minute())
}

/// `1912` for a minute count.
fn clock(minute: i64) -> String {
    let m = minute.rem_euclid(24 * 60);
    format!("{:02}{:02}", m / 60, m % 60)
}

/// Where a rover is: its own county, or else its own grid square.
fn rover_place(qso: &Qso) -> String {
    qso.adif_value("MY_CNTY")
        .map(str::to_ascii_uppercase)
        .or_else(|| {
            qso.adif_value("MY_GRIDSQUARE")
                .and_then(|g| Grid::parse(g).ok())
                .map(|g| g.square().to_string())
        })
        .unwrap_or_default()
}

/// Each multiplier of `kind` the contact counts for. A station on a county
/// or grid line sends both, such as `ESS/MID` or `FN31/FN42`, and counts
/// for each.
fn multiplier_keys(qso: &Qso, kind: Multiplier) -> Vec<String> {
    let received = || qso.srx.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let line = |text: &str| -> Vec<String> {
        text.split(['/', ','])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_ascii_uppercase)
            .collect()
    };
    match kind {
        Multiplier::County => {
            // ADIF writes CNTY as `MA,Middlesex`: the state is not a county.
            if let Some(cnty) = qso.adif_value("CNTY") {
                let county = cnty.split_once(',').map_or(cnty, |(_, c)| c);
                return line(county);
            }
            received().map(line).unwrap_or_default()
        }
        Multiplier::Grid if qso.grid.is_none() => received()
            .map(|s| {
                let squares: Vec<String> = line(s)
                    .iter()
                    .filter_map(|g| Grid::parse(g).ok())
                    .map(|g| g.square().to_string())
                    .collect();
                squares
            })
            .unwrap_or_default(),
        _ => multiplier_key(qso, kind).into_iter().collect(),
    }
}

fn multiplier_key(qso: &Qso, kind: Multiplier) -> Option<String> {
    let received = || qso.srx.as_deref().map(str::trim).filter(|s| !s.is_empty());
    match kind {
        Multiplier::None => None,
        Multiplier::Dxcc => qso.dxcc.map(|n| n.to_string()),
        Multiplier::State => qso
            .state
            .as_deref()
            .or_else(|| received().filter(|s| is_us_state(s)))
            .map(str::to_ascii_uppercase),
        Multiplier::Grid => qso
            .grid
            .clone()
            .or_else(|| received().and_then(|s| Grid::parse(s).ok()))
            .map(|g| g.square().to_string()),
        Multiplier::County => qso
            .adif_value("CNTY")
            .or_else(received)
            .map(str::to_ascii_uppercase),
        Multiplier::Exchange => received()
            .filter(|s| !s.chars().all(|c| c.is_ascii_digit()))
            .map(str::to_ascii_uppercase),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::band::Band;
    use crate::callsign::Callsign;
    use crate::mode::Mode;
    use crate::time::{UtcDate, UtcTime};

    fn qso(call: &str, band: Band, dxcc: u16) -> Qso {
        let mut qso = Qso::new(
            Callsign::parse(call).unwrap(),
            UtcDate::parse_adif("20261217").unwrap(),
            UtcTime::parse_adif("194400").unwrap(),
        );
        qso.band = Some(band);
        qso.mode = Some(Mode::Cw);
        qso.dxcc = Some(dxcc);
        qso.freq_hz = Some(14_025_000);
        qso
    }

    #[test]
    fn same_call_on_another_band_is_not_a_dupe_and_scores_a_new_entity() {
        let rules = ContestRules::simple("TEST", 1, Multiplier::Dxcc);
        let mut session = ContestSession::new(rules);
        let first = session.log(qso("N0CALL", Band::M20, 291));
        assert!(!first.dupe);
        assert!(first.new_multiplier);
        let other_band = session.check(&qso("N0CALL", Band::M40, 291));
        assert!(!other_band.dupe);
        assert!(!other_band.new_multiplier);
        let second = session.log(qso("N0CALL", Band::M20, 291));
        assert!(second.dupe);
        assert_eq!(second.points, 0);
        session.log(qso("K1AMXT", Band::M20, 1));
        let score = session.score();
        assert_eq!(score.qsos, 2);
        assert_eq!(score.dupes, 1);
        assert_eq!(score.multipliers, 2);
        assert_eq!(score.total, 4);
    }

    #[test]
    fn takes_a_state_or_grid_multiplier_from_the_received_exchange() {
        let rules = |multiplier| ContestRules::simple("TEST", 2, multiplier);
        let mut states = ContestSession::new(rules(Multiplier::State));
        let mut ma = qso("K1ABC", Band::M40, 291);
        ma.srx = Some("ma".into());
        assert!(states.log(ma.clone()).new_multiplier);
        let mut also_ma = qso("W1AMXY", Band::M40, 291);
        also_ma.srx = Some("MA".into());
        assert!(!states.check(&also_ma).new_multiplier);
        // A serial number is not a state.
        let mut serial = qso("K1AMXT", Band::M40, 291);
        serial.srx = Some("001".into());
        assert!(!states.check(&serial).new_multiplier);
        assert_eq!(states.dupe_of(&ma).map(|q| q.call.as_str()), Some("K1ABC"));
        assert!(states.dupe_of(&also_ma).is_none());

        let mut grids = ContestSession::new(rules(Multiplier::Grid));
        let mut fn31 = qso("K1ABC", Band::M2, 291);
        fn31.srx = Some("FN31pr".into());
        grids.log(fn31);
        assert_eq!(grids.score().multipliers, 1);
        assert_eq!(grids.score().total, 2);
    }

    #[test]
    fn a_definition_scores_by_mode_band_multipliers_and_rover_places() {
        let def: ContestDefinition = example_definition();
        def.check().unwrap();
        let mut session = ContestSession::new(def.rules());
        let mut cw = qso("K1ABC", Band::M40, 291);
        cw.srx = Some("ess".into());
        cw.adif_fields = vec![crate::AdifField::new("MY_CNTY", "MID")];
        assert_eq!(session.log(cw.clone()).points, 2);
        // The same county on another band is a new band multiplier.
        let mut other_band = cw.clone();
        other_band.band = Some(Band::M20);
        let preview = session.check(&other_band);
        assert!(!preview.dupe && preview.new_multiplier);
        session.log(other_band);
        // Phone scores one point, and the same call on the same band is a
        // dupe in any mode: the rule is per band.
        let mut phone = cw.clone();
        phone.mode = Some(Mode::Ssb);
        assert!(session.check(&phone).dupe);
        // A rover in a new county may work the station again.
        let mut moved = phone.clone();
        moved.adif_fields = vec![crate::AdifField::new("MY_CNTY", "WOR")];
        let again = session.check(&moved);
        assert!(!again.dupe);
        assert_eq!(again.points, 1);
        session.log(moved);
        let score = session.score();
        // 2 + 2 + 1 points; ESS on 40 m and 20 m.
        assert_eq!(
            (score.qsos, score.points, score.multipliers, score.total),
            (3, 5, 2, 10)
        );
    }

    fn example_definition() -> ContestDefinition {
        ContestDefinition {
            id: "example-qp".into(),
            name: Some("Example QSO party".into()),
            exchange: vec!["RST".into(), "county".into()],
            points_per_qso: 1,
            points: [("CW".to_string(), 2), ("DG".to_string(), 2)]
                .into_iter()
                .collect(),
            multipliers: vec![MultiplierRule {
                kind: Multiplier::County,
                per: MultiplierScope::Band,
            }],
            dupe: DupeScope::Band,
            rover: true,
            off_minutes: Some(30),
            band_changes: Vec::new(),
        }
    }

    #[test]
    fn a_definition_the_scorer_cannot_use_is_refused() {
        let mut def = example_definition();
        def.id = "two words".into();
        assert!(def.check().unwrap_err().contains("one word"));
        let mut def = example_definition();
        def.points.insert("SSB".into(), 1);
        assert!(def.check().unwrap_err().contains("not SSB"));
        let mut def = example_definition();
        def.off_minutes = Some(0);
        assert!(def.check().is_err());
    }

    #[test]
    fn band_change_limits_bind_by_category_and_warn_before_logging() {
        let mut def = example_definition();
        def.band_changes = vec![
            BandChangeLimit {
                categories: vec!["SINGLE-OP".into()],
                per_hour: None,
                minutes_on_band: Some(10),
            },
            BandChangeLimit {
                categories: vec!["multi-op".into()],
                per_hour: Some(2),
                minutes_on_band: None,
            },
        ];
        def.check().unwrap();
        assert!(def.rules_for(None).band_limits.is_empty());
        assert_eq!(def.rules_for(Some("MULTI-OP")).band_limits.len(), 1);

        let at = |call: &str, band: Band, time: &str| {
            let mut q = qso(call, band, 0);
            q.time_on = crate::UtcTime::parse_adif(time).unwrap();
            q
        };
        let mut single = ContestSession::new(def.rules_for(Some("SINGLE-OP")));
        single.log(at("K1ABC", Band::M40, "190200"));
        single.log(at("K1ABD", Band::M40, "190500"));
        let early = single.check(&at("W1AMXY", Band::M20, "191000"));
        assert_eq!(
            early.band_change.as_deref(),
            Some("10-minute rule: on 40m since 1902, so change band at 1912 or later")
        );
        assert!(single
            .check(&at("W1AMXY", Band::M40, "191000"))
            .band_change
            .is_none());
        assert!(single
            .check(&at("W1AMXY", Band::M20, "191200"))
            .band_change
            .is_none());

        let mut multi = ContestSession::new(def.rules_for(Some("MULTI-OP")));
        for (call, band, time) in [
            ("K1ABC", Band::M40, "185900"),
            ("K1ABD", Band::M20, "190100"),
            ("K1AMXT", Band::M40, "190200"),
        ] {
            assert!(multi.log(at(call, band, time)).band_change.is_none());
        }
        let third = multi.check(&at("W1AMXY", Band::M20, "190300"));
        assert_eq!(
            third.band_change.as_deref(),
            Some("band change 3 in the 1900 hour; the limit is 2")
        );
        // A new hour starts the count again.
        assert!(multi
            .check(&at("W1AMXY", Band::M20, "200000"))
            .band_change
            .is_none());

        def.band_changes = vec![BandChangeLimit {
            categories: Vec::new(),
            per_hour: None,
            minutes_on_band: None,
        }];
        assert!(def.check().is_err());
    }

    #[test]
    fn a_county_or_grid_line_counts_for_each_side() {
        let rules = |kind| ContestRules::simple("TEST", 1, kind);
        let mut counties = ContestSession::new(rules(Multiplier::County));
        let mut on_line = qso("K1ABC", Band::M40, 0);
        on_line.srx = Some("ess/mid".into());
        let preview = counties.log(on_line);
        assert!(preview.new_multiplier);
        // MID is already counted from the line, so it is not new.
        let mut mid = qso("K1ABD", Band::M40, 0);
        mid.srx = Some("MID".into());
        assert!(!counties.check(&mid).new_multiplier);
        counties.log(mid);
        // A CNTY field names the state first; only the county counts.
        let mut recorded = qso("W1AMXY", Band::M40, 0);
        recorded.adif_fields = vec![crate::AdifField::new("CNTY", "MA,Worcester")];
        counties.log(recorded);
        let score = counties.score();
        assert_eq!((score.multipliers, score.total), (3, 9));

        let mut grids = ContestSession::new(rules(Multiplier::Grid));
        let mut corner = qso("K1AMXT", Band::M6, 0);
        corner.srx = Some("FN31/FN42".into());
        grids.log(corner);
        assert_eq!(grids.score().multipliers, 2);
    }
}
