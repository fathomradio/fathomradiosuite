//! Activations as the log has them: one for each own park or summit, UTC day
//! and station call.

use std::collections::{BTreeMap, BTreeSet};

use fathomlogger_core::{Qso, UtcDate, UtcTime};

/// Which activation a contact belongs to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct OutingKey {
    pub date: UtcDate,
    /// `US-9998` or `W1/XX-001`.
    pub reference: String,
    /// The call on the air, or empty when the contacts do not say.
    pub call: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outing {
    pub key: OutingKey,
    pub summit: bool,
    pub contacts: usize,
    /// Without repeats of one station on the same band and mode. A station
    /// that moved to another park or summit counts again.
    pub counted: usize,
    /// Different calls.
    pub stations: usize,
    /// Counted contacts with stations that were at a park or summit too.
    pub both: usize,
    pub bands: Vec<String>,
    pub modes: Vec<String>,
    pub first: UtcTime,
    pub last: UtcTime,
    /// The most counted contacts in 60 minutes.
    pub best_hour: usize,
    /// When each counted contact began, the first one first.
    pub times: Vec<UtcTime>,
}

/// The own parks or summit of a contact, and those of the other station.
/// Nothing for a record whose references cannot be read.
fn places(qso: &Qso) -> Option<(Vec<String>, String, bool)> {
    let activity = qso.activity().ok()?;
    let joined = |refs: Vec<String>| refs.join(",");
    if let Some(pota) = activity.pota {
        let mine: BTreeSet<String> = pota.my_parks.iter().map(|p| p.to_string()).collect();
        if !mine.is_empty() {
            let theirs = pota.their_parks.iter().map(|p| p.to_string()).collect();
            return Some((mine.into_iter().collect(), joined(theirs), false));
        }
    }
    let sota = activity.sota?;
    let mine = sota.my_summit?;
    let theirs = sota.their_summit.map(|s| s.to_string());
    Some((vec![mine.to_string()], theirs.unwrap_or_default(), true))
}

fn call_of(qso: &Qso) -> String {
    let call = qso.station_call.as_ref();
    call.map(|c| c.as_str().to_string()).unwrap_or_default()
}

/// Whether the contact is part of this activation.
pub fn in_outing(qso: &Qso, key: &OutingKey) -> bool {
    qso.qso_date == key.date
        && call_of(qso) == key.call
        && places(qso).is_some_and(|(mine, ..)| mine.contains(&key.reference))
}

fn minutes(time: UtcTime) -> u32 {
    let text = time.to_adif();
    let part = |at: usize| text[at..at + 2].parse::<u32>().unwrap_or(0);
    part(0) * 60 + part(2)
}

/// Every activation, the newest first.
pub fn outings<'a>(qsos: impl IntoIterator<Item = &'a Qso>) -> Vec<Outing> {
    // Whether it is a summit, and each contact with the other station's places.
    type Found<'a> = (bool, Vec<(&'a Qso, String)>);
    let mut found: BTreeMap<OutingKey, Found> = BTreeMap::new();
    for qso in qsos {
        let Some((mine, theirs, summit)) = places(qso) else {
            continue;
        };
        for reference in mine {
            let key = OutingKey {
                date: qso.qso_date,
                reference,
                call: call_of(qso),
            };
            let of = found.entry(key).or_insert_with(|| (summit, Vec::new()));
            of.1.push((qso, theirs.clone()));
        }
    }
    let all = found.into_iter().rev();
    all.map(|(key, (summit, mut contacts))| {
        contacts.sort_by_key(|(q, _)| (q.time_on, q.id.map(|id| id.0)));
        let mut seen = BTreeSet::new();
        let (mut bands, mut modes) = (BTreeSet::new(), BTreeSet::new());
        let (mut times, mut both) = (Vec::new(), 0);
        for (qso, theirs) in &contacts {
            let band = qso.band.map(|b| b.as_adif());
            let mode = qso.mode.as_ref().map(|m| m.as_adif().to_string());
            bands.extend(qso.band);
            modes.extend(mode.clone());
            if seen.insert((qso.call.as_str(), band, mode, theirs.as_str())) {
                times.push(qso.time_on);
                both += usize::from(!theirs.is_empty());
            }
        }
        let at: Vec<u32> = times.iter().map(|t| minutes(*t)).collect();
        let hour = |from: &u32| at.iter().filter(|t| (*from..from + 60).contains(t)).count();
        let calls: BTreeSet<&str> = contacts.iter().map(|(q, _)| q.call.as_str()).collect();
        Outing {
            summit,
            contacts: contacts.len(),
            counted: times.len(),
            stations: calls.len(),
            both,
            bands: bands.iter().map(|b| b.as_adif().to_string()).collect(),
            modes: modes.into_iter().collect(),
            first: contacts[0].0.time_on,
            last: contacts[contacts.len() - 1].0.time_on,
            best_hour: at.iter().map(hour).max().unwrap_or(0),
            times,
            key,
        }
    })
    .collect()
}

/// The contacts of one activation for a file of its own, with only its
/// reference as the own one, and what is not right about them.
pub fn outing_contacts(qsos: &[Qso], key: &OutingKey) -> (Vec<Qso>, Vec<String>) {
    let mut file: Vec<Qso> = qsos.iter().filter(|q| in_outing(q, key)).cloned().collect();
    file.sort_by_key(|q| (q.time_on, q.id.map(|id| id.0)));
    let mut problems = Vec::new();
    if key.call.is_empty() {
        problems.push("the contacts do not name your station call".to_string());
    }
    let mut lacks = |what: &str, missing: &dyn Fn(&Qso) -> bool| {
        let of: Vec<&str> = file
            .iter()
            .filter(|q| missing(q))
            .map(|q| q.call.as_str())
            .collect();
        if !of.is_empty() {
            problems.push(format!("no {what}: {}", of.join(", ")));
        }
    };
    lacks("band", &|q| q.band.is_none());
    lacks("mode", &|q| q.mode.is_none());
    if let Some(of) = outings(&file).iter().find(|o| o.key == *key) {
        let again = of.contacts - of.counted;
        if again > 0 {
            problems.push(format!(
                "{again} with a station already logged on that band and mode"
            ));
        }
    }
    for qso in &mut file {
        qso.my_sig_info = Some(key.reference.clone());
    }
    (file, problems)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathomlogger_core::{Band, Callsign, Mode};

    fn qso(call: &str, band: Band, time: &str, mine: &str, theirs: &str) -> Qso {
        let mut qso = Qso::new(
            Callsign::parse(call).unwrap(),
            UtcDate::parse_adif("20261217").unwrap(),
            UtcTime::parse_adif(time).unwrap(),
        );
        qso.station_call = Some(Callsign::parse("N0CALL").unwrap());
        qso.band = Some(band);
        qso.mode = Some(Mode::Cw);
        let sig = |r: &str| if r.contains('/') { "SOTA" } else { "POTA" }.to_string();
        if !mine.is_empty() {
            qso.my_sig = Some(sig(mine));
            qso.my_sig_info = Some(mine.into());
        }
        if !theirs.is_empty() {
            qso.sig = Some(sig(theirs));
            qso.sig_info = Some(theirs.into());
        }
        qso
    }

    #[test]
    fn each_park_day_and_call_is_an_activation() {
        let two = "US-9998,US-9999";
        let mut other = qso("K1ABC", Band::M20, "1200", "US-9998", "");
        other.station_call = Some(Callsign::parse("N0CALL/P").unwrap());
        let mut next = qso("K1ABC", Band::M20, "0001", "US-9998", "");
        next.qso_date = UtcDate::parse_adif("20261218").unwrap();
        let log = [
            qso("K1ABC", Band::M20, "1210", two, ""),
            qso("K1ABC", Band::M20, "1215", two, ""),
            qso("K1ABC", Band::M40, "1309", two, ""),
            qso("K1ABD", Band::M20, "1200", two, "US-9997"),
            // The same station from its next park.
            qso("K1ABD", Band::M20, "1400", two, "US-9996"),
            other,
            next,
            qso("K1AMXT", Band::M20, "1200", "W1/XX-001", ""),
            qso("K1AMXT", Band::M20, "1200", "", "US-9998"),
        ];
        let all = outings(&log);
        let names: Vec<_> = all
            .iter()
            .map(|o| {
                let k = &o.key;
                (k.date.to_adif(), k.reference.as_str(), k.call.as_str())
            })
            .collect();
        assert_eq!(
            names,
            [
                ("20261218".into(), "US-9998", "N0CALL"),
                ("20261217".into(), "W1/XX-001", "N0CALL"),
                ("20261217".into(), "US-9999", "N0CALL"),
                ("20261217".into(), "US-9998", "N0CALL/P"),
                ("20261217".into(), "US-9998", "N0CALL"),
            ]
        );
        let main = &all[4];
        assert_eq!((main.contacts, main.counted, main.stations), (5, 4, 2));
        assert_eq!((main.both, main.best_hour), (2, 2));
        assert_eq!((main.bands.len(), main.modes.len()), (2, 1));
        assert_eq!(main.first.to_adif()[..4], *"1200");
        assert_eq!(main.last.to_adif()[..4], *"1400");
        assert!(all[1].summit && !main.summit);
    }

    #[test]
    fn a_file_has_one_park_and_says_what_is_not_right() {
        let mut bare = qso("K1ABD", Band::M20, "1230", "US-9998,US-9999", "");
        bare.mode = None;
        let log = [
            qso("K1ABC", Band::M20, "1210", "US-9998,US-9999", ""),
            qso("K1ABC", Band::M20, "1215", "US-9998", ""),
            bare,
        ];
        let key = outings(&log)[1].key.clone();
        assert_eq!(key.reference, "US-9998");
        let (file, problems) = outing_contacts(&log, &key);
        assert_eq!(file.len(), 3);
        assert!(file
            .iter()
            .all(|q| q.my_sig_info.as_deref() == Some("US-9998")));
        assert_eq!(
            problems,
            [
                "no mode: K1ABD",
                "1 with a station already logged on that band and mode"
            ]
        );
    }
}
