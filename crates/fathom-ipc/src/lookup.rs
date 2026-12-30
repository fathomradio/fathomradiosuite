// SPDX-License-Identifier: GPL-2.0-or-later

//! Who a station is, asked of the logger (station API 1.32).
//!
//! The logger has the operator's own log, and the lookup services that the
//! operator turned on. An app asks on a press of the operator, for one call,
//! and gets one answer. What it says is about a person: the station gives it
//! to the app that asked and to nobody else, and keeps nothing.

use std::io;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::{new_event_id, open, ApiVersion, ConnectOptions, StationLink, SuiteEvent, SuitePeer};

/// Ask the logger for a station. Hearing or selecting a station never sends
/// one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookupRequest {
    /// The app's own ID, which the answer repeats.
    pub request_id: String,
    /// The station.
    pub call: String,
}

/// What the logger knows. An empty field was not found.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookupAnswer {
    /// The ID of the request.
    pub request_id: String,
    /// The station that was asked for.
    pub call: String,
    /// First name, or how the station wants to be called.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Town, state or both, in words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub place: String,
    /// Locator, as the source gave it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub grid: String,
    /// Where it comes from, in words, such as `Your log`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// Why there is no answer. The fields above are then empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub problem: String,
}

/// A name and a place are not for a log file.
impl std::fmt::Debug for LookupAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LookupAnswer")
            .field("request_id", &self.request_id)
            .field("problem", &self.problem)
            .finish_non_exhaustive()
    }
}

/// Longest text of an answer, in characters.
const MAX_TEXT: usize = 200;

fn asked(request_id: &str, call: &str) -> Option<&'static str> {
    if request_id.trim().is_empty()
        || request_id.len() > 128
        || request_id.chars().any(char::is_control)
    {
        return Some("a lookup needs a request_id of at most 128 bytes");
    }
    let fits = (3..=20).contains(&call.len())
        && call.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'/');
    (!fits).then_some("a lookup needs a call of 3 to 20 letters, digits and slashes")
}

impl LookupRequest {
    /// Why the request should not be sent, if anything.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        asked(&self.request_id, &self.call)
    }
}

impl LookupAnswer {
    /// An answer that says why there is none.
    #[must_use]
    pub fn none(request: &LookupRequest, why: impl Into<String>) -> Self {
        Self {
            request_id: request.request_id.clone(),
            call: request.call.clone(),
            problem: why.into(),
            ..Self::default()
        }
    }

    /// Why the answer should not be sent, if anything.
    #[must_use]
    pub fn invalid(&self) -> Option<&'static str> {
        let texts = [
            &self.name,
            &self.place,
            &self.grid,
            &self.source,
            &self.problem,
        ];
        if texts
            .iter()
            .any(|t| t.chars().count() > MAX_TEXT || t.chars().any(char::is_control))
        {
            return Some("a lookup answer has lines of at most 200 characters");
        }
        asked(&self.request_id, &self.call)
    }
}

/// Ask the logger at the station at `addr` for `call`, on a press of the
/// operator. The logger may ask a service on the internet, so give it time.
///
/// # Errors
///
/// Why there is no answer, in words for the operator.
pub fn look_up(
    addr: SocketAddr,
    peer: SuitePeer,
    call: &str,
    patience: Duration,
) -> Result<LookupAnswer, String> {
    let request = LookupRequest {
        request_id: new_event_id(),
        call: call.trim().to_ascii_uppercase(),
    };
    if let Some(problem) = request.problem() {
        return Err(problem.into());
    }
    let options = ConnectOptions {
        addr,
        peer,
        client: "lookup".into(),
        ..ConnectOptions::default()
    };
    let words = |e: io::Error| e.to_string();
    let mut session = match open(&options).map_err(words)? {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => return Err(reason),
    };
    if !session.peer_api().supports(ApiVersion::LOOKUPS) {
        return Err("the station is too old to pass on a lookup".into());
    }
    let id = request.request_id.clone();
    session
        .send(&SuiteEvent::LookupRequest { request })
        .map_err(words)?;
    let until = Instant::now() + patience;
    while Instant::now() < until {
        match session.recv_timeout(Duration::from_millis(100)) {
            Ok(Some(SuiteEvent::LookupAnswer { answer })) if answer.request_id == id => {
                return if answer.problem.is_empty() {
                    Ok(answer)
                } else {
                    Err(answer.problem)
                };
            }
            Ok(_) => {}
            Err(e) => return Err(words(e)),
        }
    }
    Err("the logger did not answer".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_call_can_be_asked_for() {
        let ask = |id: &str, call: &str| {
            LookupRequest {
                request_id: id.into(),
                call: call.into(),
            }
            .problem()
        };
        assert_eq!(ask("1", "N0CALL/P"), None);
        for (id, call) in [("", "N0CALL"), ("1", ""), ("1", "N0 CALL"), ("1", "K1")] {
            assert!(ask(id, call).is_some(), "{id} {call}");
        }
    }

    #[test]
    fn an_answer_is_short_and_not_written_to_a_log() {
        let mut answer = LookupAnswer {
            request_id: "1".into(),
            call: "N0CALL".into(),
            name: "Example".into(),
            ..LookupAnswer::default()
        };
        assert_eq!(answer.invalid(), None);
        assert!(!format!("{answer:?}").contains("Example"));
        let text = serde_json::to_string(&answer).unwrap();
        assert_eq!(
            text,
            r#"{"request_id":"1","call":"N0CALL","name":"Example"}"#
        );
        answer.place = "a\nb".into();
        assert!(answer.invalid().is_some());
        answer.place = "x".repeat(201);
        assert!(answer.invalid().is_some());
    }
}
