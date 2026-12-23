//! Public reference lists: who uses LoTW, eQSL and Club Log, and the parks and
//! summits. The operator fetches each one, or picks a file they already have.
//! A list is kept beside the logbook in one plain form, so it works offline,
//! and nothing about the operator is sent to get it.
//!
//! What a list says is shown beside a call or a reference. It never changes a
//! contact.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use fathomlogger_core::Grid;
use serde::{Deserialize, Serialize};

use crate::services::agent;

const LONGEST: Duration = Duration::from_secs(180);
/// The largest is about 11 MB, and one is packed down from 40.
const LARGEST: u64 = 200 << 20;
const WEEK_MS: i64 = 7 * 86_400_000;
/// After a failure, a fresh copy waits this long.
const AGAIN_MS: i64 = 6 * 3_600_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Lotw,
    Eqsl,
    Clublog,
    Parks,
    Summits,
}

impl Kind {
    const ALL: [Kind; 5] = [
        Kind::Lotw,
        Kind::Eqsl,
        Kind::Clublog,
        Kind::Parks,
        Kind::Summits,
    ];

    fn word(self) -> &'static str {
        match self {
            Kind::Lotw => "lotw",
            Kind::Eqsl => "eqsl",
            Kind::Clublog => "clublog",
            Kind::Parks => "parks",
            Kind::Summits => "summits",
        }
    }

    fn address(self) -> &'static str {
        match self {
            Kind::Lotw => "https://lotw.arrl.org/lotw-user-activity.csv",
            Kind::Eqsl => "https://www.eqsl.cc/qslcard/DownloadedFiles/AGMemberlist.txt",
            Kind::Clublog => "https://clublog.org/clublog-users.json.zip",
            Kind::Parks => "https://pota.app/all_parks_ext.csv",
            Kind::Summits => "https://storage.sota.org.uk/summitslist.csv",
        }
    }

    /// The fewest rows that make a real list. A shorter one is a cut or wrong
    /// answer and does not replace a good one.
    fn least(self) -> usize {
        1_000
    }
}

/// Lines sorted by what stands before the first tab, searched in place.
#[derive(Debug, Default)]
struct Table {
    text: String,
    lines: Vec<u32>,
}

fn key(line: &str) -> &str {
    line.split('\t').next().unwrap_or(line)
}

impl Table {
    fn new(text: String) -> Self {
        let mut lines = Vec::new();
        let mut at = 0;
        for line in text.split_inclusive('\n') {
            if !line.starts_with('#') && !line.trim().is_empty() {
                lines.push(at as u32);
            }
            at += line.len();
        }
        let mut table = Self { text, lines };
        let by = |t: &Self, a: u32, b: u32| key(t.line(a)).cmp(key(t.line(b)));
        if !table
            .lines
            .windows(2)
            .all(|w| by(&table, w[0], w[1]) != Ordering::Greater)
        {
            let mut lines = std::mem::take(&mut table.lines);
            lines.sort_by(|a, b| by(&table, *a, *b));
            table.lines = lines;
        }
        table
    }

    fn line(&self, at: u32) -> &str {
        let rest = &self.text[at as usize..];
        rest.split('\n').next().unwrap_or(rest)
    }

    fn get(&self, wanted: &str) -> Option<Vec<&str>> {
        let at = self
            .lines
            .binary_search_by(|at| key(self.line(*at)).cmp(wanted))
            .ok()?;
        Some(self.line(self.lines[at]).split('\t').collect())
    }
}

#[derive(Default)]
struct List {
    table: Arc<Table>,
    fetched_ms: i64,
    /// Fetch it again each week.
    fresh: bool,
    busy: bool,
    problem: String,
    tried_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListView {
    pub kind: Kind,
    pub rows: usize,
    /// When it was fetched or read from a file, or 0.
    pub fetched_ms: i64,
    pub fresh: bool,
    pub busy: bool,
    pub problem: String,
}

/// What the lists say of a call. A missing list says nothing, so `false` and
/// none mean "not in the list", if there is one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    /// The last upload to LoTW, `2026-12-01`.
    pub lotw: Option<String>,
    /// In eQSL's Authenticity Guaranteed list.
    pub eqsl: bool,
    /// The last upload to Club Log.
    pub clublog: Option<String>,
    /// Takes requests for cards through Club Log.
    pub oqrs: bool,
}

/// A park or summit.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    pub reference: String,
    pub name: String,
    /// The region and association of a summit, or the location codes of a park.
    pub area: String,
    pub grid: Option<String>,
    pub alt_m: Option<i32>,
    pub points: Option<u8>,
    /// Points added in the season the association sets.
    pub bonus: Option<u8>,
    /// How often it was activated, by the list.
    pub activations: Option<u32>,
    /// No longer counts, or not yet, on the day asked about.
    pub closed: bool,
}

pub struct Lists {
    folder: PathBuf,
    all: Mutex<BTreeMap<Kind, List>>,
}

impl Lists {
    /// The lists kept beside `logbook`.
    pub fn open(logbook: &Path) -> Self {
        let folder = logbook.with_extension("lists");
        let fresh: Vec<Kind> = std::fs::read(folder.join("fresh.json"))
            .ok()
            .and_then(|t| serde_json::from_slice(&t).ok())
            .unwrap_or_default();
        let read = |kind: Kind| {
            let mut list = List {
                fresh: fresh.contains(&kind),
                ..List::default()
            };
            if let Ok(text) =
                std::fs::read_to_string(folder.join(kind.word()).with_extension("tsv"))
            {
                let first = text.lines().next().and_then(|l| l.strip_prefix('#'));
                list.fetched_ms = first.and_then(|t| t.trim().parse().ok()).unwrap_or(0);
                list.table = Arc::new(Table::new(text));
            }
            (kind, list)
        };
        let all = Kind::ALL.into_iter().map(read).collect();
        Self {
            folder,
            all: Mutex::new(all),
        }
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<Kind, List>> {
        self.all.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn table(&self, kind: Kind) -> Arc<Table> {
        self.lock().entry(kind).or_default().table.clone()
    }

    pub fn view(&self) -> Vec<ListView> {
        let row = |(kind, list): (&Kind, &List)| ListView {
            kind: *kind,
            rows: list.table.lines.len(),
            fetched_ms: list.fetched_ms,
            fresh: list.fresh,
            busy: list.busy,
            problem: list.problem.clone(),
        };
        self.lock().iter().map(row).collect()
    }

    pub fn set_fresh(&self, kind: Kind, on: bool) -> Result<(), String> {
        let mut all = self.lock();
        all.entry(kind).or_default().fresh = on;
        let fresh: Vec<Kind> = all
            .iter()
            .filter(|(_, l)| l.fresh)
            .map(|(k, _)| *k)
            .collect();
        let text = serde_json::to_vec(&fresh).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&self.folder)
            .and_then(|()| std::fs::write(self.folder.join("fresh.json"), text))
            .map_err(|e| format!("cannot keep the choice: {e}"))
    }

    pub fn forget(&self, kind: Kind) -> Result<(), String> {
        let file = self.folder.join(kind.word()).with_extension("tsv");
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("cannot delete the list: {e}"))
            }
            _ => {}
        }
        let mut all = self.lock();
        let fresh = all.get(&kind).is_some_and(|l| l.fresh);
        all.insert(
            kind,
            List {
                fresh,
                ..List::default()
            },
        );
        Ok(())
    }

    pub fn fetch(&self, kind: Kind, now_ms: i64) -> Result<(), String> {
        self.renew(kind, now_ms, || download(kind.address()))
    }

    /// Take a list from a file, as its site gives it.
    pub fn read(&self, kind: Kind, file: &Path, now_ms: i64) -> Result<(), String> {
        self.renew(kind, now_ms, || {
            let mut bytes = Vec::new();
            std::fs::File::open(file)
                .and_then(|f| f.take(LARGEST).read_to_end(&mut bytes))
                .map_err(|e| format!("cannot read the file: {e}"))?;
            Ok(bytes)
        })
    }

    fn renew(
        &self,
        kind: Kind,
        now_ms: i64,
        get: impl FnOnce() -> Result<Vec<u8>, String>,
    ) -> Result<(), String> {
        {
            let mut all = self.lock();
            let list = all.entry(kind).or_default();
            if list.busy {
                return Err("it is being fetched already".into());
            }
            (list.busy, list.tried_ms) = (true, now_ms);
        }
        let made = get()
            .and_then(|bytes| plain(kind, &bytes))
            .and_then(|rows| {
                if rows.len() < kind.least() {
                    return Err("that is not the whole list. The one kept is unchanged".into());
                }
                let text = format!(
                    "#{now_ms}\n{}\n",
                    rows.into_values().collect::<Vec<_>>().join("\n")
                );
                // A crash leaves the old list or the new one, never half of one.
                let file = self.folder.join(kind.word());
                std::fs::create_dir_all(&self.folder)
                    .and_then(|()| std::fs::write(file.with_extension("part"), &text))
                    .and_then(|()| {
                        std::fs::rename(file.with_extension("part"), file.with_extension("tsv"))
                    })
                    .map_err(|e| format!("cannot keep the list: {e}"))?;
                Ok(Table::new(text))
            });
        let mut all = self.lock();
        let list = all.entry(kind).or_default();
        list.busy = false;
        match made {
            Ok(table) => {
                list.table = Arc::new(table);
                list.fetched_ms = now_ms;
                list.problem.clear();
                Ok(())
            }
            Err(why) => {
                list.problem.clone_from(&why);
                Err(why)
            }
        }
    }

    /// The list to fetch again now, if one is a week old and kept fresh.
    pub fn due(&self, now_ms: i64) -> Option<Kind> {
        self.lock()
            .iter()
            .find(|(_, l)| {
                l.fresh
                    && !l.busy
                    && now_ms - l.fetched_ms >= WEEK_MS
                    && now_ms - l.tried_ms >= AGAIN_MS
            })
            .map(|(kind, _)| *kind)
    }

    /// What the lists say of each call. One that no list has is left out.
    pub fn members(&self, calls: &[String]) -> HashMap<String, Member> {
        let [lotw, eqsl, clublog] = [Kind::Lotw, Kind::Eqsl, Kind::Clublog].map(|k| self.table(k));
        calls
            .iter()
            .filter_map(|call| {
                let name = call.trim().to_ascii_uppercase();
                let club = clublog.get(&name);
                let day =
                    |row: &Vec<&str>| row.get(1).filter(|d| !d.is_empty()).map(|d| d.to_string());
                let member = Member {
                    lotw: lotw.get(&name).as_ref().and_then(day),
                    eqsl: eqsl.get(&name).is_some(),
                    oqrs: club.as_ref().is_some_and(|r| r.get(2) == Some(&"1")),
                    clublog: club.as_ref().and_then(day),
                };
                (member != Member::default()).then_some((call.clone(), member))
            })
            .collect()
    }

    /// A park or summit, by the lists. `today` is `20261217`.
    pub fn place(&self, reference: &str, today: &str) -> Option<Place> {
        let reference = reference.trim().to_ascii_uppercase();
        let grid = |lat: &str, lon: &str| {
            Grid::at(lat.parse().ok()?, lon.parse().ok()?).map(|g| g.as_str().to_string())
        };
        if reference.contains('/') {
            let table = self.table(Kind::Summits);
            let row = table.get(&reference)?;
            let [_, name, alt, points, bonus, region, association, lat, lon, from, to, count] =
                row[..]
            else {
                return None;
            };
            return Some(Place {
                name: name.into(),
                area: format!("{region}, {association}"),
                grid: grid(lat, lon),
                alt_m: alt.parse().ok(),
                points: points.parse().ok(),
                bonus: bonus.parse().ok().filter(|b| *b > 0),
                activations: count.parse().ok(),
                closed: (!from.is_empty() && today < from) || (!to.is_empty() && today > to),
                reference,
            });
        }
        let table = self.table(Kind::Parks);
        let row = table.get(&reference)?;
        let [_, name, area, lat, lon, given, active] = row[..] else {
            return None;
        };
        Some(Place {
            name: name.into(),
            area: area.into(),
            grid: Grid::parse(given)
                .ok()
                .map(|g| g.as_str().into())
                .or_else(|| grid(lat, lon)),
            closed: active == "0",
            reference,
            ..Place::default()
        })
    }
}

fn download(at: &str) -> Result<Vec<u8>, String> {
    let sent = agent()
        .get(at)
        .config()
        .timeout_global(Some(LONGEST))
        .build()
        .call();
    let answer = sent.map_err(|e| format!("could not be reached: {e}"))?;
    if answer.status().as_u16() != 200 {
        return Err(format!(
            "the site answered with code {}",
            answer.status().as_u16()
        ));
    }
    let whole: Option<u64> = answer
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok()?.parse().ok());
    let mut bytes = Vec::new();
    answer
        .into_body()
        .into_reader()
        .take(LARGEST)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("the site stopped answering: {e}"))?;
    if whole.is_some_and(|n| n != bytes.len() as u64) {
        return Err("the list broke off".into());
    }
    Ok(bytes)
}

/// The rows of a list as its site gives it, by key.
fn plain(kind: Kind, bytes: &[u8]) -> Result<BTreeMap<String, String>, String> {
    let unpacked;
    let bytes = if bytes.starts_with(b"PK\x03\x04") {
        unpacked = unzip(bytes)?;
        &unpacked[..]
    } else {
        bytes
    };
    if kind == Kind::Clublog {
        return clublog(bytes);
    }
    let text = String::from_utf8_lossy(bytes);
    let mut rows = BTreeMap::new();
    let mut add = |key: &str, rest: &[&str]| {
        let key = key.trim().to_ascii_uppercase();
        if !key.is_empty() && key.len() <= 24 && !key.contains(char::is_whitespace) {
            let line = [&[key.as_str()], rest].concat().join("\t");
            rows.insert(key, line);
        }
    };
    match kind {
        Kind::Lotw => {
            for line in text.lines() {
                if let [call, day, ..] = line.split(',').collect::<Vec<_>>()[..] {
                    if day.len() == 10 {
                        add(call, &[day]);
                    }
                }
            }
        }
        // Its first line says what it is.
        Kind::Eqsl => text.lines().skip(1).for_each(|call| add(call, &[])),
        Kind::Parks | Kind::Summits => {
            let mut lines = csv(&text);
            let names: &[&str] = if kind == Kind::Parks {
                &[
                    "reference",
                    "name",
                    "locationDesc",
                    "latitude",
                    "longitude",
                    "grid",
                    "active",
                ]
            } else {
                &[
                    "SummitCode",
                    "SummitName",
                    "AltM",
                    "Points",
                    "BonusPoints",
                    "RegionName",
                    "AssociationName",
                    "Latitude",
                    "Longitude",
                    "ValidFrom",
                    "ValidTo",
                    "ActivationCount",
                ]
            };
            // The summit list starts with a line about itself.
            let head = lines
                .by_ref()
                .take(3)
                .find(|l| l.iter().any(|c| c == names[0]));
            let head = head.ok_or("that is not the list")?;
            let at: Vec<usize> = names
                .iter()
                .map(|n| head.iter().position(|c| c == n))
                .collect::<Option<_>>()
                .ok_or("the list has changed its form")?;
            for line in lines {
                let cells: Option<Vec<String>> = at
                    .iter()
                    .zip(names)
                    .map(|(i, n)| {
                        line.get(*i).map(|c| {
                            if n.starts_with("Valid") {
                                day(c)
                            } else {
                                c.clone()
                            }
                        })
                    })
                    .collect();
                if let Some(cells) = cells {
                    let rest: Vec<&str> = cells[1..].iter().map(String::as_str).collect();
                    add(&cells[0], &rest);
                }
            }
        }
        Kind::Clublog => {}
    }
    Ok(rows)
}

/// `31/12/2099` as `20991231`, or empty.
fn day(text: &str) -> String {
    match text.split('/').collect::<Vec<_>>()[..] {
        [d, m, y] if y.len() == 4 => format!("{y}{m:0>2}{d:0>2}"),
        _ => String::new(),
    }
}

fn clublog(bytes: &[u8]) -> Result<BTreeMap<String, String>, String> {
    #[derive(Deserialize)]
    struct User {
        #[serde(default)]
        lastupload: Option<String>,
        #[serde(default)]
        oqrs: bool,
    }
    let users: HashMap<String, User> = serde_json::from_slice(bytes)
        .map_err(|_| "that is not the whole list of Club Log users")?;
    Ok(users
        .into_iter()
        // `N0CALL_1` is another log of the same call.
        .filter(|(call, u)| !call.contains('_') && (u.oqrs || u.lastupload.is_some()))
        .map(|(call, u)| {
            let day = u
                .lastupload
                .as_deref()
                .and_then(|d| d.get(..10))
                .unwrap_or("");
            let call = call.to_ascii_uppercase();
            let line = format!("{call}\t{day}\t{}", u8::from(u.oqrs));
            (call, line)
        })
        .collect())
}

/// The first file in a zip archive.
fn unzip(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let two = |at: usize| {
        bytes
            .get(at..at + 2)
            .map(|b| usize::from(b[0]) + 256 * usize::from(b[1]))
    };
    let packed = || {
        let (method, name, extra) = (two(8)?, two(26)?, two(28)?);
        (method == 8).then_some(())?;
        bytes.get(30 + name + extra..)
    };
    let packed = packed().ok_or("the archive cannot be read")?;
    let mut out = Vec::new();
    flate2::read::DeflateDecoder::new(packed)
        .take(LARGEST)
        .read_to_end(&mut out)
        .map_err(|_| "the archive is broken")?;
    Ok(out)
}

/// The rows of a CSV file. Tabs and line ends inside a cell become spaces.
fn csv(text: &str) -> impl Iterator<Item = Vec<String>> + '_ {
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    std::iter::from_fn(move || {
        chars.peek()?;
        let (mut row, mut cell, mut quoted) = (Vec::new(), String::new(), false);
        while let Some(c) = chars.next() {
            match c {
                '"' if quoted && chars.peek() == Some(&'"') => {
                    chars.next();
                    cell.push('"');
                }
                '"' => quoted = !quoted,
                ',' if !quoted => row.push(std::mem::take(&mut cell)),
                '\n' if !quoted => break,
                '\r' => {}
                c if c.is_control() => cell.push(' '),
                c => cell.push(c),
            }
        }
        row.push(cell);
        Some(row)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filler(line: impl Fn(usize) -> String) -> String {
        (0..1_000).map(|i| line(i) + "\n").collect()
    }

    fn folder(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("fathomlogger-lists-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn zip(text: &str) -> Vec<u8> {
        use std::io::Write;
        let mut packed =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
        packed.write_all(text.as_bytes()).unwrap();
        let mut out = b"PK\x03\x04\x14\0\x08\0\x08\0".to_vec();
        out.extend([0; 16]);
        out.extend([1, 0, 0, 0, b'a']);
        out.extend(packed.finish().unwrap());
        out
    }

    #[test]
    fn members_are_told_by_each_list_and_kept_for_offline() {
        let dir = folder("members");
        let log = dir.join("log.sqlite");
        let lists = Lists::open(&log);
        assert!(lists.members(&["K1ABC".into()]).is_empty());
        let take = |kind, bytes: Vec<u8>, now| lists.renew(kind, now, || Ok(bytes));
        let lotw =
            filler(|i| format!("N0CALL/{i},2020-01-01,00:00:00")) + "K1ABC,2026-12-01,10:11:12\n";
        take(Kind::Lotw, lotw.into(), 5).unwrap();
        take(
            Kind::Eqsl,
            ("List of AG members\n".to_string() + &filler(|i| format!("N0CALL/{i}")) + "k1abd")
                .into(),
            6,
        )
        .unwrap();
        let users: Vec<String> = (0..1_000)
            .map(|i| format!(r#""N0CALL/{i}":{{"lastupload":null,"oqrs":true}}"#))
            .collect();
        let users = format!(
            r#"{{{},"K1ABC":{{"lastupload":"2026-11-02 01:02:03","oqrs":true,"locator":"FN31"}},"K1ABC_1":{{"oqrs":false}}}}"#,
            users.join(",")
        );
        take(Kind::Clublog, zip(&users), 7).unwrap();
        let ask = |lists: &Lists| lists.members(&["k1abc".into(), "K1ABD".into(), "W1AMXY".into()]);
        let got = ask(&lists);
        assert_eq!(got.len(), 2);
        assert_eq!(
            got["k1abc"],
            Member {
                lotw: Some("2026-12-01".into()),
                eqsl: false,
                clublog: Some("2026-11-02".into()),
                oqrs: true
            }
        );
        assert!(got["K1ABD"].eqsl);

        // A cut answer keeps the good list and says why.
        assert!(take(Kind::Lotw, b"K1ABC,2026".to_vec(), 9)
            .unwrap_err()
            .contains("not the whole"));
        assert!(take(Kind::Clublog, zip(&users[..900]), 9).is_err());
        assert!(!lists.view()[0].problem.is_empty());
        assert_eq!(ask(&lists), got);
        // The next start needs no network.
        let again = Lists::open(&log);
        assert_eq!(ask(&again), got);
        assert_eq!(
            (again.view()[0].rows, again.view()[0].fetched_ms),
            (1_001, 5)
        );

        // Fetched again by itself only when that is chosen, and once a week.
        assert_eq!(again.due(WEEK_MS + 5), None);
        again.set_fresh(Kind::Lotw, true).unwrap();
        assert_eq!(
            (again.due(WEEK_MS + 4), again.due(WEEK_MS + 5)),
            (None, Some(Kind::Lotw))
        );
        assert!(Lists::open(&log).view()[0].fresh);
        again
            .renew(Kind::Lotw, WEEK_MS + 5, || Err("offline".into()))
            .unwrap_err();
        assert_eq!(again.due(WEEK_MS + 6), None);
        again.forget(Kind::Lotw).unwrap();
        assert_eq!(Lists::open(&log).view()[0].rows, 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn parks_and_summits_give_their_details() {
        let dir = folder("places");
        let lists = Lists::open(&dir.join("log.sqlite"));
        let head = "SOTA Summits List (Date=17/12/2026)\nSummitCode,AssociationName,RegionName,SummitName,AltM,AltFt,GridRef1,GridRef2,Longitude,Latitude,Points,BonusPoints,ValidFrom,ValidTo,ActivationCount,ActivationDate,ActivationCall\n";
        let row = |code: &str, to: &str| {
            format!("{code},Example,\"East, Hills\",\"The \"\"Example\"\" Peak\",500,1640,-72.5,41.5,-72.5,41.5,4,3,01/01/2010,{to},7,17/12/2026,N0CALL")
        };
        let text = format!(
            "{head}{}{}\n{}",
            filler(|i| row(&format!("W1/ZZ-{i:03}"), "31/12/2099")),
            row("W1/AA-001", "31/12/2099"),
            row("W1/AA-002", "01/02/2020")
        );
        lists.renew(Kind::Summits, 1, || Ok(text.into())).unwrap();
        let summit = lists.place("w1/aa-001", "20261217").unwrap();
        assert_eq!(
            (summit.name.as_str(), summit.area.as_str()),
            ("The \"Example\" Peak", "East, Hills, Example")
        );
        assert_eq!(
            (
                summit.alt_m,
                summit.points,
                summit.bonus,
                summit.activations
            ),
            (Some(500), Some(4), Some(3), Some(7))
        );
        assert_eq!(
            (summit.grid.as_deref(), summit.closed),
            (Some("FN31SM"), false)
        );
        assert!(lists.place("W1/AA-002", "20261217").unwrap().closed);

        let parks = format!("\"reference\",\"name\",\"active\",\"entityId\",\"locationDesc\",\"latitude\",\"longitude\",\"grid\"\n{}\"US-9998\",\"Example Park\",\"0\",\"291\",\"US-CT,US-MA\",\"41.5\",\"-72.5\",\"FN31sl\"\n", filler(|i| format!("\"XX-{i:04}\",\"P\",\"1\",\"1\",\"US-CT\",\"\",\"\",\"\"")));
        lists.renew(Kind::Parks, 1, || Ok(parks.into())).unwrap();
        let park = lists.place("US-9998", "20261217").unwrap();
        assert_eq!(
            (park.area.as_str(), park.grid.as_deref(), park.closed),
            ("US-CT,US-MA", Some("FN31SL"), true)
        );
        assert_eq!(lists.place("XX-0001", "").unwrap().grid, None);
        assert_eq!(
            (lists.place("US-0000", ""), lists.place("", "")),
            (None, None)
        );
        assert!(plain(Kind::Parks, b"a,b\n1,2").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
