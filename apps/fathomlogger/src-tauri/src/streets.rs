//! The street map: pieces of OpenStreetMap, when the operator asks for them.
//!
//! They come from OpenFreeMap, whose terms of 2026-12-19 allow apps and allow
//! an app to keep an area for use without a network: a download the operator
//! starts, of at most 3,000 pieces and 50 MB, with at most 4 requests at once
//! and the name of the app in each. The limits here are theirs or stricter.
//! The server learns which pieces are asked for, so roughly where the
//! operator looks, and nothing else.
//!
//! Pieces that were shown stay in a file beside the log up to a limit, the
//! ones of a kept area until the operator removes it. The file is never the
//! log's, so losing it loses nothing.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use ureq::Agent;

use crate::services::bytes_up_to;

pub const FROM: &str = "https://tiles.openfreemap.org";
const SOURCE: &str = "OpenFreeMap";
/// The map does not come closer than this needs.
const CLOSEST: u8 = 11;
/// At once, for everything here.
const AT_ONCE: usize = 4;
/// Of those, for an area. One stays for what is being looked at.
const FOR_AREA: usize = 3;
/// In one area, well below the 3,000 that are allowed.
const AREA_PIECES: usize = 1_000;
/// Below the 50 MB that are allowed, since pieces under way still come.
const AREA_BYTES: i64 = 48_000_000;
/// Pieces outside of the areas.
const SHOWN_BYTES: i64 = 200_000_000;
const PIECE: u64 = 4 << 20;
const UNPACKED: u64 = 8 << 20;
const LONGEST: Duration = Duration::from_secs(30);
/// Roads change slowly. An older piece is asked for again when it is shown.
const OLD_MS: i64 = 60 * 86_400_000;
/// The address of the pieces has a date in it.
const ADDRESS_MS: i64 = 12 * 3_600_000;
const DAY_MS: i64 = 86_400_000;
/// Failures after which an area is left for later.
const ENOUGH: u32 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Piece {
    z: u8,
    x: u32,
    y: u32,
}

/// Degrees. `east` is the larger, past 180 for an area over the date line.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
pub struct Bounds {
    south: f64,
    north: f64,
    west: f64,
    east: f64,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Area {
    pub id: i64,
    pub name: String,
    /// Pieces that are here, of those it has.
    pub have: i64,
    pub of: i64,
    pub bytes: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Going {
    pub name: String,
    pub done: usize,
    pub of: usize,
    pub bytes: i64,
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct View {
    pub areas: Vec<Area>,
    /// Of the pieces that were shown and are in no area.
    pub shown: i64,
    pub going: Option<Going>,
}

/// How a download ended.
#[derive(Debug, PartialEq, Serialize)]
pub struct Ended {
    pub id: i64,
    /// Left out because the most that one download may have was reached.
    pub cut: usize,
    pub stopped: bool,
    pub problem: Option<String>,
}

pub struct Streets {
    file: PathBuf,
    db: Mutex<Option<Connection>>,
    asking: Mutex<usize>,
    freed: Condvar,
    /// When it was asked for, and with `{z}/{x}/{y}` in it.
    address: Mutex<Option<(i64, String)>>,
    going: Mutex<Option<Going>>,
    stop: AtomicBool,
    added: AtomicUsize,
}

fn held<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|p| p.into_inner())
}

fn kept_badly(e: rusqlite::Error) -> String {
    format!("the kept street map cannot be used: {e}")
}

/// One of the few requests there may be.
struct Slot<'a>(&'a Streets);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        *held(&self.0.asking) -= 1;
        self.0.freed.notify_one();
    }
}

impl Streets {
    pub fn open(logbook: &Path) -> Self {
        Self {
            file: logbook.with_file_name("streets.sqlite"),
            db: Mutex::default(),
            asking: Mutex::default(),
            freed: Condvar::new(),
            address: Mutex::default(),
            going: Mutex::default(),
            stop: AtomicBool::new(false),
            added: AtomicUsize::new(0),
        }
    }

    /// Nothing is written until the first piece comes.
    fn with<T>(
        &self,
        run: impl FnOnce(&mut Connection) -> rusqlite::Result<T>,
    ) -> Result<T, String> {
        let mut db = held(&self.db);
        if db.is_none() {
            let new = Connection::open(&self.file).map_err(kept_badly)?;
            new.execute_batch(
                "PRAGMA auto_vacuum = FULL;
                 PRAGMA journal_mode = WAL;
                 PRAGMA synchronous = NORMAL;
                 CREATE TABLE IF NOT EXISTS piece (
                   z INTEGER, x INTEGER, y INTEGER, size INTEGER NOT NULL,
                   fetched_ms INTEGER NOT NULL, used_ms INTEGER NOT NULL,
                   bytes BLOB NOT NULL, PRIMARY KEY (z, x, y));
                 CREATE TABLE IF NOT EXISTS area (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
                 CREATE TABLE IF NOT EXISTS area_piece (
                   area INTEGER, z INTEGER, x INTEGER, y INTEGER,
                   PRIMARY KEY (z, x, y, area)) WITHOUT ROWID;",
            )
            .map_err(kept_badly)?;
            *db = Some(new);
        }
        run(db.as_mut().expect("just opened")).map_err(kept_badly)
    }

    fn slot(&self) -> Slot<'_> {
        let mut asking = held(&self.asking);
        while *asking >= AT_ONCE {
            asking = self.freed.wait(asking).unwrap_or_else(|p| p.into_inner());
        }
        *asking += 1;
        Slot(self)
    }

    /// A piece as it was made, or nothing while it is not here and `ask` is off.
    pub fn tile(
        &self,
        agent: &Agent,
        from: &str,
        ask: bool,
        (z, x, y): (u8, u32, u32),
        now: i64,
    ) -> Result<Vec<u8>, String> {
        if z > CLOSEST || x >= 1 << z || y >= 1 << z {
            return Err("There is no such piece of the map".into());
        }
        let piece = Piece { z, x, y };
        let here = self.read(piece, now)?;
        if let Some((_, packed)) = here.as_ref().filter(|(at, _)| now - at < OLD_MS) {
            if let Ok(tile) = unpacked(packed) {
                return Ok(tile);
            }
        }
        let old = here.and_then(|(_, packed)| unpacked(&packed).ok());
        if !ask {
            return Ok(old.unwrap_or_default());
        }
        match (self.fetch(agent, from, piece, now), old) {
            (Ok(packed), _) => unpacked(&packed),
            (Err(_), Some(old)) => Ok(old),
            (Err(why), None) => Err(why),
        }
    }

    fn read(&self, p: Piece, now: i64) -> Result<Option<(i64, Vec<u8>)>, String> {
        if !self.file.exists() {
            return Ok(None);
        }
        self.with(|db| {
            let at = params![p.z, p.x, p.y];
            let found = db
                .query_row(
                    "SELECT fetched_ms, bytes, used_ms FROM piece WHERE z=?1 AND x=?2 AND y=?3",
                    at,
                    |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)?)),
                )
                .optional()?;
            if found.as_ref().is_some_and(|f| now - f.2 > DAY_MS) {
                db.execute(
                    "UPDATE piece SET used_ms=?4 WHERE z=?1 AND x=?2 AND y=?3",
                    params![p.z, p.x, p.y, now],
                )?;
            }
            Ok(found.map(|f| (f.0, f.1)))
        })
    }

    fn get(&self, agent: &Agent, at: &str) -> Result<Vec<u8>, String> {
        let _slot = self.slot();
        let sent = agent
            .get(at)
            .header("Accept-Encoding", "gzip")
            .config()
            .timeout_global(Some(LONGEST))
            .build()
            .call();
        let (status, bytes) =
            bytes_up_to(sent, PIECE + 1).map_err(|why| format!("{SOURCE} {why}"))?;
        match status {
            200 if bytes.is_empty() => Err(format!("{SOURCE} gave an empty answer")),
            200 if bytes.len() as u64 > PIECE => Err(format!("{SOURCE} gave too much")),
            200 => Ok(bytes),
            429 => Err(format!("{SOURCE} asks to wait. Try again later")),
            code => Err(format!("{SOURCE} answered with code {code}")),
        }
    }

    fn address(&self, agent: &Agent, from: &str, now: i64) -> Result<String, String> {
        // Held while asking, so that it is asked for once.
        let mut kept = held(&self.address);
        if let Some((_, address)) = kept.as_ref().filter(|(at, _)| now - at < ADDRESS_MS) {
            return Ok(address.clone());
        }
        let text = unpacked(&self.get(agent, &format!("{from}/planet"))?)?;
        let address = address_in(&text, from)
            .ok_or_else(|| format!("{SOURCE} gave an address this app does not know"))?;
        *kept = Some((now, address.clone()));
        Ok(address)
    }

    fn fetch(&self, agent: &Agent, from: &str, p: Piece, now: i64) -> Result<Vec<u8>, String> {
        let address = self
            .address(agent, from, now)?
            .replace("{z}", &p.z.to_string())
            .replace("{x}", &p.x.to_string())
            .replace("{y}", &p.y.to_string());
        let bytes = self.get(agent, &address)?;
        // Only a whole one is kept.
        unpacked(&bytes)?;
        self.with(|db| {
            db.execute(
                "INSERT OR REPLACE INTO piece (z, x, y, size, fetched_ms, used_ms, bytes)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)",
                params![p.z, p.x, p.y, bytes.len() as i64, now, bytes],
            )
        })?;
        if self.added.fetch_add(1, Ordering::Relaxed) % 50 == 49 {
            self.make_room(SHOWN_BYTES)?;
        }
        Ok(bytes)
    }

    /// Lets go of the pieces that were shown longest ago.
    fn make_room(&self, most: i64) -> Result<(), String> {
        self.with(|db| {
            db.execute(
                "DELETE FROM piece WHERE (z, x, y) IN (
                   SELECT z, x, y FROM (
                     SELECT z, x, y, SUM(size) OVER (ORDER BY used_ms DESC, z, x, y) AS sum
                     FROM piece WHERE (z, x, y) NOT IN (SELECT z, x, y FROM area_piece))
                   WHERE sum > ?1)",
                [most],
            )
        })
        .map(drop)
    }

    pub fn view(&self) -> Result<View, String> {
        let going = held(&self.going).clone();
        if !self.file.exists() {
            return Ok(View {
                going,
                ..View::default()
            });
        }
        self.with(|db| {
            let areas = db
                .prepare(
                    "SELECT id, name, COUNT(p.size), COUNT(*), COALESCE(SUM(p.size), 0)
                     FROM area JOIN area_piece a ON a.area = id
                     LEFT JOIN piece p USING (z, x, y)
                     GROUP BY id ORDER BY name COLLATE NOCASE, id",
                )?
                .query_map([], |r| {
                    Ok(Area {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        have: r.get(2)?,
                        of: r.get(3)?,
                        bytes: r.get(4)?,
                    })
                })?
                .collect::<Result<_, _>>()?;
            let shown = db.query_row(
                "SELECT COALESCE(SUM(size), 0) FROM piece
                 WHERE (z, x, y) NOT IN (SELECT z, x, y FROM area_piece)",
                [],
                |r| r.get(0),
            )?;
            Ok(View {
                areas,
                shown,
                going,
            })
        })
    }

    /// Keeps what the bounds hold, from the whole world down to as close as fits.
    pub fn keep(
        &self,
        agent: &Agent,
        from: &str,
        name: &str,
        bounds: Bounds,
        now: i64,
    ) -> Result<Ended, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Give the area a name".into());
        }
        let name: String = name.chars().take(60).collect();
        let pieces = pieces_of(bounds).ok_or("This part of the map cannot be kept")?;
        let _turn = self.begin(&name, pieces.len())?;
        // So that a wrong address or no network leaves no empty area.
        self.address(agent, from, now)?;
        let id = self.with(|db| {
            let all = db.transaction()?;
            all.execute("INSERT INTO area (name) VALUES (?1)", [&name])?;
            let id = all.last_insert_rowid();
            for p in &pieces {
                all.execute(
                    "INSERT INTO area_piece (area, z, x, y) VALUES (?1, ?2, ?3, ?4)",
                    params![id, p.z, p.x, p.y],
                )?;
            }
            all.commit()?;
            Ok(id)
        })?;
        self.fill(agent, from, id, now, AREA_BYTES)
    }

    /// Gets the pieces of an area that did not come the last time.
    pub fn complete(&self, agent: &Agent, from: &str, id: i64, now: i64) -> Result<Ended, String> {
        let name = self
            .view()?
            .areas
            .into_iter()
            .find(|a| a.id == id)
            .ok_or("This area is no longer kept")?
            .name;
        let _turn = self.begin(&name, 0)?;
        self.fill(agent, from, id, now, AREA_BYTES)
    }

    fn begin(&self, name: &str, of: usize) -> Result<Turn<'_>, String> {
        let mut going = held(&self.going);
        if going.is_some() {
            return Err("Another area is being downloaded. Wait for it or stop it".into());
        }
        *going = Some(Going {
            name: name.into(),
            done: 0,
            of,
            bytes: 0,
        });
        self.stop.store(false, Ordering::SeqCst);
        Ok(Turn(self))
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    fn fill(
        &self,
        agent: &Agent,
        from: &str,
        id: i64,
        now: i64,
        most: i64,
    ) -> Result<Ended, String> {
        let lacking: Vec<Piece> = self.with(|db| {
            db.prepare(
                "SELECT z, x, y FROM area_piece WHERE area=?1
                 AND (z, x, y) NOT IN (SELECT z, x, y FROM piece) ORDER BY z, x, y",
            )?
            .query_map([id], |r| {
                Ok(Piece {
                    z: r.get(0)?,
                    x: r.get(1)?,
                    y: r.get(2)?,
                })
            })?
            .collect()
        })?;
        if let Some(going) = held(&self.going).as_mut() {
            going.of = lacking.len();
        }
        let (next, bytes, failed) = (AtomicUsize::new(0), AtomicI64::new(0), AtomicU32::new(0));
        let problem = Mutex::new(None);
        let full = || bytes.load(Ordering::SeqCst) >= most;
        let over = || {
            self.stop.load(Ordering::SeqCst) || failed.load(Ordering::SeqCst) >= ENOUGH || full()
        };
        std::thread::scope(|all| {
            for _ in 0..FOR_AREA {
                all.spawn(|| {
                    while !over() {
                        let Some(&p) = lacking.get(next.fetch_add(1, Ordering::SeqCst)) else {
                            return;
                        };
                        match self.fetch(agent, from, p, now) {
                            Ok(got) => {
                                let sum = bytes.fetch_add(got.len() as i64, Ordering::SeqCst)
                                    + got.len() as i64;
                                if let Some(going) = held(&self.going).as_mut() {
                                    going.done += 1;
                                    going.bytes = going.bytes.max(sum);
                                }
                            }
                            Err(why) => {
                                failed.fetch_add(1, Ordering::SeqCst);
                                *held(&problem) = Some(why);
                            }
                        }
                    }
                });
            }
        });
        let stopped = self.stop.load(Ordering::SeqCst);
        let rest = lacking.get(next.load(Ordering::SeqCst)..).unwrap_or(&[]);
        // What one download may not have is no part of the area, so that
        // nobody gets it by asking again.
        let cut = if full() { rest } else { &[] };
        if !cut.is_empty() {
            self.with(|db| {
                let all = db.transaction()?;
                for p in cut {
                    all.execute(
                        "DELETE FROM area_piece WHERE area=?1 AND z=?2 AND x=?3 AND y=?4",
                        params![id, p.z, p.x, p.y],
                    )?;
                }
                all.commit()
            })?;
        }
        Ok(Ended {
            id,
            cut: cut.len(),
            stopped,
            problem: problem.into_inner().unwrap_or_else(|p| p.into_inner()),
        })
    }

    /// Removes an area with the pieces that no other one has, or without an
    /// `id` the pieces that were only shown.
    pub fn forget(&self, id: Option<i64>) -> Result<(), String> {
        if held(&self.going).is_some() {
            return Err("An area is being downloaded. Wait for it or stop it".into());
        }
        if !self.file.exists() {
            return Ok(());
        }
        self.with(|db| {
            let all = db.transaction()?;
            if let Some(id) = id {
                all.execute(
                    "DELETE FROM piece WHERE (z, x, y) IN (SELECT z, x, y FROM area_piece WHERE area=?1)
                     AND (z, x, y) NOT IN (SELECT z, x, y FROM area_piece WHERE area<>?1)",
                    [id],
                )?;
                all.execute("DELETE FROM area_piece WHERE area=?1", [id])?;
                all.execute("DELETE FROM area WHERE id=?1", [id])?;
            } else {
                all.execute(
                    "DELETE FROM piece WHERE (z, x, y) NOT IN (SELECT z, x, y FROM area_piece)",
                    [],
                )?;
            }
            all.commit()
        })
    }
}

/// The one download there may be.
struct Turn<'a>(&'a Streets);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *held(&self.0.going) = None;
    }
}

/// The address of the pieces. They are only asked for where the list came from.
fn address_in(text: &[u8], from: &str) -> Option<String> {
    let list: serde_json::Value = serde_json::from_slice(text).ok()?;
    let address = list.get("tiles")?.get(0)?.as_str()?;
    let date = address
        .strip_prefix(from)?
        .strip_prefix("/planet/")?
        .strip_suffix("/{z}/{x}/{y}.pbf")?;
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
    (!date.is_empty() && date.bytes().all(plain)).then(|| address.to_owned())
}

fn unpacked(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if !bytes.starts_with(&[0x1f, 0x8b]) {
        return Ok(bytes.to_vec());
    }
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .take(UNPACKED + 1)
        .read_to_end(&mut out)
        .map_err(|_| "a piece of the street map is not whole".to_owned())?;
    if out.len() as u64 > UNPACKED {
        return Err("a piece of the street map is too large".into());
    }
    Ok(out)
}

/// Level by level, as far as the number allows.
fn pieces_of(b: Bounds) -> Option<Vec<Piece>> {
    let usual = [b.south, b.north, b.west, b.east]
        .iter()
        .all(|d| d.is_finite() && d.abs() <= 540.0);
    if !usual || b.south >= b.north || b.west >= b.east {
        return None;
    }
    let mut all = Vec::new();
    for z in 0..=CLOSEST {
        let count = 1_i64 << z;
        let row = |lat: f64| {
            let lat = lat.clamp(-85.05, 85.05).to_radians();
            let down = (1.0 - lat.tan().asinh() / std::f64::consts::PI) / 2.0;
            ((down * count as f64) as i64).clamp(0, count - 1)
        };
        let column = |lon: f64| (lon + 180.0) / 360.0 * count as f64;
        let first = column(b.west).floor() as i64;
        let last = (column(b.east).ceil() as i64 - 1).clamp(first, first + count - 1);
        let rows = row(b.north)..=row(b.south);
        // Counted first, since a whole world close in is millions.
        let more = (last - first + 1) * (rows.end() - rows.start() + 1);
        if all.len() as i64 + more > AREA_PIECES as i64 {
            break;
        }
        let level: BTreeSet<Piece> = rows
            .flat_map(|y| (first..=last).map(move |x| (x, y)))
            .map(|(x, y)| Piece {
                z,
                x: x.rem_euclid(count) as u32,
                y: y as u32,
            })
            .collect();
        all.extend(level);
    }
    Some(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::Arc;

    const NOW: i64 = 1_800_000_000_000;

    struct Server {
        at: String,
        asked: Arc<Mutex<Vec<String>>>,
        most: Arc<AtomicUsize>,
    }

    /// Answers until the test ends. A piece is its own name, packed.
    fn serve(broken: &'static str) -> Server {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", server.local_addr().unwrap());
        let (asked, most) = (
            Arc::new(Mutex::new(Vec::new())),
            Arc::new(AtomicUsize::new(0)),
        );
        let made = Server {
            at: at.clone(),
            asked: asked.clone(),
            most: most.clone(),
        };
        let now = Arc::new(AtomicUsize::new(0));
        std::thread::spawn(move || {
            for to in server.incoming() {
                let (at, asked, most, now) = (at.clone(), asked.clone(), most.clone(), now.clone());
                std::thread::spawn(move || {
                    let mut to = to.unwrap();
                    let mut buf = [0; 2_048];
                    let n = to.read(&mut buf).unwrap();
                    let text = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let Some(path) = text.split(' ').nth(1).map(str::to_owned) else {
                        return;
                    };
                    most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(3));
                    asked.lock().unwrap().push(text);
                    let (status, body) = if path == "/planet" {
                        (
                            "200 OK",
                            format!(
                                r#"{{"tiles":["{at}/planet/20261227_pt/{{z}}/{{x}}/{{y}}.pbf"]}}"#
                            )
                            .into_bytes(),
                        )
                    } else if !broken.is_empty() && path.contains(broken) {
                        ("500 No", Vec::new())
                    } else {
                        (
                            "200 OK",
                            packed(path.trim_start_matches("/planet/20261227_pt/")),
                        )
                    };
                    now.fetch_sub(1, Ordering::SeqCst);
                    let _ = write!(to, "HTTP/1.1 {status}\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    let _ = to.write_all(&body);
                });
            }
        });
        made
    }

    fn packed(text: &str) -> Vec<u8> {
        let mut to = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        to.write_all(text.as_bytes()).unwrap();
        to.finish().unwrap()
    }

    fn folder(name: &str) -> PathBuf {
        let at = std::env::temp_dir().join(format!("fathom-streets-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).unwrap();
        at
    }

    const SMALL: Bounds = Bounds {
        south: 41.0,
        north: 42.0,
        west: -73.5,
        east: -72.0,
    };

    #[test]
    fn a_piece_is_asked_for_once_and_then_works_without_a_network() {
        let (folder, server) = (folder("once"), serve(""));
        let agent = crate::services::build(false);
        let of = Streets::open(&folder.join("log.sqlite"));
        let tile = |ask, now| of.tile(&agent, &server.at, ask, (3, 2, 2), now);
        assert_eq!(tile(false, NOW).unwrap(), b"");
        assert!(!folder.join("streets.sqlite").exists());
        assert!(server.asked.lock().unwrap().is_empty());
        for ask in [true, true, false] {
            assert_eq!(tile(ask, NOW).unwrap(), b"3/2/2.pbf");
        }
        let asked = server.asked.lock().unwrap().clone();
        assert_eq!(asked.len(), 2, "{asked:?}");
        let agent_line = asked[1].to_lowercase();
        assert!(agent_line.contains("user-agent: fathomlogger/"));
        // An old one is asked for again, and serves as long as no new one comes.
        assert_eq!(tile(false, NOW + 2 * OLD_MS).unwrap(), b"3/2/2.pbf");
        assert_eq!(tile(true, NOW + 2 * OLD_MS).unwrap(), b"3/2/2.pbf");
        assert_eq!(server.asked.lock().unwrap().len(), 4);
        assert_eq!(
            of.tile(
                &agent,
                "http://127.0.0.1:1",
                true,
                (3, 2, 2),
                NOW + 9 * OLD_MS
            )
            .unwrap(),
            b"3/2/2.pbf"
        );
        for wrong in [(12, 0, 0), (3, 8, 0), (3, 0, 8)] {
            assert!(of.tile(&agent, &server.at, true, wrong, NOW).is_err());
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_area_is_kept_whole_and_removed_without_the_pieces_of_another() {
        let (folder, server) = (folder("area"), serve(""));
        let agent = crate::services::build(false);
        let of = Streets::open(&folder.join("log.sqlite"));
        let one = of.keep(&agent, &server.at, " Camp ", SMALL, NOW).unwrap();
        assert_eq!((one.cut, one.stopped, &one.problem), (0, false, &None));
        let all = pieces_of(SMALL).unwrap();
        let view = of.view().unwrap();
        assert_eq!(view.areas.len(), 1);
        assert_eq!(
            (
                view.areas[0].name.as_str(),
                view.areas[0].have,
                view.areas[0].of
            ),
            ("Camp", all.len() as i64, all.len() as i64)
        );
        assert_eq!((view.going, view.shown), (None, 0));
        assert!(server.most.load(Ordering::SeqCst) <= AT_ONCE);
        let asked = server.asked.lock().unwrap().len();
        of.keep(&agent, &server.at, "Again", SMALL, NOW).unwrap();
        assert_eq!(server.asked.lock().unwrap().len(), asked);
        // Room is never made from an area.
        of.tile(&agent, &server.at, true, (5, 0, 0), NOW).unwrap();
        of.make_room(0).unwrap();
        assert_eq!(of.view().unwrap().shown, 0);
        of.forget(Some(one.id)).unwrap();
        let left = of.view().unwrap();
        assert_eq!(
            (left.areas.len(), left.areas[0].have),
            (1, all.len() as i64)
        );
        of.forget(Some(left.areas[0].id)).unwrap();
        assert_eq!(of.view().unwrap(), View::default());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_download_stops_at_its_limits_and_goes_on_after_failures() {
        let folder = folder("limits");
        let agent = crate::services::build(false);
        let of = Streets::open(&folder.join("log.sqlite"));
        let gone = of.keep(&agent, "http://127.0.0.1:1", "None", SMALL, NOW);
        assert!(gone.is_err());
        assert!(of.view().unwrap().areas.is_empty());
        let bad = serve("/11/");
        let ended = of.keep(&agent, &bad.at, "Camp", SMALL, NOW).unwrap();
        assert_eq!(
            ended.problem.as_deref(),
            Some("OpenFreeMap answered with code 500")
        );
        let before = of.view().unwrap().areas.remove(0);
        assert!(before.have < before.of);
        *held(&of.address) = None;
        let good = serve("");
        let ended = of.complete(&agent, &good.at, ended.id, NOW).unwrap();
        assert_eq!(ended.problem, None);
        let after = of.view().unwrap().areas.remove(0);
        assert_eq!((after.have, after.of), (before.of, before.of));
        // At the most bytes the rest is no part of the area.
        of.forget(Some(ended.id)).unwrap();
        of.with(|db| {
            db.execute("INSERT INTO area VALUES (7, 'Large')", [])?;
            for p in pieces_of(SMALL).unwrap() {
                db.execute(
                    "INSERT INTO area_piece VALUES (7, ?1, ?2, ?3)",
                    params![p.z, p.x, p.y],
                )?;
            }
            Ok(())
        })
        .unwrap();
        let ended = of.fill(&agent, &good.at, 7, NOW, 100).unwrap();
        assert!(ended.cut > 0);
        let cut = of.view().unwrap().areas.remove(0);
        assert_eq!(cut.have, cut.of);
        assert!(cut.have < 10);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_pieces_of_an_area_stay_within_the_terms() {
        let world = Bounds {
            south: -90.0,
            north: 90.0,
            west: -180.0,
            east: 180.0,
        };
        assert_eq!(pieces_of(world).unwrap().len(), 1 + 4 + 16 + 64 + 256);
        let small = pieces_of(SMALL).unwrap();
        assert!(small.len() <= AREA_PIECES && small.iter().any(|p| p.z == CLOSEST));
        // New York, as others number it.
        assert!(small.contains(&Piece {
            z: 9,
            x: 152,
            y: 190
        }));
        let over = pieces_of(Bounds {
            west: 170.0,
            east: 190.0,
            ..SMALL
        })
        .unwrap();
        assert!(
            over.contains(&Piece { z: 4, x: 0, y: 5 })
                && over.contains(&Piece { z: 4, x: 15, y: 5 })
        );
        assert!(pieces_of(Bounds {
            south: f64::NAN,
            ..SMALL
        })
        .is_none());
        assert!(pieces_of(Bounds {
            south: 50.0,
            ..SMALL
        })
        .is_none());
    }

    #[test]
    fn only_the_known_address_is_taken() {
        let of = |at: &str| address_in(format!(r#"{{"tiles":["{at}"]}}"#).as_bytes(), FROM);
        assert!(
            of("https://tiles.openfreemap.org/planet/20261227_080001_pt/{z}/{x}/{y}.pbf").is_some()
        );
        for wrong in [
            "https://example.org/planet/1/{z}/{x}/{y}.pbf",
            "https://tiles.openfreemap.org.example.org/planet/1/{z}/{x}/{y}.pbf",
            "https://tiles.openfreemap.org/planet/../x/{z}/{x}/{y}.pbf",
            "https://tiles.openfreemap.org/planet//{z}/{x}/{y}.pbf",
        ] {
            assert_eq!(of(wrong), None);
        }
        assert_eq!(address_in(b"<html>", FROM), None);
    }
}
