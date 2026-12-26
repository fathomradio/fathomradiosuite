//! Which antenna is in use, by the operator's word, and what the kept reports
//! say about two of them. Nothing here switches an antenna or asks anyone.

use std::collections::{BTreeMap, BTreeSet};

use fathomlogger_core::{
    antenna_difference, antenna_pairs, AntennaDifference, AntennaStay, Band, Countries, Heard,
    Signal, SignalPair,
};
use serde::Serialize;

/// Without a sign of life for this long, such as while the computer sleeps,
/// nobody can say which antenna was in use.
const SILENCE_MS: i64 = 5 * 60_000;
/// Antennas used within this time are offered.
pub const NAMES_MS: i64 = 400 * 86_400_000;

/// The antenna in use, goes on while the window is open.
#[derive(Debug, Default)]
pub struct Antenna(Option<AntennaStay>);

impl Antenna {
    /// Say which is in use from now on. Empty is that nobody says.
    pub fn choose(&mut self, name: &str, now_ms: i64) {
        let name: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
        let name = name.trim();
        if self.0.as_ref().is_some_and(|s| s.antenna == name) {
            return self.goes_on(now_ms);
        }
        self.0 = (!name.is_empty()).then(|| AntennaStay {
            antenna: name.into(),
            from_ms: now_ms,
            to_ms: now_ms,
        });
    }

    /// It is still in use. After a silence it counts from now again.
    pub fn goes_on(&mut self, now_ms: i64) {
        if let Some(s) = &mut self.0 {
            if !(0..=SILENCE_MS).contains(&(now_ms - s.to_ms)) {
                s.from_ms = now_ms;
            }
            s.to_ms = now_ms;
        }
    }

    pub fn stay(&self) -> Option<&AntennaStay> {
        self.0.as_ref()
    }
}

/// The reports that came while an antenna was in use and say how strong the
/// operator was. `comment` begins with the signal, as `reception.rs` writes it.
pub fn signals(heard: &[Heard], stays: &[AntennaStay]) -> Vec<Signal> {
    heard
        .iter()
        .filter_map(|h| {
            let stay = stays.iter().find(|s| s.covers(h.last_ms))?;
            Some(Signal {
                call: h.call.as_str().to_string(),
                reporter: h.reporter.clone(),
                band: h.band()?,
                mode: h.mode.as_ref()?.as_adif().to_string(),
                at_ms: h.last_ms,
                db: crate::reception::strength(&h.comment)?,
                antenna: stay.antenna.clone(),
            })
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Compared {
    pub band: String,
    /// Where the stations are, or none for all of them.
    pub continent: Option<String>,
    pub stations: usize,
    pub pairs: usize,
    pub median: f64,
    pub low: f64,
    pub high: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AntennasView {
    /// The one in use, or none when nobody says.
    pub current: Option<String>,
    /// Those used before, the last first, with their number of reports.
    pub known: Vec<(String, usize)>,
    pub rows: Vec<Compared>,
}

/// Every band, and below it each continent when there is more than one.
pub fn compare(
    signals: &[Signal],
    first: &str,
    second: &str,
    countries: Option<&Countries>,
) -> Vec<Compared> {
    let mut by: BTreeMap<Band, Vec<(Option<String>, SignalPair)>> = BTreeMap::new();
    for pair in antenna_pairs(signals, first, second) {
        let place = fathomlogger_core::Callsign::parse(&pair.reporter)
            .ok()
            .and_then(|c| Some(countries?.place(&c)?.continent.to_string()));
        by.entry(pair.band).or_default().push((place, pair));
    }
    let row = |band: Band, continent, d: AntennaDifference| Compared {
        band: band.as_adif().into(),
        continent,
        stations: d.stations,
        pairs: d.pairs,
        median: d.median,
        low: d.low,
        high: d.high,
    };
    let mut rows = Vec::new();
    for (band, pairs) in by {
        let all = antenna_difference(pairs.iter().map(|(_, p)| p));
        rows.extend(all.map(|d| row(band, None, d)));
        let places: BTreeSet<_> = pairs.iter().filter_map(|(c, _)| c.clone()).collect();
        if places.len() < 2 {
            continue;
        }
        for place in places {
            let there = pairs.iter().filter(|(c, _)| c.as_ref() == Some(&place));
            let d = antenna_difference(there.map(|(_, p)| p));
            rows.extend(d.map(|d| row(band, Some(place), d)));
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathomlogger_core::{Callsign, Mode};

    const MINUTE: i64 = 60_000;

    #[test]
    fn an_antenna_goes_on_until_another_is_chosen_or_nobody_is_there() {
        let mut antenna = Antenna::default();
        antenna.goes_on(1);
        assert_eq!(antenna.stay(), None);
        antenna.choose("  Beam\n", 0);
        antenna.goes_on(MINUTE);
        antenna.choose("Beam", 2 * MINUTE);
        let stay = antenna.stay().unwrap();
        assert_eq!(
            (stay.antenna.as_str(), stay.from_ms, stay.to_ms),
            ("Beam", 0, 2 * MINUTE)
        );
        // The computer slept.
        antenna.goes_on(60 * MINUTE);
        assert_eq!(antenna.stay().unwrap().from_ms, 60 * MINUTE);
        antenna.choose("Wire", 61 * MINUTE);
        assert_eq!(antenna.stay().unwrap().from_ms, 61 * MINUTE);
        antenna.choose(" ", 62 * MINUTE);
        assert_eq!(antenna.stay(), None);
    }

    #[test]
    fn reports_belong_to_the_antenna_of_their_time() {
        let stay = |antenna: &str, from_ms, to_ms| AntennaStay {
            antenna: antenna.into(),
            from_ms,
            to_ms,
        };
        let stays = [
            stay("Wire", 10 * MINUTE, 20 * MINUTE),
            stay("Beam", 0, 10 * MINUTE),
        ];
        let heard = |minute: i64, comment: &str| Heard {
            source: "PSK Reporter".into(),
            reporter: "K1ABC".into(),
            call: Callsign::parse("N0CALL").unwrap(),
            freq_hz: 14_075_000,
            mode: Some(Mode::parse("FT8")),
            comment: comment.into(),
            first_ms: minute * MINUTE,
            last_ms: minute * MINUTE,
        };
        let all = [
            heard(5, "-4 dB, heard in FN42"),
            heard(15, "-10 dB"),
            heard(25, "-1 dB"),
            heard(6, "heard in FN42"),
        ];
        let found = signals(&all, &stays);
        let short: Vec<_> = found.iter().map(|s| (s.antenna.as_str(), s.db)).collect();
        assert_eq!(short, [("Beam", -4), ("Wire", -10)]);
        let rows = compare(&found, "Beam", "Wire", None);
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].median, rows[0].continent.as_ref()), (6.0, None));
    }

    #[test]
    fn continents_stand_apart_only_when_there_are_several() {
        let countries = Countries::parse(
            "K,United States,291,NA,5,8,37.60,91.87,5.0,K N W;\n\
             DL,Germany,230,EU,14,28,51.00,-10.00,-1.0,DL;\n",
        )
        .unwrap();
        let signal = |reporter: &str, antenna: &str, db| Signal {
            call: "N0CALL".into(),
            reporter: reporter.into(),
            band: Band::M20,
            mode: "FT8".into(),
            at_ms: 0,
            db,
            antenna: antenna.into(),
        };
        let mut all = vec![signal("K1ABC", "Beam", 0), signal("K1ABC", "Wire", 4)];
        let rows = |all: &[Signal]| {
            compare(all, "Beam", "Wire", Some(&countries))
                .into_iter()
                .map(|r| (r.continent, r.stations, r.median))
                .collect::<Vec<_>>()
        };
        assert_eq!(rows(&all), [(None, 1, -4.0)]);
        all.push(signal("DL/N0CALL", "Beam", 9));
        all.push(signal("DL/N0CALL", "Wire", 1));
        assert_eq!(
            rows(&all),
            [
                (None, 2, 2.0),
                (Some("EU".into()), 1, 8.0),
                (Some("NA".into()), 1, -4.0)
            ]
        );
    }
}
