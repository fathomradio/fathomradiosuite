//! Two antennas compared by how strongly the same stations received the
//! operator on each, a short time apart.

use std::collections::{BTreeMap, BTreeSet};

use crate::Band;

/// Signals and antennas are forgotten after this long.
pub const SIGNAL_KEEP_MS: i64 = 400 * 86_400_000;
/// Two reports farther apart than this say more about the band than about the
/// antennas.
pub const PAIR_GAP_MS: i64 = 30 * 60_000;
/// A report this soon after a change may be of a transmission from before it.
const SETTLE_MS: i64 = 15_000;

/// When the operator said an antenna was in use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AntennaStay {
    pub antenna: String,
    pub from_ms: i64,
    pub to_ms: i64,
}

impl AntennaStay {
    /// The antenna was in use, and the change to it was over.
    pub fn covers(&self, at_ms: i64) -> bool {
        (self.from_ms + SETTLE_MS..=self.to_ms).contains(&at_ms)
    }
}

/// How strongly one station received the operator, once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signal {
    /// The call the operator used.
    pub call: String,
    pub reporter: String,
    pub band: Band,
    pub mode: String,
    pub at_ms: i64,
    pub db: i32,
    pub antenna: String,
}

/// One station's report of each antenna. Each report is in one pair at most.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignalPair {
    pub reporter: String,
    pub band: Band,
    /// How much stronger the first antenna was.
    pub db: i32,
}

/// The reports of `first` and `second` by the same station on the same band
/// and mode within [`PAIR_GAP_MS`], the closest in time first.
pub fn antenna_pairs(signals: &[Signal], first: &str, second: &str) -> Vec<SignalPair> {
    let mut groups: BTreeMap<_, (Vec<&Signal>, Vec<&Signal>)> = BTreeMap::new();
    for s in signals {
        let key = (&s.reporter, s.band.as_adif(), &s.mode, &s.call);
        if s.antenna == first {
            groups.entry(key).or_default().0.push(s);
        } else if s.antenna == second {
            groups.entry(key).or_default().1.push(s);
        }
    }
    let mut pairs = Vec::new();
    for (a, b) in groups.values() {
        let mut close: Vec<(i64, usize, usize)> = Vec::new();
        for (i, x) in a.iter().enumerate() {
            for (j, y) in b.iter().enumerate() {
                let gap = (x.at_ms - y.at_ms).abs();
                if gap <= PAIR_GAP_MS {
                    close.push((gap, i, j));
                }
            }
        }
        close.sort_unstable();
        let (mut used_a, mut used_b) = (BTreeSet::new(), BTreeSet::new());
        for (_, i, j) in close {
            if used_a.contains(&i) || used_b.contains(&j) {
                continue;
            }
            used_a.insert(i);
            used_b.insert(j);
            pairs.push(SignalPair {
                reporter: a[i].reporter.clone(),
                band: a[i].band,
                db: a[i].db - b[j].db,
            });
        }
    }
    pairs
}

/// What the pairs say together. Every station counts once, by the median of
/// its pairs, so one that reports often does not decide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AntennaDifference {
    pub stations: usize,
    pub pairs: usize,
    /// The median, and the middle half of the stations around it. Above zero
    /// the first antenna was stronger.
    pub median: f64,
    pub low: f64,
    pub high: f64,
}

pub fn antenna_difference<'a>(
    pairs: impl IntoIterator<Item = &'a SignalPair>,
) -> Option<AntennaDifference> {
    let mut by: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
    for p in pairs {
        by.entry(&p.reporter).or_default().push(f64::from(p.db));
    }
    let count = by.values().map(Vec::len).sum();
    let mut medians: Vec<f64> = by
        .into_values()
        .map(|mut of| quantile(&mut of, 0.5))
        .collect();
    (!medians.is_empty()).then(|| AntennaDifference {
        stations: medians.len(),
        pairs: count,
        median: quantile(&mut medians, 0.5),
        low: quantile(&mut medians, 0.25),
        high: quantile(&mut medians, 0.75),
    })
}

/// Between the two nearest values. `values` is not empty.
fn quantile(values: &mut [f64], at: f64) -> f64 {
    values.sort_by(f64::total_cmp);
    let place = at * (values.len() - 1) as f64;
    let (below, part) = (place.floor() as usize, place.fract());
    let above = (below + 1).min(values.len() - 1);
    values[below] + part * (values[above] - values[below])
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: i64 = 60_000;

    fn signal(reporter: &str, antenna: &str, minute: i64, db: i32) -> Signal {
        Signal {
            call: "N0CALL".into(),
            reporter: reporter.into(),
            band: Band::M20,
            mode: "FT8".into(),
            at_ms: minute * MINUTE,
            db,
            antenna: antenna.into(),
        }
    }

    #[test]
    fn reports_close_in_time_make_pairs_and_each_counts_once() {
        let mut all = vec![
            signal("K1ABC", "Beam", 0, -5),
            signal("K1ABC", "Wire", 10, -12),
            signal("K1ABC", "Beam", 12, -8),
            // Too long after.
            signal("K1ABC", "Wire", 60, 10),
            // Never on the other antenna.
            signal("K1ABD", "Beam", 0, 10),
        ];
        let other = |s: Signal, band, mode: &str| Signal {
            band,
            mode: mode.into(),
            ..s
        };
        all.push(other(signal("K1ABD", "Wire", 1, 0), Band::M40, "FT8"));
        all.push(other(signal("K1ABD", "Wire", 1, 0), Band::M20, "CW"));
        let pairs = antenna_pairs(&all, "Beam", "Wire");
        let found: Vec<_> = pairs.iter().map(|p| (p.reporter.as_str(), p.db)).collect();
        assert_eq!(found, [("K1ABC", 4)]);
        assert_eq!(antenna_pairs(&all, "Wire", "Beam")[0].db, -4);
        assert!(antenna_pairs(&all, "Beam", "Loop").is_empty());
    }

    #[test]
    fn a_station_that_reports_often_does_not_decide() {
        let pair = |reporter: &str, db| SignalPair {
            reporter: reporter.into(),
            band: Band::M20,
            db,
        };
        let mut pairs = vec![pair("K1ABC", 2), pair("K1ABD", 4)];
        pairs.extend((0..9).map(|_| pair("K1AMXT", 20)));
        let d = antenna_difference(&pairs).unwrap();
        assert_eq!((d.stations, d.pairs, d.median), (3, 11, 4.0));
        assert_eq!((d.low, d.high), (3.0, 12.0));
        assert_eq!(antenna_difference(&[]), None);
    }

    #[test]
    fn a_report_right_after_the_change_belongs_to_neither() {
        let stay = AntennaStay {
            antenna: "Beam".into(),
            from_ms: 0,
            to_ms: MINUTE,
        };
        assert!(!stay.covers(SETTLE_MS - 1) && stay.covers(SETTLE_MS));
        assert!(stay.covers(MINUTE) && !stay.covers(MINUTE + 1));
    }
}
