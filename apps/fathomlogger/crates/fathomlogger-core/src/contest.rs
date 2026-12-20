use std::collections::BTreeSet;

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
    pub points_per_qso: u32,
    pub multiplier: Multiplier,
}

/// What counts as a multiplier, once per contest. A state or grid comes from
/// the record, or else from the received exchange when that is a US state or
/// a Maidenhead locator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Multiplier {
    None,
    Dxcc,
    State,
    Grid,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryPreview {
    pub dupe: bool,
    pub points: u32,
    pub new_multiplier: bool,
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
        let seen = self.dupe_keys();
        let dupe = seen.contains(&dupe_key(qso));
        let new_multiplier = !dupe && self.multiplier_is_new(qso);
        EntryPreview {
            dupe,
            points: if dupe { 0 } else { self.rules.points_per_qso },
            new_multiplier,
        }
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
            if !seen.insert(dupe_key(qso)) {
                dupes += 1;
                continue;
            }
            points += u64::from(self.rules.points_per_qso);
            if let Some(key) = multiplier_key(qso, self.rules.multiplier) {
                mults.insert(key);
            }
        }
        let multipliers = mults.len();
        let total = match self.rules.multiplier {
            Multiplier::None => points,
            _ => points.saturating_mul(multipliers as u64),
        };
        ContestScore {
            qsos: self.qsos.len() - dupes,
            dupes,
            points,
            multipliers,
            total,
        }
    }

    /// The earlier contact `qso` would repeat: same call, band and mode.
    pub fn dupe_of(&self, qso: &Qso) -> Option<&Qso> {
        let key = dupe_key(qso);
        self.qsos.iter().find(|logged| dupe_key(logged) == key)
    }

    fn dupe_keys(&self) -> BTreeSet<String> {
        self.qsos.iter().map(dupe_key).collect()
    }

    fn multiplier_is_new(&self, qso: &Qso) -> bool {
        let Some(key) = multiplier_key(qso, self.rules.multiplier) else {
            return false;
        };
        let mut counted = BTreeSet::new();
        for logged in &self.qsos {
            if !counted.insert(dupe_key(logged)) {
                continue;
            }
            if multiplier_key(logged, self.rules.multiplier).as_deref() == Some(key.as_str()) {
                return false;
            }
        }
        true
    }
}

fn dupe_key(qso: &Qso) -> String {
    let band = qso.band.map(|b| b.as_adif()).unwrap_or("");
    let mode = qso.mode.as_ref().map(Mode::as_adif).unwrap_or("");
    format!("{}|{band}|{mode}", qso.call.as_str())
}

fn multiplier_key(qso: &Qso, kind: Multiplier) -> Option<String> {
    match kind {
        Multiplier::None => None,
        Multiplier::Dxcc => qso.dxcc.map(|n| n.to_string()),
        Multiplier::State => qso
            .state
            .as_deref()
            .or_else(|| qso.srx.as_deref().map(str::trim).filter(|s| is_us_state(s)))
            .map(str::to_ascii_uppercase),
        Multiplier::Grid => qso
            .grid
            .clone()
            .or_else(|| qso.srx.as_deref().and_then(|s| Grid::parse(s).ok()))
            .map(|g| g.square().to_string()),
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
        let rules = ContestRules {
            id: "TEST".into(),
            points_per_qso: 1,
            multiplier: Multiplier::Dxcc,
        };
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
        let rules = |multiplier| ContestRules {
            id: "TEST".into(),
            points_per_qso: 2,
            multiplier,
        };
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
}
