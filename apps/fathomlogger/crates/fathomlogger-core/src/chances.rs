//! How often a place was worked on each band and at each hour, from the log.
//!
//! The count is in days, and beside it stands on how many days the operator
//! made any contact there and then. So a band that is used a lot does not look
//! better than it is, and neither does a contest weekend. Nothing here models
//! the ionosphere. It says what happened before, and no more.

use std::collections::{BTreeMap, BTreeSet};

use crate::Band;

/// Days on each side of today that are the same time of the year.
pub const SEASON_DAYS: i64 = 45;
const YEAR: i64 = 365;

/// One contact of the operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    /// Julian day, UTC.
    pub day: i64,
    pub year: i32,
    pub hour: u8,
    pub band: Band,
    /// It was with the place in question.
    pub there: bool,
}

/// Days on which the place was worked, of the days with any contact.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Share {
    pub worked: u32,
    pub active: u32,
}

impl Share {
    /// The share that can be counted on: the lower end of the Wilson score
    /// interval at one standard deviation. One day of one is less than nine
    /// of ten.
    #[must_use]
    pub fn sure(self) -> f64 {
        if self.active == 0 {
            return 0.0;
        }
        let n = f64::from(self.active);
        let p = f64::from(self.worked) / n;
        let spread = (p * (1.0 - p) / n + 1.0 / (4.0 * n * n)).sqrt();
        ((p + 1.0 / (2.0 * n) - spread) / (1.0 + 1.0 / n)).max(0.0)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chances {
    /// For each band and UTC hour, with the hour before and after it.
    pub hours: BTreeMap<(Band, u8), Share>,
    /// For each year and band, at any hour.
    pub years: BTreeMap<(i32, Band), Share>,
}

/// Whether two days are the same time of the year, whatever the year.
#[must_use]
pub fn same_season(day: i64, today: i64) -> bool {
    // A leap day more or less does not matter here.
    let apart = (day - today).rem_euclid(YEAR);
    // Each year drifts by a quarter of a day.
    let drift = (day - today).abs() / YEAR / 4;
    apart.min(YEAR - apart) <= SEASON_DAYS + drift
}

/// Count `samples`.
#[must_use]
pub fn chances(samples: &[Sample]) -> Chances {
    type Days = (BTreeSet<i64>, BTreeSet<i64>);
    fn add(days: &mut Days, day: i64, there: bool) {
        days.0.insert(day);
        if there {
            days.1.insert(day);
        }
    }
    fn share(days: &Days) -> Share {
        let count = |d: &BTreeSet<i64>| u32::try_from(d.len()).unwrap_or(u32::MAX);
        Share {
            worked: count(&days.1),
            active: count(&days.0),
        }
    }
    let mut hours: BTreeMap<(Band, u8), Days> = BTreeMap::new();
    let mut years: BTreeMap<(i32, Band), Days> = BTreeMap::new();
    for s in samples {
        let slot = s.day * 24 + i64::from(s.hour);
        for near in slot - 1..=slot + 1 {
            let hour = u8::try_from(near.rem_euclid(24)).unwrap_or(0);
            let days = hours.entry((s.band, hour)).or_default();
            add(days, near.div_euclid(24), s.there);
        }
        add(years.entry((s.year, s.band)).or_default(), s.day, s.there);
    }
    Chances {
        hours: hours.iter().map(|(k, d)| (*k, share(d))).collect(),
        years: years.iter().map(|(k, d)| (*k, share(d))).collect(),
    }
}

/// How often each part of the world was worked at `hour`, with the hour before
/// and after it, on each band. A part is any key, such as a square of a map.
/// Every contact counts as a day on the band, also one without a part.
#[must_use]
pub fn chances_at<K: Ord + Copy>(
    samples: &[(Option<K>, Sample)],
    hour: u8,
) -> BTreeMap<(K, Band), Share> {
    let mut active: BTreeMap<Band, BTreeSet<i64>> = BTreeMap::new();
    let mut worked: BTreeMap<(K, Band), BTreeSet<i64>> = BTreeMap::new();
    for (part, s) in samples {
        let slot = s.day * 24 + i64::from(s.hour);
        let Some(near) = (slot - 1..=slot + 1).find(|n| n.rem_euclid(24) == i64::from(hour)) else {
            continue;
        };
        let day = near.div_euclid(24);
        active.entry(s.band).or_default().insert(day);
        if let Some(part) = part {
            worked.entry((*part, s.band)).or_default().insert(day);
        }
    }
    let count = |d: &BTreeSet<i64>| u32::try_from(d.len()).unwrap_or(u32::MAX);
    worked
        .into_iter()
        .map(|((part, band), days)| {
            let share = Share {
                worked: count(&days),
                active: active.get(&band).map_or(0, count),
            };
            ((part, band), share)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(day: i64, hour: u8, band: Band, there: bool) -> Sample {
        Sample {
            day,
            year: 2026,
            hour,
            band,
            there,
        }
    }

    #[test]
    fn each_part_of_the_world_is_counted_against_all_days_of_the_band() {
        let at = |day, hour, band| sample(day, hour, band, false);
        let all = [
            (Some('a'), at(10, 14, Band::M20)),
            (Some('a'), at(10, 13, Band::M20)),
            (Some('b'), at(11, 15, Band::M20)),
            (None, at(12, 14, Band::M20)),
            (Some('b'), at(12, 17, Band::M20)),
            (Some('b'), at(12, 14, Band::M40)),
        ];
        let share = |worked, active| Share { worked, active };
        let found = chances_at(&all, 14);
        assert_eq!(found.len(), 3);
        assert_eq!(found[&('a', Band::M20)], share(1, 3));
        assert_eq!(found[&('b', Band::M20)], share(1, 3));
        assert_eq!(found[&('b', Band::M40)], share(1, 1));
        // Around midnight the day is that of the hour in question.
        let late = [
            (Some('a'), at(10, 23, Band::M20)),
            (Some('a'), at(11, 1, Band::M20)),
        ];
        assert_eq!(chances_at(&late, 0)[&('a', Band::M20)], share(1, 1));
    }

    #[test]
    fn days_are_counted_and_not_contacts() {
        // A contest: a hundred contacts there in one hour of one day.
        let mut all = vec![sample(10, 14, Band::M20, true); 100];
        // Three more days on the band, once with success, an hour later.
        all.push(sample(11, 14, Band::M20, false));
        all.push(sample(12, 15, Band::M20, true));
        all.push(sample(13, 14, Band::M20, false));
        let found = chances(&all);
        let at = |hour| found.hours[&(Band::M20, hour)];
        assert_eq!(
            at(14),
            Share {
                worked: 2,
                active: 4
            }
        );
        assert_eq!(
            at(16),
            Share {
                worked: 1,
                active: 1
            }
        );
        assert!(!found.hours.contains_key(&(Band::M20, 17)));
        assert_eq!(
            found.years[&(2026, Band::M20)],
            Share {
                worked: 2,
                active: 4
            }
        );
    }

    #[test]
    fn an_hour_reaches_over_midnight() {
        let found = chances(&[
            sample(10, 23, Band::M40, true),
            sample(11, 0, Band::M40, false),
        ]);
        // Both are the same night around midnight.
        assert_eq!(
            found.hours[&(Band::M40, 0)],
            Share {
                worked: 1,
                active: 1
            }
        );
        assert_eq!(found.hours[&(Band::M40, 22)].worked, 1);
    }

    #[test]
    fn more_days_make_a_share_surer() {
        let sure = |worked, active| Share { worked, active }.sure();
        assert!(sure(9, 10) > sure(1, 1));
        assert!(sure(1, 1) > sure(1, 4));
        assert!(sure(0, 0).abs() < f64::EPSILON && sure(0, 50) < 0.001);
        assert!(sure(50, 50) < 1.0);
    }

    #[test]
    fn the_season_is_the_same_in_every_year() {
        let today = crate::UtcDate::new(2026, 1, 10).unwrap().julian_day();
        let on = |y, m, d| same_season(crate::UtcDate::new(y, m, d).unwrap().julian_day(), today);
        assert!(on(2025, 12, 1) && on(2026, 2, 20) && on(2015, 1, 10));
        assert!(!on(2025, 7, 1) && !on(2026, 3, 5) && !on(2015, 10, 15));
    }
}
