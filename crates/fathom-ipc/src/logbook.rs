// SPDX-License-Identifier: GPL-2.0-or-later

//! The log, asked of the logger for a page away from it (station API 1.46).
//!
//! The station's gateway asks for a paired device: for the newest contacts, or
//! to add one that its operator typed and pressed a button for. The logger
//! answers only what its own operator allowed. The station gives the answer to
//! the client that asked and to nobody else, and keeps nothing.

use serde::{Deserialize, Serialize};

/// Longest text in one field, in characters.
const MAX_TEXT: usize = 80;
/// Longest thing that is said about a request, in characters.
const MAX_SAID: usize = 200;

/// What is wanted of the log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogAsk {
    /// The newest contacts that match a text. An empty text matches all.
    Find {
        /// As in the logger's own search.
        #[serde(default)]
        text: String,
        /// How many at most.
        most: u16,
    },
    /// Add one contact, on a press of the operator.
    Add(Box<LogEntry>),
}

/// Ask the logger to show its log or to add a contact.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogRequest {
    /// The asking client's own ID, which the answer repeats.
    pub request_id: String,
    /// What is wanted.
    pub ask: LogAsk,
}

/// A contact as an operator typed it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogEntry {
    /// The same for every try to add this contact, so that it is added once.
    pub key: String,
    /// The other station.
    pub call: String,
    /// In hertz.
    pub freq_hz: u64,
    /// Such as `CW`, `SSB` or `FT8`.
    pub mode: String,
    /// The report sent.
    pub sent: String,
    /// The report received.
    pub received: String,
    /// The park, summit or other reference of the other station.
    pub place: String,
    /// A note.
    pub note: String,
    /// Add it although the log has this station on the band and in the mode.
    pub again: bool,
}

/// A contact in the log. Names, notes and the operator's own place stay out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogLine {
    /// In UTC, `2026-12-17`.
    pub date: String,
    /// In UTC, `1944`.
    pub time: String,
    /// The other station.
    pub call: String,
    /// Such as `20m`.
    pub band: String,
    /// Such as `CW`.
    pub mode: String,
    /// The report sent.
    pub sent: String,
    /// The report received.
    pub received: String,
    /// The park, summit or other reference of the other station.
    pub place: String,
}

/// What became of a contact to add.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "text")]
pub enum LogAdded {
    /// It is in the log.
    Saved(String),
    /// The log has this station. The operator has to say that it is another
    /// contact.
    Dupe(String),
    /// It was not added, and why.
    Refused(String),
}

/// What the logger answers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogAnswer {
    /// The ID of the request.
    pub request_id: String,
    /// The contacts, newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<LogLine>,
    /// There are more that match.
    #[serde(default)]
    pub more: bool,
    /// The logger's operator lets contacts be added from here.
    #[serde(default)]
    pub adds: bool,
    /// What became of the contact, for [`LogAsk::Add`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<LogAdded>,
    /// Why there is no answer. The fields above are then empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub problem: String,
}

fn too_long(text: &str, most: usize) -> bool {
    text.chars().count() > most || text.chars().any(char::is_control)
}

fn bad_id(id: &str) -> bool {
    id.trim().is_empty() || id.len() > 128 || id.chars().any(char::is_control)
}

impl LogRequest {
    /// The most contacts in one answer.
    pub const MOST: u16 = 200;

    /// Why the request should not be sent, if anything.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        if bad_id(&self.request_id) {
            return Some("a log request needs a request_id of at most 128 bytes");
        }
        match &self.ask {
            LogAsk::Find { text, .. } if too_long(text, MAX_TEXT) => {
                Some("Search for at most 80 characters")
            }
            LogAsk::Find { most, .. } if !(1..=Self::MOST).contains(most) => {
                Some("a log request is for 1 to 200 contacts")
            }
            LogAsk::Find { .. } => None,
            LogAsk::Add(entry) => entry.problem(),
        }
    }
}

impl LogEntry {
    fn problem(&self) -> Option<&'static str> {
        let texts = [
            &self.key,
            &self.call,
            &self.mode,
            &self.sent,
            &self.received,
            &self.place,
            &self.note,
        ];
        if texts.into_iter().any(|t| too_long(t, MAX_TEXT)) {
            return Some("A field is too long");
        }
        if self.key.trim().is_empty() {
            return Some("a contact to add needs a key");
        }
        if self.call.trim().is_empty() || self.mode.trim().is_empty() || self.freq_hz == 0 {
            return Some("Type the call, the frequency and the mode");
        }
        None
    }
}

impl LogAnswer {
    /// An answer that says why there is none.
    #[must_use]
    pub fn none(request: &LogRequest, why: impl Into<String>) -> Self {
        Self {
            request_id: request.request_id.clone(),
            problem: why.into(),
            ..Self::default()
        }
    }

    /// Why the answer should not be sent, if anything.
    #[must_use]
    pub fn invalid(&self) -> Option<&'static str> {
        let said = match &self.added {
            Some(LogAdded::Saved(t) | LogAdded::Dupe(t) | LogAdded::Refused(t)) => t.as_str(),
            None => "",
        };
        let texts = self.lines.iter().flat_map(|l| {
            [
                &l.date,
                &l.time,
                &l.call,
                &l.band,
                &l.mode,
                &l.sent,
                &l.received,
                &l.place,
            ]
        });
        if bad_id(&self.request_id)
            || self.lines.len() > usize::from(LogRequest::MOST)
            || too_long(said, MAX_SAID)
            || too_long(&self.problem, MAX_SAID)
            || texts.into_iter().any(|t| too_long(t, MAX_TEXT))
        {
            return Some("a log answer is too long");
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SuiteEvent;

    #[test]
    fn requests_and_answers_as_json_and_their_limits() {
        let json = r#"{"type":"log_request","request":{"request_id":"r",
            "ask":{"find":{"text":"K1ABC","most":50}}}}"#;
        let SuiteEvent::LogRequest { request } = serde_json::from_str(json).unwrap() else {
            panic!("not a log request");
        };
        assert_eq!(request.problem(), None);
        let find = |text: &str, most| LogRequest {
            request_id: "r".into(),
            ask: LogAsk::Find {
                text: text.into(),
                most,
            },
        };
        for bad in [find("", 0), find("", 201), find(&"A".repeat(81), 1)] {
            assert!(bad.problem().is_some(), "{bad:?}");
        }

        let json = r#"{"type":"log_request","request":{"request_id":"r","ask":{"add":
            {"key":"k","call":"K1ABC","freq_hz":14025000,"mode":"CW"}}}}"#;
        let SuiteEvent::LogRequest { request } = serde_json::from_str(json).unwrap() else {
            panic!("not a log request");
        };
        assert_eq!(request.problem(), None);
        let LogAsk::Add(good) = request.ask else {
            panic!("not a contact");
        };
        type Change = fn(&mut LogEntry);
        let changes: [Change; 5] = [
            |e| e.key.clear(),
            |e| e.call.clear(),
            |e| e.freq_hz = 0,
            |e| e.note = "a\nb".into(),
            |e| e.note = "a".repeat(81),
        ];
        for change in changes {
            let mut entry = good.clone();
            change(&mut entry);
            assert!(entry.problem().is_some(), "{entry:?}");
        }

        let mut answer = LogAnswer {
            request_id: "r".into(),
            added: Some(LogAdded::Dupe("K1ABC 20m".into())),
            ..LogAnswer::default()
        };
        let text = serde_json::to_string(&answer).unwrap();
        assert!(text.contains(r#""added":{"kind":"dupe","text":"K1ABC 20m"}"#));
        assert_eq!(serde_json::from_str::<LogAnswer>(&text).unwrap(), answer);
        assert_eq!(answer.invalid(), None);
        answer.lines = vec![LogLine::default(); 201];
        assert!(answer.invalid().is_some());
    }
}
