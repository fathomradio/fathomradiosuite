//! Which band to try for a place, from the operator's own log and from the
//! reports that are kept. Nobody is asked, and nothing is a forecast.

use std::collections::{BTreeMap, BTreeSet};

use fathomlogger_core::{
    chances, chances_at, own_grid, same_season, Band, Callsign, Countries, Grid, Heard, Qso,
    Sample, Share, UtcDate,
};
use serde::Serialize;

/// Contacts made farther from home than this say little about home.
const HOME_KM: f64 = 500.0;
/// How far from the middle of a typed grid still counts as there.
const NEAR_KM: f64 = 1_000.0;
/// What was heard within this time is about now.
pub const LATELY_MS: i64 = 24 * 3_600_000;
const HOUR_MS: i64 = 3_600_000;

const CONTINENTS: [(&str, &str); 7] = [
    ("AF", "Africa"),
    ("AN", "Antarctica"),
    ("AS", "Asia"),
    ("EU", "Europe"),
    ("NA", "North America"),
    ("OC", "Oceania"),
    ("SA", "South America"),
];
/// Ways a contact goes that say nothing about the band.
const OTHER_WAYS: [&str; 6] = ["SAT", "EME", "RPT", "ECH", "IRL", "INTERNET"];

/// The place that was asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum To {
    Entity(u16, String),
    Continent(&'static str, &'static str),
    Around(Grid),
}

impl To {
    /// A continent such as `EU`, a grid, a prefix or name of an entity, or a
    /// callsign.
    pub fn read(text: &str, countries: Option<&Countries>) -> Result<Self, String> {
        let text = text.trim().to_uppercase();
        if text.is_empty() {
            return Err("Type a call, a country, a continent such as EU, or a grid".into());
        }
        let continent = |(code, name): &&(&str, &str)| text == *code || text == name.to_uppercase();
        if let Some((code, name)) = CONTINENTS.iter().find(continent) {
            return Ok(Self::Continent(code, name));
        }
        if let Ok(grid) = Grid::parse(&text) {
            return Ok(Self::Around(grid));
        }
        let countries = countries
            .filter(|c| c.has_numbers())
            .ok_or("Load a country file in Settings to look for a country or a call")?;
        let entities = countries.entities();
        let by = |fits: &dyn Fn(&str, &str) -> bool| {
            entities
                .iter()
                .find(|(_, prefix, name)| fits(&prefix.to_uppercase(), &name.to_uppercase()))
                .map(|(number, _, name)| Self::Entity(*number, (*name).to_string()))
        };
        by(&|prefix, name| prefix == text || name == text)
            .or_else(|| {
                let place = countries.place(&Callsign::parse(&text).ok()?)?;
                Some(Self::Entity(place.number?, place.entity))
            })
            .or_else(|| by(&|_, name| text.len() > 2 && name.starts_with(&text)))
            .ok_or_else(|| format!("{text} is no place that the country file knows"))
    }

    fn name(&self) -> String {
        match self {
            Self::Entity(_, name) => name.clone(),
            Self::Continent(_, name) => (*name).into(),
            Self::Around(grid) => format!("{NEAR_KM:.0} km around {}", grid.as_str()),
        }
    }

    /// `None` when the log does not say where the other station was.
    fn has(&self, qso: &Qso) -> Option<bool> {
        match self {
            Self::Entity(number, _) => qso.dxcc.map(|d| d == *number),
            Self::Continent(code, _) => qso
                .adif_value("CONT")
                .map(|c| c.trim().eq_ignore_ascii_case(code)),
            Self::Around(grid) => qso.grid.as_ref().map(|g| g.km_to(grid) <= NEAR_KM),
        }
    }

    fn has_station(&self, call: &str, grid: Option<&Grid>, countries: Option<&Countries>) -> bool {
        if let Self::Around(at) = self {
            return grid.is_some_and(|g| g.km_to(at) <= NEAR_KM);
        }
        let place = Callsign::parse(call)
            .ok()
            .and_then(|c| countries?.place(&c));
        place.is_some_and(|place| match self {
            Self::Entity(number, _) => place.number == Some(*number),
            Self::Continent(code, _) => place.continent == *code,
            Self::Around(_) => false,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Days {
    worked: u32,
    active: u32,
}

impl From<Share> for Days {
    fn from(share: Share) -> Self {
        Self {
            worked: share.worked,
            active: share.active,
        }
    }
}

/// One band, the best for this hour first.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BandRow {
    band: String,
    /// For each UTC hour.
    hours: Vec<Days>,
    /// How much of the days can be counted on at this hour, 0 to 1.
    sure: f64,
    /// Stations there that reported hearing the operator in the last 24 hours,
    /// and minutes since the newest.
    heard_me: usize,
    heard_me_min: Option<i64>,
    /// Stations there that own receivers heard in the last 24 hours.
    heard_here: usize,
    heard_here_min: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct YearRow {
    year: i32,
    bands: BTreeMap<String, Days>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ChancesView {
    place: String,
    /// The UTC hour that the order is for.
    hour: u8,
    bands: Vec<BandRow>,
    /// The newest first.
    years: Vec<YearRow>,
    /// Contacts that were counted, and those among them with the place.
    counted: usize,
    there: usize,
    /// Left out: made far from home, or without a place in the log.
    away: usize,
    unplaced: usize,
}

/// What the log and the kept reports say.
pub struct Known<'a> {
    pub contacts: &'a [Qso],
    /// Of the last 24 hours. Reports of the operator, and what was heard here.
    pub heard: &'a [Heard],
    pub own: &'a [String],
    pub home: Option<Grid>,
    pub countries: Option<&'a Countries>,
}

/// The moment that is asked about.
#[derive(Clone, Copy)]
pub struct Now {
    pub ms: i64,
    pub date: UtcDate,
    pub hour: u8,
}

fn sample(qso: &Qso, band: Band, there: bool) -> Sample {
    Sample {
        day: qso.qso_date.julian_day(),
        year: qso.qso_date.year(),
        hour: qso.time_on.hour(),
        band,
        there,
    }
}

/// The contacts that say something about the bands from home, and how many
/// were left out because they were made far from it.
fn usable<'a>(known: &Known<'a>, season: bool, now: Now) -> (Vec<(&'a Qso, Band)>, usize) {
    let today = now.date.julian_day();
    let (mut found, mut away) = (Vec::new(), 0);
    for qso in known.contacts {
        let Some(band) = qso.band.or_else(|| qso.freq_hz.and_then(Band::from_hz)) else {
            continue;
        };
        let way = qso.adif_value("PROP_MODE").map_or("", str::trim);
        if OTHER_WAYS.iter().any(|w| way.eq_ignore_ascii_case(w))
            || (season && !same_season(qso.qso_date.julian_day(), today))
        {
            continue;
        }
        let here = own_grid(qso).and_then(|g| Grid::parse(&g).ok());
        if let (Some(home), Some(here)) = (&known.home, &here) {
            if home.km_to(here) > HOME_KM {
                away += 1;
                continue;
            }
        }
        found.push((qso, band));
    }
    (found, away)
}

/// Squares of the map, as wide and as high as this in degrees.
const SQUARE: (f64, f64) = (10.0, 5.0);

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SquareBand {
    band: String,
    worked: u32,
    active: u32,
    sure: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Square {
    west: i32,
    south: i32,
    bands: Vec<SquareBand>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ChanceMap {
    hour: u8,
    squares: Vec<Square>,
    /// Contacts counted at any hour, and those among them that stand at the
    /// place the country file gives for their entity.
    counted: usize,
    rough: usize,
}

/// How often each square of the world was worked at this hour of the day.
pub fn map(known: &Known<'_>, season: bool, now: Now) -> ChanceMap {
    let mut rough = 0;
    let (usable, _) = usable(known, season, now);
    let samples: Vec<_> = usable
        .into_iter()
        .map(|(qso, band)| {
            let grid = qso.grid.as_ref().map(Grid::centre);
            let place = || {
                let at = known.countries?.place(&qso.call)?;
                // The record may say that the station was elsewhere.
                let same = qso.dxcc.is_none() || qso.dxcc == at.number;
                (same && !qso.in_no_entity()).then_some((at.lat, at.lon))
            };
            let at = grid.or_else(|| place().inspect(|_| rough += 1));
            let square = at.map(|(lat, lon)| {
                let edge = |of: f64, size: f64| ((of / size).floor() * size) as i32;
                (edge(lon, SQUARE.0), edge(lat, SQUARE.1))
            });
            (square, sample(qso, band, false))
        })
        .collect();
    let mut squares: BTreeMap<(i32, i32), Vec<SquareBand>> = BTreeMap::new();
    for ((square, band), share) in chances_at(&samples, now.hour) {
        squares.entry(square).or_default().push(SquareBand {
            band: band.as_adif().into(),
            worked: share.worked,
            active: share.active,
            sure: share.sure(),
        });
    }
    ChanceMap {
        hour: now.hour,
        squares: squares
            .into_iter()
            .map(|((west, south), bands)| Square { west, south, bands })
            .collect(),
        counted: samples.len(),
        rough,
    }
}

pub fn look(to: &To, known: &Known<'_>, season: bool, now: Now) -> ChancesView {
    let (usable, away) = usable(known, season, now);
    let mut unplaced = 0;
    let mut samples = Vec::new();
    for (qso, band) in usable {
        let there = to.has(qso);
        unplaced += usize::from(there.is_none());
        samples.push(sample(qso, band, there == Some(true)));
    }
    let found = chances(&samples);

    // The band, who it was and when.
    let mut me: BTreeMap<Band, (BTreeSet<&str>, i64)> = BTreeMap::new();
    let mut here = me.clone();
    for heard in known.heard {
        let Some(band) = heard.band() else { continue };
        let at = crate::reception::heard_where(heard).and_then(|w| Grid::parse(&w.grid).ok());
        let own = known.own.iter().any(|c| c == heard.call.as_str());
        let (list, call) = if own {
            (&mut me, heard.reporter.as_str())
        } else if heard.source == "suite" {
            (&mut here, heard.call.as_str())
        } else {
            continue;
        };
        if to.has_station(call, at.as_ref(), known.countries) {
            let entry = list.entry(band).or_default();
            entry.0.insert(call);
            entry.1 = entry.1.max(heard.last_ms);
        }
    }
    let minutes = |at: i64| (now.ms - at).max(0) / 60_000;

    let mut bands: BTreeSet<Band> = found
        .hours
        .iter()
        .filter(|(_, share)| share.worked > 0)
        .map(|((band, _), _)| *band)
        .collect();
    bands.extend(me.keys().chain(here.keys()));
    let mut rows: Vec<BandRow> = bands
        .into_iter()
        .map(|band| {
            let at = |hour| found.hours.get(&(band, hour)).copied().unwrap_or_default();
            let (me, here) = (me.get(&band), here.get(&band));
            BandRow {
                band: band.as_adif().into(),
                hours: (0..24).map(|h| at(h).into()).collect(),
                sure: at(now.hour).sure(),
                heard_me: me.map_or(0, |m| m.0.len()),
                heard_me_min: me.map(|m| minutes(m.1)),
                heard_here: here.map_or(0, |h| h.0.len()),
                heard_here_min: here.map(|h| minutes(h.1)),
            }
        })
        .collect();
    // Being heard there within the hour counts more than any earlier year.
    let fresh = |r: &BandRow| r.heard_me_min.is_some_and(|m| m * 60_000 <= HOUR_MS);
    rows.sort_by(|a, b| {
        fresh(b)
            .cmp(&fresh(a))
            .then(b.sure.total_cmp(&a.sure))
            .then(b.heard_here.cmp(&a.heard_here))
    });

    let mut years: BTreeMap<i32, BTreeMap<String, Days>> = BTreeMap::new();
    for ((year, band), share) in found.years {
        let bands = years.entry(year).or_default();
        bands.insert(band.as_adif().into(), share.into());
    }
    ChancesView {
        place: to.name(),
        hour: now.hour,
        bands: rows,
        years: years
            .into_iter()
            .rev()
            .map(|(year, bands)| YearRow { year, bands })
            .collect(),
        counted: samples.len(),
        there: samples.iter().filter(|s| s.there).count(),
        away,
        unplaced,
    }
}

#[cfg(test)]
mod tests {
    use fathomlogger_core::{Mode, UtcTime};

    use super::*;

    const CTY: &str = "K,United States,291,NA,5,8,37.53,91.67,5.0,AA K N W;\n\
                       JA,Japan,339,AS,25,45,36.40,-138.38,-9.0,JA JE JF;\n";

    fn countries() -> Countries {
        Countries::parse(CTY).unwrap()
    }

    fn qso(date: &str, time: &str, band: Band, dxcc: Option<u16>) -> Qso {
        let mut qso = Qso::new(
            Callsign::parse("N0CALL").unwrap(),
            UtcDate::parse_adif(date).unwrap(),
            UtcTime::parse_adif(time).unwrap(),
        );
        qso.band = Some(band);
        qso.dxcc = dxcc;
        qso
    }

    fn now() -> Now {
        Now {
            ms: 1_798_286_400_000,
            date: UtcDate::parse_adif("20261226").unwrap(),
            hour: 12,
        }
    }

    fn known<'a>(contacts: &'a [Qso], heard: &'a [Heard], own: &'a [String]) -> Known<'a> {
        Known {
            contacts,
            heard,
            own,
            home: Grid::parse("FN31").ok(),
            countries: None,
        }
    }

    #[test]
    fn the_map_has_a_square_for_each_part_worked_at_this_hour() {
        let countries = countries();
        let grid = |mut q: Qso, grid: &str| {
            q.grid = Grid::parse(grid).ok();
            q
        };
        let mut japan = qso("20261225", "1200", Band::M20, None);
        japan.call = Callsign::parse("JA1ABC").unwrap();
        let mut elsewhere = japan.clone();
        elsewhere.dxcc = Some(1);
        let contacts = [
            grid(qso("20261226", "1210", Band::M20, None), "FN42"),
            grid(qso("20261226", "1100", Band::M40, None), "FN42"),
            // At another hour, and at another time of the year.
            grid(qso("20261226", "2000", Band::M10, None), "FN42"),
            grid(qso("20260626", "1200", Band::M10, None), "FN42"),
            japan,
            elsewhere,
        ];
        let known = Known {
            countries: Some(&countries),
            ..known(&contacts, &[], &[])
        };
        let found = map(&known, true, now());
        let short: Vec<_> = found
            .squares
            .iter()
            .map(|s| (s.west, s.south, s.bands.len()))
            .collect();
        // FN42 is from 72 to 70 degrees west, and Japan stands at one point.
        assert_eq!(short, [(-80, 40, 2), (130, 35, 1)]);
        let japan = &found.squares[1].bands[0];
        assert_eq!((japan.worked, japan.active), (1, 2));
        assert_eq!((found.counted, found.rough), (5, 1));
    }

    #[test]
    fn a_place_is_typed_in_several_ways() {
        let c = countries();
        let read = |text: &str| To::read(text, Some(&c));
        assert_eq!(read(" eu ").unwrap(), To::Continent("EU", "Europe"));
        assert!(matches!(read("fn42").unwrap(), To::Around(_)));
        for text in ["JA", "japan", "jap", "JA1ABC"] {
            assert_eq!(
                read(text).unwrap(),
                To::Entity(339, "Japan".into()),
                "{text}"
            );
        }
        assert!(read("").is_err() && read("nowhere at all").is_err());
        assert!(To::read("JA", None).unwrap_err().contains("country file"));
        assert!(To::read("EU", None).is_ok());
    }

    #[test]
    fn the_band_that_worked_most_often_at_this_hour_is_first() {
        let mut log = Vec::new();
        for day in 1..=9 {
            // 20 m: Japan on 6 of 9 days. 15 m: on 1 of 9, although used more.
            let there = if day <= 6 { 339 } else { 291 };
            log.push(qso(
                &format!("2025120{day}"),
                "1210",
                Band::M20,
                Some(there),
            ));
            let there = if day == 1 { 339 } else { 291 };
            for minute in 10..40 {
                let time = format!("12{minute}");
                log.push(qso(&format!("2025120{day}"), &time, Band::M15, Some(there)));
            }
            // In summer, 10 m was sure.
            log.push(qso(&format!("2025060{day}"), "1210", Band::M10, Some(339)));
        }
        let mut far = qso("20251220", "1200", Band::M20, Some(339));
        far.set_adif_value("MY_GRIDSQUARE", Some("JO22"));
        let mut moon = qso("20251220", "1200", Band::M2, Some(339));
        moon.set_adif_value("PROP_MODE", Some("EME"));
        log.extend([far, moon, qso("20251221", "1200", Band::M20, None)]);
        let japan = To::Entity(339, "Japan".into());

        let winter = look(&japan, &known(&log, &[], &[]), true, now());
        let names = |v: &ChancesView| v.bands.iter().map(|b| b.band.clone()).collect::<Vec<_>>();
        assert_eq!(names(&winter), ["20M", "15M"]);
        let best = winter.bands[0].hours[12];
        assert_eq!((best.worked, best.active), (6, 10));
        assert_eq!((winter.away, winter.unplaced), (1, 1));
        let year = look(&japan, &known(&log, &[], &[]), false, now());
        assert_eq!(names(&year)[0], "10M");
        assert_eq!(year.years[0].year, 2025);
        assert_eq!(year.years[0].bands["10M"].worked, 9);
    }

    #[test]
    fn being_heard_there_now_comes_first() {
        let heard = |call: &str, reporter: &str, source: &str, hz, minutes: i64| Heard {
            source: source.into(),
            reporter: reporter.into(),
            call: Callsign::parse(call).unwrap(),
            freq_hz: hz,
            mode: Some(Mode::Cw),
            comment: format!(
                "-12 dB, heard in {}",
                if reporter == "JA1ABC" { "PM95" } else { "FN42" }
            ),
            first_ms: now().ms - minutes * 60_000,
            last_ms: now().ms - minutes * 60_000,
        };
        let reports = [
            heard("K1ABC", "JA1ABC", "PSK Reporter", 28_025_000, 20),
            heard("K1ABC", "W1AMXY", "PSK Reporter", 7_025_000, 5),
            heard("JA1ABC", "fathomcw", "suite", 21_025_000, 90),
            heard("JA1ABC", "W1AMXY", "cluster", 3_525_000, 1),
        ];
        let log = [qso("20251220", "1200", Band::M20, Some(339))];
        let (own, countries) = (["K1ABC".to_string()], countries());
        let known = Known {
            countries: Some(&countries),
            ..known(&log, &reports, &own)
        };
        let found = look(&To::Entity(339, "Japan".into()), &known, true, now());
        let order: Vec<_> = found.bands.iter().map(|b| b.band.as_str()).collect();
        assert_eq!(order, ["10M", "20M", "15M"]);
        assert_eq!(found.bands[0].heard_me_min, Some(20));
        assert_eq!(found.bands[2].heard_here, 1);
        let grid = To::Around(Grid::parse("PM95").unwrap());
        assert_eq!(look(&grid, &known, true, now()).bands[0].band, "10M");
    }
}
