// SPDX-License-Identifier: MIT

//! Country lookup from a `cty.dat` file.
//!
//! The operator loads the file. This crate does not download one.
//!
//! An entity line is
//! `Name: CQ: ITU: Continent: Latitude: Longitude: GMT offset: Primary prefix:`
//! followed by prefixes and exact calls (`=CALL`), comma separated, through
//! a `;`. An entry may override the zones: `(5)` CQ, `[8]` ITU, `{NA}` continent.

use std::collections::HashMap;

use thiserror::Error;

use crate::base_call;

/// One DXCC entity, plus the zones a prefix resolved to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dxcc {
    /// Entity name from the file.
    pub entity: String,
    /// Primary prefix, with a leading `*` removed.
    pub prefix: String,
    /// CQ zone.
    pub cq: u16,
    /// ITU zone.
    pub itu: u16,
    /// Continent abbreviation from the file, such as `NA`.
    pub continent: String,
}

#[derive(Clone, Debug)]
struct Entity {
    dxcc: Dxcc,
}

/// A parsed `cty.dat`.
#[derive(Clone, Debug)]
pub struct Cty {
    prefixes: HashMap<String, Dxcc>,
    calls: HashMap<String, Dxcc>,
    longest: usize,
}

/// The text was not a country file this parser accepts.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CtyError {
    /// An entity header did not have the eight colon-separated fields.
    #[error("country record is missing fields")]
    Header,
}

const IGNORED_SUFFIX: &[&str] = &["P", "M", "QRP", "A", "B", "LH", "J"];

impl Cty {
    /// Parse `text` as `cty.dat`.
    ///
    /// # Errors
    ///
    /// [`CtyError::Header`] when a record line has too few fields.
    pub fn parse(text: &str) -> Result<Self, CtyError> {
        let mut prefixes = HashMap::new();
        let mut calls = HashMap::new();
        let mut longest = 0usize;
        let mut current: Option<Entity> = None;
        let mut list = String::new();

        let mut flush = |current: &Entity, list: &mut String| {
            for raw in list.split(',') {
                let entry = raw.trim();
                if entry.is_empty() {
                    continue;
                }
                let exact = entry.starts_with('=');
                let body = if exact { &entry[1..] } else { entry };
                let key = prefix_key(body);
                if key.is_empty() {
                    continue;
                }
                let dxcc = apply_overrides(body, &current.dxcc);
                if exact {
                    calls.insert(key, dxcc);
                } else {
                    longest = longest.max(key.len());
                    prefixes.insert(key, dxcc);
                }
            }
            list.clear();
        };

        for line in text.split(['\n', '\r']) {
            if line.trim().is_empty() {
                continue;
            }
            if !line.starts_with([' ', '\t']) && line.contains(':') {
                if let Some(entity) = current.as_ref() {
                    flush(entity, &mut list);
                }
                let fields: Vec<&str> = line.split(':').map(str::trim).collect();
                if fields.len() < 8 {
                    return Err(CtyError::Header);
                }
                current = Some(Entity {
                    dxcc: Dxcc {
                        entity: fields[0].to_string(),
                        cq: fields[1].parse().unwrap_or(0),
                        itu: fields[2].parse().unwrap_or(0),
                        continent: fields[3].to_string(),
                        prefix: fields[7].trim_start_matches('*').to_string(),
                    },
                });
                continue;
            }
            let Some(entity) = current.as_ref() else {
                continue;
            };
            if let Some(end) = line.find(';') {
                list.push_str(&line[..end]);
                list.push(',');
                flush(entity, &mut list);
                current = None;
            } else {
                list.push_str(line);
                list.push(',');
            }
        }
        if let Some(entity) = current.as_ref() {
            flush(entity, &mut list);
        }
        Ok(Self {
            prefixes,
            calls,
            longest,
        })
    }

    /// How many prefix rows were stored.
    #[must_use]
    pub fn prefix_count(&self) -> usize {
        self.prefixes.len()
    }

    /// DXCC entity, CQ zone, and ITU zone for `call`.
    ///
    /// Exact calls win. Otherwise the longest prefix of the country part
    /// wins. Maritime (`/MM`, `/AM`) returns [`None`].
    #[must_use]
    pub fn lookup(&self, call: &str) -> Option<Dxcc> {
        let upper = call.trim().to_ascii_uppercase();
        if let Some(exact) = self.calls.get(&upper) {
            return Some(exact.clone());
        }
        let part = country_part(&upper)?;
        let home = base_call(&upper).to_ascii_uppercase();
        if part == home {
            if let Some(exact) = self.calls.get(&home) {
                return Some(exact.clone());
            }
        }
        let n = part.len().min(self.longest);
        for len in (1..=n).rev() {
            if let Some(hit) = self.prefixes.get(&part[..len]) {
                return Some(hit.clone());
            }
        }
        None
    }
}

/// The part of a call that decides its country: `DL` in `DL/K1AMXT`, `KH6` in `K1AMXT/KH6`.
///
/// `None` for maritime mobile (`/MM`) and aeronautical mobile (`/AM`).
#[must_use]
pub fn country_part(call: &str) -> Option<String> {
    let upper = call.trim().to_ascii_uppercase();
    let parts: Vec<&str> = upper.split('/').filter(|part| !part.is_empty()).collect();
    if parts.iter().any(|part| *part == "MM" || *part == "AM") {
        return None;
    }
    if parts.len() <= 1 {
        return Some(upper);
    }
    let home = base_call(&upper).to_ascii_uppercase();
    let mut others: Vec<&str> = parts
        .iter()
        .copied()
        .filter(|part| *part != home && !IGNORED_SUFFIX.contains(part) && !is_single_digit(part))
        .collect();
    if others.is_empty() {
        return Some(home);
    }
    others.sort_by_key(|part| part.len());
    Some(others[0].to_string())
}

fn is_single_digit(part: &str) -> bool {
    part.len() == 1 && part.chars().all(|c| c.is_ascii_digit())
}

fn prefix_key(body: &str) -> String {
    let end = body.find(['(', '[', '<', '{', '~']).unwrap_or(body.len());
    body[..end].to_ascii_uppercase()
}

fn apply_overrides(body: &str, base: &Dxcc) -> Dxcc {
    let mut dxcc = base.clone();
    if let Some(cq) = between(body, '(', ')') {
        dxcc.cq = cq;
    }
    if let Some(itu) = between(body, '[', ']') {
        dxcc.itu = itu;
    }
    if let Some(start) = body.find('{') {
        if let Some(end) = body[start + 1..].find('}') {
            let continent = &body[start + 1..start + 1 + end];
            if continent.len() == 2 && continent.chars().all(|c| c.is_ascii_alphabetic()) {
                dxcc.continent = continent.to_ascii_uppercase();
            }
        }
    }
    dxcc
}

fn between(body: &str, open: char, close: char) -> Option<u16> {
    let start = body.find(open)? + open.len_utf8();
    let end = body[start..].find(close)? + start;
    body[start..end].parse().ok()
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
        assert!(cty.lookup("K1ABC/MM").is_none());
        assert!(cty.lookup("K1ABC/P").unwrap().entity == "United States");
    }

    #[test]
    fn a_short_header_is_an_error() {
        assert!(Cty::parse("Only: three: fields:\n    K;\n").is_err());
    }
}
