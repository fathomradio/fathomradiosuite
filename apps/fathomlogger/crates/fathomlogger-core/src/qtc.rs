//! QTCs of the WAE DX Contest: reports of earlier contacts, passed on in
//! series of ten at most.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::contest::ContestSession;
use crate::{Band, Callsign, Qso, UtcDate, UtcTime};

/// The most QTCs in one series.
pub const QTC_SERIES: usize = 10;

/// What a contest allows for QTCs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QtcRule {
    /// The most that two stations exchange, both ways together.
    pub most: u32,
    /// The continent whose stations take QTCs, and to which the others send.
    /// Without it, every station does both with other continents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

impl QtcRule {
    pub fn check(&self) -> Result<(), String> {
        if self.most == 0 {
            return Err("qtc needs the most that two stations exchange".into());
        }
        Ok(())
    }

    /// Why no QTC goes that way between two continents.
    pub fn refuses(&self, sent: bool, mine: &str, theirs: &str) -> Option<String> {
        if mine.eq_ignore_ascii_case(theirs) {
            return Some("QTCs go between different continents".into());
        }
        let to = self.to.as_deref()?;
        let taker = if sent { theirs } else { mine };
        (!taker.eq_ignore_ascii_case(to)).then(|| {
            if sent {
                format!("QTCs go to stations in {to}")
            } else {
                format!("only stations in {to} take QTCs")
            }
        })
    }
}

/// One reported contact: when it was made, with whom, and the number received.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QtcLine {
    /// `1307`.
    pub time: String,
    pub call: String,
    pub number: String,
}

impl QtcLine {
    /// `1307 DA1AA 431`. A time of two figures is in the hour of the line
    /// `before` it, as many send it.
    pub fn read(text: &str, before: Option<&Self>) -> Result<Self, String> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let [time, call, number] = words[..] else {
            return Err(format!(
                "{text}: a QTC is a time, a call and a number, such as 1307 DA1AA 431"
            ));
        };
        let time = match (time.len(), before) {
            (2, Some(line)) => format!("{}{time}", &line.time[..2]),
            _ => time.to_string(),
        };
        let line = Self {
            time,
            call: call.to_ascii_uppercase(),
            number: number.to_string(),
        };
        line.check()?;
        Ok(line)
    }

    fn check(&self) -> Result<(), String> {
        let figures = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        if self.time.len() != 4 || !figures(&self.time) || UtcTime::parse_adif(&self.time).is_err()
        {
            return Err(format!("{} is not a time such as 1307", self.time));
        }
        Callsign::parse(&self.call).map_err(|_| format!("{} is not a call", self.call))?;
        if !figures(&self.number) || self.number.len() > 5 {
            return Err(format!("{} is not a serial number", self.number));
        }
        Ok(())
    }
}

/// A block of QTCs passed on at one time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QtcSeries {
    /// 0 until it is stored.
    #[serde(default)]
    pub id: i64,
    pub contest_id: String,
    /// The station it went to or came from.
    pub call: String,
    pub sent: bool,
    pub date: UtcDate,
    pub time: UtcTime,
    pub freq_hz: Option<u64>,
    pub band: Option<Band>,
    /// The mode's letters in a Cabrillo file, such as `CW`.
    pub mode: String,
    /// The 3 of `QTC 3/7`. The sender counts them.
    pub number: u32,
    pub lines: Vec<QtcLine>,
}

impl QtcSeries {
    /// What a series must have before it is stored.
    pub fn check(&self) -> Result<(), String> {
        Callsign::parse(&self.call).map_err(|_| "enter the call of the other station")?;
        if self.number == 0 {
            return Err("the number of the series starts at 1".into());
        }
        if self.band.is_none() {
            return Err("a QTC series needs its frequency or band".into());
        }
        if !matches!(self.mode.as_str(), "CW" | "PH" | "RY" | "DG") {
            return Err("a QTC series needs its mode".into());
        }
        if self.lines.is_empty() || self.lines.len() > QTC_SERIES {
            return Err(format!("a series has 1 to {QTC_SERIES} QTCs"));
        }
        let mut seen = BTreeSet::new();
        for line in &self.lines {
            line.check()?;
            if self.same_station(&line.call) {
                return Err(format!("{} cannot be told of its own contact", line.call));
            }
            if !seen.insert((&line.time, &line.call, line.number.trim_start_matches('0'))) {
                return Err(format!(
                    "{} {} {} is there twice",
                    line.time, line.call, line.number
                ));
            }
        }
        Ok(())
    }

    fn same_station(&self, call: &str) -> bool {
        self.call.trim().eq_ignore_ascii_case(call.trim())
    }
}

/// What tells one contact from the others in a QTC.
type Key = (String, String, u32);

fn number_of(text: &str) -> Option<u32> {
    text.trim().parse().ok()
}

fn key_of(line: &QtcLine) -> Option<Key> {
    let call = line.call.trim().to_ascii_uppercase();
    Some((line.time.clone(), call, number_of(&line.number)?))
}

fn line_of(qso: &Qso) -> Option<QtcLine> {
    let number = qso.srx.as_deref()?.split_whitespace().next()?;
    // 000 stands for a number that was not sent.
    (number_of(number)? > 0).then(|| QtcLine {
        time: qso.time_on.to_cabrillo(),
        call: qso.call.as_str().to_ascii_uppercase(),
        number: number.to_string(),
    })
}

impl ContestSession {
    /// How many QTCs count: no more than the rule allows with one station, and
    /// each contact once.
    pub fn qtc_points(&self) -> u32 {
        let Some(rule) = &self.rules().qtc else {
            return 0;
        };
        let mut with: BTreeMap<String, u32> = BTreeMap::new();
        let mut told = BTreeSet::new();
        for series in self.qtcs() {
            let count = with
                .entry(series.call.trim().to_ascii_uppercase())
                .or_default();
            for line in &series.lines {
                if *count < rule.most && (!series.sent || told.insert(key_of(line))) {
                    *count += 1;
                }
            }
        }
        with.values().sum()
    }

    /// How many more QTCs `call` and the entrant may exchange.
    pub fn qtc_left(&self, call: &str) -> u32 {
        let with = self.qtcs().iter().filter(|s| s.same_station(call));
        let count: usize = with.map(|s| s.lines.len()).sum();
        let most = self.rules().qtc.as_ref().map_or(0, |rule| rule.most);
        most.saturating_sub(u32::try_from(count).unwrap_or(u32::MAX))
    }

    /// Why `series` cannot be stored beside the others. One with its id is
    /// about to be changed, and does not stand in its way.
    pub fn qtc_problem(&self, series: &QtcSeries) -> Option<String> {
        if let Err(why) = series.check() {
            return Some(why);
        }
        let mut others = Self::new(self.rules().clone());
        for other in self.qtcs().iter().filter(|s| s.id != series.id) {
            others.add_qtc(other.clone());
        }
        let left = others.qtc_left(&series.call) as usize;
        if series.lines.len() > left {
            return Some(format!(
                "{} and you may exchange {left} more QTCs, not {}",
                series.call,
                series.lines.len()
            ));
        }
        if !series.sent {
            return None;
        }
        let sent = others.qtcs().iter().filter(|s| s.sent);
        let told: BTreeSet<Key> = sent
            .flat_map(|s| s.lines.iter().filter_map(key_of))
            .collect();
        let again = series
            .lines
            .iter()
            .find(|l| key_of(l).is_some_and(|key| told.contains(&key)))?;
        Some(format!(
            "the contact with {} at {} is reported already",
            again.call, again.time
        ))
    }

    /// The number of the next series sent.
    pub fn next_qtc(&self) -> u32 {
        let sent = self.qtcs().iter().filter(|s| s.sent);
        sent.map(|s| s.number).max().unwrap_or(0) + 1
    }

    /// The next contacts to report to `call`, the oldest first: those not
    /// reported yet, and none made with that station itself.
    pub fn qtc_offer(&self, call: &str) -> Vec<QtcLine> {
        let sent = self.qtcs().iter().filter(|s| s.sent);
        let told: BTreeSet<Key> = sent
            .flat_map(|s| s.lines.iter().filter_map(key_of))
            .collect();
        let mut qsos: Vec<&Qso> = self.countable().collect();
        qsos.sort_by_key(|q| (q.qso_date, q.time_on));
        qsos.into_iter()
            .filter(|q| !q.call.as_str().eq_ignore_ascii_case(call.trim()))
            .filter_map(line_of)
            .filter(|line| key_of(line).is_some_and(|key| !told.contains(&key)))
            .take(QTC_SERIES.min(self.qtc_left(call) as usize))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_read_as_it_is_sent() {
        let first = QtcLine::read("1307 da1aa 431", None).unwrap();
        assert_eq!(
            (first.time.as_str(), first.call.as_str()),
            ("1307", "DA1AA")
        );
        let next = QtcLine::read("09 K1ABC 12", Some(&first)).unwrap();
        assert_eq!(next.time, "1309");
        for wrong in [
            "09 K1ABC 12",
            "1307 DA1AA",
            "2507 DA1AA 1",
            "1307 DA1AA 5N1",
            "1307 11 1",
        ] {
            assert!(QtcLine::read(wrong, None).is_err(), "{wrong}");
        }
    }

    #[test]
    fn they_go_from_others_to_europe_or_between_continents() {
        let to_europe = QtcRule {
            most: 10,
            to: Some("EU".into()),
        };
        assert_eq!(to_europe.refuses(true, "NA", "EU"), None);
        assert_eq!(to_europe.refuses(false, "EU", "NA"), None);
        assert!(to_europe.refuses(true, "EU", "NA").is_some());
        assert!(to_europe.refuses(false, "NA", "EU").is_some());
        let any = QtcRule { most: 10, to: None };
        assert_eq!(any.refuses(true, "EU", "NA"), None);
        assert!(any.refuses(true, "NA", "NA").is_some());
    }
}
