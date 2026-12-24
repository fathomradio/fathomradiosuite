//! What a signal that comes in now needs to be read (station API 1.22).

use serde::{Deserialize, Serialize};

/// An app that follows a signal says which mode reads it, such as a
/// satellite program during a pass. It is a hint: a decoder that the operator
/// lets follow it may change to that mode and back, and it only receives.
///
/// The app sends it when the signal begins, again at least every
/// [`REPEAT_MS`](Self::REPEAT_MS), and once with `on` false at the end. One
/// that was not repeated for [`OVER_MS`](Self::OVER_MS) is over.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecoderWanted {
    /// The same for as long as the signal lasts.
    pub event_id: String,
    /// The mode by its lowercase name, such as `packet-1200` or `sstv`.
    pub mode: String,
    /// What is followed, such as a satellite name. The operator reads it.
    pub target: String,
    /// False when the signal is over.
    pub on: bool,
    /// The app that asks, such as `fathomsatellite`.
    pub source: String,
}

impl DecoderWanted {
    /// Longest `target`, in characters.
    pub const MAX_TARGET: usize = 64;
    /// How long the app may wait before it says it again, in milliseconds.
    pub const REPEAT_MS: u64 = 10_000;
    /// After this long without a word the signal is over, in milliseconds.
    pub const OVER_MS: u64 = 30_000;

    /// Why it should not be sent, if anything.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        let word = |text: &str| {
            !text.is_empty()
                && text.len() <= 32
                && text
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b))
        };
        if self.event_id.trim().is_empty() || self.event_id.len() > 128 {
            return Some("a wanted decoder needs an event_id of at most 128 bytes");
        }
        if !word(&self.mode) || !word(&self.source) {
            return Some("the mode and source of a wanted decoder are short lowercase words");
        }
        if self.target.trim().is_empty() || self.target.chars().count() > Self::MAX_TARGET {
            return Some("a wanted decoder needs a target of at most 64 characters");
        }
        [&self.event_id, &self.target]
            .iter()
            .any(|t| t.chars().any(char::is_control))
            .then_some("a wanted decoder has a control character")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SuiteEvent;

    #[test]
    fn it_is_read_and_checked() {
        let json = r#"{"type":"decoder_wanted","wanted":{"event_id":"p1","mode":"packet-1200",
            "target":"TEST-1","on":true,"source":"fathomsatellite","later":1}}"#;
        let SuiteEvent::DecoderWanted { wanted } = serde_json::from_str(json).unwrap() else {
            panic!("not a wanted decoder");
        };
        assert_eq!(wanted.problem(), None);
        type Change = fn(&mut DecoderWanted);
        let changes: [Change; 7] = [
            |w| w.event_id.clear(),
            |w| w.event_id = "x".repeat(129),
            |w| w.mode = "Packet 1200".into(),
            |w| w.source.clear(),
            |w| w.target = " ".into(),
            |w| w.target = "x".repeat(65),
            |w| w.target = "a\nb".into(),
        ];
        for change in changes {
            let mut w = wanted.clone();
            change(&mut w);
            assert!(w.problem().is_some(), "{w:?}");
        }
    }
}
