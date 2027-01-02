//! The weather radar of the United States, when the operator asks for it.
//!
//! Written from the files of NOAA's Multi-Radar/Multi-Sensor System as they
//! were on 2026-12-30, and from the World Meteorological Organization's
//! description of GRIB edition 2. NOAA puts them in a public store at Amazon,
//! where they may be used as desired. What is drawn is worked out from them:
//! the strongest echo in each tenth of a degree, in three steps. Nothing
//! about the operator is sent.

use std::io::{Cursor, Read};

use fathomlogger_core::utc_from_ms;
use serde::Serialize;
use ureq::Agent;

use crate::sky::{get, SOURCE};

pub const FROM: &str = "https://noaa-mrms-pds.s3.amazonaws.com";
/// Reflectivity close to the ground, checked by NOAA for false echoes.
const PRODUCT: &str = "CONUS/SeamlessHSR_00.00/";
/// A file comes every two minutes. One older than this is not looked for.
const BACK_MS: i64 = 30 * 60_000;
/// A file has 1.2 MB unpacked on a quiet day.
const LARGEST: u64 = 64 << 20;
/// The grid the files have: hundredths of a degree from the north-west corner.
const ACROSS: usize = 7_000;
const DOWN: usize = 3_500;
/// Points to one side of a square on the map.
const SQUARE: usize = 10;
/// Decibels (dBZ) from which each level starts.
pub const LEVELS: [f32; 3] = [20.0, 35.0, 50.0];

/// Level (0 to 2), then south, north, west and east in tenths of a degree.
pub type Box = (u8, i16, i16, i16, i16);

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Radar {
    /// The time of the picture, `2026-12-30T07:32:00Z`.
    pub at: String,
    pub boxes: Vec<Box>,
    pub fetched_ms: i64,
}

pub fn radar(agent: &Agent, from: &str, now: i64) -> Result<Radar, String> {
    let (day, time) = utc_from_ms(now - BACK_MS).map_err(|e| e.to_string())?;
    let day = day.to_adif();
    let file = |rest: &str| format!("{PRODUCT}{day}/MRMS_SeamlessHSR_00.00_{day}-{rest}");
    // The names sort by time, so this lists only the last half hour.
    let after = file(&time.to_adif());
    let list = get(
        agent,
        &format!("{from}/?list-type=2&prefix={PRODUCT}&start-after={after}"),
    )?;
    let list = String::from_utf8_lossy(&list);
    let newest = newest(&list).ok_or("NOAA has no radar picture of the last half hour")?;
    let bytes = get(agent, &format!("{from}/{newest}"))?;
    read(&bytes, now)
}

/// The last file in a list of the store. Its name goes into an address, so
/// only one of the usual form is taken.
fn newest(list: &str) -> Option<&str> {
    list.split("<Key>")
        .skip(1)
        .filter_map(|rest| rest.split_once("</Key>").map(|(key, _)| key))
        .filter(|key| {
            key.starts_with(PRODUCT)
                && key.ends_with(".grib2.gz")
                && !key.contains("..")
                && key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"/_.-".contains(&b))
        })
        .max()
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn short(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

/// GRIB writes a negative number as its size with the first bit set.
fn signed(bytes: &[u8], at: usize) -> Option<i32> {
    let n = short(bytes, at)?;
    let size = i32::from(n & 0x7fff);
    Some(if n & 0x8000 == 0 { size } else { -size })
}

fn read(packed: &[u8], now: i64) -> Result<Radar, String> {
    let odd = || format!("{SOURCE} gave a radar picture this app does not know");
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(packed)
        .take(LARGEST)
        .read_to_end(&mut bytes)
        .map_err(|_| format!("the radar picture from {SOURCE} is not whole"))?;
    let (at, scale, picture) = sections(&bytes).ok_or_else(odd)?;
    let levels = squares(picture, scale).ok_or_else(odd)?;
    Ok(Radar {
        at,
        boxes: boxes(&levels),
        fetched_ms: now,
    })
}

/// How a stored number becomes decibels: (`reference` + n × `step`) × `tens`.
#[derive(Clone, Copy)]
struct Scale {
    reference: f32,
    step: f32,
    tens: f32,
}

/// The time, the scale and the picture in a file with one field on the grid
/// this app knows. Anything else gives none.
fn sections(bytes: &[u8]) -> Option<(String, Scale, &[u8])> {
    if bytes.get(..4)? != b"GRIB" || bytes.get(7) != Some(&2) {
        return None;
    }
    let (mut at, mut time, mut grid, mut scale, mut picture) = (16, None, false, None, None);
    while bytes.get(at..at + 4)? != b"7777" {
        let length = number(bytes, at)? as usize;
        let part = bytes.get(at..at.checked_add(length)?)?;
        match *part.get(4)? {
            1 => {
                let two = |n: usize| part.get(n).copied();
                let (month, day) = (two(14)?, two(15)?);
                let (hour, minute, second) = (two(16)?, two(17)?, two(18)?);
                let year = short(part, 12)?;
                time = Some(format!(
                    "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"
                ));
            }
            // Latitude and longitude in millionths, from the north-west, row by row.
            3 => {
                grid = short(part, 12)? == 0
                    && number(part, 30)? as usize == ACROSS
                    && number(part, 34)? as usize == DOWN
                    && number(part, 46)? == 54_995_000
                    && number(part, 50)? == 230_005_000
                    && number(part, 63)? == 10_000
                    && number(part, 67)? == 10_000
                    && part.get(71) == Some(&0);
            }
            // The values are a PNG picture of two bytes a point.
            5 => {
                if short(part, 9)? != 41 || part.get(19) != Some(&16) {
                    return None;
                }
                scale = Some(Scale {
                    reference: f32::from_bits(number(part, 11)?),
                    step: 2f32.powi(signed(part, 15)?),
                    tens: 10f32.powi(-signed(part, 17)?),
                });
            }
            // No map of missing points.
            6 if part.get(5) != Some(&255) => return None,
            7 => picture = part.get(5..),
            _ => {}
        }
        at += length.max(5);
    }
    if !grid {
        return None;
    }
    Some((time?, scale?, picture?))
}

/// The level of each square, from the north-west, by its strongest echo.
fn squares(picture: &[u8], scale: Scale) -> Option<Vec<Option<u8>>> {
    let mut reader = png::Decoder::new(Cursor::new(picture)).read_info().ok()?;
    let info = reader.info();
    let known = info.width as usize == ACROSS
        && info.height as usize == DOWN
        && info.bit_depth == png::BitDepth::Sixteen
        && info.color_type == png::ColorType::Grayscale
        && !info.interlaced;
    if !known {
        return None;
    }
    // Echoes that are missing or out of reach are far below zero.
    let level = |n: u16| {
        let value = (scale.reference + f32::from(n) * scale.step) * scale.tens;
        LEVELS.iter().rposition(|l| value >= *l).map(|l| l as u8)
    };
    let across = ACROSS / SQUARE;
    let mut all = vec![None; across * (DOWN / SQUARE)];
    for down in 0..DOWN {
        let row = reader.next_row().ok()??;
        for (n, point) in row.data().as_chunks::<2>().0.iter().enumerate() {
            let to = &mut all[down / SQUARE * across + n / SQUARE];
            *to = (*to).max(level(u16::from_be_bytes(*point)));
        }
    }
    Some(all)
}

/// Neighbors of one level as one box: along the row, then down while the next
/// row has the same.
fn boxes(levels: &[Option<u8>]) -> Vec<Box> {
    let across = ACROSS / SQUARE;
    let mut done: Vec<Box> = Vec::new();
    // Of the row above, by where each begins.
    let mut open: Vec<Box> = Vec::new();
    for (down, row) in levels.chunks(across).enumerate() {
        // The corner is at 55° north and 130° west.
        let north = 550 - down as i16;
        let mut here = Vec::new();
        let mut from = 0;
        while from < across {
            let level = row[from];
            let to = (from..across).find(|n| row[*n] != level).unwrap_or(across);
            if let Some(level) = level {
                let (west, east) = (from as i16 - 1_300, to as i16 - 1_300);
                let above = open
                    .binary_search_by_key(&west, |b| b.3)
                    .ok()
                    .map(|n| open[n])
                    .filter(|b| (b.0, b.4) == (level, east));
                let top = above.map_or(north, |b| b.2);
                here.push((level, north - 1, top, west, east));
            }
            from = to;
        }
        // Those that did not go on are finished.
        done.extend(open.drain(..).filter(|b| {
            let on = here.binary_search_by_key(&b.3, |h| h.3).ok();
            on.is_none_or(|n| here[n].2 != b.2)
        }));
        open = here;
    }
    done.extend(open);
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A file like NOAA's, with the echoes that `echo` gives in dBZ.
    pub fn file(across: u32, echo: impl Fn(usize, usize) -> i32) -> Vec<u8> {
        let mut picture = Vec::new();
        let mut to = png::Encoder::new(&mut picture, across, DOWN as u32);
        to.set_color(png::ColorType::Grayscale);
        to.set_depth(png::BitDepth::Sixteen);
        let points: Vec<u8> = (0..DOWN)
            .flat_map(|y| (0..across as usize).map(move |x| (x, y)))
            .flat_map(|(x, y)| ((echo(x, y) * 10 + 9_990) as u16).to_be_bytes())
            .collect();
        to.write_header()
            .unwrap()
            .write_image_data(&points)
            .unwrap();
        let part = |n: u8, length: usize, set: &[(usize, &[u8])]| {
            let mut part = vec![0; length];
            part[..4].copy_from_slice(&(length as u32).to_be_bytes());
            part[4] = n;
            for (at, bytes) in set {
                part[*at..at + bytes.len()].copy_from_slice(bytes);
            }
            part
        };
        let n = |n: u32| n.to_be_bytes();
        let mut all = b"GRIB\0\0\xd1\x02\0\0\0\0\0\0\0\0".to_vec();
        all.extend(part(1, 21, &[(12, &[0x07, 0xea, 12, 30, 7, 32, 0])]));
        all.extend(part(
            3,
            72,
            &[
                (30, &n(across)),
                (34, &n(DOWN as u32)),
                (46, &n(54_995_000)),
                (50, &n(230_005_000)),
                (63, &n(10_000)),
                (67, &n(10_000)),
            ],
        ));
        let reference = (-9_990f32).to_be_bytes();
        all.extend(part(
            5,
            21,
            &[(10, &[41]), (11, &reference), (18, &[1]), (19, &[16])],
        ));
        all.extend(part(6, 6, &[(5, &[255])]));
        all.extend(part(7, 5 + picture.len(), &[(5, &picture)]));
        all.extend(b"7777");
        let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        packed.write_all(&all).unwrap();
        packed.finish().unwrap()
    }

    #[test]
    fn the_strongest_echo_of_a_square_gives_its_level() {
        let whole = file(ACROSS as u32, |x, y| match (x, y) {
            // Two rows of squares with one shape, and a strong point in one.
            (100..=119, 0..=19) => 25,
            (205, 5) => 52,
            // The south-east corner, and echoes that count for nothing.
            (6_999, 3_499) => 35,
            (300, 300) => 19,
            _ => -999,
        });
        let got = read(&whole, 7).unwrap();
        assert_eq!(
            (got.at.as_str(), got.fetched_ms),
            ("2026-12-30T07:32:00Z", 7)
        );
        assert_eq!(
            got.boxes,
            [
                (2, 549, 550, -1_280, -1_279),
                (0, 548, 550, -1_290, -1_288),
                (1, 200, 201, -601, -600),
            ]
        );
        // A part of a file, or another grid, is refused.
        assert!(read(&whole[..whole.len() - 40], 7).is_err());
        assert!(read(&file(700, |_, _| 30), 7).is_err());
        assert!(read(b"<html>", 7).is_err());
    }

    #[test]
    fn a_broken_file_gives_no_picture() {
        let mut bytes = Vec::new();
        flate2::read::GzDecoder::new(&file(ACROSS as u32, |_, _| 30)[..])
            .read_to_end(&mut bytes)
            .unwrap();
        assert!(sections(&bytes).is_some());
        for cut in [0, 5, 16, 40, 110, 140, bytes.len() - 4] {
            assert!(sections(&bytes[..cut]).is_none(), "{cut}");
        }
        // A length of zero or of more than there is ends the reading.
        for length in [0u32, 3, u32::MAX] {
            let mut bad = bytes.clone();
            bad[16..20].copy_from_slice(&length.to_be_bytes());
            assert!(sections(&bad).is_none(), "{length}");
        }
    }

    #[test]
    fn only_the_newest_file_of_the_usual_name_is_asked_for() {
        let key = |rest: &str| format!("<Contents><Key>{PRODUCT}{rest}</Key></Contents>");
        let list = [
            key("20261230/a-073000.grib2.gz"),
            key("20261230/a-073200.grib2.gz"),
            key("20261231/../x.grib2.gz"),
            key("20261231/a?b.grib2.gz"),
            "<Key>ALASKA/z.grib2.gz</Key>".into(),
        ]
        .concat();
        assert_eq!(
            newest(&list),
            Some(&*format!("{PRODUCT}20261230/a-073200.grib2.gz"))
        );
        assert_eq!(newest("<html>"), None);
    }

    #[test]
    #[ignore = "asks NOAA's public store, or reads the file FATHOM_RADAR_FILE"]
    fn the_real_picture_is_read() {
        let started = std::time::Instant::now();
        let now = crate::desk::now_ms();
        let got = match std::env::var("FATHOM_RADAR_FILE") {
            Ok(file) => read(&std::fs::read(file).unwrap(), now),
            Err(_) => radar(crate::services::agent(), FROM, now),
        }
        .unwrap();
        println!(
            "{} boxes at {}, in {:?}",
            got.boxes.len(),
            got.at,
            started.elapsed()
        );
        assert!(!got.boxes.is_empty());
        if let Ok(to) = std::env::var("FATHOM_RADAR_TO") {
            std::fs::write(to, serde_json::to_string(&got).unwrap()).unwrap();
        }
    }
}
