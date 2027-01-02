//! What a contest exchanges, part by part: how a typed exchange is checked
//! and read.
//!
//! The section list is the ARRL and RAC section list as revised in 2025. The
//! states and provinces are those of the North American QSO Party.

use serde::{Deserialize, Serialize};

use crate::condition::Lists;
use crate::was::US_STATES;

/// The ARRL and RAC sections.
pub const SECTIONS: &[&str] = &[
    "CT", "EMA", "ME", "NH", "RI", "VT", "WMA", "ENY", "NLI", "NNJ", "NNY", "SNJ", "WNY", "DE",
    "EPA", "MDC", "WPA", "AL", "GA", "KY", "NC", "NFL", "SC", "SFL", "TN", "VA", "WCF", "PR", "VI",
    "AR", "LA", "MS", "NM", "NTX", "OK", "STX", "WTX", "EB", "LAX", "ORG", "SB", "SCV", "SDG",
    "SF", "SJV", "SV", "PAC", "AK", "AZ", "EWA", "ID", "MT", "NV", "OR", "UT", "WWA", "WY", "MI",
    "OH", "WV", "IL", "IN", "WI", "CO", "IA", "KS", "MN", "MO", "NE", "ND", "SD", "AB", "BC", "GH",
    "MB", "NB", "NL", "NS", "ONE", "ONN", "ONS", "PE", "QC", "SK", "TER",
];

/// The Canadian provinces and territories.
pub const PROVINCES: &[&str] = &[
    "AB", "BC", "MB", "NB", "NL", "NS", "NT", "NU", "ON", "PE", "QC", "SK", "YT",
];

/// Whether `raw` is a US state, the District of Columbia or a Canadian
/// province or territory.
pub fn is_state_or_province(raw: &str) -> bool {
    let place = raw.trim().to_ascii_uppercase();
    place == "DC" || US_STATES.contains(&place.as_str()) || PROVINCES.contains(&place.as_str())
}

/// What one part of an exchange is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PartKind {
    /// A number of transmitters and a category letter, such as `3A`.
    Class,
    /// An ARRL or RAC section.
    Section,
    /// A CQ zone, 1 to 40.
    Zone,
    /// A serial number.
    Serial,
    /// A precedence: one of `letters`, for the kind of entry.
    Precedence,
    /// A check: the last two digits of a year.
    Check,
    /// The operator's name, one word.
    Name,
    /// A state, a province, `DX` or a country prefix.
    Location,
    /// A word of the part's `list`.
    List,
    /// A Maidenhead locator of at least four characters.
    Grid,
    /// An ITU zone, 1 to 90.
    Itu,
    /// Transmit power as a number or an abbreviation, such as `100`, `KW` or
    /// `1K`.
    Power,
    /// One word of anything.
    Word,
    /// Latitude and longitude in whole degrees, such as `57N85O`: `O` or `E`
    /// is east.
    Coordinates,
}

/// Latitude and longitude of a word such as `57N85O`, north and east up.
pub(crate) fn degrees(word: &str) -> Option<(i32, i32)> {
    let word = word.to_ascii_uppercase();
    let (lat, rest) = word.split_once(['N', 'S'])?;
    let lon = rest.strip_suffix(['O', 'E', 'W'])?;
    let number = |text: &str, most: i32| {
        let figures = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        let value = text.parse::<i32>().ok().filter(|_| figures)?;
        (value <= most).then_some(value)
    };
    let (lat, lon) = (number(lat, 90)?, number(lon, 180)?);
    Some((
        if word.contains('S') { -lat } else { lat },
        if rest.ends_with('W') { -lon } else { lon },
    ))
}

/// The tens of degrees of latitude and longitude at the start of a number such
/// as `69001`: 6 and 9, before a serial number of three figures. `69#` is one
/// whose number is not filled in yet.
pub(crate) fn tens_of_degrees(word: &str) -> Option<(u32, u32)> {
    let word = &word.replace('#', "001");
    let figures = word.bytes().all(|b| b.is_ascii_digit());
    if !figures || !(5..=6).contains(&word.len()) {
        return None;
    }
    let (lat, lon) = word[..word.len() - 3].split_at(1);
    let (lat, lon) = (lat.parse().ok()?, lon.parse().ok()?);
    (lat <= 9 && lon <= 18).then_some((lat, lon))
}

/// The minutes a clock is ahead of UTC, from a word such as `0530E`, `0330W`
/// or `0000Z`.
pub(crate) fn clock_offset(word: &str) -> Option<i32> {
    let word = word.to_ascii_uppercase();
    let (figures, side) = word.split_at_checked(4)?;
    if !figures.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (hours, minutes): (i32, i32) = (figures[..2].parse().ok()?, figures[2..].parse().ok()?);
    let offset = hours * 60 + minutes;
    match side {
        "E" if minutes < 60 => Some(offset),
        "W" if minutes < 60 => Some(-offset),
        "Z" if offset == 0 => Some(0),
        _ => None,
    }
}

/// One part of a contest's exchange, in the order it is sent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExchangePart {
    pub kind: PartKind,
    /// The category letters of a class, such as `ABCDEF`, or those of a
    /// precedence. Empty takes any.
    #[serde(default)]
    pub letters: String,
    /// Values taken besides the list, such as `DX` for a section.
    #[serde(default)]
    pub also: Vec<String>,
    /// The lists a `list` part takes its words from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub list: Vec<String>,
    /// What to call the part, such as `county`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Other forms the part may take, such as a serial number from a station
    /// that has no state.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub or: Vec<ExchangePart>,
    /// A station may leave the part out.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
    /// An operator scoring mark omitted from Cabrillo.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local: bool,
    /// What a Cabrillo file has where an optional part was left out, such as
    /// `DX`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blank: Option<String>,
    /// How many figures of a `serial` are the number, when a code follows in
    /// the same word: 3 for `001542`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub figures: Option<usize>,
}

/// A word read, and which kind of part it is.
type Read = (PartKind, String);

impl ExchangePart {
    /// The part and its other forms.
    pub fn forms(&self) -> Vec<&ExchangePart> {
        let mut all = vec![self];
        all.extend(self.or.iter().flat_map(ExchangePart::forms));
        all
    }

    /// Reads `word` as one of the part's forms.
    fn read(&self, lists: &Lists, word: &str, prefix: Option<&str>) -> Result<Read, String> {
        let forms = self.forms();
        for form in &forms {
            if form.problem(lists, word, prefix).is_none() {
                return Ok((form.kind, word.to_string()));
            }
        }
        if forms.len() == 1 {
            Err(self.problem(lists, word, prefix).unwrap_or_default())
        } else {
            Err(format!("{word} is not a {}", self.name()))
        }
    }

    /// Why `word` is not this part, or `None` when it is. `prefix` is the
    /// country prefix of the station, when known.
    fn problem(&self, lists: &Lists, word: &str, prefix: Option<&str>) -> Option<String> {
        if self
            .also
            .iter()
            .any(|a| a.trim().eq_ignore_ascii_case(word))
        {
            return None;
        }
        let digits = !word.is_empty() && word.chars().all(|c| c.is_ascii_digit());
        match self.kind {
            PartKind::Class => {
                let (count, letter) = word.split_at(word.len() - last_len(word));
                let counted = count.parse::<u16>().is_ok_and(|n| n > 0);
                let listed = letter.chars().all(|c| c.is_ascii_alphabetic())
                    && (self.letters.is_empty()
                        || self.letters.to_ascii_uppercase().contains(letter));
                (!(counted && listed)).then(|| {
                    if self.letters.is_empty() {
                        format!("{word} is not a class such as 1A")
                    } else {
                        format!(
                            "{word} is not a class: a number and one of {}",
                            self.letters
                        )
                    }
                })
            }
            PartKind::Section => {
                (!SECTIONS.contains(&word)).then(|| format!("{word} is not an ARRL or RAC section"))
            }
            PartKind::Zone => (!(digits
                && word.parse::<u8>().is_ok_and(|z| (1..=40).contains(&z))))
            .then(|| format!("{word} is not a CQ zone from 1 to 40")),
            PartKind::Serial => match self.figures {
                Some(figures) if !digits || word.len() <= figures => Some(format!(
                    "{word} is not a number of {figures} figures and the code after it"
                )),
                None if !digits => Some(format!("{word} is not a serial number")),
                _ => None,
            },
            PartKind::Precedence => {
                let letter = word.len() == 1
                    && word.chars().all(|c| c.is_ascii_alphabetic())
                    && (self.letters.is_empty()
                        || self.letters.to_ascii_uppercase().contains(word));
                (!letter).then(|| {
                    if self.letters.is_empty() {
                        format!("{word} is not a precedence, which is one letter")
                    } else {
                        format!("{word} is not a precedence: one of {}", self.letters)
                    }
                })
            }
            PartKind::Check => (!(digits && word.len() == 2))
                .then(|| format!("{word} is not a check: the last two digits of a year")),
            PartKind::Name => {
                (!word.chars().any(char::is_alphabetic)).then(|| format!("{word} is not a name"))
            }
            PartKind::Location => {
                let country = prefix.is_some_and(|p| p.eq_ignore_ascii_case(word));
                (!(word == "DX" || country || is_state_or_province(word)))
                    .then(|| format!("{word} is not a state, a province or DX"))
            }
            PartKind::List => lists
                .place(&self.list, word)
                .is_none()
                .then(|| format!("{word} is not a {}", self.name())),
            PartKind::Grid => crate::grid::Grid::parse(word)
                .is_err()
                .then(|| format!("{word} is not a grid square such as FN31")),
            PartKind::Itu => (!(digits && word.parse::<u8>().is_ok_and(|z| (1..=90).contains(&z))))
                .then(|| format!("{word} is not an ITU zone from 1 to 90")),
            PartKind::Power => {
                let number = word.trim_end_matches('W').trim_end_matches('K');
                let listed = number.chars().all(|c| c.is_ascii_digit()) && word != "W";
                (!listed).then(|| format!("{word} is not a power such as 100 or KW"))
            }
            PartKind::Word => None,
            PartKind::Coordinates => degrees(word)
                .is_none()
                .then(|| format!("{word} is not a place such as 57N85O")),
        }
    }

    fn name(&self) -> String {
        if let Some(name) = &self.name {
            return name.clone();
        }
        let own = match self.kind {
            PartKind::Class => "class",
            PartKind::Section => "section",
            PartKind::Zone => "zone",
            PartKind::Serial => "number",
            PartKind::Precedence => "precedence",
            PartKind::Check => "check",
            PartKind::Name => "name",
            PartKind::Location => "state, province or DX",
            PartKind::List => "place on the list",
            PartKind::Grid => "grid square",
            PartKind::Itu => "ITU zone",
            PartKind::Power => "power",
            PartKind::Word => "exchange",
            PartKind::Coordinates => "latitude and longitude",
        };
        let others = self.or.iter().map(ExchangePart::name);
        std::iter::once(own.to_string())
            .chain(others)
            .collect::<Vec<_>>()
            .join(" or ")
    }
}

fn last_len(word: &str) -> usize {
    word.chars().next_back().map_or(0, char::len_utf8)
}

/// Read a received exchange into its parts, upper case and in order. Only the
/// lists every definition has are known.
///
/// # Errors
///
/// What is missing or wrong, worded for the operator.
pub fn read_exchange(
    parts: &[ExchangePart],
    typed: &str,
    prefix: Option<&str>,
) -> Result<Vec<Read>, String> {
    read_listed(parts, &Lists::default(), typed, prefix)
}

/// As [`read_exchange`], with the lists of a contest's definition.
///
/// # Errors
///
/// What is missing or wrong, worded for the operator.
pub fn read_listed(
    parts: &[ExchangePart],
    lists: &Lists,
    typed: &str,
    prefix: Option<&str>,
) -> Result<Vec<Read>, String> {
    let words: Vec<String> = typed
        .split_whitespace()
        .map(str::to_ascii_uppercase)
        .collect();
    // Each way of leaving out as many optional parts as there are words too
    // few, the last ones first. The first that reads is the exchange.
    let spare = parts.iter().filter(|p| p.optional).count();
    let short = parts.len().saturating_sub(words.len());
    if short > 0 && short <= spare {
        let mut why = None;
        for kept in without(parts, short) {
            match read_all(&kept, lists, &words, prefix) {
                Ok(read) => return Ok(read),
                Err(reason) => why = why.or(Some(reason)),
            }
        }
        return Err(why.unwrap_or_default());
    }
    let needed = if short > 0 {
        parts.iter().filter(|p| !p.optional).cloned().collect()
    } else {
        parts.to_vec()
    };
    read_all(&needed, lists, &words, prefix)
}

/// An exchange with the word a Cabrillo file wants for each optional part
/// left out, scoring marks omitted and an island group in full.
pub fn fill_blanks(parts: &[ExchangePart], lists: &Lists, exchange: &str) -> String {
    let mut words = exchange.split_whitespace().peekable();
    let mut filled = Vec::new();
    for part in parts {
        let next = words.peek().map(|w| w.to_ascii_uppercase());
        let there = next.is_some_and(|w| part.read(lists, &w, None).is_ok());
        if part.local {
            if there {
                words.next();
            }
            continue;
        }
        match &part.blank {
            Some(blank) if part.optional && !there => filled.push(blank.as_str()),
            _ => filled.extend(words.next()),
        }
    }
    filled.extend(words);
    // Sponsors want an island as `EU-005`, however it was typed.
    let iota = ["iota".to_string()];
    let written = filled.into_iter().map(|word| {
        let island = lists.place(&iota, word).filter(|_| has_iota(parts));
        island.unwrap_or_else(|| word.to_string())
    });
    written.collect::<Vec<_>>().join(" ")
}

fn has_iota(parts: &[ExchangePart]) -> bool {
    let mut lists = parts.iter().flat_map(|p| p.forms()).flat_map(|p| &p.list);
    lists.any(|l| l == "iota")
}

/// `parts` without `count` of the optional ones, in each way there is.
fn without(parts: &[ExchangePart], count: usize) -> Vec<Vec<ExchangePart>> {
    if count == 0 {
        return vec![parts.to_vec()];
    }
    let mut ways = Vec::new();
    for at in (0..parts.len()).rev().filter(|&at| parts[at].optional) {
        for mut way in without(&parts[..at], count - 1) {
            way.extend_from_slice(&parts[at + 1..]);
            ways.push(way);
        }
    }
    ways
}

fn read_all(
    parts: &[ExchangePart],
    lists: &Lists,
    words: &[String],
    prefix: Option<&str>,
) -> Result<Vec<Read>, String> {
    if words.len() < parts.len() {
        // Name the first part that is not there: `CT` alone lacks the class.
        let mut words = words.iter().map(String::as_str).peekable();
        let missing = parts
            .iter()
            .find(|part| match words.peek() {
                Some(word) if part.read(lists, word, prefix).is_ok() => {
                    words.next();
                    false
                }
                _ => true,
            })
            .map_or("exchange".to_string(), ExchangePart::name);
        return Err(match words.next() {
            Some(word) => format!("the {missing} is missing before {word}"),
            None => format!("the {missing} is missing"),
        });
    }
    if words.len() > parts.len() {
        return Err(format!(
            "too much: the exchange has {} part{}",
            parts.len(),
            if parts.len() == 1 { "" } else { "s" }
        ));
    }
    parts
        .iter()
        .zip(words)
        .map(|(part, word)| part.read(lists, word, prefix))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(kind: PartKind, letters: &str, also: &[&str]) -> ExchangePart {
        ExchangePart {
            kind,
            letters: letters.into(),
            also: also.iter().map(|s| s.to_string()).collect(),
            list: Vec::new(),
            name: None,
            or: Vec::new(),
            optional: false,
            local: false,
            blank: None,
            figures: None,
        }
    }

    #[test]
    fn the_list_has_every_section_once() {
        let mut sorted = SECTIONS.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!((sorted.len(), SECTIONS.len()), (85, 85));
    }

    #[test]
    fn a_class_and_section_are_read_and_mistakes_named() {
        let fd = [
            part(PartKind::Class, "ABCDEF", &[]),
            part(PartKind::Section, "", &["DX"]),
        ];
        let read = |text: &str| read_exchange(&fd, text, None);
        assert_eq!(
            read("3a ema").unwrap(),
            vec![
                (PartKind::Class, "3A".to_string()),
                (PartKind::Section, "EMA".to_string())
            ]
        );
        assert!(read("12F DX").is_ok());
        assert_eq!(
            read("3H EMA").unwrap_err(),
            "3H is not a class: a number and one of ABCDEF"
        );
        assert_eq!(
            read("0A EMA").unwrap_err(),
            "0A is not a class: a number and one of ABCDEF"
        );
        assert_eq!(
            read("3A MA").unwrap_err(),
            "MA is not an ARRL or RAC section"
        );
        assert_eq!(read("3A").unwrap_err(), "the section is missing");
        assert_eq!(read("CT").unwrap_err(), "the class is missing before CT");
        assert_eq!(read("").unwrap_err(), "the class is missing");
        assert!(read("3A CT CT").unwrap_err().starts_with("too much"));
        assert!(read("3Å CT").is_err());
    }

    #[test]
    fn a_long_exchange_is_read_part_by_part() {
        let long = [
            part(PartKind::Serial, "", &[]),
            part(PartKind::Precedence, "AB", &[]),
            part(PartKind::Check, "", &[]),
            part(PartKind::Section, "", &[]),
        ];
        let read = |text: &str| read_exchange(&long, text, None);
        assert_eq!(read("123 b 09 ema").unwrap()[1].1, "B");
        for (typed, why) in [
            ("123 C 09 EMA", "C is not a precedence: one of AB"),
            ("123 AB 09 EMA", "AB is not a precedence: one of AB"),
            (
                "123 A 1974 EMA",
                "1974 is not a check: the last two digits of a year",
            ),
            ("123 A EMA", "the check is missing before EMA"),
            ("123 74 EMA", "the precedence is missing before 74"),
        ] {
            assert_eq!(read(typed).unwrap_err(), why);
        }
    }

    #[test]
    fn zones_names_and_places() {
        let zone = [part(PartKind::Zone, "", &[])];
        assert!(read_exchange(&zone, "05", None).is_ok());
        for bad in ["0", "41", "5A", "-5", "+5"] {
            assert!(read_exchange(&zone, bad, None).is_err(), "{bad}");
        }
        let party = [
            part(PartKind::Name, "", &[]),
            part(PartKind::Location, "", &[]),
        ];
        for good in ["Avery ma", "AVERY DC", "AVERY ON", "AVERY DX"] {
            assert!(read_exchange(&party, good, None).is_ok(), "{good}");
        }
        assert!(read_exchange(&party, "AVERY XE", Some("XE")).is_ok());
        assert!(read_exchange(&party, "AVERY XE", None).is_err());
        assert_eq!(
            read_exchange(&party, "AVERY", None).unwrap_err(),
            "the state, province or DX is missing"
        );
    }

    #[test]
    fn a_part_may_take_other_forms_or_be_left_out() {
        let parts: Vec<ExchangePart> = serde_json::from_str(
            r#"[{"kind":"zone"},
                {"kind":"list","list":["states48","dc","area"],"name":"state or area","optional":true}]"#,
        )
        .unwrap();
        let lists = Lists::new(&[("area".to_string(), vec!["LB".to_string()])].into());
        let read = |text: &str| read_listed(&parts, &lists, text, None);
        assert_eq!(read("05").unwrap(), [(PartKind::Zone, "05".into())]);
        let mut parts = parts.clone();
        parts[1].blank = Some("DX".into());
        assert_eq!(fill_blanks(&parts, &lists, "13"), "13 DX");
        assert_eq!(fill_blanks(&parts, &lists, "5 MA"), "5 MA");
        parts[1].also = vec!["DX".into()];
        assert_eq!(fill_blanks(&parts, &lists, "13 DX"), "13 DX");
        assert_eq!(read("2 lb").unwrap()[1], (PartKind::List, "LB".into()));
        assert_eq!(read("31 HI").unwrap_err(), "HI is not a state or area");
        assert_eq!(read("MA").unwrap_err(), "MA is not a CQ zone from 1 to 40");
        assert_eq!(read("").unwrap_err(), "the zone is missing");
        assert!(read("5 MA MA").unwrap_err().starts_with("too much"));

        let either: Vec<ExchangePart> = serde_json::from_str(
            r#"[{"kind":"list","list":["states","provinces"],"name":"state, province or number",
                 "or":[{"kind":"serial"}]}]"#,
        )
        .unwrap();
        let read = |text: &str| read_exchange(&either, text, None);
        assert_eq!(read("ma").unwrap()[0].0, PartKind::List);
        assert_eq!(read("014").unwrap()[0].0, PartKind::Serial);
        assert_eq!(
            read("ZZ").unwrap_err(),
            "ZZ is not a state, province or number"
        );
        assert_eq!(
            read("").unwrap_err(),
            "the state, province or number is missing"
        );
    }

    #[test]
    fn squares_and_itu_zones() {
        let parts: Vec<ExchangePart> =
            serde_json::from_str(r#"[{"kind":"grid"},{"kind":"itu"}]"#).unwrap();
        assert!(read_exchange(&parts, "FN31pr 8", None).is_ok());
        assert!(read_exchange(&parts, "FN3 8", None).is_err());
        assert!(read_exchange(&parts, "FN31 91", None).is_err());
        let power: Vec<ExchangePart> = serde_json::from_str(r#"[{"kind":"power"}]"#).unwrap();
        for (word, good) in [
            ("100", true),
            ("5W", true),
            ("KW", true),
            ("1K", true),
            ("k", true),
            ("W", false),
            ("MA", false),
            ("1KX", false),
        ] {
            assert_eq!(read_exchange(&power, word, None).is_ok(), good, "{word}");
        }
    }
}
