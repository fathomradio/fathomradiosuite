//! Public reference lists: who uses LoTW, eQSL and Club Log, and the parks and
//! summits. The operator fetches each one, or picks a file they already have.
//! A list is kept beside the logbook in one plain form, so it works offline,
//! and nothing about the operator is sent to get it.
//!
//! One list is the operator's own: the parks they hunted, from the file that the
//! Parks on the Air site gives them. It is only read from a file.
//!
//! What a list says is shown beside a call or a reference. It never changes a
//! contact.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use fathomlogger_core::{km_between, Grid, ParkRef};
use serde::{Deserialize, Serialize};

use crate::lookup::Station;
use crate::services::agent;

const LONGEST: Duration = Duration::from_secs(1_800);
/// The FCC's archive is about 190 MB. The others are far smaller.
const LARGEST: u64 = 400 << 20;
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
    /// US licenses, from the FCC.
    Us,
    /// Canadian call signs, from the government.
    Canada,
    /// The counties each US ZIP code is in, from the Census Bureau.
    Zips,
    /// The parks the operator hunted, by the park site.
    Hunted,
}

impl Kind {
    pub const ALL: [Kind; 9] = [
        Kind::Lotw,
        Kind::Eqsl,
        Kind::Clublog,
        Kind::Parks,
        Kind::Summits,
        Kind::Us,
        Kind::Canada,
        Kind::Zips,
        Kind::Hunted,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Kind::Lotw => "lotw",
            Kind::Eqsl => "eqsl",
            Kind::Clublog => "clublog",
            Kind::Parks => "parks",
            Kind::Summits => "summits",
            Kind::Us => "us",
            Kind::Canada => "canada",
            Kind::Zips => "zips",
            Kind::Hunted => "hunted",
        }
    }

    /// None for a list that only the operator can get.
    fn address(self) -> Option<&'static str> {
        Some(match self {
            Kind::Lotw => "https://lotw.arrl.org/lotw-user-activity.csv",
            Kind::Eqsl => "https://www.eqsl.cc/qslcard/DownloadedFiles/AGMemberlist.txt",
            Kind::Clublog => "https://clublog.org/clublog-users.json.zip",
            Kind::Parks => "https://pota.app/all_parks_ext.csv",
            Kind::Summits => "https://storage.sota.org.uk/summitslist.csv",
            Kind::Us => "https://data.fcc.gov/download/pub/uls/complete/l_amat.zip",
            Kind::Canada => "https://apc-cap.ic.gc.ca/datafiles/amateur_delim.zip",
            Kind::Zips => "https://www2.census.gov/geo/docs/maps-data/data/rel2020/zcta520/tab20_zcta520_county20_natl.txt",
            Kind::Hunted => return None,
        })
    }

    /// The fewest rows that make a real list. A shorter one is a cut or wrong
    /// answer and does not replace a good one.
    fn least(self) -> usize {
        match self {
            Kind::Hunted => 1,
            _ => 1_000,
        }
    }
}

/// Lines sorted by what stands before the first tab, searched in place.
#[derive(Debug, Default)]
struct Table {
    text: String,
    lines: Vec<u32>,
}

/// A list as its file has it: when it was fetched, then its rows.
fn kept(text: String) -> List {
    let first = text.lines().next().and_then(|l| l.strip_prefix('#'));
    List {
        fetched_ms: first.and_then(|t| t.trim().parse().ok()).unwrap_or(0),
        table: Arc::new(Table::new(text)),
        ..List::default()
    }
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
    /// Contacts with this park that the park site credits the operator with.
    pub hunted: Option<u32>,
    /// No longer counts, or not yet, on the day asked about.
    pub closed: bool,
}

#[derive(Default)]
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
            let text = std::fs::read_to_string(folder.join(kind.word()).with_extension("tsv"));
            let list = List {
                fresh: fresh.contains(&kind),
                ..text.map(kept).unwrap_or_default()
            };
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
            .and_then(|()| crate::keep::write(&self.folder.join("fresh.json"), text))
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
        let at = kind
            .address()
            .ok_or("the site gives this list only to you. Read it from a file")?;
        self.renew(kind, now_ms, || download(at))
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
            .and_then(|bytes| match kind {
                Kind::Us | Kind::Canada | Kind::Zips => callbook(kind, &bytes),
                _ => Ok(plain(kind, &bytes)?.into_values().collect()),
            })
            .and_then(|rows: Vec<String>| {
                if rows.len() < kind.least() {
                    return Err("that is not the whole list. The one kept is unchanged".into());
                }
                let text = format!("#{now_ms}\n{}\n", rows.join("\n"));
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

    /// The file of each list that is kept.
    pub fn files(&self) -> Vec<(Kind, PathBuf)> {
        self.lock()
            .iter()
            .filter(|(_, l)| !l.table.lines.is_empty())
            .map(|(k, _)| (*k, self.folder.join(k.word()).with_extension("tsv")))
            .collect()
    }

    /// Take a list another computer kept, unless this one's is as new.
    /// Whether it was taken.
    pub fn adopt(&self, kind: Kind, file: &Path) -> Result<bool, String> {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let list = kept(text);
        let mut all = self.lock();
        let own = all.entry(kind).or_default();
        if own.busy || list.table.lines.is_empty() || own.fetched_ms >= list.fetched_ms {
            return Ok(false);
        }
        let to = self.folder.join(kind.word());
        std::fs::create_dir_all(&self.folder)
            .and_then(|()| std::fs::copy(file, to.with_extension("part")))
            .and_then(|_| std::fs::rename(to.with_extension("part"), to.with_extension("tsv")))
            .map_err(|e| format!("cannot keep the list: {e}"))?;
        *own = List {
            fresh: own.fresh,
            ..list
        };
        Ok(true)
    }

    /// The list to fetch again now, if one is a week old and kept fresh.
    pub fn due(&self, now_ms: i64) -> Option<Kind> {
        self.lock()
            .iter()
            .find(|(kind, l)| {
                l.fresh
                    && kind.address().is_some()
                    && !l.busy
                    && now_ms - l.fetched_ms >= WEEK_MS
                    && now_ms - l.tried_ms >= AGAIN_MS
            })
            .map(|(kind, _)| *kind)
    }

    /// The parks the operator hunted, by the park site.
    pub fn hunted(&self) -> Vec<String> {
        let table = self.table(Kind::Hunted);
        let all = table.lines.iter().map(|at| key(table.line(*at)).into());
        all.collect()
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
                hunted: None,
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
            hunted: self
                .table(Kind::Hunted)
                .get(&reference)
                .and_then(|row| row.get(1)?.parse().ok()),
            reference,
            ..Place::default()
        })
    }
}

/// Where a line of the park or summit list is, in degrees north and east.
/// The exact point, or the middle of the grid it gives.
fn point(row: &[&str]) -> Option<(f64, f64)> {
    let (lat, lon, given) = match row.len() {
        7 => (row[3], row[4], row[5]),
        12 => (row[7], row[8], ""),
        _ => return None,
    };
    let exact = lat.parse().ok().zip(lon.parse().ok());
    exact
        .filter(|(lat, lon): &(f64, f64)| lat.abs() <= 90.0 && lon.abs() <= 180.0)
        .or_else(|| Some(Grid::parse(given).ok()?.centre()))
}

/// A listed park or summit and how far away its point is.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NearPlace {
    #[serde(flatten)]
    pub place: Place,
    pub lat: f64,
    pub lon: f64,
    pub km: f64,
}

impl Lists {
    /// The parks and summits within `km` of a point, the nearest first, and
    /// whether there were more than `most`. Places that no longer count on
    /// `today` are left out.
    pub fn near(
        &self,
        from: (f64, f64),
        km: f64,
        today: &str,
        most: usize,
    ) -> (Vec<NearPlace>, bool) {
        // A degree of latitude is 111.2 km. The rest is measured only here.
        let high = km / 111.0;
        let mut found = Vec::new();
        for kind in [Kind::Parks, Kind::Summits] {
            let table = self.table(kind);
            for at in &table.lines {
                let row: Vec<&str> = table.line(*at).split('\t').collect();
                let Some(there) = point(&row).filter(|p| (p.0 - from.0).abs() <= high) else {
                    continue;
                };
                let away = km_between(from, there);
                if away <= km {
                    found.push((away, there, row[0].to_string()));
                }
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.2.cmp(&b.2)));
        let mut near = found.into_iter().filter_map(|(km, (lat, lon), reference)| {
            let place = self.place(&reference, today).filter(|p| !p.closed)?;
            Some(NearPlace {
                place,
                lat,
                lon,
                km,
            })
        });
        let shown = near.by_ref().take(most).collect();
        (shown, near.next().is_some())
    }

    /// Who holds a US or Canadian call, by the lists, and when the list was
    /// fetched. The place is where the license is mailed.
    pub fn holder(&self, call: &str) -> Option<(i64, Station)> {
        let of = |kind: Kind| {
            let all = self.lock();
            let list = all.get(&kind)?;
            Some((list.fetched_ms, list.table.clone()))
        };
        if let Some((at, table)) = of(Kind::Us) {
            if let Some([_, name, town, state, zip, class]) = table.get(call).as_deref() {
                let zips = self.table(Kind::Zips);
                let within = format!("{state},");
                let counties: Vec<String> = zips
                    .get(zip)
                    .and_then(|row| row.get(1).map(|c| c.to_string()))
                    .unwrap_or_default()
                    .split(';')
                    .filter_map(|c| c.strip_prefix(&within).map(String::from))
                    .collect();
                let one = counties.len() == 1;
                let station = Station {
                    name: (*name).into(),
                    qth: (*town).into(),
                    state: (*state).into(),
                    county: counties
                        .first()
                        .filter(|_| one)
                        .cloned()
                        .unwrap_or_default(),
                    counties: if one { Vec::new() } else { counties },
                    country: "United States".into(),
                    class: (*class).into(),
                    ..Station::default()
                };
                return Some((at, station));
            }
        }
        let (at, table) = of(Kind::Canada)?;
        let row = table.get(call)?;
        let [_, name, town, province] = row[..] else {
            return None;
        };
        let place = [town, province].map(str::trim);
        let station = Station {
            name: name.into(),
            qth: place
                .iter()
                .filter(|p| !p.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join(", "),
            country: "Canada".into(),
            ..Station::default()
        };
        Some((at, station))
    }
}

/// The lines of the three lists about people and places, sorted by key. Of an
/// address only the town, state and ZIP code are kept.
fn callbook(kind: Kind, bytes: &[u8]) -> Result<Vec<String>, String> {
    let mut rows = match kind {
        Kind::Us => us(bytes)?,
        Kind::Canada => canada(bytes)?,
        _ => zips(bytes)?,
    };
    rows.sort_unstable();
    rows.dedup_by(|b, a| key(a) == key(b));
    Ok(rows)
}

/// The FCC's three files with one line for each license: its state, who holds
/// it, and the class. A number of its own ties them together.
fn us(bytes: &[u8]) -> Result<Vec<String>, String> {
    let mut active = HashSet::new();
    each_line(bytes, "HD.dat", |line| {
        if let ["HD", id, _, _, call, "A", ..] = line.split('|').collect::<Vec<_>>()[..] {
            if !call.is_empty() {
                active.extend(id.parse::<u32>());
            }
        }
    })?;
    let mut classes: HashMap<u32, &'static str> = HashMap::new();
    each_line(bytes, "AM.dat", |line| {
        let mut cells = line.split('|').skip(1);
        let id = cells.next().and_then(|id| id.parse().ok());
        let class = match cells.nth(3) {
            Some("E") => "Extra",
            Some("A") => "Advanced",
            Some("G") => "General",
            Some("T") => "Technician",
            Some("P") => "Technician Plus",
            Some("N") => "Novice",
            _ => return,
        };
        if let Some(id) = id.filter(|id| active.contains(id)) {
            classes.insert(id, class);
        }
    })?;
    let mut rows = Vec::with_capacity(active.len());
    each_line(bytes, "EN.dat", |line| {
        let cells: Vec<&str> = line.split('|').collect();
        let ["EN", id, _, _, call, "L", _, whole, first, _, last, ..] = cells[..] else {
            return;
        };
        let Some(id) = id.parse::<u32>().ok().filter(|id| active.contains(id)) else {
            return;
        };
        let cell = |at: usize| cells.get(at).copied().unwrap_or_default();
        let name = if last.trim().is_empty() {
            whole.to_string()
        } else {
            format!("{} {}", first.trim(), last.trim())
        };
        let zip: String = cell(18).chars().take(5).collect();
        let class = classes.get(&id).copied().unwrap_or_default();
        rows.push(row(&[
            &call.trim().to_ascii_uppercase(),
            &capitals(&name),
            &capitals(cell(16)),
            cell(17),
            &zip,
            class,
        ]));
    })?;
    Ok(rows)
}

fn canada(bytes: &[u8]) -> Result<Vec<String>, String> {
    let mut rows = Vec::new();
    each_line(bytes, "amateur_delim.txt", |line| {
        let cells: Vec<&str> = line.split(';').collect();
        let [call, first, last, _, town, province, ..] = cells[..] else {
            return;
        };
        if call == "callsign" || call.trim().is_empty() {
            return;
        }
        let person = format!("{} {}", first.trim(), last.trim());
        let club = cells.get(12).copied().unwrap_or_default();
        let home = [town, province].iter().any(|c| !c.trim().is_empty());
        let club_place = |at: usize| cells.get(at).copied().unwrap_or_default();
        let (town, province) = if home {
            (town, province)
        } else {
            (club_place(15), club_place(16))
        };
        let name = if person.trim().is_empty() {
            club
        } else {
            &person
        };
        rows.push(row(&[
            &call.trim().to_ascii_uppercase(),
            &capitals(name),
            &capitals(town),
            province.trim(),
        ]));
    })?;
    Ok(rows)
}

/// The FIPS numbers of the states and territories, each with its letters.
const FIPS: &str = "01AL02AK04AZ05AR06CA08CO09CT10DE11DC12FL13GA15HI16ID17IL18IN19IA20KS21KY22LA23ME24MD25MA26MI27MN28MS29MO30MT31NE32NV33NH34NJ35NM36NY37NC38ND39OH40OK41OR42PA44RI45SC46SD47TN48TX49UT50VT51VA53WA54WV55WI56WY60AS66GU69MP72PR78VI";

/// Each ZIP code with its counties, the one with the most of its land first.
fn zips(bytes: &[u8]) -> Result<Vec<String>, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    let head: Vec<&str> = lines.next().unwrap_or_default().split('|').collect();
    let at = |name: &str| {
        head.iter()
            .position(|h| *h == name)
            .ok_or("that is not the list of ZIP codes and counties")
    };
    let (zip, id, name, land) = (
        at("GEOID_ZCTA5_20")?,
        at("GEOID_COUNTY_20")?,
        at("NAMELSAD_COUNTY_20")?,
        at("AREALAND_PART")?,
    );
    let mut by: BTreeMap<&str, Vec<(u64, String)>> = BTreeMap::new();
    for line in lines {
        let cells: Vec<&str> = line.split('|').collect();
        let cell = |at: usize| cells.get(at).copied().unwrap_or_default();
        let number = cell(id).get(..2).unwrap_or("--");
        let state = FIPS
            .as_bytes()
            .chunks(4)
            .find(|s| &s[..2] == number.as_bytes())
            .and_then(|s| std::str::from_utf8(&s[2..]).ok());
        // Some touch a county with water only, where nobody gets mail.
        let land: u64 = cell(land).parse().unwrap_or(0);
        if let (Some(state), 5, true) = (state, cell(zip).len(), land > 0) {
            let county = cell(name);
            let county = [" County", " Parish"]
                .iter()
                .find_map(|s| county.strip_suffix(s))
                .unwrap_or(county);
            by.entry(cell(zip))
                .or_default()
                .push((land, format!("{state},{county}")));
        }
    }
    Ok(by
        .into_iter()
        .map(|(zip, mut all)| {
            all.sort_by_key(|(land, _)| std::cmp::Reverse(*land));
            let names: Vec<_> = all.into_iter().map(|(_, name)| name).collect();
            row(&[zip, &names.join(";")])
        })
        .collect())
}

/// One line, with nothing in a cell that would end it.
fn row(cells: &[&str]) -> String {
    let clean = |c: &&str| c.trim().replace(|c: char| c.is_control(), " ");
    cells.iter().map(clean).collect::<Vec<_>>().join("\t")
}

/// `SPRINGFIELD` as `Springfield`. Words already in small letters stay.
fn capitals(text: &str) -> String {
    if text.chars().any(char::is_lowercase) {
        return text.trim().into();
    }
    let mut out = String::with_capacity(text.len());
    let mut start = true;
    for c in text.trim().chars() {
        if start {
            out.push(c);
        } else {
            out.extend(c.to_lowercase());
        }
        start = !c.is_alphanumeric() && c != '\'';
    }
    out
}

/// Each line of the file called `name` in a zip archive, by the directory at
/// the archive's end. The FCC's largest unpacks to 240 MB, so none is held.
fn each_line(archive: &[u8], name: &str, mut take: impl FnMut(&str)) -> Result<(), String> {
    let number = |at: usize, bytes: usize| {
        let cell = archive.get(at..at + bytes)?;
        Some(
            cell.iter()
                .rev()
                .fold(0_usize, |n, b| n << 8 | usize::from(*b)),
        )
    };
    let find = || {
        let tail = archive.len().saturating_sub(66_000);
        let end = tail
            + archive[tail..]
                .windows(4)
                .rposition(|w| w == b"PK\x05\x06")?;
        let mut at = number(end + 16, 4)?;
        for _ in 0..number(end + 10, 2)? {
            if archive.get(at..at + 4)? != b"PK\x01\x02" {
                return None;
            }
            let (named, extra, note) = (
                number(at + 28, 2)?,
                number(at + 30, 2)?,
                number(at + 32, 2)?,
            );
            if archive.get(at + 46..at + 46 + named)? == name.as_bytes() {
                let (method, size, from) = (
                    number(at + 10, 2)?,
                    number(at + 20, 4)?,
                    number(at + 42, 4)?,
                );
                let data = from + 30 + number(from + 26, 2)? + number(from + 28, 2)?;
                return (method == 8).then_some(archive.get(data..data + size)?);
            }
            at += 46 + named + extra + note;
        }
        None
    };
    let packed = find().ok_or("that is not the list, or it broke off")?;
    let mut lines = std::io::BufReader::new(flate2::read::DeflateDecoder::new(packed));
    let mut line = Vec::new();
    loop {
        line.clear();
        let got = std::io::BufRead::read_until(&mut lines, b'\n', &mut line);
        if got.map_err(|_| "the archive is broken")? == 0 {
            return Ok(());
        }
        let line = line.trim_ascii_end();
        match std::str::from_utf8(line) {
            Ok(text) => take(text),
            // Old records are in Latin-1.
            Err(_) => take(&line.iter().map(|b| char::from(*b)).collect::<String>()),
        }
    }
}

fn download(at: &str) -> Result<Vec<u8>, String> {
    let sent = agent()
        .get(at)
        .config()
        .timeout_global(Some(LONGEST))
        .build()
        .call();
    let answer = sent.map_err(crate::services::not_reached)?;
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
        Kind::Hunted => {
            let mut lines = csv(&text);
            let head = lines.next().unwrap_or_default();
            let at = |name: &str| {
                let is = |c: &String| c.trim().eq_ignore_ascii_case(name);
                head.iter().position(is)
            };
            // The site gives a file of activated parks too.
            let activated = head
                .iter()
                .any(|c| c.to_ascii_lowercase().contains("activat"));
            let (Some(park), Some(contacts), false) = (at("Reference"), at("QSOs"), activated)
            else {
                return Err("that is not the file of hunted parks".into());
            };
            for line in lines.filter(|l| l.iter().any(|c| !c.trim().is_empty())) {
                let park = line.get(park).and_then(|c| ParkRef::parse(c).ok());
                let contacts = line
                    .get(contacts)
                    .and_then(|c| c.trim().parse::<u32>().ok());
                // A row left out would show a hunted park as new.
                let (Some(park), Some(contacts)) = (park, contacts) else {
                    return Err("the file of hunted parks has a line this app cannot read".into());
                };
                if contacts > 0 {
                    add(park.as_str(), &[&contacts.to_string()]);
                }
            }
        }
        _ => {}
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

    /// An archive with several files, as the FCC's.
    fn archive(files: &[(&str, String)]) -> Vec<u8> {
        use std::io::Write;
        let (mut out, mut index) = (Vec::new(), Vec::new());
        for (name, text) in files {
            let from = u32::try_from(out.len()).unwrap();
            let mut packed =
                flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
            // Latin-1, as the old records are.
            let bytes: Vec<u8> = text.chars().map(|c| u8::try_from(c).unwrap()).collect();
            packed.write_all(&bytes).unwrap();
            let packed = packed.finish().unwrap();
            let size = u32::try_from(packed.len()).unwrap().to_le_bytes();
            let named = u16::try_from(name.len()).unwrap().to_le_bytes();
            out.extend(b"PK\x03\x04\x14\0\x08\0\x08\0");
            out.extend([0; 16]);
            out.extend(named);
            out.extend([0, 0]);
            out.extend(name.as_bytes());
            out.extend(packed);
            index.extend(b"PK\x01\x02\x14\0\x14\0\x08\0\x08\0");
            index.extend([0; 8]);
            index.extend(size);
            index.extend([0; 4]);
            index.extend(named);
            index.extend([0; 12]);
            index.extend(from.to_le_bytes());
            index.extend(name.as_bytes());
        }
        let at = u32::try_from(out.len()).unwrap();
        out.extend(index);
        out.extend(b"PK\x05\x06\0\0\0\0");
        let count = u16::try_from(files.len()).unwrap().to_le_bytes();
        out.extend(count);
        out.extend(count);
        out.extend([0; 4]);
        out.extend(at.to_le_bytes());
        out.extend([0, 0]);
        out
    }

    #[test]
    fn call_lists_name_the_holder_and_the_counties_of_the_address() {
        let dir = folder("holders");
        let lists = Lists::open(&dir.join("log.sqlite"));
        let hd = |id: usize, call: &str, state: &str| format!("HD|{id}|||{call}|{state}|HA|\n");
        let en = |id: usize, call: &str, kind: &str, name: &str, zip: &str| {
            format!(
                "EN|{id}|||{call}|{kind}|L1|{name}||||||||1 EXAMPLE ST|SPRINGFIELD|MA|{zip}||||\n"
            )
        };
        let many = 2_000;
        let hds = (10..many).map(|i| hd(i, &format!("N0CALL{i}"), "A"));
        let ens = (10..many).map(|i| en(i, &format!("N0CALL{i}"), "L", "X", ""));
        let us = archive(&[
            ("counts", "x".into()),
            ("AM.dat", "AM|2|||K1ABC|E||\nAM|1|||K1ABC|G||\n".into()),
            (
                "EN.dat",
                en(1, "K1ABC", "L", "OLD HOLDER|OLD||HOLDER", "00001")
                    + &en(2, "K1ABC", "CL", "CONTACT|A||B", "00001")
                    + "EN|2|||K1ABC|L|L1|EXAMPLE, AVERY|AVERY|Q|EXAMPLE|||||1 EXAMPLE ST|SPRINGFIELD|MA|000011234||||\n"
                    + "EN|3|||W1AMXY|L|L1|RADIO CLUB|||||||||SPRINGFIELD|MA|00002||||\n"
                    + &ens.collect::<String>(),
            ),
            (
                "HD.dat",
                hd(1, "K1ABC", "C") + &hd(2, "K1ABC", "A") + &hd(3, "W1AMXY", "A") + &hds.collect::<String>(),
            ),
        ]);
        lists.renew(Kind::Us, 7, || Ok(us.clone())).unwrap();
        let (at, who) = lists.holder("K1ABC").unwrap();
        assert_eq!(
            (at, who.name.as_str(), who.qth.as_str(), who.state.as_str()),
            (7, "Avery Example", "Springfield", "MA")
        );
        assert_eq!((who.class.as_str(), who.county.as_str()), ("Extra", ""));
        assert_eq!(lists.holder("W1AMXY").unwrap().1.name, "Radio Club");
        assert!(lists.holder("K1ABD").is_none());

        let head = "\u{feff}OID_ZCTA5_20|GEOID_ZCTA5_20|GEOID_COUNTY_20|NAMELSAD_COUNTY_20|AREALAND_PART\n";
        let zips = format!(
            "{head}1|00001|25015|Hampshire County|5\n1|00001|25013|Hampden County|90\n1|00001|09003|Hartford County|8\n1|00002|25013|Hampden County|1\n1|00002|25015|Hampshire County|0\n||25013|Hampden County|7\n{}",
            filler(|i| format!("1|{:05}|22001|Acadia Parish|1", i + 100))
        );
        lists.renew(Kind::Zips, 8, || Ok(zips.into())).unwrap();
        let who = lists.holder("K1ABC").unwrap().1;
        // The part in the next state is not where a Massachusetts address is.
        assert_eq!(who.counties, ["Hampden", "Hampshire"]);
        assert!(who.county.is_empty());
        assert_eq!(lists.holder("W1AMXY").unwrap().1.county, "Hampden");

        let canada = "callsign;first_name;surname;address_line;city;prov_cd;postal_code;qual_a;qual_b;qual_c;qual_d;qual_e;club_name;club_name_2;club_address;club_city;club_prov_cd;club_postal_code\r\n".to_string()
            + &filler(|i| format!("N0CALL{i};A;B;;;;;;;;;;;;;;;"))
            + "VE3AMXT;Avery;Example;1 Example St;Montr\u{e9}al;QC;X0X 0X0;A;;;;E;;;;;;\r\n"
            + "VE3AMXY;;;;;;;;;;;;Radio Club;;;Example Town;ON;\r\n";
        let canada = archive(&[("readme", "x".into()), ("amateur_delim.txt", canada)]);
        lists.renew(Kind::Canada, 9, || Ok(canada)).unwrap();
        let who = lists.holder("VE3AMXT").unwrap().1;
        assert_eq!(
            (who.name.as_str(), who.qth.as_str(), who.country.as_str()),
            ("Avery Example", "Montr\u{e9}al, QC", "Canada")
        );
        assert_eq!(lists.holder("VE3AMXY").unwrap().1.qth, "Example Town, ON");

        // Broken off, or something else: the good list stays.
        assert!(lists
            .renew(Kind::Us, 10, || Ok(us[..us.len() / 2].to_vec()))
            .is_err());
        assert!(lists.renew(Kind::Us, 10, || Ok(b"no".to_vec())).is_err());
        assert!(lists.holder("K1ABC").is_some());
        // Streets and postcodes are not kept.
        for file in std::fs::read_dir(&dir).unwrap().flatten() {
            if let Ok(text) = std::fs::read_to_string(file.path()) {
                assert!(!text.to_uppercase().contains("1 EXAMPLE ST"));
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    #[ignore = "reads the real files named in FATHOM_REAL_LISTS"]
    fn real_files_are_read() {
        let from = PathBuf::from(std::env::var("FATHOM_REAL_LISTS").unwrap());
        for (kind, file) in [
            (Kind::Us, "fcc/l.zip"),
            (Kind::Canada, "ca/a.zip"),
            (Kind::Zips, "census/z.txt"),
        ] {
            let bytes = std::fs::read(from.join(file)).unwrap();
            let start = std::time::Instant::now();
            let rows = callbook(kind, &bytes).unwrap();
            let size: usize = rows.iter().map(String::len).sum();
            if kind == Kind::Zips {
                let one = rows.iter().filter(|r| !r.contains(';')).count();
                println!("one county: {one}");
            }
            println!(
                "{kind:?} {} rows, {size} bytes, {:?}",
                rows.len(),
                start.elapsed()
            );
        }
    }

    #[test]
    fn hunted_parks_come_from_the_operators_own_file() {
        let dir = folder("hunted");
        let lists = Lists::open(&dir.join("log.sqlite"));
        let head = "\u{feff}\"HASC\",\"Reference\",\"Another, unknown\",\"QSOs\"";
        let row =
            |park: &str, n: &str| format!("\"US-CT\",\"{park}\",\"Example, \"\"East\"\"\",\"{n}\"");
        let read = |rows: &[String]| {
            let text = format!("{head}\r\n{}\r\n\r\n", rows.join("\r\n"));
            lists.renew(Kind::Hunted, 1, || Ok(text.into()))
        };
        read(&[
            row("US-9998", "3"),
            row("us-9999", "1"),
            row("US-9997", "0"),
        ])
        .unwrap();
        assert_eq!(lists.hunted(), ["US-9998", "US-9999"]);
        // Another file, or a line that makes no sense, changes nothing.
        assert!(read(&[row("US-9996", "1"), row("somewhere", "1")]).is_err());
        assert!(read(&[row("US-9996", "many")]).is_err());
        assert!(plain(Kind::Hunted, b"Reference,Activations,QSOs\nUS-9996,2,30").is_err());
        assert!(plain(Kind::Hunted, b"reference,name\nUS-9996,Example").is_err());
        assert_eq!(lists.hunted().len(), 2);
        // It is kept, and never asked for on the internet.
        let again = Lists::open(&dir.join("log.sqlite"));
        assert_eq!(again.hunted(), ["US-9998", "US-9999"]);
        assert!(again.fetch(Kind::Hunted, 2).unwrap_err().contains("file"));
        again.set_fresh(Kind::Hunted, true).unwrap();
        assert_eq!(again.due(i64::MAX / 2), None);

        let parks = format!("\"reference\",\"name\",\"active\",\"locationDesc\",\"latitude\",\"longitude\",\"grid\"\n{}\"US-9998\",\"Example Park\",\"1\",\"US-CT\",\"41.5\",\"-72.5\",\"FN31sl\"\n", filler(|i| format!("\"XX-{i:04}\",\"P\",\"1\",\"US-CT\",\"\",\"\",\"\"")));
        again.renew(Kind::Parks, 1, || Ok(parks.into())).unwrap();
        assert_eq!(again.place("US-9998", "").unwrap().hunted, Some(3));
        assert_eq!(again.place("XX-0001", "").unwrap().hunted, None);
        again.forget(Kind::Hunted).unwrap();
        assert!(again.hunted().is_empty());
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
        // The closed park and the summit out of date are left out.
        let near = |km, most| {
            let (found, more) = lists.near((41.6, -72.5), km, "20261217", most);
            let names: Vec<_> = found.iter().map(|n| n.place.reference.clone()).collect();
            (names, more)
        };
        assert_eq!(near(12.0, 1).0, ["W1/AA-001"]);
        assert!(near(12.0, 1).1 && near(12.0, 5000).0.len() > 1);
        assert_eq!(near(11.0, 9), (vec![], false));
        assert!(!near(12.0, 5000).0.contains(&"W1/AA-002".to_string()));
        assert!(!near(12.0, 5000).0.contains(&"US-9998".to_string()));
        assert_eq!(
            (lists.place("US-0000", ""), lists.place("", "")),
            (None, None)
        );
        assert!(plain(Kind::Parks, b"a,b\n1,2").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
