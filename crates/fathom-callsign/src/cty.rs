// SPDX-License-Identifier: GPL-2.0-or-later

//! Country lookup from a `cty.dat` or `cty.csv` file.
//!
//! The operator loads the file. This crate does not download one.
//!
//! An entity in `cty.dat` is
//! `Name: CQ: ITU: Continent: Latitude: Longitude: GMT offset: Primary prefix:`
//! followed by prefixes and exact calls (`=CALL`), comma separated, through
//! a `;`. In `cty.csv` it is one line,
//! `Primary prefix,Name,ADIF number,Continent,CQ,ITU,Latitude,Longitude,GMT offset,`
//! then the same entries separated by spaces. Only `cty.csv` has the entity
//! number that award counts and ADIF records use.
//!
//! An entry may override the entity's `(5)` CQ zone, `[8]` ITU zone, `{NA}`
//! continent and `<39.0/98.0>` position. When a file lists an entry twice,
//! the first one counts. Format: <https://www.country-files.com/cty-dat-format/>.

use std::collections::HashMap;

use thiserror::Error;

use crate::{base_call, normalize};

/// The entity a call resolved to, with the zones of its prefix.
#[derive(Clone, Debug, PartialEq)]
pub struct Dxcc {
    /// Entity name from the file.
    pub entity: String,
    /// Primary prefix, with a leading `*` removed.
    pub prefix: String,
    /// ADIF number of the DXCC entity. `None` from a `cty.dat`.
    pub number: Option<u16>,
    /// The prefix was marked `*`: this is an entity of its own on the CQ and
    /// WAE lists only. For DXCC it counts as the entity in `number`.
    pub cq_only: bool,
    /// CQ zone.
    pub cq: u16,
    /// ITU zone.
    pub itu: u16,
    /// Continent abbreviation from the file, such as `NA`.
    pub continent: String,
    /// Degrees north. A place in the entity, not the station.
    pub lat: f64,
    /// Degrees east. The file counts west as positive; this does not.
    pub lon: f64,
}

/// A parsed country file.
#[derive(Clone, Debug)]
pub struct Cty {
    entities: Vec<Dxcc>,
    prefixes: HashMap<String, Dxcc>,
    calls: HashMap<String, Dxcc>,
    longest: usize,
}

/// The text was not a country file this parser accepts.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CtyError {
    /// An entity did not have all of its fields.
    #[error("country record is missing fields")]
    Header,
    /// Nothing in the text was an entity.
    #[error("not a country file")]
    Empty,
}

/// Where a call says it is operating from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mobile {
    /// `/MM`, on the water.
    Maritime,
    /// `/AM`, in the air.
    Aeronautical,
}

/// Endings that say how a station operates, not where.
const IGNORED_SUFFIX: &[&str] = &["P", "M", "QRP", "A", "B", "LH", "J", "R"];

impl Cty {
    /// Parse `text` as `cty.dat` or `cty.csv`, whichever it is.
    ///
    /// # Errors
    ///
    /// [`CtyError::Header`] when a record has too few fields and
    /// [`CtyError::Empty`] when there is no record at all.
    pub fn parse(text: &str) -> Result<Self, CtyError> {
        let mut cty = Self {
            entities: Vec::new(),
            prefixes: HashMap::new(),
            calls: HashMap::new(),
            longest: 0,
        };
        let first = text.lines().find(|line| !line.trim().is_empty());
        if first.is_some_and(|line| line.split(',').count() >= 10 && !line.contains(':')) {
            cty.read_csv(text)?;
        } else {
            cty.read_dat(text)?;
        }
        if cty.prefixes.is_empty() && cty.calls.is_empty() {
            return Err(CtyError::Empty);
        }
        Ok(cty)
    }

    fn read_csv(&mut self, text: &str) -> Result<(), CtyError> {
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            let fields: Vec<&str> = line.splitn(10, ',').map(str::trim).collect();
            let [prefix, name, number, continent, cq, itu, lat, lon, _gmt, entries] = fields[..]
            else {
                return Err(CtyError::Header);
            };
            let mut dxcc = entity(prefix, name, continent, [cq, itu], [lat, lon]);
            dxcc.number = number.parse().ok().filter(|n| *n > 0);
            self.entities.push(dxcc.clone());
            let entries = entries.split(';').next().unwrap_or_default();
            for entry in entries.split_whitespace() {
                self.add(entry, &dxcc);
            }
        }
        Ok(())
    }

    fn read_dat(&mut self, text: &str) -> Result<(), CtyError> {
        let mut current: Option<Dxcc> = None;
        for line in text.split(['\n', '\r']) {
            if !line.starts_with([' ', '\t']) && line.contains(':') {
                let fields: Vec<&str> = line.split(':').map(str::trim).collect();
                let [name, cq, itu, continent, lat, lon, _gmt, prefix, ..] = fields[..] else {
                    return Err(CtyError::Header);
                };
                let dxcc = entity(prefix, name, continent, [cq, itu], [lat, lon]);
                self.entities.push(dxcc.clone());
                current = Some(dxcc);
                continue;
            }
            let Some(dxcc) = current.as_ref() else {
                continue;
            };
            let (entries, ended) = match line.split_once(';') {
                Some((entries, _)) => (entries, true),
                None => (line, false),
            };
            for entry in entries.split(',') {
                self.add(entry.trim(), dxcc);
            }
            if ended {
                current = None;
            }
        }
        Ok(())
    }

    fn add(&mut self, entry: &str, dxcc: &Dxcc) {
        let (body, exact) = match entry.strip_prefix('=') {
            Some(body) => (body, true),
            None => (entry, false),
        };
        let key = prefix_key(body);
        if key.is_empty() {
            return;
        }
        let table = if exact {
            &mut self.calls
        } else {
            self.longest = self.longest.max(key.len());
            &mut self.prefixes
        };
        table
            .entry(key)
            .or_insert_with(|| apply_overrides(body, dxcc));
    }

    /// Every entity in the file, in its order, with the zones the file gives
    /// the entity as a whole. Those with `cq_only` are not on the DXCC list.
    #[must_use]
    pub fn entities(&self) -> &[Dxcc] {
        &self.entities
    }

    /// How many prefix rows were stored.
    #[must_use]
    pub fn prefix_count(&self) -> usize {
        self.prefixes.len()
    }

    /// Whether the file gave entity numbers.
    #[must_use]
    pub fn has_numbers(&self) -> bool {
        self.prefixes.values().any(|dxcc| dxcc.number.is_some())
    }

    /// DXCC entity, CQ zone, and ITU zone for `call`.
    ///
    /// Exact calls win. Otherwise the longest prefix of the country part
    /// wins. A station at sea or in the air ([`mobile`]) is in no entity.
    #[must_use]
    pub fn lookup(&self, call: &str) -> Option<Dxcc> {
        let upper = normalize(call);
        let part = country_part(&upper)?;
        if let Some(exact) = self.calls.get(&upper) {
            return Some(exact.clone());
        }
        if part == base_call(&upper) {
            if let Some(exact) = self.calls.get(&part) {
                return Some(exact.clone());
            }
        }
        let n = part.len().min(self.longest);
        (1..=n)
            .rev()
            .filter_map(|len| part.get(..len))
            // Guantanamo Bay has the KG4 calls with two letters. The rest
            // were issued in the United States.
            .filter(|prefix| *prefix != "KG4" || matches!(part.len(), 3 | 5))
            .find_map(|prefix| self.prefixes.get(prefix))
            .cloned()
    }
}

/// Whether `call` is signed from the water (`/MM`) or the air (`/AM`).
///
/// In front of a call these are country prefixes: `MM/K1ABC` is in Scotland.
#[must_use]
pub fn mobile(call: &str) -> Option<Mobile> {
    normalize(call)
        .split('/')
        .skip(1)
        .find_map(|part| match part {
            "MM" => Some(Mobile::Maritime),
            "AM" => Some(Mobile::Aeronautical),
            _ => None,
        })
}

/// The part of a call that decides its country: `DL` in `DL/K1AMXT`, `KH6` in
/// `K1AMXT/KH6`. A single digit moves the call to that call area, so
/// `K1AMXT/4` gives `K4AMXT`.
///
/// `None` for a station at sea or in the air ([`mobile`]).
#[must_use]
pub fn country_part(call: &str) -> Option<String> {
    let upper = normalize(call);
    if mobile(&upper).is_some() {
        return None;
    }
    let home = base_call(&upper);
    let parts: Vec<&str> = upper.split('/').filter(|part| !part.is_empty()).collect();
    let at = parts.iter().position(|part| *part == home).unwrap_or(0);
    if at > 0 {
        return Some(parts[0].to_string());
    }
    for part in parts.iter().skip(1) {
        if let [digit @ b'0'..=b'9'] = part.as_bytes() {
            return Some(in_call_area(home, char::from(*digit)));
        }
        let word = part.len() > 2 && part.chars().all(|c| c.is_ascii_alphabetic());
        if !word && !IGNORED_SUFFIX.contains(part) {
            return Some((*part).to_string());
        }
    }
    Some(home.to_string())
}

/// `home` signed from call area `digit`.
fn in_call_area(home: &str, digit: char) -> String {
    // Alaska, Hawaii and the other United States islands have the digit in
    // their own prefix. Signed /4, they are on the mainland.
    let island = matches!(
        home.as_bytes(),
        [b'A' | b'K' | b'N' | b'W', b'H' | b'L' | b'P', ..]
    );
    let Some(at) = home.rfind(|c: char| c.is_ascii_digit()) else {
        return home.to_string();
    };
    let prefix = if island { "K" } else { &home[..at] };
    format!("{prefix}{digit}{}", &home[at + 1..])
}

fn prefix_key(body: &str) -> String {
    let end = body.find(['(', '[', '<', '{', '~']).unwrap_or(body.len());
    body[..end].to_ascii_uppercase()
}

fn entity(
    prefix: &str,
    name: &str,
    continent: &str,
    zones: [&str; 2],
    position: [&str; 2],
) -> Dxcc {
    let [cq, itu] = zones.map(|text| text.parse().unwrap_or(0));
    let [lat, west] = position.map(|text| text.parse().unwrap_or(0.0));
    Dxcc {
        entity: name.to_string(),
        prefix: prefix.trim_start_matches('*').to_string(),
        number: None,
        cq_only: prefix.starts_with('*'),
        cq,
        itu,
        continent: continent.to_string(),
        lat,
        lon: 0.0 - west,
    }
}

fn apply_overrides(body: &str, base: &Dxcc) -> Dxcc {
    let mut dxcc = base.clone();
    if let Some(cq) = between(body, '(', ')').and_then(|text| text.parse().ok()) {
        dxcc.cq = cq;
    }
    if let Some(itu) = between(body, '[', ']').and_then(|text| text.parse().ok()) {
        dxcc.itu = itu;
    }
    if let Some(continent) = between(body, '{', '}') {
        if continent.len() == 2 && continent.chars().all(|c| c.is_ascii_alphabetic()) {
            dxcc.continent = continent.to_ascii_uppercase();
        }
    }
    let position = between(body, '<', '>').and_then(|text| text.split_once('/'));
    if let Some((Ok(lat), Ok(west))) = position.map(|(a, b)| (a.parse(), b.parse::<f64>())) {
        dxcc.lat = lat;
        dxcc.lon = 0.0 - west;
    }
    dxcc
}

fn between(body: &str, open: char, close: char) -> Option<&str> {
    let start = body.find(open)? + open.len_utf8();
    let end = body[start..].find(close)? + start;
    Some(&body[start..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
United States:  5:  8:  NA:  39.0:  -98.0:  5.0:  K:
    K,W,N,AA,=K1AMXT;
Canada:  4:  9:  NA:  45.0:  -75.0:  5.0:  VE:
    VE;
Germany:  14:  28:  EU:  51.0:  10.0:  -1.0:  DL:
    DL;
Hawaii:  31:  64:  OC:  21.0:  -157.0:  10.0:  KH6:
    KH6(31)[64];
";

    #[test]
    fn zones_follow_the_longest_prefix_and_exact_calls() {
        let cty = Cty::parse(SAMPLE).unwrap();
        let us = cty.lookup("K1ABC").unwrap();
        assert_eq!(us.entity, "United States");
        assert_eq!((us.cq, us.itu, us.continent.as_str()), (5, 8, "NA"));
        assert_eq!(cty.lookup("N0CALL").unwrap().prefix, "K");
        assert_eq!(cty.lookup("DL/K1ABC").unwrap().entity, "Germany");
        assert_eq!(cty.lookup("K1ABC/KH6").unwrap().entity, "Hawaii");
        assert_eq!(cty.lookup("K1ABC/KH6").unwrap().cq, 31);
        assert_eq!(cty.lookup("K1AMXT/4").unwrap().entity, "United States");
        assert_eq!(cty.lookup("K1AMXT").unwrap().entity, "United States");
        assert!(cty.lookup("K1ABC/P").unwrap().entity == "United States");
    }

    #[test]
    fn a_short_header_is_an_error() {
        assert!(Cty::parse("Only: three: fields:\n    K;\n").is_err());
    }

    /// The same shape as the published `cty.csv`, with made-up entries.
    const CSV: &str = "\
K,United States,291,NA,5,8,37.60,91.87,5.0,K N W W6(3)[6]<37.0/120.0> KH6 =N0CALL/MM;
KG4,Guantanamo Bay,105,NA,8,11,20.00,75.00,5.0,KG4;
KH6,Hawaii,110,OC,31,61,21.12,157.48,10.0,KH6 KH7;
KL,Alaska,6,NA,1,1,61.40,148.87,8.0,KL;
MM,Scotland,279,EU,14,27,56.82,4.18,0.0,MM;
R,European Russia,54,EU,16,29,53.65,-41.37,-4.0,R UA;
UA9,Asiatic Russia,15,AS,17,30,55.88,-84.08,-7.0,UA9;
SV,Greece,236,EU,20,28,39.78,-21.78,-2.0,SV;
SV9,Crete,40,EU,20,28,35.23,-24.78,-2.0,SV9;
VP2E,Anguilla,12,NA,8,11,18.23,63.00,4.0,VP2E;
*IT9,Sicily,248,EU,15,28,37.50,-14.00,-1.0,IT9;
";

    #[test]
    fn a_csv_file_gives_the_number_and_the_position() {
        let cty = Cty::parse(CSV).unwrap();
        assert!(cty.has_numbers());
        assert!(!Cty::parse(SAMPLE).unwrap().has_numbers());
        let us = cty.lookup("K1ABC").unwrap();
        assert_eq!((us.number, us.cq, us.itu), (Some(291), 5, 8));
        assert_eq!((us.lat, us.lon), (37.6, -91.87));
        let west = cty.lookup("W6ABC").unwrap();
        assert_eq!((west.number, west.cq, west.itu), (Some(291), 3, 6));
        assert_eq!((west.lat, west.lon), (37.0, -120.0));
        // An entity on the CQ list only still says which DXCC entity it is in.
        let sicily = cty.lookup("IT9/K1ABC").unwrap();
        assert_eq!(
            (sicily.number, sicily.cq_only, sicily.prefix.as_str()),
            (Some(248), true, "IT9")
        );
        // KH6 was listed twice, and the first one counts.
        assert_eq!(
            cty.lookup("KH6/K1ABC").unwrap().entity,
            "United States",
            "first entry"
        );
    }

    #[test]
    fn every_entity_is_listed_once_in_file_order() {
        for (text, count) in [
            (SAMPLE, SAMPLE.matches(';').count()),
            (CSV, CSV.lines().count()),
        ] {
            let cty = Cty::parse(text).unwrap();
            assert_eq!(cty.entities().len(), count);
            for entity in cty.entities() {
                assert!(text.contains(&entity.entity), "{}", entity.entity);
            }
        }
        let cty = Cty::parse(CSV).unwrap();
        assert!(cty.entities().iter().any(|entity| entity.cq_only));
        assert!(cty.entities().iter().all(|entity| entity.number.is_some()));
    }

    #[test]
    fn portable_calls_resolve_to_where_they_are() {
        let cty = Cty::parse(&CSV.replace(" KH6 =", " =")).unwrap();
        let name = |call: &str| cty.lookup(call).map(|dxcc| dxcc.entity);
        for (call, want) in [
            ("KH6/K1ABC", "Hawaii"),
            ("K1ABC/KH6", "Hawaii"),
            ("VP2E/K1ABC", "Anguilla"),
            ("K1ABC/VP2E", "Anguilla"),
            ("MM/K1ABC", "Scotland"),
            ("MM/K1ABC/P", "Scotland"),
            ("K1ABC/R", "United States"),
            ("K1ABC/QRPP", "United States"),
            ("K1ABC/4", "United States"),
            ("KH6AMX", "Hawaii"),
            ("KH6AMX/4", "United States"),
            ("KL7AMX/1", "United States"),
            ("SV1AMX/9", "Crete"),
            ("UA1AMX/9", "Asiatic Russia"),
            ("KG4AM", "Guantanamo Bay"),
            ("KG4/K1ABC", "Guantanamo Bay"),
            ("KG4AMX", "United States"),
        ] {
            assert_eq!(name(call).as_deref(), Some(want), "{call}");
        }
    }

    #[test]
    fn a_station_at_sea_or_in_the_air_is_in_no_entity() {
        let cty = Cty::parse(CSV).unwrap();
        for (call, want) in [
            ("K1ABC/MM", Some(Mobile::Maritime)),
            ("k1abc/am", Some(Mobile::Aeronautical)),
            // Listed in the file by name, and still in no entity.
            ("N0CALL/MM", Some(Mobile::Maritime)),
            ("MM/K1ABC", None),
            ("K1ABC/M", None),
        ] {
            assert_eq!(mobile(call), want, "{call}");
            assert_eq!(cty.lookup(call).is_none(), want.is_some(), "{call}");
        }
    }

    #[test]
    fn other_text_is_refused() {
        assert_eq!(Cty::parse("").unwrap_err(), CtyError::Empty);
        assert_eq!(Cty::parse("K1ABC\nN0CALL\n").unwrap_err(), CtyError::Empty);
        assert_eq!(
            Cty::parse(&format!("{CSV}K,United States,291\n")).unwrap_err(),
            CtyError::Header
        );
    }

    /// Set `FATHOM_CTY` to a published file to check that all of it is read.
    #[test]
    #[ignore = "needs a country file"]
    fn a_published_file_is_read() {
        let path = std::env::var("FATHOM_CTY").expect("FATHOM_CTY");
        let cty = Cty::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
        println!(
            "{} prefixes, {} calls, numbers: {}",
            cty.prefixes.len(),
            cty.calls.len(),
            cty.has_numbers()
        );
        let all = || cty.prefixes.values().chain(cty.calls.values());
        assert!(all().all(|d| (1..=40).contains(&d.cq) && (1..=90).contains(&d.itu)));
        assert!(all().all(|d| d.lat.abs() <= 90.0 && d.lon.abs() <= 180.0));
        if cty.has_numbers() {
            assert!(all().all(|d| d.number.is_some()));
        }
        assert_eq!(cty.lookup("K1ABC").unwrap().entity, "United States");
        assert_eq!(cty.lookup("KG4AMX").unwrap().entity, "United States");
        assert_eq!(cty.lookup("MM/K1ABC").unwrap().entity, "Scotland");
    }
}
