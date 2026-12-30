//! Stations on the air from WWFF areas now, from the Spotline site of the
//! World Wide Flora and Fauna program. Off until the operator turns it on.
//!
//! Written from the file that the site offers for other programs, as it was
//! on 2026-12-30. The site asks for 30 seconds or more between two requests.
//! The list is public and asked for whole, so nothing about the operator or
//! the log is sent.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

use fathomlogger_core::{Activation, Band, Callsign, FloraRef, Grid, Mode, Program};
use fathomlogger_spots::{Spot, SpotSource};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ureq::Agent;

use crate::parks::Update;
use crate::services::{agent, read_up_to, said};

const SPOTS: &str = "https://spots.wwff.co/static/spots.json";
const LEAST_MS: i64 = 30_000;
const LARGEST: u64 = 4 << 20;

#[derive(Debug, Deserialize)]
struct Reported {
    id: i64,
    activator: String,
    frequency_khz: f64,
    #[serde(default)]
    mode: Option<String>,
    reference: String,
    #[serde(default)]
    reference_name: Option<String>,
    #[serde(default)]
    remarks: Option<String>,
    #[serde(default)]
    spotter: Option<String>,
    #[serde(default)]
    latitude: Option<f64>,
    #[serde(default)]
    longitude: Option<f64>,
    /// Seconds since 1970.
    spot_time: i64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FloraView {
    pub on: bool,
    /// When the spots last came, or 0.
    pub fetched_ms: i64,
    pub problem: String,
}

#[derive(Default)]
struct State {
    seen: HashSet<i64>,
    asked_ms: i64,
    fetched_ms: i64,
    problem: String,
}

#[derive(Default)]
pub struct Flora {
    on: AtomicBool,
    state: Mutex<State>,
}

impl Flora {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn is_on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    /// Turning it off forgets what came, but not when the site was asked.
    pub fn set(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
        if !on {
            let mut state = self.state();
            *state = State {
                asked_ms: state.asked_ms,
                ..State::default()
            };
        }
    }

    pub fn view(&self) -> FloraView {
        let state = self.state();
        FloraView {
            on: self.is_on(),
            fetched_ms: state.fetched_ms,
            problem: state.problem.clone(),
        }
    }

    /// Ask for the spots. None when it is off, was asked a moment ago or did
    /// not work. [`Self::view`] says why.
    pub fn fetch(&self, now_ms: i64) -> Option<Update> {
        self.fetch_from(agent(), SPOTS, now_ms)
    }

    fn fetch_from(&self, agent: &Agent, spots: &str, now_ms: i64) -> Option<Update> {
        if !self.is_on() {
            return None;
        }
        {
            let mut state = self.state();
            if (0..LEAST_MS).contains(&(now_ms - state.asked_ms)) {
                return None;
            }
            state.asked_ms = now_ms;
        }
        let answer = ask(agent, spots);
        let mut state = self.state();
        // Turned off while the site was slow.
        if !self.is_on() {
            return None;
        }
        match answer {
            Ok(rows) => {
                state.problem.clear();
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
    let answer =
        read_up_to(agent.get(at).call(), LARGEST).map_err(|why| format!("The WWFF site {why}"))?;
    match answer.status {
        200 => serde_json::from_str(&answer.text)
            .map_err(|_| "The WWFF site gave an answer this app does not know".into()),
        code => Err(format!("The WWFF site answered with code {code}")),
    }
}

/// The file has every report of a day. Only the newest of each station
/// counts, and one that says QRT ends it.
pub(crate) fn update(rows: Vec<Value>, seen: &mut HashSet<i64>, now_ms: i64) -> Update {
    let mut newest: HashMap<String, Reported> = HashMap::new();
    // One row that makes no sense does not lose the rest.
    for r in rows
        .into_iter()
        .filter_map(|v| serde_json::from_value::<Reported>(v).ok())
    {
        let call = r.activator.trim().to_ascii_uppercase();
        match newest.get(&call) {
            Some(had) if (had.spot_time, had.id) >= (r.spot_time, r.id) => {}
            _ => {
                newest.insert(call, r);
            }
        }
    }
    let mut out = Update::default();
    let mut still = HashSet::new();
    for r in newest.into_values() {
        let id = r.id;
        still.insert(id);
        if ended(r.remarks.as_deref()) {
            continue;
        }
        let Some((spot, name, grid)) = spot(r, now_ms) else {
            continue;
        };
        out.active.insert(spot.call.as_str().to_string());
        for reference in spot.activations.iter().filter_map(|a| a.reference.clone()) {
            out.places
                .entry(reference)
                .or_insert((name.clone(), grid.clone()));
        }
        if !seen.contains(&id) {
            out.fresh.push(spot);
        }
    }
    out.fresh.sort_by_key(|s| s.spotted_at_ms);
    *seen = still;
    out
}

fn ended(remarks: Option<&str>) -> bool {
    remarks.is_some_and(|r| {
        r.split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| word.eq_ignore_ascii_case("QRT"))
    })
}

fn plain(text: Option<String>) -> String {
    said(text.unwrap_or_default().trim())
}

fn spot(r: Reported, now_ms: i64) -> Option<(Spot, String, Option<String>)> {
    if !(100.0..1e9).contains(&r.frequency_khz) {
        return None;
    }
    let freq_hz = (r.frequency_khz * 1_000.0).round() as u64;
    Band::from_hz(freq_hz)?;
    let areas = FloraRef::list(&r.reference)?;
    // An area without a position is at 0, 0.
    let grid = r
        .latitude
        .zip(r.longitude)
        .filter(|at| *at != (0.0, 0.0))
        .and_then(|(lat, lon)| Grid::at(lat, lon));
    let spot = Spot {
        source: SpotSource::Wwff,
        spotter: plain(r.spotter),
        call: Callsign::parse(&r.activator.trim().to_ascii_uppercase()).ok()?,
        freq_hz,
        mode: r
            .mode
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty() && !m.eq_ignore_ascii_case("OTHER"))
            .map(Mode::parse),
        comment: plain(r.remarks),
        // A clock ahead of ours must not keep a spot longer.
        spotted_at_ms: r.spot_time.checked_mul(1_000)?.min(now_ms),
        dxcc: None,
        entity: None,
        continent: None,
        state: None,
        home: None,
        // The place is the area's. The station did not send one.
        grid: None,
        cqz: None,
        ituz: None,
        cq_country: None,
        iota: None,
        activations: areas
            .iter()
            .map(|area| Activation {
                program: Program::Wwff,
                reference: Some(area.as_str().to_string()),
            })
            .collect(),
    };
    Some((
        spot,
        plain(r.reference_name),
        grid.map(|g| g.as_str().to_string()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{build, tests::service};
    use serde_json::json;

    const NOW: i64 = 1_800_000_000_000;

    fn row(id: i64, call: &str, khz: f64, ago_s: i64, remarks: &str) -> Value {
        json!({ "id": id, "activator": call, "frequency_khz": khz, "mode": "CW", "reference": "KFF-9998",
            "reference_name": "Example Ridge", "remarks": remarks, "spotter": "K1ABD", "latitude": 41.7, "longitude": -72.7,
            "spot_time": NOW / 1_000 - ago_s, "spot_time_formatted": "2027-01-15 08:00:00" })
    }

    #[test]
    fn the_newest_report_of_a_station_counts_and_qrt_ends_it() {
        let first = json!([
            row(5, "k1abc", 14_044.2, 60, "599 \u{7} tnx"),
            row(4, "K1ABC", 7_030.0, 900, ""),
            row(3, "W1AMXY", 7_030.0, 120, "now qrt, tnx"),
            row(2, "W1AMXY", 7_030.0, 600, ""),
            row(1, "W1AMXT", 7_031.0, -600, ""),
            {"id": "odd"},
            json!({ "id": 9, "activator": "N0CALL", "frequency_khz": 14_050, "mode": "OTHER", "reference": "KFF-1, K-0001",
                "spot_time": NOW / 1_000 }),
        ]);
        let second = json!([
            row(6, "K1ABC", 14_044.2, 0, "QRT"),
            row(1, "W1AMXT", 7_031.0, -600, "")
        ]);
        let (at, asked) = service(&[
            (200, &first.to_string()),
            (200, &second.to_string()),
            (503, ""),
            (200, "<html>"),
        ]);
        let flora = Flora::default();
        let agent = build(false);
        let ask = |after_ms: i64| flora.fetch_from(&agent, &at, NOW + after_ms);
        assert!(ask(0).is_none(), "off until it is turned on");
        flora.set(true);

        let got = ask(0).unwrap();
        let calls: Vec<_> = got.fresh.iter().map(|s| s.call.as_str()).collect();
        assert_eq!(calls, ["K1ABC", "W1AMXT"]);
        let s = &got.fresh[0];
        assert_eq!((s.freq_hz, &s.grid), (14_044_200, &None));
        assert_eq!(
            s.activations,
            [Activation {
                program: Program::Wwff,
                reference: Some("KFF-9998".into())
            }]
        );
        assert!(!s.comment.contains('\u{7}'));
        assert_eq!(got.fresh[1].spotted_at_ms, NOW, "never from the future");
        assert_eq!(
            got.places["KFF-9998"],
            ("Example Ridge".to_string(), Some("FN31PQ".to_string()))
        );

        // The site is not asked again too soon, not even by switching.
        assert!(ask(LEAST_MS - 1).is_none());
        let got = ask(LEAST_MS).unwrap();
        assert!(got.fresh.is_empty());
        assert_eq!(got.active, HashSet::from(["W1AMXT".to_string()]));
        flora.set(false);
        flora.set(true);
        assert!(ask(LEAST_MS + 1).is_none());

        assert!(ask(2 * LEAST_MS).is_none());
        assert!(flora.view().problem.contains("code 503"));
        assert!(ask(3 * LEAST_MS).is_none());
        assert!(flora.view().problem.contains("does not know"));
        flora.set(false);
        assert!(flora.view().problem.is_empty());
        let asked = asked.join().unwrap();
        assert!(asked
            .iter()
            .all(|(head, body)| !head.contains("N0CALL") && body.is_empty()));
    }

    #[test]
    #[ignore = "reads the real file named by FATHOM_REAL_WWFF"]
    fn a_real_file_is_read() {
        let text = std::fs::read_to_string(std::env::var("FATHOM_REAL_WWFF").unwrap()).unwrap();
        let rows: Vec<Value> = serde_json::from_str(&text).unwrap();
        let now = rows[0]["spot_time"].as_i64().unwrap() * 1_000;
        let count = rows.len();
        let got = update(rows, &mut HashSet::new(), now);
        let recent = got
            .fresh
            .iter()
            .filter(|s| now - s.spotted_at_ms <= 3_600_000);
        println!(
            "{count} rows, {} stations, {} in the last hour, {} areas",
            got.active.len(),
            recent.count(),
            got.places.len()
        );
        for s in &got.fresh {
            println!("{} {} {:?} {:?}", s.call, s.freq_hz, s.mode, s.activations);
        }
        assert!(!got.fresh.is_empty());
    }
}
