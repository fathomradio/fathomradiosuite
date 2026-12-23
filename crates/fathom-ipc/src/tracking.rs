// SPDX-License-Identifier: MIT

//! A tracking lease (station API 1.10): the station lends its receiver and
//! rotator to one app for a short time, such as for one satellite pass.
//!
//! The app sends a [`TrackingRequest`]. The operator allows or refuses it on
//! the station's panel. While the lease lasts the app sends a
//! [`TrackingStep`] at least every [`TrackingStep::QUIET_MS`]. The lease is
//! for receiving unless it asks for an uplink (station API 1.14), which sets
//! split, a transmit frequency and a tone. Nothing in it ever keys.
//! It ends for good on any loss, and is never given again without a new
//! request and a new answer from the operator.
//!
//! [`ActivityNotice`] is unrelated to tuning: a line for the station's
//! history, such as a file that arrived.

use serde::{Deserialize, Serialize};

/// A frequency range, both ends included.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Band {
    /// Lowest frequency in hertz.
    pub low_hz: u64,
    /// Highest frequency in hertz.
    pub high_hz: u64,
}

impl Band {
    /// Whether `hz` is inside.
    #[must_use]
    pub fn contains(&self, hz: u64) -> bool {
        (self.low_hz..=self.high_hz).contains(&hz)
    }
}

/// Ask to borrow the receiver, the rotator or both, from an explicit operator
/// action such as a "Track this pass" button.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackingRequest {
    /// Stable ID from the requester.
    pub request_id: String,
    /// What is followed, such as a satellite name. The operator reads it.
    pub target: String,
    /// How long the lease should last, in milliseconds.
    pub hold_ms: u64,
    /// Where the receiver may be tuned. `None` leaves the radio alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receive: Option<Band>,
    /// Turn the rotator.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rotator: bool,
    /// Where the radio may be set to transmit, by split. It needs `receive`
    /// too. A station before API 1.14 ignores it: check the station's version,
    /// and [`TrackingGrant::uplink`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uplink: Option<Band>,
    /// The asking client's id. The station sets it from the connection and
    /// ignores what the sender wrote.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client: String,
}

impl TrackingRequest {
    /// Longest lease: 30 minutes.
    pub const MAX_HOLD_MS: u64 = 30 * 60 * 1000;
    /// Widest range that one answer may cover: 1 MHz.
    pub const MAX_WIDTH_HZ: u64 = 1_000_000;

    /// Why the request should not be sent, if anything.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        let short = |text: &str, most: usize| {
            !text.trim().is_empty()
                && text.chars().count() <= most
                && !text.chars().any(char::is_control)
        };
        if !short(&self.request_id, 64) || !short(&self.target, 64) {
            return Some(
                "tracking request needs a request_id and a target of at most 64 characters",
            );
        }
        if !(1..=Self::MAX_HOLD_MS).contains(&self.hold_ms) {
            return Some("tracking request must last at most 30 minutes");
        }
        if let Some(b) = self.uplink {
            if self.receive.is_none() {
                return Some("tracking request needs a receive range beside its uplink");
            }
            if b.low_hz == 0 || b.high_hz < b.low_hz || b.high_hz - b.low_hz > Self::MAX_WIDTH_HZ {
                return Some("tracking request uplink range is not a range of at most 1 MHz");
            }
        }
        match self.receive {
            None if !self.rotator => Some("tracking request asks for nothing"),
            Some(b) if b.low_hz == 0 || b.high_hz < b.low_hz => {
                Some("tracking request receive range is not a range")
            }
            Some(b) if b.high_hz - b.low_hz > Self::MAX_WIDTH_HZ => {
                Some("tracking request receive range is wider than 1 MHz")
            }
            _ => None,
        }
    }
}

/// Where to tune the receiver.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialStep {
    /// The dial this step was worked out from. When the radio is somewhere
    /// else, the operator has turned it: the station does not tune, and sends
    /// the dial it read instead.
    pub from_hz: u64,
    /// Where to tune, in hertz.
    pub to_hz: u64,
    /// Mode to set, when it should change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

/// What the radio is to transmit on when the operator keys it (station API
/// 1.14). The station never keys for it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UplinkStep {
    /// The transmit frequency this step was worked out from. When the radio
    /// has another one, the operator has turned it: the station leaves it and
    /// sends what it read. `None` in the first step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_hz: Option<u64>,
    /// Transmit frequency in hertz.
    pub to_hz: u64,
    /// Transmit mode, when it should be set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// CTCSS tone in tenths of a hertz, such as 670. It belongs in every step
    /// that wants it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone_dhz: Option<u32>,
}

impl UplinkStep {
    /// Lowest and highest tone, in tenths of a hertz.
    pub const TONES: (u32, u32) = (670, 2541);
}

/// Where to point the antenna.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PointStep {
    /// Degrees from true north. Past 360 for a rotator with overlap.
    pub azimuth_deg: f64,
    /// Degrees above the horizon.
    pub elevation_deg: f64,
}

/// One move under a lease. With neither part it only says that the app is
/// still there.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackingStep {
    /// Lease number from the grant.
    pub lease: u64,
    /// Tune the receiver.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dial: Option<DialStep>,
    /// Set the transmit side. Not taken while the radio transmits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uplink: Option<UplinkStep>,
    /// Turn the rotator.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point: Option<PointStep>,
}

impl TrackingStep {
    /// The lease ends when no step arrives for this long.
    pub const QUIET_MS: u64 = 10_000;
    /// A dial this close to `from_hz` is the same: radios round.
    pub const SAME_DIAL_HZ: u64 = 20;
}

/// Where the station's operator lets the antenna point.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RotatorLimits {
    /// Lowest and highest azimuth in degrees. Past 360 with overlap.
    pub azimuth_deg: (f64, f64),
    /// Lowest and highest elevation in degrees.
    pub elevation_deg: (f64, f64),
}

impl Default for RotatorLimits {
    fn default() -> Self {
        Self {
            azimuth_deg: (0.0, 360.0),
            elevation_deg: (0.0, 90.0),
        }
    }
}

impl RotatorLimits {
    /// Whether the antenna may point there.
    #[must_use]
    pub fn contains(&self, to: &PointStep) -> bool {
        let within = |(low, high): (f64, f64), x: f64| x >= low && x <= high;
        within(self.azimuth_deg, to.azimuth_deg) && within(self.elevation_deg, to.elevation_deg)
    }
}

/// The lease was granted.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackingGrant {
    /// The request it answers.
    pub request_id: String,
    /// Lease number for each step.
    pub lease: u64,
    /// How long it lasts, in milliseconds.
    pub hold_ms: u64,
    /// How far the rotator may turn, when the lease has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<RotatorLimits>,
    /// Where the uplink may be, when the lease has it (station API 1.14).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uplink: Option<Band>,
}

/// The request was refused, or the lease is over. It does not come back.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackingEnd {
    /// The request it answers.
    pub request_id: String,
    /// The lease that ended. `None` when none was granted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease: Option<u64>,
    /// Why. Text safe to show the operator.
    pub reason: String,
}

/// Where the rotator is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RotatorState {
    /// Degrees from true north.
    pub azimuth_deg: f64,
    /// Degrees above the horizon.
    pub elevation_deg: f64,
    /// The rotator has stopped answering, and this is the last it said.
    pub stale: bool,
}

/// The lease or the waiting request, for the panel and a diagnostics report.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackingReport {
    /// Client id that asked.
    pub client: String,
    /// What is followed.
    pub target: String,
    /// Number of the lease, or the one it will have if the operator allows it.
    pub lease: u64,
    /// The operator allowed it. Otherwise it waits for an answer.
    pub granted: bool,
    /// Milliseconds until it ends by itself.
    pub left_ms: u64,
    /// Where the receiver may be tuned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receive: Option<Band>,
    /// It turns the rotator.
    pub rotator: bool,
    /// Where the radio may be set to transmit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uplink: Option<Band>,
}

/// A line for the station's history, such as a file that arrived or a
/// recording that was made (station API 1.10). It says that something
/// happened, never what a message or file contains.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityNotice {
    /// Stable ID from the publisher. A later notice with the same ID replaces
    /// the earlier one, such as when a transfer ends.
    pub event_id: String,
    /// What it is about: `transfer`, `message`, `recording`, `radio` or
    /// another short word.
    pub kind: String,
    /// How it stands, such as `started`, `verified` or `stopped`.
    pub state: String,
    /// A short line for the operator.
    pub text: String,
    /// The other station, when there is one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub call: String,
    /// UTC milliseconds since 1970 when it happened.
    pub utc_ms: i64,
    /// The dial, in hertz, when it is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freq_hz: Option<u64>,
    /// The publishing app, such as `fathomdigital`.
    pub source: String,
}

impl ActivityNotice {
    /// Longest `text`, in characters.
    pub const MAX_TEXT: usize = 200;

    /// Why the notice should not be sent, if anything.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        let word = |text: &str| {
            !text.is_empty()
                && text.len() <= 32
                && text
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        };
        if self.event_id.trim().is_empty() || self.event_id.len() > 128 {
            return Some("activity needs an event_id of at most 128 bytes");
        }
        if ![&self.kind, &self.state, &self.source]
            .iter()
            .all(|t| word(t))
        {
            return Some("activity kind, state and source are short lowercase words");
        }
        if self.text.trim().is_empty() || self.text.chars().count() > Self::MAX_TEXT {
            return Some("activity needs a text of at most 200 characters");
        }
        if [&self.event_id, &self.text]
            .iter()
            .any(|t| t.chars().any(char::is_control))
        {
            return Some("activity has a control character");
        }
        if self.call.len() > 20
            || !self
                .call
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'/')
        {
            return Some("activity call must be at most 20 letters, digits and slashes");
        }
        (self.utc_ms <= 0).then_some("activity needs a time")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SuiteEvent;

    #[test]
    fn tracking_requests_and_their_problems() {
        let json = r#"{"type":"tracking_request","request":{"request_id":"t1","target":"RS-44",
            "hold_ms":900000,"receive":{"low_hz":435600000,"high_hz":435680000},"rotator":true}}"#;
        let SuiteEvent::TrackingRequest { request } = serde_json::from_str(json).unwrap() else {
            panic!("not a tracking request");
        };
        assert_eq!(request.problem(), None);
        type Change = fn(&mut TrackingRequest);
        let bad: [(Change, &str); 8] = [
            (|r| r.request_id.clear(), "request_id"),
            (|r| r.target = "a\nb".into(), "target"),
            (|r| r.target = "x".repeat(65), "at most 64"),
            (|r| r.hold_ms = 0, "30 minutes"),
            (
                |r| r.hold_ms = TrackingRequest::MAX_HOLD_MS + 1,
                "30 minutes",
            ),
            (
                |r| (r.receive, r.rotator) = (None, false),
                "asks for nothing",
            ),
            (
                |r| {
                    r.receive = Some(Band {
                        low_hz: 9,
                        high_hz: 8,
                    })
                },
                "not a range",
            ),
            (
                |r| {
                    r.receive = Some(Band {
                        low_hz: 1,
                        high_hz: 1_000_002,
                    })
                },
                "wider than 1 MHz",
            ),
        ];
        for (change, why) in bad {
            let mut r = request.clone();
            change(&mut r);
            assert!(r.problem().is_some_and(|p| p.contains(why)), "{r:?}");
        }
        let still = serde_json::to_string(&TrackingStep {
            lease: 4,
            ..TrackingStep::default()
        })
        .unwrap();
        assert_eq!(still, r#"{"lease":4}"#);
    }

    #[test]
    fn activity_and_its_problems() {
        let json = r#"{"type":"activity","activity":{"event_id":"a1","kind":"transfer",
            "state":"verified","text":"File from K1ABC","call":"K1ABC","utc_ms":1797782400000,
            "source":"fathomdigital"}}"#;
        let SuiteEvent::Activity { activity } = serde_json::from_str(json).unwrap() else {
            panic!("not an activity");
        };
        assert_eq!(activity.problem(), None);
        type Change = fn(&mut ActivityNotice);
        let bad: [(Change, &str); 6] = [
            (|a| a.event_id = " ".into(), "event_id"),
            (|a| a.kind = "A file".into(), "lowercase words"),
            (|a| a.text = "x".repeat(201), "at most 200"),
            (|a| a.text = "a\u{7}".into(), "control character"),
            (|a| a.call = "K1 ABC".into(), "letters, digits"),
            (|a| a.utc_ms = 0, "needs a time"),
        ];
        for (change, why) in bad {
            let mut a = activity.clone();
            change(&mut a);
            assert!(a.problem().is_some_and(|p| p.contains(why)), "{a:?}");
        }
    }
}
