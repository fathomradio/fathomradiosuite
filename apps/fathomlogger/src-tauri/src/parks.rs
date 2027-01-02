//! Stations on the air from parks now, and the ones planned, from Parks on
//! the Air. Off until the operator turns it on.
//!
//! Both lists are public and are asked for whole, so nothing about the
//! operator or the log is sent. A spot is taken in once: one the operator
//! cleared stays away until the site has a newer report.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

use fathomlogger_core::{
    Activation, Band, Callsign, Grid, Mode, ParkRef, Program, UtcDate, UtcTime,
};
use fathomlogger_spots::{Spot, SpotSource};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ureq::Agent;

use crate::services::{agent, read_up_to, said};

const SPOTS: &str = "https://api.pota.app/spot/activator";
const PLANNED: &str = "https://api.pota.app/activation";
pub const EVERY_MS: i64 = 120_000;
const PLANNED_EVERY_MS: i64 = 3_600_000;
/// 1970-01-01 as a Julian day.
pub(crate) const EPOCH_DAY: i64 = 2_440_588;
const LARGEST: u64 = 8 << 20;
/// Plans that start later than this are left out.
const AHEAD_MS: i64 = 7 * 86_400_000;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reported {
    spot_id: i64,
    activator: String,
    /// In kHz.
    frequency: String,
    #[serde(default)]
    mode: Option<String>,
    reference: String,
    spot_time: String,
    #[serde(default)]
    spotter: Option<String>,
    #[serde(default)]
    comments: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    location_desc: Option<String>,
    #[serde(default)]
    grid6: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Plan {
    activator: String,
    reference: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    location_desc: Option<String>,
    start_date: String,
    start_time: String,
    end_date: String,
    end_time: String,
    #[serde(default)]
    frequencies: Option<String>,
    #[serde(default)]
    comments: Option<String>,
}

/// A visit to a park that an activator announced.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Planned {
    pub call: String,
    pub reference: String,
    pub name: String,
    /// `US-CT`.
    pub area: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub frequencies: String,
    pub comment: String,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParksView {
    pub on: bool,
    /// When the spots last came, or 0.
    pub fetched_ms: i64,
    pub problem: String,
    pub planned: Vec<Planned>,
}

/// What one answer adds to the spot list.
#[derive(Debug, Default)]
pub struct Update {
    pub fresh: Vec<Spot>,
    /// Calls that are on the air now. Any other has stopped.
    pub active: HashSet<String>,
    /// The name and grid of each park.
    pub places: HashMap<String, (String, Option<String>)>,
}

#[derive(Default)]
struct State {
    seen: HashSet<i64>,
    fetched_ms: i64,
    planned_ms: i64,
    planned: Vec<Planned>,
    problem: String,
}

#[derive(Default)]
pub struct Parks {
    on: AtomicBool,
    state: Mutex<State>,
}

impl Parks {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn is_on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    /// Turning it off forgets what came, so turning it on starts anew.
    pub fn set(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
        if !on {
            *self.state() = State::default();
        }
    }

    pub fn view(&self, now_ms: i64) -> ParksView {
        let state = self.state();
        ParksView {
            on: self.is_on(),
            fetched_ms: state.fetched_ms,
            problem: state.problem.clone(),
            planned: state
                .planned
                .iter()
                .filter(|p| p.end_ms > now_ms)
                .cloned()
                .collect(),
        }
    }

    /// Ask for the spots, and once an hour for the plans. None when it is off
    /// or did not work. [`Self::view`] says why.
    pub fn fetch(&self, now_ms: i64) -> Option<Update> {
        self.fetch_from(agent(), SPOTS, PLANNED, now_ms)
    }

    fn fetch_from(&self, agent: &Agent, spots: &str, planned: &str, now_ms: i64) -> Option<Update> {
        if !self.is_on() {
            return None;
        }
        let answer = ask(agent, spots);
        let plans =
            (now_ms - self.state().planned_ms >= PLANNED_EVERY_MS).then(|| ask(agent, planned));
        let mut state = self.state();
        // Turned off while the site was slow.
        if !self.is_on() {
            return None;
        }
        state.problem.clear();
        match plans {
            Some(Ok(rows)) => {
                state.planned = coming(rows, now_ms);
                state.planned_ms = now_ms;
            }
            Some(Err(why)) => state.problem = why,
            None => {}
        }
        match answer {
            Ok(rows) => {
                state.fetched_ms = now_ms;
                Some(update(rows, &mut state.seen, now_ms))
            }
            Err(why) => {
                state.problem = why;
                None
            }
        }
    }
}

fn ask(agent: &Agent, at: &str) -> Result<Vec<Value>, String> {
    let answer = read_up_to(agent.get(at).call(), LARGEST)
        .map_err(|why| format!("Parks on the Air {why}"))?;
    match answer.status {
        200 => serde_json::from_str(&answer.text)
            .map_err(|_| "Parks on the Air gave an answer this app does not know".into()),
        code => Err(format!("Parks on the Air answered with code {code}")),
    }
}

/// `2026-12-23T14:51:34`, UTC.
fn time(text: &str) -> Option<i64> {
    let (date, time) = text.split_once('T')?;
    at(date, time.get(..5)?)
}

fn at(date: &str, time: &str) -> Option<i64> {
    let date = UtcDate::parse_adif(&date.replace('-', "")).ok()?;
    let time = UtcTime::parse_adif(&time.replace(':', "")).ok()?;
    let day = date.julian_day() - EPOCH_DAY;
    Some(((day * 24 + i64::from(time.hour())) * 60 + i64::from(time.minute())) * 60_000)
}

fn plain(text: Option<String>) -> String {
    said(text.unwrap_or_default().trim())
}

fn update(rows: Vec<Value>, seen: &mut HashSet<i64>, now_ms: i64) -> Update {
    let mut out = Update::default();
    let mut still = HashSet::new();
    // One row that makes no sense does not lose the rest.
    for r in rows
        .into_iter()
        .filter_map(|v| serde_json::from_value::<Reported>(v).ok())
    {
        let id = r.spot_id;
        let Some((spot, name, grid)) = spot(r, now_ms) else {
            continue;
        };
        still.insert(id);
        out.active.insert(spot.call.as_str().to_string());
        for a in &spot.activations {
            if let Some(reference) = &a.reference {
                out.places
                    .entry(reference.clone())
                    .or_insert((name.clone(), grid.clone()));
            }
        }
        if !seen.contains(&id) {
            out.fresh.push(spot);
        }
    }
    out.fresh.sort_by_key(|s| s.spotted_at_ms);
    *seen = still;
    out
}

fn spot(r: Reported, now_ms: i64) -> Option<(Spot, String, Option<String>)> {
    let khz: f64 = r.frequency.trim().parse().ok()?;
    if !(100.0..1e9).contains(&khz) {
        return None;
    }
    let freq_hz = (khz * 1_000.0).round() as u64;
    Band::from_hz(freq_hz)?;
    let park = ParkRef::parse(r.reference.trim()).ok()?;
    // A state only when the park is in one alone.
    let state = r
        .location_desc
        .as_deref()
        .and_then(|l| l.trim().strip_prefix("US-"))
        .filter(|s| s.len() == 2 && s.chars().all(|c| c.is_ascii_uppercase()))
        .map(Into::into);
    let grid = r.grid6.as_deref().and_then(|g| Grid::parse(g).ok());
    let spot = Spot {
        source: SpotSource::Pota,
        spotter: plain(r.spotter),
        call: Callsign::parse(&r.activator.trim().to_ascii_uppercase()).ok()?,
        freq_hz,
        mode: r
            .mode
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(Mode::parse),
        comment: plain(r.comments),
        // A clock ahead of ours must not keep a spot longer.
        spotted_at_ms: time(&r.spot_time)?.min(now_ms),
        dxcc: None,
        entity: None,
        continent: None,
        state,
        home: None,
        // The grid is the park's. The station did not send one.
        grid: None,
        cqz: None,
        ituz: None,
        cq_country: None,
        iota: None,
        activations: vec![Activation {
            program: Program::Pota,
            reference: Some(park.as_str().to_string()),
        }],
    };
    Some((spot, plain(r.name), grid.map(|g| g.as_str().to_string())))
}

/// Plans under way or starting soon, by their start.
fn coming(rows: Vec<Value>, now_ms: i64) -> Vec<Planned> {
    let mut out: Vec<Planned> = rows
        .into_iter()
        .filter_map(|v| {
            let p: Plan = serde_json::from_value(v).ok()?;
            let start_ms = at(&p.start_date, &p.start_time)?;
            let end_ms = at(&p.end_date, &p.end_time)?;
            Some(Planned {
                call: Callsign::parse(&p.activator.trim().to_ascii_uppercase())
                    .ok()?
                    .as_str()
                    .to_string(),
                reference: ParkRef::parse(p.reference.trim())
                    .ok()?
                    .as_str()
                    .to_string(),
                name: plain(p.name),
                area: plain(p.location_desc),
                start_ms,
                // `00:00` on the first day means its end.
                end_ms: if end_ms <= start_ms {
                    end_ms + 86_400_000
                } else {
                    end_ms
                },
                frequencies: plain(p.frequencies),
                comment: plain(p.comments),
            })
        })
        .filter(|p| p.end_ms > now_ms && p.end_ms > p.start_ms && p.start_ms < now_ms + AHEAD_MS)
        .collect();
    out.sort_by(|a, b| (a.start_ms, &a.call).cmp(&(b.start_ms, &b.call)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{build, tests::service};
    use serde_json::json;

    fn row(id: i64, call: &str, khz: &str, at: &str) -> Value {
        json!({ "spotId": id, "activator": call, "frequency": khz, "mode": "CW", "reference": "US-9998", "parkName": null,
            "spotTime": at, "spotter": "K1ABD", "comments": "599 \u{7} tnx", "source": "Web", "invalid": null, "name": "Example Ridge",
            "locationDesc": "US-CT", "grid4": "FN31", "grid6": "FN31pr", "latitude": 41.7, "longitude": -72.7, "count": 1, "expire": 1700 })
    }

    #[test]
    fn a_report_is_taken_in_once_and_a_station_that_left_is_known() {
        let now = at("2026-12-17", "15:00").unwrap();
        let first = json!([
            row(1, "k1abc", "14044.2", "2026-12-17T14:51:34"),
            row(2, "W1AMXY", "7030", "2026-12-17T15:30:00"),
            row(3, "W1AMXT", "nonsense", "2026-12-17T14:51:34"),
            {"spotId": "odd"},
        ]);
        let plans = json!([{ "activator": "K1ABD", "reference": "US-9999", "name": "Example Park", "locationDesc": "US-NY,US-CT",
            "startDate": "2026-12-18", "startTime": "14:00", "endDate": "2026-12-18", "endTime": "00:00", "frequencies": "20m", "comments": null },
            { "activator": "K1ABD", "reference": "US-9999", "startDate": "2026-12-01", "startTime": "14:00", "endDate": "2026-12-02", "endTime": "10:00" },
            { "activator": "K1ABD", "reference": "US-9999", "startDate": "2027-02-01", "startTime": "14:00", "endDate": "2027-02-02", "endTime": "10:00" }]);
        let (spots, asked) = service(&[
            (200, &first.to_string()),
            (
                200,
                &json!([row(2, "W1AMXY", "7030", "2026-12-17T14:58:00")]).to_string(),
            ),
            (500, ""),
            (200, "<html>"),
        ]);
        let (planned, asked_plans) = service(&[(200, &plans.to_string()), (500, "")]);
        let parks = Parks::default();
        let agent = build(false);
        let ask = |at_ms| parks.fetch_from(&agent, &spots, &planned, at_ms);
        assert!(ask(now).is_none(), "off until it is turned on");
        parks.set(true);

        let got = ask(now).unwrap();
        let calls: Vec<_> = got.fresh.iter().map(|s| s.call.as_str()).collect();
        assert_eq!(calls, ["K1ABC", "W1AMXY"]);
        let s = &got.fresh[0];
        assert_eq!(
            (s.freq_hz, s.state.as_deref(), &s.grid),
            (14_044_200, Some("CT"), &None)
        );
        assert_eq!(s.activations[0].reference.as_deref(), Some("US-9998"));
        assert!(!s.comment.contains('\u{7}'));
        assert_eq!(got.fresh[1].spotted_at_ms, now, "never from the future");
        assert_eq!(
            got.places["US-9998"],
            ("Example Ridge".to_string(), Some("FN31PR".to_string()))
        );
        let plan = &parks.view(now).planned;
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].end_ms - plan[0].start_ms, 10 * 3_600_000);

        let got = ask(now + EVERY_MS).unwrap();
        assert!(got.fresh.is_empty() && got.active.len() == 1);
        assert!(ask(now + 2 * EVERY_MS).is_none());
        assert!(parks.view(now).problem.contains("code 500"));
        // A plan list that fails keeps the one there is.
        assert!(ask(now + PLANNED_EVERY_MS).is_none());
        assert_eq!(parks.view(now).planned.len(), 1);
        parks.set(false);
        assert!(parks.view(now).planned.is_empty() && parks.view(now).problem.is_empty());
        let asked = asked.join().unwrap();
        assert!(asked
            .iter()
            .all(|(head, body)| !head.contains("N0CALL") && body.is_empty()));
        asked_plans.join().unwrap();
    }
}
