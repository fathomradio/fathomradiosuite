//! Pass predictions for the app view, as JSON.
//!
//! The page passes the element text, the observer and UTC times, and gets
//! text back. Nothing here reads a clock, uses the network or asks for any
//! equipment. Times are UTC Unix seconds.

use fathomsatellite_core::{
    geodetic, ground_distance_km, import_elements, import_transmitters, look, sun_look, ElementSet,
    Footprint, GroundPoint, Observer, PassEnd, PassStart, PredictedPass, Predictor, SearchOptions,
    SubPoint, Sunlight, Warning,
};
use serde_json::{json, Value};
use wasm_bindgen::prelude::wasm_bindgen;

/// A fallback list also holds satellites that nobody follows any more. Older
/// elements than this say nothing useful, in days at the time of import.
const FALLBACK_DAYS: f64 = 30.0;

/// Points of a pass's ground track and sky path.
const STEPS: f64 = 120.0;

/// Imported elements, ready to predict.
#[wasm_bindgen]
pub struct Catalog {
    satellites: Vec<Satellite>,
    problems: Vec<String>,
    sources: Vec<Read>,
}

struct Satellite {
    predictor: Predictor,
    /// Index of the source its elements come from.
    source: usize,
}

/// Which source wins when several have a satellite, before the age counts.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Rank {
    /// Only for satellites that nothing else has.
    Last,
    Usual,
    First,
}

/// What one source held.
struct Read {
    name: String,
    rank: Rank,
    epochs: Vec<f64>,
}

fn label(set: &ElementSet) -> String {
    set.name()
        .map_or_else(|| set.catalog_id().to_string(), str::to_owned)
}

#[wasm_bindgen]
impl Catalog {
    /// Read one source, in any form that `import_elements` knows.
    #[wasm_bindgen(constructor)]
    pub fn new(text: &str, imported_at: f64) -> Self {
        let mut catalog = Self::empty();
        catalog.add("file", text, imported_at, false);
        catalog
    }

    /// A catalog without sources, for `add`.
    pub fn empty() -> Self {
        Self {
            satellites: Vec::new(),
            problems: Vec::new(),
            sources: Vec::new(),
        }
    }

    /// Read another source. Records that cannot be used are left out and
    /// listed by `contents`. When a satellite comes twice, a source marked
    /// `first` wins, and then the newest elements.
    pub fn add(&mut self, name: &str, text: &str, imported_at: f64, first: bool) {
        let rank = if first { Rank::First } else { Rank::Usual };
        self.read(name, text, imported_at, rank, None);
    }

    /// Read a source that is used only for the satellites `ids`, and only
    /// where no other source has them. The rest of it is not counted, nor are
    /// elements more than 30 days old.
    #[wasm_bindgen(js_name = addFallback)]
    pub fn add_fallback(&mut self, name: &str, text: &str, imported_at: f64, ids: &[f64]) {
        self.read(name, text, imported_at, Rank::Last, Some(ids));
    }

    /// The elements in use for one satellite as OMM JSON, or nothing.
    pub fn record(&self, id: f64) -> String {
        self.find(id)
            .map_or_else(|_| String::new(), |p| p.set().to_omm_json())
    }

    /// `{satellites: [{id, name, epoch, source}], problems: [text],
    /// sources: [{name, read, used, oldest, newest}]}`
    pub fn contents(&self) -> String {
        let satellites: Vec<Value> = self
            .satellites
            .iter()
            .map(|s| {
                let set = s.predictor.set();
                json!({
                    "id": set.catalog_id(),
                    "name": label(set),
                    "epoch": set.epoch_unix(),
                    "source": self.sources[s.source].name,
                })
            })
            .collect();
        let sources: Vec<Value> = self
            .sources
            .iter()
            .enumerate()
            .map(|(index, read)| {
                json!({
                    "name": read.name,
                    "read": read.epochs.len(),
                    "used": self.satellites.iter().filter(|s| s.source == index).count(),
                    "oldest": read.epochs.iter().copied().reduce(f64::min),
                    "newest": read.epochs.iter().copied().reduce(f64::max),
                })
            })
            .collect();
        json!({"satellites": satellites, "problems": self.problems, "sources": sources}).to_string()
    }

    /// Passes of one satellite from `start` to `end`, with the warnings
    /// about its elements: `{passes, warnings}` or `{error}`. It can be seen
    /// by eye once the sun is `twilight` degrees below the horizon.
    pub fn passes(&self, id: f64, observer: &[f64], start: f64, end: f64, twilight: f64) -> String {
        self.try_passes(id, observer, start, end, twilight)
            .unwrap_or_else(|error| json!({ "error": error }))
            .to_string()
    }

    /// When `partner` also has the satellite, within one pass from `start`
    /// to `end`: `{possible, windows: [{start, end, partnerPeak}]}` or
    /// `{error}`. `possible` is false when the stations are too far apart
    /// for this orbit at any time.
    pub fn shared(
        &self,
        id: f64,
        observer: &[f64],
        partner: &[f64],
        start: f64,
        end: f64,
        min_seconds: f64,
    ) -> String {
        self.try_shared(id, observer, partner, start, end, min_seconds)
            .unwrap_or_else(|error| json!({ "error": error }))
            .to_string()
    }

    /// Where one satellite is at `utc`, or `{error}`.
    pub fn at(&self, id: f64, observer: &[f64], utc: f64) -> String {
        self.try_at(id, observer, utc)
            .unwrap_or_else(|error| json!({ "error": error }))
            .to_string()
    }
}

impl Satellite {
    fn id(&self) -> u64 {
        self.predictor.set().catalog_id()
    }
}

impl Catalog {
    fn read(&mut self, name: &str, text: &str, imported_at: f64, rank: Rank, ids: Option<&[f64]>) {
        let import = import_elements(text, name, imported_at as i64);
        let many = !self.sources.is_empty();
        let source = self.sources.len();
        self.sources.push(Read {
            name: name.to_owned(),
            rank,
            epochs: Vec::new(),
        });
        let mut problems: Vec<String> = import.rejected.iter().map(ToString::to_string).collect();
        let mut seen: Vec<(u64, f64)> = Vec::new();
        for set in import.sets {
            if let Some(ids) = ids {
                let old = imported_at - set.epoch_unix() > FALLBACK_DAYS * 86_400.0;
                if old || !ids.contains(&(set.catalog_id() as f64)) {
                    continue;
                }
            }
            let satellite = label(&set);
            let predictor = match Predictor::new(set) {
                Ok(predictor) => predictor,
                Err(err) => {
                    problems.push(format!("{satellite}: {err}"));
                    continue;
                }
            };
            let (id, epoch) = (predictor.set().catalog_id(), predictor.set().epoch_unix());
            match seen.iter_mut().find(|(other, _)| *other == id) {
                Some((_, newest)) => *newest = newest.max(epoch),
                None => seen.push((id, epoch)),
            }
            let new = Satellite { predictor, source };
            match self.satellites.iter_mut().find(|s| s.id() == id) {
                Some(old) => {
                    let rank = |s: &Satellite| {
                        (self.sources[s.source].rank, s.predictor.set().epoch_unix())
                    };
                    if rank(old) < rank(&new) {
                        *old = new;
                    }
                }
                None => self.satellites.push(new),
            }
        }
        self.sources[source].epochs = seen.into_iter().map(|(_, epoch)| epoch).collect();
        // One source needs no name with its problems.
        self.problems.extend(problems.into_iter().map(|p| {
            if many {
                format!("{name}: {p}")
            } else {
                p
            }
        }));
    }

    fn find(&self, id: f64) -> Result<&Predictor, String> {
        self.satellites
            .iter()
            .map(|s| &s.predictor)
            .find(|p| p.set().catalog_id() as f64 == id)
            .ok_or_else(|| "no such satellite".into())
    }

    fn try_passes(
        &self,
        id: f64,
        at: &[f64],
        start: f64,
        end: f64,
        twilight: f64,
    ) -> Result<Value, String> {
        let observer = observer(at)?;
        let predictor = self.find(id)?;
        if !(start.is_finite() && end > start && end - start <= 10.0 * 86_400.0) {
            return Err("the search must be between 0 and 10 days long".into());
        }
        if !(0.0..=18.0).contains(&twilight) {
            return Err("twilight must be 0 to 18 degrees".into());
        }
        let search = predictor
            .passes(&observer, start, end, &SearchOptions::default())
            .map_err(|e| e.to_string())?;
        let warnings: Vec<String> = search
            .warnings
            .iter()
            // The page says once that it goes by the device's clock.
            .filter(|w| !matches!(w, Warning::ClockUnknown))
            .map(ToString::to_string)
            .collect();
        let passes = search
            .passes
            .iter()
            .map(|pass| describe(predictor, &observer, pass, twilight))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(json!({"passes": passes, "warnings": warnings}))
    }

    fn try_shared(
        &self,
        id: f64,
        at: &[f64],
        partner: &[f64],
        start: f64,
        end: f64,
        min_seconds: f64,
    ) -> Result<Value, String> {
        let (home, partner) = (observer(at)?, observer(partner)?);
        let predictor = self.find(id)?;
        if !(start.is_finite() && end > start && end - start <= 10.0 * 86_400.0) {
            return Err("the pass must be between 0 and 10 days long".into());
        }
        if !predictor.can_be_shared(&home, &partner) {
            return Ok(json!({"possible": false, "windows": []}));
        }
        let windows: Vec<Value> = predictor
            .shared_windows(&partner, start, end, min_seconds)
            .map_err(|e| e.to_string())?
            .iter()
            .map(|w| json!({"start": w.start, "end": w.end, "partnerPeak": w.peak.elevation_deg}))
            .collect();
        Ok(json!({"possible": true, "windows": windows}))
    }

    fn try_at(&self, id: f64, at: &[f64], utc: f64) -> Result<Value, String> {
        let observer = observer(at)?;
        let predictor = self.find(id)?;
        let state = predictor.state(utc).map_err(|e| e.to_string())?;
        let look = look(&observer, state.ecef_km, state.ecef_km_s);
        let (ground, altitude_km) = geodetic(state.ecef_km);
        let sub = SubPoint {
            utc,
            ground,
            altitude_km,
        };
        let home = GroundPoint {
            latitude_deg: observer.latitude_deg,
            longitude_deg: observer.longitude_deg,
        };
        Ok(json!({
            "utc": utc,
            "azimuth": look.azimuth_deg,
            "elevation": look.elevation_deg,
            "rangeKm": look.range_km,
            "rangeRateKmS": look.range_rate_km_s,
            "altitudeKm": sub.altitude_km,
            "sunlight": match state.sunlight() {
                Sunlight::Full => "full",
                Sunlight::Partial => "partial",
                Sunlight::Eclipse => "eclipse",
            },
            "sunElevation": sun_look(&observer, utc).elevation_deg,
            "speedKmS": state.speed_km_s(),
            "heading": state.heading_deg(),
            "groundKm": ground_distance_km(home, ground),
            "lat": sub.ground.latitude_deg,
            "lon": sub.ground.longitude_deg,
            "footprintKm": Footprint::new(&sub, 0.0, 8).radius_km,
        }))
    }
}

/// The active transmitters of a list: `{transmitters: [...], skipped}` or
/// `{error}`.
#[wasm_bindgen]
pub fn transmitters(text: &str) -> String {
    match import_transmitters(text) {
        Ok(read) => {
            let all: Vec<Value> = read.active.iter().map(|t| t.to_json()).collect();
            json!({"transmitters": all, "skipped": read.skipped})
        }
        Err(error) => json!({ "error": error }),
    }
    .to_string()
}

/// Latitude, longitude, height in metres and mask in degrees.
fn observer(at: &[f64]) -> Result<Observer, String> {
    let &[lat, lon, height, mask] = at else {
        return Err("expected latitude, longitude, height and mask".into());
    };
    Observer::new(lat, lon, height, mask).map_err(Into::into)
}

fn below(predictor: &Predictor, utc: f64) -> Result<SubPoint, String> {
    predictor
        .ground_track(utc, utc, 1.0)
        .map_err(|e| e.to_string())?
        .into_iter()
        .next()
        .ok_or_else(|| "no position".into())
}

fn describe(
    predictor: &Predictor,
    observer: &Observer,
    pass: &PredictedPass,
    twilight: f64,
) -> Result<Value, String> {
    let (start, end) = (pass.start.utc(), pass.end.utc());
    let step = ((end - start) / STEPS).max(1.0);
    let mut times: Vec<f64> = (0..)
        .map(|n| start + f64::from(n) * step)
        .take_while(|t| *t < end)
        .collect();
    times.push(end);
    let mut sky = Vec::with_capacity(times.len());
    let mut track = Vec::with_capacity(times.len());
    for t in times {
        let look = predictor.look(observer, t).map_err(|e| e.to_string())?;
        sky.push(json!([t, look.azimuth_deg, look.elevation_deg]));
        let ground = below(predictor, t)?.ground;
        track.push(json!([ground.latitude_deg, ground.longitude_deg]));
    }
    let peak = below(predictor, pass.peak_utc)?;
    let by_eye: Vec<(f64, f64)> = predictor
        .eye_windows(observer, start, end, twilight)
        .map_err(|e| e.to_string())?
        .into_iter()
        // Too short to find and see.
        .filter(|(from, to)| to - from >= 10.0)
        .collect();
    Ok(json!({
        "satellite": pass.catalog_id,
        "name": label(predictor.set()),
        "start": start,
        "upAtStart": matches!(pass.start, PassStart::AlreadyVisible(_)),
        "startAzimuth": pass.start_look.azimuth_deg,
        "end": end,
        "upAtEnd": matches!(pass.end, PassEnd::StillVisible(_)),
        "endAzimuth": pass.end_look.azimuth_deg,
        "peak": pass.peak_utc,
        "peakAzimuth": pass.peak.azimuth_deg,
        "peakElevation": pass.peak.elevation_deg,
        "peakLat": peak.ground.latitude_deg,
        "peakLon": peak.ground.longitude_deg,
        "footprintKm": Footprint::new(&peak, 0.0, 8).radius_km,
        "sky": sky,
        "track": track,
        "byEye": by_eye,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ISS: &str = include_str!("../../../examples/iss-2008.tle");
    const FN31: [f64; 4] = [41.5, -73.0, 0.0, 0.0];

    fn parse(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn a_pass_matches_the_command_line_example() {
        let catalog = Catalog::new(ISS, 0.0);
        let contents = parse(&catalog.contents());
        assert_eq!(contents["satellites"][0]["id"], 25_544);
        assert_eq!(contents["satellites"][0]["name"], "ISS (ZARYA)");
        let found = parse(&catalog.passes(25_544.0, &FN31, 1_222_038_000.0, 1_222_041_600.0, 6.0));
        assert_eq!(found["passes"].as_array().unwrap().len(), 1);
        assert_eq!(found["warnings"].as_array().unwrap().len(), 0);
        let pass = &found["passes"][0];
        // 2008-09-21T23:15:31Z to 23:25:18Z, peaking at 49 degrees at 23:20:24Z.
        let near = |key: &str, want: f64, by: f64| {
            let got = pass[key].as_f64().unwrap();
            assert!((got - want).abs() <= by, "{key}: {got}");
        };
        near("start", 1_222_038_931.0, 1.0);
        near("peak", 1_222_039_224.0, 1.0);
        near("end", 1_222_039_518.0, 1.0);
        near("peakElevation", 49.0, 0.5);
        near("startAzimuth", 221.8, 0.1);
        near("endAzimuth", 58.7, 0.1);
        assert_eq!(pass["upAtStart"], false);
        assert_eq!(pass["upAtEnd"], false);
        // An evening pass, seen until the ISS enters the Earth's shadow.
        let by_eye = pass["byEye"].as_array().unwrap();
        assert_eq!(by_eye.len(), 1);
        let shadow = by_eye[0][1].as_f64().unwrap();
        let light = |utc| parse(&catalog.at(25_544.0, &FN31, utc))["sunlight"].clone();
        assert_eq!(light(shadow - 5.0), "full");
        assert_ne!(light(shadow + 5.0), "full");
        // The path starts and ends with the pass, on the horizon.
        let sky = pass["sky"].as_array().unwrap();
        assert_eq!(sky.len(), pass["track"].as_array().unwrap().len());
        assert_eq!(sky[0][0], pass["start"]);
        assert_eq!(sky.last().unwrap()[0], pass["end"]);
        assert!(sky[0][2].as_f64().unwrap().abs() < 0.1);
        // The live position at the peak agrees with the pass.
        let peak = pass["peak"].as_f64().unwrap();
        let now = parse(&catalog.at(25_544.0, &FN31, peak));
        assert_eq!(now["elevation"], pass["peakElevation"]);
        assert_eq!(now["lat"], pass["peakLat"]);
        assert_eq!(now["footprintKm"], pass["footprintKm"]);
        // Inside its coverage, moving north-east at the speed of a low orbit.
        assert!(now["groundKm"].as_f64().unwrap() < now["footprintKm"].as_f64().unwrap());
        assert!((40.0..80.0).contains(&now["heading"].as_f64().unwrap()));
        assert!((now["speedKmS"].as_f64().unwrap() - 7.7).abs() < 0.1);
    }

    #[test]
    fn a_pass_cut_by_the_search_says_so() {
        let catalog = Catalog::new(ISS, 0.0);
        let found = parse(&catalog.passes(25_544.0, &FN31, 1_222_039_000.0, 1_222_039_100.0, 6.0));
        assert_eq!(found["passes"][0]["upAtStart"], true);
        assert_eq!(found["passes"][0]["upAtEnd"], true);
    }

    #[test]
    fn a_partner_shares_part_of_the_pass_or_can_never() {
        let catalog = Catalog::new(ISS, 0.0);
        let (start, end) = (1_222_038_931.0, 1_222_039_518.0);
        let shared = |partner: &[f64], min| {
            parse(&catalog.shared(25_544.0, &FN31, partner, start, end, min))
        };
        let near = shared(&[41.5, -93.0, 0.0, 0.0], 60.0);
        assert_eq!(near["possible"], true);
        let window = &near["windows"][0];
        assert!(window["start"].as_f64().unwrap() >= start);
        assert!(window["end"].as_f64().unwrap() < end);
        assert_eq!(
            shared(&[41.5, -93.0, 0.0, 0.0], 900.0)["windows"],
            json!([])
        );
        let far = shared(&[48.0, 2.0, 0.0, 0.0], 0.0);
        assert_eq!(far, json!({"possible": false, "windows": []}));
        assert!(shared(&[41.5], 0.0)["error"].is_string());
    }

    #[test]
    fn old_elements_and_bad_input_are_reported() {
        let catalog = Catalog::new(ISS, 0.0);
        let late = 1_222_038_000.0 + 20.0 * 86_400.0;
        let found = parse(&catalog.passes(25_544.0, &FN31, late, late + 3600.0, 6.0));
        assert!(found["warnings"][0].as_str().unwrap().contains("stale"));
        for bad in [
            catalog.passes(1.0, &FN31, 0.0, 10.0, 6.0),
            catalog.passes(25_544.0, &[41.5], 0.0, 10.0, 6.0),
            catalog.passes(25_544.0, &[95.0, 0.0, 0.0, 0.0], 0.0, 10.0, 6.0),
            catalog.passes(25_544.0, &FN31, 10.0, 10.0, 6.0),
            catalog.passes(25_544.0, &FN31, f64::NAN, 10.0, 6.0),
            catalog.passes(25_544.0, &FN31, 0.0, 20.0 * 86_400.0, 6.0),
            catalog.at(1.0, &FN31, 0.0),
        ] {
            assert!(parse(&bad)["error"].is_string(), "{bad}");
        }
        let broken = Catalog::new(&ISS.replace("2927", "2926"), 0.0);
        let contents = parse(&broken.contents());
        assert_eq!(contents["satellites"].as_array().unwrap().len(), 0);
        assert_eq!(contents["problems"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn the_newest_elements_win() {
        let older = ISS.replace("08264.51782528", "08263.51782528");
        // Keep the checksum right for the changed digit.
        let older = older.replace("2927\n", "2926\n");
        for text in [format!("{ISS}\n{older}"), format!("{older}\n{ISS}")] {
            let contents = parse(&Catalog::new(&text, 0.0).contents());
            assert_eq!(contents["problems"], json!([]));
            let satellites = contents["satellites"].as_array().unwrap();
            assert_eq!(satellites.len(), 1);
            let epoch = satellites[0]["epoch"].as_f64().unwrap();
            assert!((epoch - 1_221_913_540.1).abs() < 1.0, "{epoch}");
        }
    }

    #[test]
    fn a_source_put_first_wins_over_newer_elements() {
        let older = ISS
            .replace("08264.51782528", "08263.51782528")
            .replace("2927\n", "2926\n");
        for (first, epoch, used) in [
            (false, 1_221_913_540.1, [0, 1]),
            (true, 1_221_827_140.1, [1, 0]),
        ] {
            for swap in [false, true] {
                let mut catalog = Catalog::empty();
                let add = |c: &mut Catalog, mine: bool| {
                    if mine {
                        c.add("mine", &older, 0.0, first);
                    } else {
                        c.add("list", ISS, 0.0, false);
                    }
                };
                add(&mut catalog, !swap);
                add(&mut catalog, swap);
                let contents = parse(&catalog.contents());
                let satellites = contents["satellites"].as_array().unwrap();
                assert_eq!(satellites.len(), 1);
                assert!((satellites[0]["epoch"].as_f64().unwrap() - epoch).abs() < 1.0);
                assert_eq!(satellites[0]["source"], if first { "mine" } else { "list" });
                for source in contents["sources"].as_array().unwrap() {
                    assert_eq!(source["read"], 1);
                    assert_eq!(source["used"], used[usize::from(source["name"] == "list")]);
                }
            }
        }
        let mut catalog = Catalog::empty();
        catalog.add("list", ISS, 0.0, false);
        catalog.add("bad", "nonsense", 0.0, false);
        let contents = parse(&catalog.contents());
        assert!(contents["problems"][0]
            .as_str()
            .unwrap()
            .starts_with("bad: "));
        assert_eq!(contents["sources"][1]["oldest"], Value::Null);
    }

    #[test]
    fn a_fallback_fills_gaps_and_a_record_can_be_edited() {
        let newer = ISS
            .replace("08264.51782528", "08265.51782528")
            .replace("2927\n", "2928\n");
        for swap in [false, true] {
            let mut catalog = Catalog::empty();
            let add = |c: &mut Catalog, last: bool| {
                if last {
                    c.add_fallback("last", &newer, 0.0, &[25_544.0]);
                } else {
                    c.add("list", ISS, 0.0, false);
                }
            };
            add(&mut catalog, swap);
            add(&mut catalog, !swap);
            let contents = parse(&catalog.contents());
            assert_eq!(contents["satellites"][0]["source"], "list");
        }
        let mut catalog = Catalog::empty();
        catalog.add_fallback("last", &newer, 0.0, &[1.0]);
        assert_eq!(parse(&catalog.contents())["sources"][0]["read"], 0);
        catalog.add_fallback("last", &newer, 0.0, &[25_544.0]);
        assert_eq!(parse(&catalog.contents())["satellites"][0]["id"], 25_544);

        let mut late = Catalog::empty();
        late.add_fallback("last", &newer, 1_225_000_000.0, &[25_544.0]);
        assert_eq!(parse(&late.contents())["satellites"], json!([]));

        let record = catalog.record(25_544.0);
        assert_eq!(catalog.record(1.0), "");
        let edited = record.replace("ISS (ZARYA)", "Mine");
        catalog.add("edited", &edited, 0.0, true);
        let contents = parse(&catalog.contents());
        assert_eq!(contents["satellites"][0]["name"], "Mine");
        assert_eq!(contents["problems"], json!([]));
    }

    #[test]
    fn transmitters_are_given_to_the_page() {
        let list = json!([{
            "norad_cat_id": 25_544, "status": "active", "type": "Transmitter",
            "description": "Made up", "mode": "FM", "downlink_low": 145_800_000,
        }]);
        let read = parse(&transmitters(&list.to_string()));
        assert_eq!(read["transmitters"][0]["kind"], "fm");
        assert_eq!(read["skipped"], 0);
        assert!(parse(&transmitters("no"))["error"].is_string());
    }
}
