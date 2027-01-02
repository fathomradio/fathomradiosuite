// SPDX-License-Identifier: GPL-2.0-or-later

//! A tuning request with an answer of its own, and where the transmit audio
//! comes from (station API 1.49).
//!
//! `set_dial` and `qsy` are answered to everybody, by the new dial or a
//! fault. An app that has to know what became of its own request asks with a
//! [`TuneRequest`]. Nothing here keys.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::{new_event_id, open, ApiVersion, ConnectOptions, StationLink, SuiteEvent, SuitePeer};

/// How long the radio gets to answer.
const PATIENCE: Duration = Duration::from_secs(8);

/// Most modes with a dial of their own in one request.
const MOST_MODES: usize = 16;

/// Furthest such a dial may be from the usual one, in hertz.
const FURTHEST_HZ: u64 = 10_000;

/// Tune the radio, and say what became of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TuneRequest {
    /// The app's own ID, which the answer repeats.
    pub request_id: String,
    /// The dial in hertz, for every mode without one in `by_mode`.
    pub freq_hz: u64,
    /// The mode to set. None keeps the one that the radio has, or that it
    /// remembers for the band.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// The dial for a mode, by the name that `rig_state` uses. To hear a CW
    /// signal at the right pitch the dial differs from mode to mode, and
    /// only the station knows which mode the radio ends up in.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub by_mode: BTreeMap<String, u64>,
}

/// What became of a [`TuneRequest`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TuneAnswer {
    /// The ID of the request.
    pub request_id: String,
    /// The dial that was set, in hertz. Zero when it was not.
    #[serde(default)]
    pub freq_hz: u64,
    /// The mode of the radio after the move.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
    /// Why the radio was not tuned. It may have moved part of the way.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub problem: String,
}

/// Where the audio of a transmission comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TxAudio {
    /// What the radio's usual transmit command takes.
    #[default]
    Usual,
    /// The data input, on a radio that tells the two apart.
    Data,
}

impl TuneRequest {
    /// Why the request should not be sent, if anything.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        let id = &self.request_id;
        if id.trim().is_empty() || id.len() > 128 || id.chars().any(char::is_control) {
            return Some("a tuning request needs a request_id of at most 128 bytes");
        }
        if self.freq_hz == 0 {
            return Some("a tuning request needs a dial above zero");
        }
        if self.by_mode.len() > MOST_MODES {
            return Some("a tuning request has a dial of its own for at most 16 modes");
        }
        let near = |hz: &u64| *hz != 0 && hz.abs_diff(self.freq_hz) <= FURTHEST_HZ;
        (!self.by_mode.values().all(near)).then_some("the dials of one request are within 10 kHz")
    }

    /// The dial for this mode.
    #[must_use]
    pub fn dial_for(&self, mode: Option<&str>) -> u64 {
        mode.and_then(|mode| self.by_mode.get(mode))
            .copied()
            .unwrap_or(self.freq_hz)
    }
}

/// Tune the radio at the station at `addr` and wait for the answer. It has a
/// `problem` when the radio was not tuned. An empty `request_id` is filled in.
///
/// # Errors
///
/// The request cannot be sent, there is no station, it is too old, or it did
/// not answer.
pub fn tune_radio(
    addr: SocketAddr,
    peer: SuitePeer,
    mut request: TuneRequest,
) -> Result<TuneAnswer, String> {
    if request.request_id.is_empty() {
        request.request_id = new_event_id();
    }
    if let Some(problem) = request.problem() {
        return Err(problem.into());
    }
    let options = ConnectOptions {
        addr,
        peer,
        client: "tune".into(),
        ..ConnectOptions::default()
    };
    let words = |e: std::io::Error| e.to_string();
    let mut session = match open(&options).map_err(words)? {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => return Err(reason),
    };
    if !session.peer_api().supports(ApiVersion::TUNING) {
        return Err("the station is too old for a tuning request".into());
    }
    let id = request.request_id.clone();
    session
        .send(&SuiteEvent::TuneRequest { request })
        .map_err(words)?;
    let until = Instant::now() + PATIENCE;
    while Instant::now() < until {
        match session.recv_timeout(Duration::from_millis(100)) {
            Ok(Some(SuiteEvent::TuneAnswer { answer })) if answer.request_id == id => {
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

    fn request(by_mode: &[(&str, u64)]) -> TuneRequest {
        TuneRequest {
            request_id: "1".into(),
            freq_hz: 7_030_000,
            mode: None,
            by_mode: by_mode.iter().map(|(m, hz)| ((*m).into(), *hz)).collect(),
        }
    }

    #[test]
    fn a_mode_can_have_a_dial_of_its_own() {
        let asked = request(&[("CWR", 7_031_200)]);
        assert_eq!(asked.problem(), None);
        assert_eq!(asked.dial_for(Some("CWR")), 7_031_200);
        assert_eq!(asked.dial_for(Some("CW")), 7_030_000);
        assert_eq!(asked.dial_for(None), 7_030_000);
    }

    #[test]
    fn a_dial_far_away_and_a_missing_id_are_refused() {
        assert!(request(&[("LSB", 14_030_000)]).problem().is_some());
        assert!(request(&[("LSB", 0)]).problem().is_some());
        let mut asked = request(&[]);
        asked.freq_hz = 0;
        assert!(asked.problem().is_some());
        asked = request(&[]);
        asked.request_id.clear();
        assert!(asked.problem().is_some());
    }
}
