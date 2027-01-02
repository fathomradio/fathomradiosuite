//! How sure a row of the spot list is: who reports it, whether its call may be
//! a wrong copy of another, and whether the station has moved.

use std::collections::{BTreeMap, BTreeSet};

use fathomlogger_core::{one_apart, Band, Mode, ModeFamily};

use crate::{AggregatedSpot, SpotSource};

/// Two signals this close are one frequency to a listener.
const SAME_HZ: u64 = 500;
/// A wrong copy comes at about the time of the right ones.
const SAME_MS: i64 = 10 * 60_000;

/// How well a row is supported, the least first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Trust {
    /// Another call, one character away on the same frequency, has more
    /// support.
    Doubtful,
    /// One report of a call that the log does not know.
    Single,
    /// Two reports, or one of a call from the log.
    Likely,
    /// Three reports or more, where the log and the own receiver count too.
    Sure,
}

impl Trust {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Doubtful => "doubtful",
            Self::Single => "single",
            Self::Likely => "likely",
            Self::Sure => "sure",
        }
    }
}

/// What is known about one row by looking at all of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standing {
    pub trust: Trust,
    /// The call this one may be a wrong copy of.
    pub maybe: Option<String>,
    /// Where the station was before on this band and mode, in hertz.
    pub from_hz: Option<u64>,
    /// Where it went. Whoever tunes to this row is late.
    pub to_hz: Option<u64>,
}

/// A spotter's own call: skimmers sign `K1ABC-#`, and nodes add numbers.
pub(crate) fn plain(spotter: &str) -> String {
    let call = match spotter.rsplit_once('-') {
        Some((call, end)) if end == "#" || end.parse::<u16>().is_ok() => call,
        _ => spotter,
    };
    call.trim().to_ascii_uppercase()
}

/// The reports that count for a row. The own station counts twice: it is this
/// receiver that has to hear the answer.
fn support(row: &AggregatedSpot, known: &BTreeSet<String>) -> usize {
    let others = row.reports.iter().filter(|r| r.source != SpotSource::Suite);
    let others: BTreeSet<&str> = others.map(|r| r.by.as_str()).collect();
    let own = usize::from(row.sources.contains(&SpotSource::Suite));
    others.len() + 2 * own + usize::from(known.contains(row.spot.call.as_str()))
}

/// The standing of every row, in their order. `known` are the calls in the log.
pub fn standings(rows: &[AggregatedSpot], known: &BTreeSet<String>) -> Vec<Standing> {
    let support: Vec<usize> = rows.iter().map(|row| support(row, known)).collect();
    let mut by_hz: Vec<usize> = (0..rows.len()).collect();
    by_hz.sort_unstable_by_key(|&i| rows[i].spot.freq_hz);
    let mut maybe: Vec<Option<usize>> = vec![None; rows.len()];
    for (place, &a) in by_hz.iter().enumerate() {
        for &b in &by_hz[place + 1..] {
            if rows[b].spot.freq_hz - rows[a].spot.freq_hz > SAME_HZ {
                break;
            }
            let (left, right) = (&rows[a].spot, &rows[b].spot);
            // Many digital stations share a frequency, and their calls come
            // with a check of their own.
            let checked = |mode: &Option<Mode>| {
                mode.as_ref()
                    .is_some_and(|m| m.family() == ModeFamily::Digital)
            };
            if left.spotted_at_ms.abs_diff(right.spotted_at_ms) > SAME_MS as u64
                || checked(&left.mode)
                || checked(&right.mode)
                || !one_apart(left.call.as_str(), right.call.as_str())
            {
                continue;
            }
            for (weak, strong) in [(a, b), (b, a)] {
                let better = maybe[weak].is_none_or(|now| support[now] < support[strong]);
                if support[strong] >= 2
                    && support[strong] > support[weak]
                    && !known.contains(rows[weak].spot.call.as_str())
                    && better
                {
                    maybe[weak] = Some(strong);
                }
            }
        }
    }
    let (from, to) = moves(rows, &maybe);
    (0..rows.len())
        .map(|i| Standing {
            trust: match support[i] {
                _ if maybe[i].is_some() => Trust::Doubtful,
                0 | 1 => Trust::Single,
                2 => Trust::Likely,
                _ => Trust::Sure,
            },
            maybe: maybe[i].map(|to| rows[to].spot.call.as_str().to_string()),
            from_hz: from[i],
            to_hz: to[i],
        })
        .collect()
}

/// A station has moved when every report of the new place came after the last
/// one of the old, on the same band and mode.
fn moves(rows: &[AggregatedSpot], maybe: &[Option<usize>]) -> (Vec<Option<u64>>, Vec<Option<u64>>) {
    let mut from = vec![None; rows.len()];
    let mut to = vec![None; rows.len()];
    let mut stations: BTreeMap<_, Vec<usize>> = BTreeMap::new();
    for (i, row) in rows.iter().enumerate() {
        let mode = row.spot.mode.as_ref();
        let digital = mode.is_some_and(|m| m.family() == ModeFamily::Digital);
        if maybe[i].is_some() || digital {
            continue;
        }
        let key = (
            row.spot.call.as_str(),
            Band::from_hz(row.spot.freq_hz),
            mode.map(|m| m.as_adif().to_string()),
        );
        stations.entry(key).or_default().push(i);
    }
    for mut places in stations.into_values() {
        places.sort_unstable_by_key(|&i| rows[i].spot.spotted_at_ms);
        for pair in places.windows(2) {
            let (old, new) = (&rows[pair[0]], &rows[pair[1]]);
            if new.first_ms > old.spot.spotted_at_ms {
                from[pair[1]] = Some(old.spot.freq_hz);
                to[pair[0]] = Some(new.spot.freq_hz);
            }
        }
    }
    (from, to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Aggregator, Hunted, Spot};
    use fathomlogger_core::Callsign;

    fn spot(source: SpotSource, by: &str, call: &str, freq_hz: u64, at: i64) -> Spot {
        Spot {
            source,
            spotter: by.into(),
            call: Callsign::parse(call).unwrap(),
            freq_hz,
            mode: Some(Mode::Cw),
            comment: String::new(),
            spotted_at_ms: at,
            dxcc: None,
            entity: None,
            continent: None,
            state: None,
            home: None,
            grid: None,
            cqz: None,
            ituz: None,
            cq_country: None,
            iota: None,
            activations: Vec::new(),
        }
    }

    fn judge(spots: Vec<Spot>, known: &[&str]) -> Vec<(String, Standing)> {
        let mut agg = Aggregator::new(3_600_000, 1_000);
        for spot in spots {
            agg.ingest(spot, &Hunted::default());
        }
        let known = known.iter().map(|c| c.to_string()).collect();
        let calls = agg.spots().iter().map(|r| r.spot.call.as_str().to_string());
        calls.zip(standings(agg.spots(), &known)).collect()
    }

    #[test]
    fn more_reporters_make_a_spot_surer() {
        use SpotSource::{Rbn, Suite, TelnetDxCluster as Cluster};
        let trust = |by: &[(SpotSource, &str)], known: &[&str]| {
            let spots = by
                .iter()
                .enumerate()
                .map(|(n, (source, by))| spot(*source, by, "K1ABC", 7_024_000, n as i64))
                .collect();
            judge(spots, known)[0].1.trust
        };
        assert_eq!(trust(&[(Rbn, "W1AMXY-#")], &[]), Trust::Single);
        // One station is one, by whichever way its report came.
        let twice = [(Rbn, "W1AMXY-#"), (Cluster, "w1amxy-3"), (Rbn, "W1AMXY-#")];
        assert_eq!(trust(&twice, &[]), Trust::Single);
        assert_eq!(trust(&[(Rbn, "W1AMXY-#")], &["K1ABC"]), Trust::Likely);
        assert_eq!(trust(&[(Suite, "fathomcw")], &[]), Trust::Likely);
        let both = [(Suite, "fathomcw"), (Rbn, "W1AMXY-#")];
        assert_eq!(trust(&both, &[]), Trust::Sure);
        let three = [(Rbn, "W1AMXY-#"), (Rbn, "W1AMXT-#"), (Cluster, "K1ABD")];
        assert_eq!(trust(&three, &[]), Trust::Sure);
    }

    #[test]
    fn a_wrong_copy_names_the_better_call() {
        let rbn = |by: &str, call: &str, hz: u64, at: i64| spot(SpotSource::Rbn, by, call, hz, at);
        let right = || {
            vec![
                rbn("W1AMXY-#", "K1ABC", 7_024_000, 1),
                rbn("W1AMXT-#", "K1ABC", 7_024_100, 2),
            ]
        };
        let with = |more: Spot, known: &[&str]| {
            let mut spots = right();
            spots.push(more);
            judge(spots, known).pop().unwrap().1
        };
        let wrong = with(rbn("K1AMXR-#", "K1ABD", 7_024_200, 3), &[]);
        assert_eq!(wrong.trust, Trust::Doubtful);
        assert_eq!(wrong.maybe.as_deref(), Some("K1ABC"));
        // Elsewhere, much later, or in the log it is a station of its own.
        for (hz, at, known) in [
            (7_026_000, 3, vec![]),
            (7_024_200, SAME_MS + 3, vec![]),
            (7_024_200, 3, vec!["K1ABD"]),
        ] {
            let other = with(rbn("K1AMXR-#", "K1ABD", hz, at), &known);
            assert_eq!(other.maybe, None, "{hz} {at} {known:?}");
        }
        // As many reports on both sides say nothing.
        let mut even = right();
        even.push(rbn("K1AMXR-#", "K1ABD", 7_024_000, 3));
        even.push(rbn("K1AMXT-#", "K1ABD", 7_024_000, 4));
        assert!(judge(even, &[]).iter().all(|(_, s)| s.maybe.is_none()));
        // Digital stations share a frequency.
        let mut digital = right();
        digital.push(rbn("K1AMXR-#", "K1ABD", 7_024_000, 3));
        for spot in &mut digital {
            spot.mode = Some(Mode::Ft8);
        }
        assert!(judge(digital, &[]).iter().all(|(_, s)| s.maybe.is_none()));
    }

    #[test]
    fn a_station_that_moved_says_where() {
        let at = |hz: u64, ms: i64| spot(SpotSource::Rbn, "W1AMXY-#", "K1ABC", hz, ms);
        let moved = judge(vec![at(7_024_000, 1), at(7_030_000, 5)], &[]);
        assert_eq!(moved[0].1.to_hz, Some(7_030_000));
        assert_eq!(moved[1].1.from_hz, Some(7_024_000));
        // Heard in both places by turns, it is not known to have moved.
        let turns = vec![at(7_024_000, 1), at(7_030_000, 5), at(7_024_000, 9)];
        let still = judge(turns, &[]);
        assert!(still
            .iter()
            .all(|(_, s)| (s.from_hz, s.to_hz) == (None, None)));
        // Another band is another signal.
        let bands = judge(vec![at(7_024_000, 1), at(14_030_000, 5)], &[]);
        assert!(bands.iter().all(|(_, s)| s.to_hz.is_none()));
    }
}
