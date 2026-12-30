// SPDX-License-Identifier: GPL-2.0-or-later

//! The radio's transmit power and how it is keyed (station API 1.33).
//!
//! An app asks on a press of the operator. The station answers the app that
//! asked. Setting the power never keys, and the station never changes it by
//! itself.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::{new_event_id, open, ApiVersion, ConnectOptions, StationLink, SuiteEvent, SuitePeer};

/// How long the radio gets to answer.
const PATIENCE: Duration = Duration::from_secs(8);

/// Read the radio's power, or set it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerRequest {
    /// The app's own ID, which the answer repeats.
    pub request_id: String,
    /// Percent of the most that the radio gives, 1 to 100. None only reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub percent: Option<u8>,
}

/// What the radio is set to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerAnswer {
    /// The ID of the request.
    pub request_id: String,
    /// Percent of the most that the radio gives. None when it does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub percent: Option<u8>,
    /// How the station keys the radio, in words, such as `the RTS line`. Empty
    /// when it does not key.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub keyed_by: String,
    /// Why it was not read or set.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub problem: String,
}

impl PowerRequest {
    /// Why the request should not be sent, if anything.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        let id = &self.request_id;
        if id.trim().is_empty() || id.len() > 128 || id.chars().any(char::is_control) {
            return Some("a power request needs a request_id of at most 128 bytes");
        }
        let fits = self.percent.is_none_or(|p| (1..=100).contains(&p));
        (!fits).then_some("the power is 1 to 100 percent")
    }
}

/// Read the power of the radio at the station at `addr`, or set it to
/// `percent` on a press of the operator. The answer has a `problem` when that
/// did not work.
///
/// # Errors
///
/// There is no station, or it is too old, or it did not answer.
pub fn radio_power(
    addr: SocketAddr,
    peer: SuitePeer,
    percent: Option<u8>,
) -> Result<PowerAnswer, String> {
    let request = PowerRequest {
        request_id: new_event_id(),
        percent,
    };
    if let Some(problem) = request.problem() {
        return Err(problem.into());
    }
    let options = ConnectOptions {
        addr,
        peer,
        client: "power".into(),
        ..ConnectOptions::default()
    };
    let words = |e: std::io::Error| e.to_string();
    let mut session = match open(&options).map_err(words)? {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => return Err(reason),
    };
    if !session.peer_api().supports(ApiVersion::POWER) {
        return Err("the station is too old to read or set the power".into());
    }
    let id = request.request_id.clone();
    session
        .send(&SuiteEvent::PowerRequest { request })
        .map_err(words)?;
    let until = Instant::now() + PATIENCE;
    while Instant::now() < until {
        match session.recv_timeout(Duration::from_millis(100)) {
            Ok(Some(SuiteEvent::PowerAnswer { answer })) if answer.request_id == id => {
                return Ok(answer);
            }
            Ok(_) => {}
            Err(e) => return Err(words(e)),
        }
    }
    Err("the station did not answer".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_reads_or_sets_1_to_100_percent() {
        let ask = |id: &str, percent| {
            let request_id = id.into();
            PowerRequest {
                request_id,
                percent,
            }
            .problem()
        };
        for fits in [None, Some(1), Some(100)] {
            assert_eq!(ask("1", fits), None);
        }
        for (id, percent) in [("", None), ("a\n", None), ("1", Some(0)), ("1", Some(101))] {
            assert!(ask(id, percent).is_some(), "{id:?} {percent:?}");
        }
    }
}
