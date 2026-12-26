//! What a contest exchanges, part by part: how a typed exchange is checked
//! and read.
//!
//! The section list is the ARRL and RAC section list as revised in 2025. The
//! states and provinces are those of the North American QSO Party.

use serde::{Deserialize, Serialize};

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
    /// One word of anything.
    Word,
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
}

impl ExchangePart {
    /// Why `word` is not this part, or `None` when it is. `prefix` is the
    /// country prefix of the station, when known.
    fn problem(&self, word: &str, prefix: Option<&str>) -> Option<String> {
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
            PartKind::Serial => (!digits).then(|| format!("{word} is not a serial number")),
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
            PartKind::Word => None,
        }
    }

    fn name(&self) -> &'static str {
        match self.kind {
            PartKind::Class => "class",
            PartKind::Section => "section",
            PartKind::Zone => "zone",
            PartKind::Serial => "number",
            PartKind::Precedence => "precedence",
            PartKind::Check => "check",
            PartKind::Name => "name",
            PartKind::Location => "state, province or DX",
            PartKind::Word => "exchange",
        }
    }
}

fn last_len(word: &str) -> usize {
    word.chars().next_back().map_or(0, char::len_utf8)
}

/// Read a received exchange into its parts, upper case and in order.
///
/// # Errors
///
/// What is missing or wrong, worded for the operator.
pub fn read_exchange(
    parts: &[ExchangePart],
    typed: &str,
    prefix: Option<&str>,
) -> Result<Vec<(PartKind, String)>, String> {
    let words: Vec<String> = typed
        .split_whitespace()
        .map(str::to_ascii_uppercase)
        .collect();
    if words.len() < parts.len() {
        // Name the first part that is not there: `CT` alone lacks the class.
        let mut words = words.iter().map(String::as_str).peekable();
        let missing = parts
            .iter()
            .find(|part| match words.peek() {
                Some(word) if part.problem(word, prefix).is_none() => {
                    words.next();
                    false
                }
                _ => true,
            })
            .map_or("exchange", ExchangePart::name);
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
        .map(|(part, word)| match part.problem(&word, prefix) {
            Some(problem) => Err(problem),
            None => Ok((part.kind, word)),
        })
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
}
