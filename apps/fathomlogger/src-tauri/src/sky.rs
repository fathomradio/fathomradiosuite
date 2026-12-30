//! Space weather and the aurora, when the operator asks for them.
//!
//! Written from the files that the Space Weather Prediction Center of NOAA
//! publishes at `services.swpc.noaa.gov`, as they were on 2026-12-24. They
//! are in the public domain. Nothing about the operator is sent, and no
//! value here is worked out: one that is missing stays missing.

use std::sync::Mutex;
use std::time::Duration;

use base64::prelude::{Engine as _, BASE64_STANDARD};
use serde::Serialize;
use serde_json::Value;
use ureq::Agent;

use crate::muf::{self, Usable};
use crate::radar::{self, Radar};
use crate::services::{agent, bytes_up_to};

pub(crate) const FROM: &str = "https://services.swpc.noaa.gov";
pub(crate) const SOURCE: &str = "NOAA";
/// The files change every few minutes at most, and hours matter here.
const EVERY_MS: i64 = 25 * 60_000;
/// Rain moves faster.
const RADAR_MS: i64 = 9 * 60_000;
/// After a failure.
const AGAIN_MS: i64 = 60_000;
const LONGEST: Duration = Duration::from_secs(45);
const LARGEST: u64 = 16 << 20;
/// Three hours each.
const KP_KEPT: usize = 16;

/// The planetary K index of the three hours from `from`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Kp {
    /// `2026-12-23T18:00:00Z`
    pub from: String,
    pub kp: f64,
}

/// The NOAA scales, 0 to 5: radio blackouts, radiation storms and
/// geomagnetic storms.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Scales {
    /// `2026-12-24`
    pub day: String,
    pub r: Option<u8>,
    pub s: Option<u8>,
    pub g: Option<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Weather {
    /// Solar flux at 10.7 cm, the sunspot number and the day both are of.
    pub flux: Option<u16>,
    pub sunspots: Option<u16>,
    pub day: Option<String>,
    /// The planetary A index, and what the message says of the day it is of.
    pub a_index: Option<u16>,
    pub issued: Option<String>,
    /// Oldest first.
    pub kp: Vec<Kp>,
    pub now: Option<Scales>,
    /// Today and the next two days, as forecast.
    pub next: Vec<Scales>,
    /// What could not be had.
    pub problems: Vec<String>,
    pub fetched_ms: i64,
}

/// Where the aurora may be seen overhead, as strips along the latitudes.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Aurora {
    /// The time it is forecast for.
    pub at: String,
    /// Level (0 to 2), latitude, and the first and last degree of longitude, −180 to 180.
    pub strips: Vec<(u8, i16, i16, i16)>,
    pub fetched_ms: i64,
}

/// Percent from which each level starts.
pub const LEVELS: [u8; 3] = [10, 30, 50];

/// The wavelengths, in ångströms, of the pictures that the solar telescope
/// of the GOES satellites takes.
const VIEWS: [&str; 6] = ["094", "131", "171", "195", "284", "304"];
/// A picture has 1280 by 1280 points today.
const WIDEST: u32 = 2_048;

/// The newest picture of the sun. It says itself when it was taken.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sun {
    pub view: String,
    /// `data:image/png;base64,…`
    pub picture: String,
    pub fetched_ms: i64,
}

type Kept<T> = Mutex<(i64, Option<T>)>;

#[derive(Default)]
pub struct Sky {
    weather: Kept<Weather>,
    aurora: Kept<Aurora>,
    radar: Kept<Radar>,
    usable: Kept<Usable>,
    /// Of the view that was asked for last.
    sun: Mutex<(String, Kept<Sun>)>,
}

impl Sky {
    pub fn weather(&self) -> Result<Weather, String> {
        kept(&self.weather, EVERY_MS, crate::desk::now_ms(), |now| {
            weather(agent(), FROM, now)
        })
    }

    pub fn aurora(&self) -> Result<Aurora, String> {
        kept(&self.aurora, EVERY_MS, crate::desk::now_ms(), |now| {
            let text = text(agent(), &format!("{FROM}/json/ovation_aurora_latest.json"))?;
            aurora(&text, now)
        })
    }

    pub fn radar(&self) -> Result<Radar, String> {
        kept(&self.radar, RADAR_MS, crate::desk::now_ms(), |now| {
            radar::radar(agent(), radar::FROM, now)
        })
    }

    pub fn usable(&self) -> Result<Usable, String> {
        kept(&self.usable, EVERY_MS, crate::desk::now_ms(), |now| {
            muf::usable(agent(), now)
        })
    }

    pub fn sun(&self, view: &str) -> Result<Sun, String> {
        let mut held = self.sun.lock().unwrap_or_else(|p| p.into_inner());
        if held.0 != view {
            *held = (view.to_owned(), Kept::default());
        }
        kept(&held.1, EVERY_MS, crate::desk::now_ms(), |now| {
            sun(agent(), FROM, view, now)
        })
    }
}

fn sun(agent: &Agent, from: &str, view: &str, now: i64) -> Result<Sun, String> {
    if !VIEWS.contains(&view) {
        return Err("there is no such picture of the sun".into());
    }
    let at = format!("{from}/images/animations/suvi/primary/{view}/latest.png");
    let bytes = get(agent, &at)?;
    if !is_picture(&bytes) {
        return Err(format!("{SOURCE} gave a picture this app does not know"));
    }
    Ok(Sun {
        view: view.to_owned(),
        picture: format!("data:image/png;base64,{}", BASE64_STANDARD.encode(bytes)),
        fetched_ms: now,
    })
}

/// A whole PNG of a usual size: its signature, the width and height in the
/// first chunk, and the last chunk.
fn is_picture(bytes: &[u8]) -> bool {
    let side = |at: usize| {
        let four = bytes.get(at..at + 4)?.try_into().ok()?;
        Some(u32::from_be_bytes(four)).filter(|n| (1..=WIDEST).contains(n))
    };
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        && bytes.get(12..16) == Some(b"IHDR")
        && side(16).is_some()
        && side(20).is_some()
        && bytes.ends_with(b"IEND\xaeB`\x82")
}

/// The last answer while it is new, or another. Nobody is asked twice at once.
fn kept<T: Clone>(
    all: &Kept<T>,
    every_ms: i64,
    now: i64,
    ask: impl FnOnce(i64) -> Result<T, String>,
) -> Result<T, String> {
    let mut held = all.lock().unwrap_or_else(|p| p.into_inner());
    if now < held.0 {
        if let Some(last) = &held.1 {
            return Ok(last.clone());
        }
        return Err(format!("{SOURCE} did not answer a moment ago"));
    }
    let got = ask(now);
    match &got {
        Ok(new) => *held = (now + every_ms, Some(new.clone())),
        Err(_) => *held = (now + AGAIN_MS, None),
    }
    got
}

fn text(agent: &Agent, at: &str) -> Result<String, String> {
    get(agent, at).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

pub(crate) fn get(agent: &Agent, at: &str) -> Result<Vec<u8>, String> {
    let sent = agent
        .get(at)
        .config()
        .timeout_global(Some(LONGEST))
        .build()
        .call();
    let (status, bytes) = bytes_up_to(sent, LARGEST).map_err(|why| format!("{SOURCE} {why}"))?;
    match status {
        200 => Ok(bytes),
        code => Err(format!("{SOURCE} answered with code {code}")),
    }
}

fn weather(agent: &Agent, from: &str, now: i64) -> Result<Weather, String> {
    let mut all = Weather {
        fetched_ms: now,
        ..Weather::default()
    };
    let mut take = |file: &str, what: &str, read: fn(&str, &mut Weather) -> Option<()>| {
        let problem = match text(agent, &format!("{from}/{file}")) {
            Ok(text) => read(&text, &mut all)
                .is_none()
                .then(|| format!("{what}: not in a form this app knows")),
            Err(why) => Some(format!("{what}: {why}")),
        };
        all.problems.extend(problem);
    };
    take("text/daily-solar-indices.txt", "Solar flux", daily);
    take("text/wwv.txt", "A index", message);
    take("products/noaa-planetary-k-index.json", "K index", k_index);
    take("products/noaa-scales.json", "Storms", scales);
    if all.problems.len() == 4 {
        return Err(all.problems.swap_remove(0));
    }
    Ok(all)
}

/// The last line of the table: `2026 12 23   88     25 …`.
fn daily(text: &str, to: &mut Weather) -> Option<()> {
    let last = text
        .lines()
        .rfind(|l| l.starts_with(|c: char| c.is_ascii_digit()))?;
    let words: Vec<&str> = last.split_whitespace().collect();
    let day = format!("{}-{}-{}", words.first()?, words.get(1)?, words.get(2)?);
    if !is_day(&day) {
        return None;
    }
    to.day = Some(day);
    // A missing value is −999 or `*`, and neither is a number here.
    to.flux = words.get(3)?.parse().ok().filter(|n| *n < 1_000);
    to.sunspots = words.get(4)?.parse().ok().filter(|n| *n < 1_000);
    to.flux.or(to.sunspots).map(|_| ())
}

/// `Solar flux 88 and estimated planetary A-index 17.`
fn message(text: &str, to: &mut Weather) -> Option<()> {
    let after = |name: &str| text.split_once(name).map(|(_, rest)| rest.trim_start());
    let number: String = after("planetary A-index")?
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    to.a_index = Some(number.parse().ok().filter(|n| *n <= 400)?);
    let issued = after(":Issued:")?.lines().next()?.trim();
    to.issued = (issued.len() <= 32 && issued.is_ascii()).then(|| issued.to_owned());
    Some(())
}

fn k_index(text: &str, to: &mut Weather) -> Option<()> {
    let rows: Vec<Kp> = serde_json::from_str::<Value>(text)
        .ok()?
        .as_array()?
        .iter()
        .filter_map(|row| {
            Some(Kp {
                from: moment(row.get("time_tag")?.as_str()?)?,
                kp: row
                    .get("Kp")?
                    .as_f64()
                    .filter(|k| (0.0..=9.0).contains(k))?,
            })
        })
        .collect();
    to.kp = rows[rows.len().saturating_sub(KP_KEPT)..].to_vec();
    (!to.kp.is_empty()).then_some(())
}

fn scales(text: &str, to: &mut Weather) -> Option<()> {
    let all = serde_json::from_str::<Value>(text).ok()?;
    let of = |key: &str| {
        let one = all.get(key)?;
        let scale = |name: &str| {
            let text = one.get(name)?.get("Scale")?.as_str()?;
            text.parse::<u8>().ok().filter(|n| *n <= 5)
        };
        let day = one.get("DateStamp")?.as_str().filter(|d| is_day(d))?;
        Some(Scales {
            day: day.to_owned(),
            r: scale("R"),
            s: scale("S"),
            g: scale("G"),
        })
    };
    to.now = of("0");
    to.next = ["1", "2", "3"].iter().filter_map(|key| of(key)).collect();
    to.now.as_ref().map(|_| ())
}

fn is_day(text: &str) -> bool {
    text.len() == 10
        && text.bytes().enumerate().all(|(n, b)| match n {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        })
}

/// A time in UTC, with or without its `Z`, as `2026-12-23T18:00:00Z`.
pub(crate) fn moment(text: &str) -> Option<String> {
    let text = text.strip_suffix('Z').unwrap_or(text);
    let (day, time) = text.split_once('T')?;
    let good = is_day(day)
        && time.len() == 8
        && time.bytes().enumerate().all(|(n, b)| match n {
            2 | 5 => b == b':',
            _ => b.is_ascii_digit(),
        });
    good.then(|| format!("{text}Z"))
}

/// The grid of whole degrees, joined where neighbors have one level.
fn aurora(text: &str, now: i64) -> Result<Aurora, String> {
    let odd = || format!("{SOURCE} gave an answer this app does not know");
    let all: Value = serde_json::from_str(text).map_err(|_| odd())?;
    let at = all
        .get("Forecast Time")
        .and_then(Value::as_str)
        .and_then(moment)
        .ok_or_else(odd)?;
    let mut grid = vec![[None::<u8>; 360]; 181];
    let mut points = 0;
    for point in all
        .get("coordinates")
        .and_then(Value::as_array)
        .ok_or_else(odd)?
    {
        let n = |i: usize| point.get(i).and_then(Value::as_i64);
        let (Some(lon), Some(lat), Some(percent)) = (n(0), n(1), n(2)) else {
            return Err(odd());
        };
        if !(0..360).contains(&lon) || !(-90..=90).contains(&lat) || !(0..=100).contains(&percent) {
            return Err(odd());
        }
        points += 1;
        // From −180, so that a strip never crosses the date line.
        grid[(lat + 90) as usize][((lon + 180) % 360) as usize] = LEVELS
            .iter()
            .rposition(|l| percent >= i64::from(*l))
            .map(|l| l as u8);
    }
    // A part of the earth without a word would look like one without aurora.
    if points != 360 * 181 {
        return Err(format!("the answer from {SOURCE} is not whole"));
    }
    let mut strips = Vec::new();
    for (row, line) in grid.iter().enumerate() {
        let mut from = 0;
        while from < 360 {
            let level = line[from];
            let to = (from..360).find(|n| line[*n] != level).unwrap_or(360);
            if let Some(level) = level {
                strips.push((level, row as i16 - 90, from as i16 - 180, to as i16 - 181));
            }
            from = to;
        }
    }
    Ok(Aurora {
        at,
        strips,
        fetched_ms: now,
    })
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use super::*;

    const DAILY: &str = "\
:Product: Daily Solar Data            DSD.txt
#  Date     10.7cm Number  Hemis. Regions Field  Flux   C  M  X  S  1  2  3
#---------------------------------------------------------------------------
2026 01 01  150     90      300      1    -999      *   0  0  0  0  0  0  0
2026 01 02  151   -999      310      0    -999      *   0  0  0  0  0  0  0
";
    const MESSAGE: &str = "\
:Product: Geophysical Alert Message wwv.txt
:Issued: 2026 Jan 03 0030 UTC
#
Solar-terrestrial indices for 02 January follow.
Solar flux 151 and estimated planetary A-index 48.
The estimated planetary K-index at 0000 UTC on 03 January was 5.67.
";
    const K: &str = r#"[{"time_tag":"2026-01-02T18:00:00","Kp":4.33,"a_running":30,"station_count":8},
        {"time_tag":"2026-01-02T21:00:00","Kp":5.67,"a_running":48,"station_count":8},
        {"time_tag":"soon","Kp":1.0},{"time_tag":"2026-01-03T00:00:00","Kp":12}]"#;
    const SCALES: &str = r#"{"0":{"DateStamp":"2026-01-03","TimeStamp":"00:10:00","R":{"Scale":"1","Text":"minor"},"S":{"Scale":"0","Text":"none"},"G":{"Scale":"2","Text":"moderate"}},
        "1":{"DateStamp":"2026-01-03","TimeStamp":"00:10:00","R":{"Scale":null,"Text":null},"S":{"Scale":null},"G":{"Scale":"3","Text":"strong"}},
        "2":{"DateStamp":"tomorrow"}}"#;

    /// Answers each request with what `of` has for its path, or 404.
    fn serve(
        count: usize,
        of: fn(&str) -> Option<String>,
    ) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", server.local_addr().unwrap());
        let thread = std::thread::spawn(move || {
            (0..count)
                .map(|_| {
                    let (mut to, _) = server.accept().unwrap();
                    let mut buf = [0; 2_048];
                    let n = to.read(&mut buf).unwrap();
                    let asked = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let path = asked.split(' ').nth(1).unwrap().to_owned();
                    let (status, text) = of(&path).map_or(("404 Not Found", String::new()), |t| ("200 OK", t));
                    let len = text.len();
                    write!(to, "HTTP/1.1 {status}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{text}").unwrap();
                    asked
                })
                .collect()
        });
        (at, thread)
    }

    #[test]
    fn each_file_gives_its_part_and_a_missing_one_is_said() {
        let (at, thread) = serve(4, |path| match path {
            "/text/daily-solar-indices.txt" => Some(DAILY.into()),
            "/products/noaa-planetary-k-index.json" => Some(K.into()),
            "/products/noaa-scales.json" => Some(SCALES.into()),
            _ => None,
        });
        let got = weather(&crate::services::build(false), &at, 7).unwrap();
        assert_eq!(
            (got.flux, got.sunspots, got.day.as_deref()),
            (Some(151), None, Some("2026-01-02"))
        );
        assert_eq!(got.a_index, None);
        assert_eq!(got.problems, ["A index: NOAA answered with code 404"]);
        assert_eq!(got.kp.len(), 2);
        assert_eq!(
            got.kp[1],
            Kp {
                from: "2026-01-02T21:00:00Z".into(),
                kp: 5.67
            }
        );
        let now = got.now.unwrap();
        assert_eq!((now.r, now.s, now.g), (Some(1), Some(0), Some(2)));
        assert_eq!(
            got.next,
            [Scales {
                day: "2026-01-03".into(),
                r: None,
                s: None,
                g: Some(3)
            }]
        );
        // Nothing about the operator goes out.
        for asked in thread.join().unwrap() {
            assert!(
                !asked.contains('?') && !asked.to_lowercase().contains("n0call"),
                "{asked}"
            );
        }
    }

    #[test]
    fn the_message_gives_the_a_index_and_nonsense_gives_nothing() {
        let mut to = Weather::default();
        message(MESSAGE, &mut to).unwrap();
        assert_eq!(
            (to.a_index, to.issued.as_deref()),
            (Some(48), Some("2026 Jan 03 0030 UTC"))
        );
        for text in [
            "",
            "{}",
            "[]",
            "[7]",
            "<html>",
            "9",
            "2026 13",
            "planetary A-index x",
            "null",
        ] {
            let mut to = Weather::default();
            for read in [daily, message, k_index, scales] {
                assert_eq!(read(text, &mut to), None, "{text}");
            }
            assert_eq!(to, Weather::default(), "{text}");
        }
    }

    #[test]
    fn only_a_whole_picture_of_a_known_view_is_shown() {
        let png = |wide: u32| {
            let mut all = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
            all.extend(wide.to_be_bytes());
            all.extend(1_280u32.to_be_bytes());
            all.extend(b"\x08\x02\0\0\0 made up \0\0\0\0IEND\xaeB`\x82");
            all
        };
        assert!(is_picture(&png(1_280)));
        assert!(!is_picture(&png(0)) && !is_picture(&png(90_000)));
        let whole = png(1_280);
        assert!((0..whole.len()).all(|n| !is_picture(&whole[..n])));

        let (at, thread) = serve(2, |path| {
            (path == "/images/animations/suvi/primary/171/latest.png").then(|| "<html>".into())
        });
        let agent = crate::services::build(false);
        let ask = |view: &str| sun(&agent, &at, view, 7).unwrap_err();
        assert!(ask("171").contains("does not know"));
        assert!(ask("304").contains("404"));
        // No other address can be made of it.
        assert!(ask("../../json").contains("no such picture"));
        thread.join().unwrap();
    }

    #[test]
    fn nothing_at_all_is_a_failure() {
        let (at, thread) = serve(4, |_| None);
        assert!(weather(&crate::services::build(false), &at, 7).is_err());
        thread.join().unwrap();
    }

    fn map(percent: impl Fn(i64, i64) -> i64) -> String {
        let all: Vec<_> = (0..360)
            .flat_map(|lon| (-90..=90).map(move |lat| (lon, lat)))
            .map(|(lon, lat)| [lon, lat, percent(lon, lat)])
            .collect();
        serde_json::json!({"Observation Time": "2026-01-03T00:00:00Z", "Forecast Time": "2026-01-03T00:50:00Z", "coordinates": all}).to_string()
    }

    #[test]
    fn neighbors_of_one_level_are_one_strip() {
        // Around the date line and around Greenwich.
        let got = aurora(
            &map(|lon, lat| match (lon, lat) {
                (170..=190, 65) => 35,
                (0..=4 | 355..=359, -70) => 50,
                (5, -70) => 12,
                (_, 0) => 9,
                _ => 0,
            }),
            3,
        )
        .unwrap();
        assert_eq!(got.at, "2026-01-03T00:50:00Z");
        assert_eq!(
            got.strips,
            [
                (2, -70, -5, 4),
                (0, -70, 5, 5),
                (1, 65, -180, -170),
                (1, 65, 170, 179)
            ]
        );
    }

    #[test]
    fn a_part_of_the_aurora_is_refused() {
        let whole = map(|_, _| 0);
        assert!(aurora(&whole, 0).unwrap().strips.is_empty());
        assert!(aurora(&whole.replacen("[0,-90,0],", "", 1), 0)
            .unwrap_err()
            .contains("not whole"));
        assert!(aurora(&whole.replacen("[0,-90,0]", "[0,-99,0]", 1), 0).is_err());
        assert!(aurora("{}", 0).is_err());
    }

    #[test]
    #[ignore = "reads the real files in the folder FATHOM_REAL_SKY"]
    fn real_files_are_read() {
        let dir = std::path::PathBuf::from(std::env::var("FATHOM_REAL_SKY").unwrap());
        let text = |file: &str| std::fs::read_to_string(dir.join(file)).unwrap();
        let mut to = Weather::default();
        daily(&text("daily-solar-indices.txt"), &mut to).unwrap();
        message(&text("wwv.txt"), &mut to).unwrap();
        k_index(&text("noaa-planetary-k-index.json"), &mut to).unwrap();
        scales(&text("noaa-scales.json"), &mut to).unwrap();
        println!("{to:?}");
        for view in VIEWS {
            let bytes = std::fs::read(dir.join(format!("{view}.png"))).unwrap();
            assert!(is_picture(&bytes), "{view}");
        }
        let lights = aurora(&text("ovation_aurora_latest.json"), 0).unwrap();
        println!("{} strips for {}", lights.strips.len(), lights.at);
        assert!(!lights.strips.is_empty());
    }

    #[test]
    fn an_answer_is_kept_and_a_failure_is_not_asked_again_at_once() {
        let all: Kept<u8> = Mutex::default();
        assert_eq!(
            kept(&all, EVERY_MS, 10, |_| Err("no".into())),
            Err("no".into())
        );
        assert!(kept(&all, EVERY_MS, 11, |_| panic!()).is_err());
        assert_eq!(kept(&all, EVERY_MS, 10 + AGAIN_MS, |_| Ok(1)), Ok(1));
        assert_eq!(
            kept(&all, EVERY_MS, 10 + AGAIN_MS + EVERY_MS - 1, |_| panic!()),
            Ok(1)
        );
        assert_eq!(
            kept(&all, EVERY_MS, 10 + AGAIN_MS + EVERY_MS, |_| Ok(2)),
            Ok(2)
        );
    }
}
