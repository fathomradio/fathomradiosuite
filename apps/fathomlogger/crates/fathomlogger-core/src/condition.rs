//! Conditions a contest definition puts on points, multipliers and contacts,
//! and the lists of places its exchange is read against.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::contest::Hours;
use crate::exchange::{PROVINCES, SECTIONS};
use crate::grid::Grid;
use crate::was::US_STATES;

/// The Mexican states and Mexico City, as the ARRL lists them for its
/// contests (version 1.2.0 of its multiplier page).
pub const MEXICAN_STATES: &[&str] = &[
    "AGS", "BAC", "BCS", "CAM", "CHI", "CHH", "CMX", "COA", "COL", "DGO", "EMX", "GTO", "GRO",
    "HGO", "JAL", "MIC", "MOR", "NAY", "NLE", "OAX", "PUE", "QRO", "QUI", "SLP", "SIN", "SON",
    "TAB", "TAM", "TLX", "VER", "YUC", "ZAC",
];

/// The names of the lists every definition can use.
const OWN: &[&str] = &[
    "states",
    "states48",
    "dc",
    "provinces",
    "mexico",
    "sections",
    "grid",
    "number",
    "callsign",
    "letters",
    "polar",
    "iota",
];

/// The lists of a definition, each word with what it counts as.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lists(BTreeMap<String, BTreeMap<String, String>>);

impl Lists {
    /// Reads the lists of a definition. `PQ=QC` takes `PQ` and counts it as
    /// `QC`. A `#` takes any number, so `#S` takes `1234S`. A `*` at the end
    /// takes more figures, so `3*` takes `3001`.
    /// The `#` of an exchange to send stands for figures too.
    pub fn new(lists: &BTreeMap<String, Vec<String>>) -> Self {
        Self(
            lists
                .iter()
                .map(|(name, words)| {
                    let words = words.iter().map(|word| {
                        let (typed, counted) = word.split_once('=').unwrap_or((word, word));
                        let upper = |s: &str| s.trim().to_ascii_uppercase();
                        (upper(typed), upper(counted))
                    });
                    (name.clone(), words.collect())
                })
                .collect(),
        )
    }

    /// Whether `name` is a list a definition can name.
    pub fn knows(&self, name: &str) -> bool {
        OWN.contains(&name) || self.0.contains_key(name)
    }

    /// Whether `name` is one of the lists every definition has.
    pub fn is_reserved(name: &str) -> bool {
        OWN.contains(&name)
    }

    /// What `word` counts as in the list `name`, or `None` when it is not
    /// there.
    fn find(&self, name: &str, word: &str) -> Option<String> {
        let word = word.trim().to_ascii_uppercase();
        let listed = |list: &[&str]| list.contains(&word.as_str());
        let there = match name {
            "states" => listed(US_STATES),
            "states48" => listed(US_STATES) && !listed(&["AK", "HI"]),
            "dc" => word == "DC",
            "provinces" => listed(PROVINCES),
            "mexico" => listed(MEXICAN_STATES),
            "sections" => listed(SECTIONS),
            "grid" => return Some(Grid::parse(&word).ok()?.square().to_string()),
            "number" => !word.is_empty() && word.chars().all(|c| c.is_ascii_digit()),
            "polar" => crate::exchange::degrees(&word).is_some_and(|(lat, _)| lat.abs() >= 66),
            "iota" => return iota(&word),
            "callsign" => crate::Callsign::parse(&word).is_ok(),
            "letters" => word.chars().any(|c| c.is_ascii_alphabetic()),
            _ => {
                let words = self.0.get(name)?;
                let pattern = || {
                    let mut pattern = String::new();
                    for c in word.chars() {
                        match c.is_ascii_digit() {
                            true if pattern.ends_with('#') => {}
                            true => pattern.push('#'),
                            false => pattern.push(c),
                        }
                    }
                    let counted = words.get(&pattern)?;
                    let itself = *counted == pattern;
                    Some(if itself {
                        word.clone()
                    } else {
                        counted.clone()
                    })
                };
                let begins = || {
                    let mut starts = words
                        .iter()
                        .filter_map(|(w, as_)| Some((w.strip_suffix('*')?, as_)));
                    let found = starts.find(|(start, _)| {
                        let rest = word.strip_prefix(start).unwrap_or("");
                        !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit() || b == b'#')
                    });
                    found.map(|(_, counted)| counted.clone())
                };
                return words.get(&word).cloned().or_else(pattern).or_else(begins);
            }
        };
        there.then_some(word)
    }

    /// What `word` counts as in the first of `names` that has it.
    pub fn place(&self, names: &[String], word: &str) -> Option<String> {
        names.iter().find_map(|name| self.find(name, word))
    }

    /// Whether one of the contest's own lists has this very word.
    pub fn have(&self, word: &str) -> bool {
        let word = word.to_ascii_uppercase();
        self.0.values().any(|list| list.contains_key(&word))
    }

    /// The first word of an exchange that is in one of `names`, and what it
    /// counts as.
    pub fn in_exchange(&self, names: &[String], exchange: &str) -> Option<String> {
        exchange
            .split_whitespace()
            .find_map(|word| self.place(names, word))
    }
}

/// The reference of an island group as `EU-005`, from `EU5`, `EU005` or
/// `EU-005`.
fn iota(word: &str) -> Option<String> {
    let (continent, rest) = word.split_at_checked(2)?;
    let number = rest.strip_prefix('-').unwrap_or(rest);
    let known = ["AF", "AN", "AS", "EU", "NA", "OC", "SA"].contains(&continent);
    let figures = (1..=3).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit());
    let number = number.parse::<u16>().ok().filter(|n| *n > 0)?;
    (known && figures).then(|| format!("{continent}-{number:03}"))
}

/// Whether two things are the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Likeness {
    Same,
    Other,
}

/// When a rule applies. Everything it names must hold; an empty condition
/// always does.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Condition {
    /// The entrant is in one of these countries, by the country file's
    /// prefix, such as `K`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mine: Vec<String>,
    /// The other station is in one of these countries.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub theirs: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub my_continents: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub their_continents: Vec<String>,
    /// The two stations are in the same country, or in different ones.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<Likeness>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub continent: Option<Likeness>,
    /// The two stations sent the same exchange, such as a zone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exchange: Option<Likeness>,
    /// Both stations sent the same word of one of these lists, such as the
    /// number of their club branch.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub same_word: Vec<String>,
    /// The exchange sent has a word of one of these lists.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sent: Vec<String>,
    /// The exchange received has a word of one of these lists.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub received: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bands: Vec<String>,
    /// Mode groups: `CW`, `PH`, `FM`, `RY` or `DG`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub modes: Vec<String>,
    /// ADIF modes or submodes, such as `FT8`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub only_modes: Vec<String>,
    /// The other station is on the water or in the air, in no country.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_sea: Option<bool>,
    /// The contact goes through a satellite, or not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub satellite: Option<bool>,
    /// The other station is one of these calls, signing portable or not.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<String>,
    /// The last figure of the other station's prefix, such as `0` for the
    /// far east of Russia.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub areas: Vec<String>,
    /// The other station's prefix begins with one of these, such as `VO`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub prefixes: Vec<String>,
    /// The two stations are in the same call area of one country, or not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<Likeness>,
    /// Whether the other station signs portable or mobile, such as `/P`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub portable: Option<bool>,
    /// The same for the entrant.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub my_portable: Option<bool>,
    /// The other station signs one of these after its call, such as `QRP`
    /// in `/QRP`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub signs: Vec<String>,
    /// The other station's call, without what it signs after it, ends in one
    /// of these, such as the `EPC` of a club's own station.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub endings: Vec<String>,
    /// The contact is in one of these stretches of the UTC day.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hours: Vec<Hours>,
    /// The contact is in one of these months, January being 1.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub months: Vec<u8>,
    /// The contact is on one of these days of the UTC week.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub days: Vec<crate::contest::Weekday>,
    /// The middles of the two grid squares are less than this many metres
    /// apart.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nearer: Option<u32>,
    /// This must not hold.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not: Option<Box<Condition>>,
    /// At least one of these must hold.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub any: Vec<Condition>,
}

/// Whether `call` is one of `calls`, signing portable or not.
pub(crate) fn names_call(calls: &[String], call: &str) -> bool {
    calls.iter().any(|named| {
        call.split('/')
            .any(|part| part.eq_ignore_ascii_case(named.trim()))
    })
}

/// Whether a call signs portable or mobile, on land, at sea or in the air.
fn signs_away(call: &str) -> bool {
    call.split('/').skip(1).any(|part| {
        ["P", "M", "MM", "AM"]
            .iter()
            .any(|sign| part.eq_ignore_ascii_case(sign))
    })
}

/// The call area of a call: the last figure of its prefix. In Canada, `VO`
/// and `VY` stand apart from the areas of `VE`.
fn call_area(call: &str) -> Option<(Option<String>, char)> {
    let prefix = crate::prefix::wpx_prefix(call)?;
    let own = ["VO", "VY"].iter().find(|own| prefix.starts_with(**own));
    let figure = prefix.chars().next_back().filter(char::is_ascii_digit)?;
    Some((own.map(|own| own.to_string()), figure))
}

/// Where a station is, as far as it is known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Unknown,
    /// On the water or in the air.
    AtSea,
    In {
        prefix: String,
        continent: Option<String>,
    },
}

/// What a condition is asked about. An empty exchange is one not known yet.
pub struct Facts<'a> {
    pub mine: &'a Place,
    pub theirs: &'a Place,
    pub sent: &'a str,
    pub received: &'a str,
    pub band: Option<&'a str>,
    pub mode: &'a str,
    pub satellite: bool,
    /// The ADIF mode and submode.
    pub adif_modes: [Option<&'a str>; 2],
    pub call: &'a str,
    /// The entrant's call, or nothing when it is not known.
    pub my_call: &'a str,
    /// A station may send no exchange at all, so an empty one is not missing.
    pub may_be_silent: bool,
    /// The same for the entrant, such as one that sends only a number.
    pub i_am_silent: bool,
    /// The minute of the UTC day.
    pub minute: u32,
    /// The month in UTC, January being 1.
    pub month: u8,
    /// The day of the UTC week, Monday being 0.
    pub day: u32,
    /// The grid squares of the two stations, the entrant's first.
    pub grids: (Option<Grid>, Option<Grid>),
    pub lists: &'a Lists,
}

fn names(list: &[String], word: &str) -> bool {
    list.iter().any(|n| n.trim().eq_ignore_ascii_case(word))
}

/// An exchange for comparing: `08` is the same zone as `8`.
fn plain(exchange: &str) -> String {
    let words = exchange.split_whitespace().map(|word| {
        if word.chars().all(|c| c.is_ascii_digit()) {
            word.trim_start_matches('0').to_string()
        } else {
            word.to_ascii_uppercase()
        }
    });
    words.collect::<Vec<_>>().join(" ")
}

impl Condition {
    /// Every condition inside this one, itself first.
    pub fn each(&self) -> Vec<&Condition> {
        let mut all = vec![self];
        if let Some(not) = &self.not {
            all.extend(not.each());
        }
        all.extend(self.any.iter().flat_map(Condition::each));
        all
    }

    /// Whether the condition holds, or `None` when that depends on something
    /// not known.
    pub fn holds(&self, facts: &Facts<'_>) -> Option<bool> {
        let country = |place: &Place, list: &[String]| match place {
            Place::Unknown => None,
            Place::AtSea => Some(false),
            Place::In { prefix, .. } => Some(names(list, prefix)),
        };
        let on = |place: &Place, list: &[String]| match place {
            Place::AtSea => Some(false),
            Place::In {
                continent: Some(continent),
                ..
            } => Some(names(list, continent)),
            _ => None,
        };
        let text = |exchange: &str, lists: &[String]| {
            (!exchange.trim().is_empty())
                .then(|| facts.lists.in_exchange(lists, exchange).is_some())
        };
        let like = |same: Option<bool>, wanted: Likeness| {
            same.map(|same| same == (wanted == Likeness::Same))
        };
        let mut answers = Vec::new();
        if !self.mine.is_empty() {
            answers.push(country(facts.mine, &self.mine));
        }
        if !self.theirs.is_empty() {
            answers.push(country(facts.theirs, &self.theirs));
        }
        if !self.my_continents.is_empty() {
            answers.push(on(facts.mine, &self.my_continents));
        }
        if !self.their_continents.is_empty() {
            answers.push(on(facts.theirs, &self.their_continents));
        }
        if let Some(wanted) = self.country {
            let same = match (facts.mine, facts.theirs) {
                (Place::Unknown, _) | (_, Place::Unknown) => None,
                (Place::In { prefix: a, .. }, Place::In { prefix: b, .. }) => {
                    Some(a.eq_ignore_ascii_case(b))
                }
                _ => Some(false),
            };
            answers.push(like(same, wanted));
        }
        if let Some(wanted) = self.continent {
            let same = match (facts.mine, facts.theirs) {
                (
                    Place::In {
                        continent: Some(a), ..
                    },
                    Place::In {
                        continent: Some(b), ..
                    },
                ) => Some(a.eq_ignore_ascii_case(b)),
                (Place::AtSea, _) | (_, Place::AtSea) => Some(false),
                _ => None,
            };
            answers.push(like(same, wanted));
        }
        if let Some(wanted) = self.exchange {
            let known = !facts.sent.trim().is_empty() && !facts.received.trim().is_empty();
            let same = known.then(|| plain(facts.sent) == plain(facts.received));
            answers.push(like(same, wanted));
        }
        if !self.same_word.is_empty() {
            let word = |exchange| facts.lists.in_exchange(&self.same_word, exchange);
            let sent = word(facts.sent);
            answers.push(Some(sent.is_some() && sent == word(facts.received)));
        }
        if !self.sent.is_empty() {
            let nothing = facts.i_am_silent && facts.sent.trim().is_empty();
            let found = text(facts.sent, &self.sent);
            answers.push(found.or(nothing.then_some(false)));
        }
        if !self.received.is_empty() {
            let nothing = facts.may_be_silent && facts.received.trim().is_empty();
            let found = text(facts.received, &self.received);
            answers.push(found.or(nothing.then_some(false)));
        }
        if !self.bands.is_empty() {
            answers.push(facts.band.map(|band| names(&self.bands, band)));
        }
        if !self.modes.is_empty() {
            answers.push((!facts.mode.is_empty()).then(|| names(&self.modes, facts.mode)));
        }
        if !self.only_modes.is_empty() {
            let mut known = facts.adif_modes.iter().flatten();
            answers.push(Some(known.any(|mode| names(&self.only_modes, mode))));
        }
        if let Some(wanted) = self.satellite {
            answers.push(Some(facts.satellite == wanted));
        }
        if let Some(wanted) = self.at_sea {
            answers.push(match facts.theirs {
                Place::Unknown => None,
                place => Some((*place == Place::AtSea) == wanted),
            });
        }
        if !self.calls.is_empty() {
            answers.push(Some(names_call(&self.calls, facts.call)));
        }
        if !self.areas.is_empty() {
            let prefix = crate::prefix::wpx_prefix(facts.call);
            let area = |prefix: &String| self.areas.iter().any(|a| prefix.ends_with(a.as_str()));
            answers.push(Some(prefix.as_ref().is_some_and(area)));
        }
        if !self.prefixes.is_empty() {
            let prefix = crate::prefix::wpx_prefix(facts.call).unwrap_or_default();
            let begins = |p: &String| prefix.starts_with(&p.to_ascii_uppercase());
            answers.push(Some(self.prefixes.iter().any(begins)));
        }
        if let Some(wanted) = self.area {
            let same = match (facts.mine, facts.theirs) {
                (Place::Unknown, _) | (_, Place::Unknown) => None,
                (Place::In { prefix: a, .. }, Place::In { prefix: b, .. })
                    if a.eq_ignore_ascii_case(b) =>
                {
                    (!facts.my_call.is_empty())
                        .then(|| call_area(facts.my_call) == call_area(facts.call))
                }
                _ => Some(false),
            };
            answers.push(like(same, wanted));
        }
        if let Some(wanted) = self.portable {
            answers.push(Some(signs_away(facts.call) == wanted));
        }
        if let Some(wanted) = self.my_portable {
            let known = !facts.my_call.is_empty();
            answers.push(known.then(|| signs_away(facts.my_call) == wanted));
        }
        if !self.signs.is_empty() {
            let mut signed = facts.call.split('/').skip(1);
            answers.push(Some(signed.any(|sign| names(&self.signs, sign))));
        }
        if !self.endings.is_empty() {
            // The longest part is the call itself, as in `DL/K1ABC/P`.
            let call = facts.call.split('/').max_by_key(|part| part.len());
            let call = call.unwrap_or("").to_ascii_uppercase();
            let mut endings = self.endings.iter().map(|e| e.trim().to_ascii_uppercase());
            answers.push(Some(endings.any(|end| call.ends_with(&end))));
        }
        if let Some(metres) = self.nearer {
            let far = |(mine, theirs): (&Grid, &Grid)| square_km(mine, theirs) * 1000.0;
            let apart = facts.grids.0.as_ref().zip(facts.grids.1.as_ref()).map(far);
            answers.push(apart.map(|apart| apart < f64::from(metres)));
        }
        if !self.months.is_empty() {
            answers.push(Some(self.months.contains(&facts.month)));
        }
        if !self.days.is_empty() {
            let mut days = self.days.iter();
            answers.push(Some(days.any(|day| *day as u32 == facts.day)));
        }
        if !self.hours.is_empty() {
            answers.push(Some(self.hours.iter().any(|h| h.hold(facts.minute))));
        }
        if let Some(not) = &self.not {
            answers.push(not.holds(facts).map(|held| !held));
        }
        if !self.any.is_empty() {
            let each: Vec<_> = self.any.iter().map(|c| c.holds(facts)).collect();
            answers.push(if each.contains(&Some(true)) {
                Some(true)
            } else if each.contains(&None) {
                None
            } else {
                Some(false)
            });
        }
        if answers.contains(&Some(false)) {
            Some(false)
        } else if answers.contains(&None) {
            None
        } else {
            Some(true)
        }
    }
}

/// How a part of a kilometre step counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rounding {
    Up,
    #[default]
    Down,
    Nearest,
}

/// Points by the distance between the middles of two grid squares.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DistancePoints {
    /// Kilometres for one point.
    pub per_km: u32,
    /// Points besides those for the distance.
    #[serde(default)]
    pub base: u32,
    /// The least the distance gives.
    #[serde(default)]
    pub least: u32,
    #[serde(default)]
    pub round: Rounding,
    /// The most the distance gives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub most: Option<u32>,
    /// What it is all multiplied by, such as a factor for the band.
    #[serde(default = "one")]
    pub times: u32,
    /// What it is divided by after `times`, leaving out any fraction:
    /// `times` 3 `over` 2 is one and a half.
    #[serde(default = "one")]
    pub over: u32,
    /// The radius of the Earth in metres, when the sponsor names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<u32>,
    /// Measure between the middles of six-character locators, not of the
    /// four-character squares.
    #[serde(default)]
    pub six: bool,
    /// Beyond some distance the points come more slowly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beyond: Option<Beyond>,
    /// Round at the end, after `times` and `over`, and not each step.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub round_last: bool,
    /// Points by a table instead: each row is a distance in kilometres and the
    /// points up to it, nearest first. The last row is for all beyond it too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub table: Vec<(u32, u32)>,
    /// Count this many times the common logarithm of the kilometres: with 10,
    /// 1000 km are 30. Then `perKm` is 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log10: Option<u32>,
    /// The square a station is taken to be in when it sends a word of a list
    /// in place of its own.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub places: BTreeMap<String, String>,
}

/// The distance past which a point takes more kilometres.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Beyond {
    pub km: u32,
    /// Kilometres for one point from there on.
    pub per_km: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn one() -> u32 {
    1
}

/// How far apart the middles of two four-character squares are.
fn square_km(a: &Grid, b: &Grid) -> f64 {
    let middle = |g: &Grid| Grid::parse(g.square()).map(|g| g.centre());
    match (middle(a), middle(b)) {
        (Ok(from), Ok(to)) => crate::grid::km_between(from, to),
        _ => a.km_to(b),
    }
}

impl DistancePoints {
    pub fn points(&self, mine: &Grid, theirs: &Grid) -> u32 {
        let km = if self.six {
            mine.km_to(theirs)
        } else {
            square_km(mine, theirs)
        };
        let km = self.radius.map_or(km, |metres| {
            km * f64::from(metres) / 1000.0 / crate::grid::EARTH_KM
        });
        let row = self.table.iter().find(|(end, _)| km <= f64::from(*end));
        let steps = match &self.beyond {
            _ if self.log10.is_some() => f64::from(self.log10.unwrap_or(0)) * km.max(1.0).log10(),
            _ if !self.table.is_empty() => {
                f64::from(row.or(self.table.last()).map_or(0, |(_, points)| *points))
            }
            Some(far) if km > f64::from(far.km) => {
                let more = (km - f64::from(far.km)) / f64::from(far.per_km.max(1));
                f64::from(far.km) / f64::from(self.per_km.max(1)) + more
            }
            _ => km / f64::from(self.per_km.max(1)),
        };
        let round = |steps: f64| match self.round {
            Rounding::Up => steps.ceil(),
            Rounding::Down => steps.floor(),
            Rounding::Nearest => steps.round(),
        };
        if self.round_last {
            let steps = steps.max(f64::from(self.least));
            let steps = steps.min(self.most.map_or(f64::INFINITY, f64::from));
            let all = (f64::from(self.base) + steps) * f64::from(self.times);
            return round(all / f64::from(self.over.max(1))) as u32;
        }
        let steps = round(steps);
        // At most 20016 km, so it fits.
        let steps = (steps as u32).max(self.least);
        let steps = steps.min(self.most.unwrap_or(u32::MAX));
        (self.base + steps).saturating_mul(self.times) / self.over.max(1)
    }
}

/// Points for the contacts a condition holds for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScoreRule {
    #[serde(default)]
    pub when: Condition,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance: Option<DistancePoints>,
    /// One point more for each degree the two stations are apart in
    /// latitude, and for each in longitude, by the coordinates they send.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub degrees: bool,
    /// Points for each unit of the number received, such as the years the
    /// other operator has been on the air.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_number: Option<u32>,
    /// `perNumber` is for the last number of the exchange, not the first.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub last_number: bool,
    /// Points besides those of `perNumber`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub besides: u32,
    /// The signal report received is the number when the exchange has none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub or_report: bool,
    /// One point more for each whole hour between the clocks of the two
    /// stations, the shorter way round, by offsets they send such as `0530E`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clocks: bool,
    /// One point more for each ten degrees the two stations are apart in
    /// latitude, and for each in longitude, by the numbers they send: tens of
    /// degrees of both and then a serial number of three figures, as `69001`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tens: bool,
}

impl ScoreRule {
    /// The points for the first number in an exchange, such as `25` or `25R`,
    /// or the last. `None` when it has none yet.
    pub fn number_points(&self, received: &str) -> Option<u32> {
        let number = |w: &str| {
            w.trim_end_matches(|c: char| c.is_ascii_alphabetic())
                .parse()
        };
        let mut numbers = received.split_whitespace().filter_map(|w| number(w).ok());
        let found = if self.last_number {
            numbers.next_back()
        } else {
            numbers.next()
        };
        let points = self.per_number?.saturating_mul(found?);
        Some(points.saturating_add(self.besides))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(prefix: &str, continent: &str) -> Place {
        Place::In {
            prefix: prefix.into(),
            continent: Some(continent.into()),
        }
    }

    fn holds(json: &str, mine: &Place, theirs: &Place, sent: &str, received: &str) -> Option<bool> {
        let condition: Condition = serde_json::from_str(json).unwrap();
        let lists = Lists::new(&BTreeMap::from([(
            "areas".to_string(),
            vec!["PQ=QC".to_string(), "QC".to_string()],
        )]));
        condition.holds(&Facts {
            mine,
            theirs,
            sent,
            received,
            band: Some("20M"),
            mode: "CW",
            adif_modes: [Some("CW"), None],
            call: "K1ABC/M",
            my_call: "N0CALL",
            satellite: false,
            may_be_silent: false,
            i_am_silent: false,
            minute: 720,
            month: 2,
            day: 5,
            grids: (None, None),
            lists: &lists,
        })
    }

    #[test]
    fn a_condition_holds_fails_or_waits_for_what_is_not_known() {
        let (us, canada, france) = (at("K", "NA"), at("VE", "NA"), at("F", "EU"));
        let ask = |json: &str, theirs: &Place| holds(json, &us, theirs, "8", "");
        assert_eq!(ask("{}", &Place::Unknown), Some(true));
        assert_eq!(ask(r#"{"theirs":["VE"]}"#, &canada), Some(true));
        assert_eq!(ask(r#"{"theirs":["VE"]}"#, &france), Some(false));
        assert_eq!(ask(r#"{"theirs":["VE"]}"#, &Place::Unknown), None);
        assert_eq!(ask(r#"{"not":{"theirs":["VE"]}}"#, &france), Some(true));
        assert_eq!(ask(r#"{"not":{"theirs":["VE"]}}"#, &Place::Unknown), None);
        assert_eq!(
            ask(r#"{"country":"other","continent":"same"}"#, &canada),
            Some(true)
        );
        assert_eq!(ask(r#"{"country":"same"}"#, &us), Some(true));
        assert_eq!(
            ask(r#"{"mine":["VE"],"theirs":["F"]}"#, &Place::Unknown),
            Some(false)
        );
        assert_eq!(ask(r#"{"theirContinents":["EU"]}"#, &france), Some(true));
        assert_eq!(ask(r#"{"atSea":true}"#, &Place::AtSea), Some(true));
        assert_eq!(ask(r#"{"atSea":true}"#, &france), Some(false));
        assert_eq!(ask(r#"{"continent":"other"}"#, &Place::AtSea), Some(true));
        assert_eq!(ask(r#"{"bands":["20m"],"modes":["CW"]}"#, &us), Some(true));
        assert_eq!(ask(r#"{"modes":["PH"]}"#, &us), Some(false));
        assert_eq!(ask(r#"{"onlyModes":["cw"]}"#, &us), Some(true));
        assert_eq!(ask(r#"{"onlyModes":["FT8"]}"#, &us), Some(false));
        assert_eq!(ask(r#"{"signs":["m"],"months":[2]}"#, &us), Some(true));
        assert_eq!(ask(r#"{"signs":["QRP"]}"#, &us), Some(false));
        assert_eq!(ask(r#"{"endings":["EPC"]}"#, &us), Some(false));
        assert_eq!(ask(r#"{"days":["friday","saturday"]}"#, &us), Some(true));
        assert_eq!(ask(r#"{"days":["sunday"]}"#, &us), Some(false));
        assert_eq!(ask(r#"{"months":[1,3]}"#, &us), Some(false));
        assert!(serde_json::from_str::<Condition>(r#"{"their":["VE"]}"#).is_err());
    }

    #[test]
    fn a_condition_reads_the_exchanges() {
        let us = at("K", "NA");
        let ask = |json: &str, received: &str| holds(json, &us, &us, "08 MA", received);
        assert_eq!(ask(r#"{"received":["areas"]}"#, "5 pq"), Some(true));
        assert_eq!(ask(r#"{"received":["areas"]}"#, "5 MA"), Some(false));
        assert_eq!(ask(r#"{"received":["areas"]}"#, ""), None);
        assert_eq!(ask(r#"{"sent":["states"]}"#, ""), Some(true));
        assert_eq!(ask(r#"{"sent":["provinces"]}"#, ""), Some(false));
        assert_eq!(ask(r#"{"exchange":"same"}"#, "8 ma"), Some(true));
        assert_eq!(ask(r#"{"exchange":"other"}"#, "9 MA"), Some(true));
        assert_eq!(ask(r#"{"exchange":"same"}"#, ""), None);
    }

    #[test]
    fn the_lists_every_definition_has() {
        let lists = Lists::default();
        let place = |name: &str, word: &str| lists.place(&[name.to_string()], word);
        assert_eq!(place("states", "hi").as_deref(), Some("HI"));
        assert_eq!(place("states48", "HI"), None);
        assert_eq!(place("states", "DC"), None);
        assert_eq!(place("dc", "DC").as_deref(), Some("DC"));
        assert_eq!(place("mexico", "CMX").as_deref(), Some("CMX"));
        assert_eq!(place("grid", "fn31pr").as_deref(), Some("FN31"));
        assert_eq!(place("number", "FN31"), None);
        assert_eq!(place("letters", "R1").as_deref(), Some("R1"));
        assert_eq!(MEXICAN_STATES.len(), 32);
        assert!(OWN.iter().all(|name| lists.knows(name)) && !lists.knows("areas"));
    }

    #[test]
    fn distances_give_the_points_of_the_sponsors_own_examples() {
        let rule = |json: &str| serde_json::from_str::<DistancePoints>(json).unwrap();
        let grid = |s: &str| Grid::parse(s).unwrap();
        // The ARRL's example log for its 222 MHz and up contest, from EN44xa.
        for (there, times, points) in [
            ("EN44bc", 2, 294),
            ("EN43xx", 6, 30),
            ("EN74de", 1, 346),
            ("EN73aa", 1, 347),
            ("EN73aa", 4, 1388),
            ("EN44xa", 2, 2),
        ] {
            let by_band = rule(&format!(
                r#"{{"perKm":1,"least":1,"round":"nearest","times":{times},"six":true}}"#
            ));
            assert_eq!(
                by_band.points(&grid("EN44xa"), &grid(there)),
                points,
                "{there}"
            );
        }
        // The same square is no distance, and one step up from it is one.
        let up = rule(r#"{"perKm":500,"base":1,"least":1,"round":"up"}"#);
        assert_eq!(up.points(&grid("FN31"), &grid("FN31pr")), 2);
        assert_eq!(up.points(&grid("FN31"), &grid("FN42")), 2);
        let down = rule(r#"{"perKm":500,"base":1}"#);
        assert_eq!(down.points(&grid("FN31"), &grid("FN42")), 1);
    }
}
