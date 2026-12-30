//! The highest usable frequency over the world, when the operator asks for it.
//!
//! Written from the files of GloTEC, a model that the Space Weather
//! Prediction Center of NOAA runs from satellite navigation signals, as they
//! were on 2026-12-30. They are in the public domain. GloTEC gives the
//! height and electron density of the F2 layer. What is drawn is worked out
//! from them and is not a product of NOAA. Nothing about the operator is sent.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use ureq::Agent;

use crate::services::bytes_up_to;
use crate::sky::{get, FROM, SOURCE};

const FILES: &str = "/products/glotec/geojson_2d_urt";
/// The list of files is long, and only its end is new.
const TAIL: &str = "bytes=-1000";
const LONGEST: Duration = Duration::from_secs(45);
/// Should the site send the whole list after all.
const LARGEST: u64 = 4 << 20;
/// Squares of 5 degrees of longitude by 2.5 of latitude.
const ACROSS: usize = 72;
const DOWN: usize = 72;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usable {
    /// The time the values are for, `2026-12-30T18:05:00Z`.
    pub at: String,
    /// In tenths of a megahertz, from the south-west, a row of 72 at a time:
    /// what comes back from straight up, and what reaches 3000 km in one hop.
    pub up: Vec<u16>,
    pub far: Vec<u16>,
    pub fetched_ms: i64,
}

#[derive(Deserialize)]
struct File {
    time_tag: String,
    features: Vec<Point>,
}

#[derive(Deserialize)]
struct Point {
    geometry: Place,
    properties: Layer,
}

#[derive(Deserialize)]
struct Place {
    /// Longitude and latitude of the middle of a square.
    coordinates: [f64; 2],
}

#[derive(Deserialize)]
struct Layer {
    /// Kilometers.
    #[serde(rename = "hmF2")]
    height: f64,
    /// Electrons in a cubic meter.
    #[serde(rename = "NmF2")]
    density: f64,
}

pub fn usable(agent: &Agent, now: i64) -> Result<Usable, String> {
    usable_from(agent, FROM, now)
}

fn usable_from(agent: &Agent, from: &str, now: i64) -> Result<Usable, String> {
    let sent = agent
        .get(format!("{from}{FILES}.json"))
        .header("Range", TAIL)
        .config()
        .timeout_global(Some(LONGEST))
        .build()
        .call();
    let (status, list) = bytes_up_to(sent, LARGEST).map_err(|why| format!("{SOURCE} {why}"))?;
    if !matches!(status, 200 | 206) {
        return Err(format!("{SOURCE} answered with code {status}"));
    }
    let list = String::from_utf8_lossy(&list);
    let newest = newest(&list).ok_or_else(odd)?;
    read(&get(agent, &format!("{from}{newest}"))?, now)
}

fn odd() -> String {
    format!("{SOURCE} gave an answer this app does not know")
}

/// The last file of the list. Its name goes into an address, so only one of
/// the usual form is taken.
fn newest(list: &str) -> Option<&str> {
    list.split('"')
        .filter(|part| {
            part.strip_prefix(FILES)
                .and_then(|rest| rest.strip_prefix("/glotec_icao_"))
                .and_then(|rest| rest.strip_suffix(".geojson"))
                .is_some_and(|time| time.bytes().all(|b| b.is_ascii_alphanumeric()))
        })
        .max()
}

/// Plasma frequency at the peak, in megahertz: what comes back from straight up.
fn straight_up(density: f64) -> f64 {
    8.98e-6 * density.sqrt()
}

/// How much higher a frequency still reaches 3000 km, by the height of the
/// layer. Shimazaki's formula of 1955.
fn slanted(height: f64) -> f64 {
    1_490.0 / (height + 176.0)
}

fn read(bytes: &[u8], now: i64) -> Result<Usable, String> {
    let file: File = serde_json::from_slice(bytes).map_err(|_| odd())?;
    let at = crate::sky::moment(&file.time_tag).ok_or_else(odd)?;
    let mut squares = vec![None; ACROSS * DOWN];
    for Point {
        geometry,
        properties,
    } in &file.features
    {
        let [lon, lat] = geometry.coordinates;
        let (x, y) = ((lon + 180.0) / 5.0, (lat + 90.0) / 2.5);
        if !(0.0..ACROSS as f64).contains(&x)
            || !(0.0..DOWN as f64).contains(&y)
            || !(100.0..=1_000.0).contains(&properties.height)
            || !(0.0..=1e14).contains(&properties.density)
        {
            return Err(odd());
        }
        let up = straight_up(properties.density);
        let tenths = |mhz: f64| (mhz * 10.0).round() as u16;
        squares[y as usize * ACROSS + x as usize] =
            Some((tenths(up), tenths(up * slanted(properties.height))));
    }
    // A part of the earth without a word would look like one without any.
    let squares: Vec<(u16, u16)> = squares
        .into_iter()
        .collect::<Option<_>>()
        .ok_or_else(|| format!("the answer from {SOURCE} is not whole"))?;
    let (up, far) = squares.into_iter().unzip();
    Ok(Usable {
        at,
        up,
        far,
        fetched_ms: now,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{build, tests::service};
    use serde_json::{json, Value};

    /// One layer everywhere, but for a denser square around 41.25° N, 72.5° W.
    fn file(points: usize) -> String {
        let all: Vec<Value> = (0..points)
            .map(|n| {
                let (lon, lat) = (
                    (n % ACROSS) as f64 * 5.0 - 177.5,
                    (n / ACROSS) as f64 * 2.5 - 88.75,
                );
                let density = if (lon, lat) == (-72.5, 41.25) { 1e12 } else { 2.5e11 };
                json!({ "type": "Feature", "geometry": { "type": "Point", "coordinates": [lon, lat] },
                    "properties": { "tec": 8.6, "anomaly": -0.2, "hmF2": 300.0, "NmF2": density, "quality_flag": 0 } })
            })
            .collect();
        json!({ "type": "FeatureCollection", "time_tag": "2026-12-30T18:05:00Z", "features": all })
            .to_string()
    }

    #[test]
    fn the_layer_gives_the_frequencies() {
        let got = read(file(ACROSS * DOWN).as_bytes(), 7).unwrap();
        assert_eq!(
            (got.at.as_str(), got.fetched_ms),
            ("2026-12-30T18:05:00Z", 7)
        );
        assert_eq!((got.up.len(), got.far.len()), (5_184, 5_184));
        // 8.98 MHz straight up, times 1490 / 476.
        let dense = 52 * ACROSS + 21;
        assert_eq!((got.up[dense], got.far[dense]), (90, 281));
        assert_eq!((got.up[0], got.far[0]), (45, 141));
        assert_eq!(got.up.iter().filter(|n| **n == 90).count(), 1);
        assert!(read(file(ACROSS * DOWN - 1).as_bytes(), 0)
            .unwrap_err()
            .contains("not whole"));
        assert!(read(b"<html>", 0).is_err());
    }

    #[test]
    fn the_newest_file_is_asked_for_and_only_one_of_the_usual_name() {
        let name = |time: &str| format!("{FILES}/glotec_icao_{time}.geojson");
        let list = format!(
            r#"Z.geojson", "time_tag": "x"}}, {{"url": "{}", "time_tag": "x"}}, {{"url": "{}", "time_tag": "x"}}, {{"url": "{}"}}]"#,
            name("20261230T175500Z"),
            name("20261230T180500Z"),
            name("99/../../x"),
        );
        let (at, asked) = service(&[(206, &list), (200, &file(ACROSS * DOWN)), (200, "[]")]);
        let agent = build(false);
        assert!(usable_from(&agent, &at, 0).is_ok());
        assert!(usable_from(&agent, &at, 0).is_err());
        let asked = asked.join().unwrap();
        assert!(asked[0].0.to_lowercase().contains("range: bytes=-1000"));
        assert!(asked[1].0.contains("glotec_icao_20261230T180500Z.geojson"));
        assert!(asked.iter().all(|(_, body)| body.is_empty()));
    }

    #[test]
    #[ignore = "asks NOAA"]
    fn the_real_file_is_read() {
        let got = usable(crate::services::agent(), 0).unwrap();
        println!(
            "{} up to {:?} and {:?}",
            got.at,
            got.up.iter().max(),
            got.far.iter().max()
        );
        println!(
            "FN31: {} and {}",
            got.up[52 * ACROSS + 21],
            got.far[52 * ACROSS + 21]
        );
    }
}
