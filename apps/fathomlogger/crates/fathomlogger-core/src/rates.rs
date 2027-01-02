//! Rate and time readouts for a contest session, counted from the contacts
//! themselves so they agree with a hand count of the log.

use serde::Serialize;

use crate::qso::Qso;
use crate::qtc::QtcSeries;
use crate::time::{UtcDate, UtcTime};

/// Contacts in one UTC hour.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HourCount {
    /// `2026-12-17 19`, the hour the contacts started in.
    pub hour: String,
    pub qsos: u32,
}

/// How the session is going. Dupes count: they were time on the air.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContestRates {
    /// Contacts in the 10 minutes up to now, and in the 60 minutes.
    pub last10: u32,
    pub last60: u32,
    /// Every hour with contacts, oldest first.
    pub by_hour: Vec<HourCount>,
    /// With an off-time rule: minutes between contacts, leaving out every
    /// break of at least the rule's length.
    pub on_minutes: Option<u32>,
    /// Breaks of at least the rule's length.
    pub off_periods: u32,
    /// Times the band differs from the contact before.
    pub band_changes: u32,
}

fn minute_of(date: UtcDate, time: UtcTime) -> i64 {
    date.julian_day() * 24 * 60 + i64::from(time.hour()) * 60 + i64::from(time.minute())
}

/// Rates for `qsos` at `now`. `min_off` is the contest's shortest off
/// period in minutes, when it has one.
pub fn contest_rates(
    qsos: &[Qso],
    qtcs: &[QtcSeries],
    now: (UtcDate, UtcTime),
    min_off: Option<u32>,
) -> ContestRates {
    let mut order: Vec<&Qso> = qsos.iter().collect();
    order.sort_by_key(|q| (q.qso_date, q.time_on));
    let now = minute_of(now.0, now.1);
    let within = |minutes: i64| {
        order
            .iter()
            .filter(|q| {
                let t = minute_of(q.qso_date, q.time_on);
                t <= now && now - t < minutes
            })
            .count() as u32
    };
    let mut by_hour: Vec<HourCount> = Vec::new();
    for q in &order {
        let d = q.qso_date.to_adif();
        let hour = format!(
            "{}-{}-{} {:02}",
            &d[..4],
            &d[4..6],
            &d[6..],
            q.time_on.hour()
        );
        match by_hour.last_mut() {
            Some(last) if last.hour == hour => last.qsos += 1,
            _ => by_hour.push(HourCount { hour, qsos: 1 }),
        }
    }
    let mut on = 0i64;
    let mut off_periods = 0;
    let mut band_changes = 0;
    let series = qtcs.iter().map(|s| minute_of(s.date, s.time));
    let mut busy: Vec<i64> = order
        .iter()
        .map(|q| minute_of(q.qso_date, q.time_on))
        .chain(series)
        .collect();
    busy.sort_unstable();
    for pair in busy.windows(2) {
        let gap = pair[1] - pair[0];
        match min_off {
            Some(off) if gap >= i64::from(off) => off_periods += 1,
            _ => on += gap,
        }
    }
    for pair in order.windows(2) {
        if let (Some(a), Some(b)) = (pair[0].band, pair[1].band) {
            if a != b {
                band_changes += 1;
            }
        }
    }
    ContestRates {
        last10: within(10),
        last60: within(60),
        by_hour,
        on_minutes: min_off.map(|_| on as u32),
        off_periods: if min_off.is_some() { off_periods } else { 0 },
        band_changes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adif_field::AdifField;

    fn q(time: &str, band: &str) -> Qso {
        Qso::from_fields(&[
            AdifField::new("CALL", "K1ABC"),
            AdifField::new("QSO_DATE", "20261217"),
            AdifField::new("TIME_ON", time),
            AdifField::new("BAND", band),
            AdifField::new("MODE", "CW"),
        ])
        .unwrap()
    }

    fn at(time: &str) -> (UtcDate, UtcTime) {
        (
            UtcDate::parse_adif("20261217").unwrap(),
            UtcTime::parse_adif(time).unwrap(),
        )
    }

    /// A fixture small enough to count by hand: 1800 1805 1810 on 20 m, a
    /// 50-minute break, 1900 1902 on 40 m, 1904 on 20 m, 1955 on 20 m.
    fn session() -> Vec<Qso> {
        vec![
            q("190200", "40M"),
            q("180000", "20M"),
            q("180500", "20M"),
            q("181000", "20M"),
            q("190000", "40M"),
            q("190400", "20M"),
            q("195500", "20M"),
        ]
    }

    #[test]
    fn rates_and_hours_agree_with_a_hand_count() {
        let r = contest_rates(&session(), &[], at("195900"), Some(30));
        // 1955 is 4 minutes before 1959; 1904 is 55 minutes before.
        assert_eq!((r.last10, r.last60), (1, 4));
        assert_eq!(
            r.by_hour,
            [
                HourCount {
                    hour: "2026-12-17 18".into(),
                    qsos: 3
                },
                HourCount {
                    hour: "2026-12-17 19".into(),
                    qsos: 4
                },
            ]
        );
        assert_eq!(r.band_changes, 2);
    }

    #[test]
    fn on_time_leaves_out_breaks_of_the_rules_length() {
        // Gaps: 5, 5, 50, 2, 2, 51. With a 30-minute rule: on 14, two breaks.
        let r = contest_rates(&session(), &[], at("195900"), Some(30));
        assert_eq!((r.on_minutes, r.off_periods), (Some(14), 2));
        // With a 60-minute rule nothing is a break.
        let r = contest_rates(&session(), &[], at("195900"), Some(60));
        assert_eq!((r.on_minutes, r.off_periods), (Some(115), 0));
        let r = contest_rates(&session(), &[], at("195900"), None);
        assert_eq!((r.on_minutes, r.off_periods), (None, 0));
        assert_eq!(
            contest_rates(&[], &[], at("195900"), Some(30)).on_minutes,
            Some(0)
        );
    }
}
