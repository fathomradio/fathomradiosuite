// SPDX-License-Identifier: GPL-2.0-or-later

//! Where a receiver hears a signal now, of the stations the logger lists
//! (station API 1.47).
//!
//! A receiver that hears more than one frequency at a time takes the list from
//! [`BandMarkers`](crate::BandMarkers) and says for each whether something is
//! there. It does not know whose signal it is.

use serde::{Deserialize, Serialize};

/// One frequency that was listened to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SignalAt {
    /// The frequency of the marker, in hertz.
    pub freq_hz: u64,
    /// The mode of the marker, which says how wide it listened.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
    /// How far a signal stood above the noise in the last seconds, in
    /// decibels. `None` when nothing did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snr_db: Option<f32>,
}

/// What one receiver hears. Each list takes the place of the one before from
/// the same client. A marker that is not in it was not listened to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SignalsHeard {
    /// The lowest frequency it hears, in hertz.
    pub low_hz: u64,
    /// The highest.
    pub high_hz: u64,
    /// The frequencies it listened to.
    #[serde(default)]
    pub signals: Vec<SignalAt>,
    /// What the operator calls the receiver.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// The receiver's client id, set by the station.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client: String,
}

impl SignalsHeard {
    /// Most frequencies in one list.
    pub const MAX: usize = crate::BandMarkers::MAX;
    /// Longest `label`, in characters.
    pub const MAX_LABEL: usize = 40;
    /// How often a receiver says it, in milliseconds.
    pub const REPEAT_MS: u64 = 2_000;
    /// After this long without a word a reader forgets it, in milliseconds.
    pub const OVER_MS: u64 = 10_000;

    /// Why the station should not relay it, if anything.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        if self.signals.len() > Self::MAX {
            return Some("there are too many signals");
        }
        if self.low_hz == 0 || self.high_hz <= self.low_hz {
            return Some("signals need the range that was heard");
        }
        let range = self.low_hz..=self.high_hz;
        let bad = |s: &SignalAt| {
            !range.contains(&s.freq_hz)
                || s.mode.chars().count() > 16
                || s.mode.chars().any(char::is_control)
                || s.snr_db.is_some_and(|db| !db.is_finite())
        };
        if self.signals.iter().any(bad) {
            return Some("a signal is outside the range or has a field that is too long");
        }
        (self.label.chars().count() > Self::MAX_LABEL || self.label.chars().any(char::is_control))
            .then_some("the name of the receiver is longer than 40 characters")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SuiteEvent;

    #[test]
    fn they_are_read_and_checked() {
        let json = r#"{"type":"signals_heard","heard":{"low_hz":14000000,"high_hz":14096000,
            "signals":[{"freq_hz":14025000,"mode":"CW","snr_db":12.5},{"freq_hz":14030000}]}}"#;
        let SuiteEvent::SignalsHeard { heard } = serde_json::from_str(json).unwrap() else {
            panic!("not signals");
        };
        assert_eq!(heard.problem(), None);
        assert_eq!(heard.signals[0].snr_db, Some(12.5));
        assert_eq!(heard.signals[1].snr_db, None);
        type Change = fn(&mut SignalsHeard);
        let changes: [Change; 6] = [
            |h| h.low_hz = 0,
            |h| h.high_hz = h.low_hz,
            |h| h.signals[0].freq_hz = 7_025_000,
            |h| h.signals[0].snr_db = Some(f32::NAN),
            |h| h.label = "x".repeat(41),
            |h| h.signals = vec![h.signals[0].clone(); SignalsHeard::MAX + 1],
        ];
        for change in changes {
            let mut heard = heard.clone();
            change(&mut heard);
            assert!(heard.problem().is_some(), "{heard:?}");
        }
    }
}
