//! The spots the logger lists, for the waterfalls of the other apps (station
//! API 1.37).

use serde::{Deserialize, Serialize};

/// One station to mark on a waterfall. It is a hint to look at. Nothing is
/// tuned, sent or logged because of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BandMarker {
    /// Callsign.
    pub call: String,
    /// Where it was heard, in hertz.
    pub freq_hz: u64,
    /// Mode token. Empty when unknown.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
    /// UTC of the newest report, milliseconds since 1970.
    pub heard_ms: i64,
    /// Who reported it, such as `suite`, `cluster`, `rbn` or `pota`. `suite`
    /// is an app of this station, so its own receiver heard the signal.
    pub sources: Vec<String>,
    /// `new`, `needed`, `dupe`, or empty. A reader takes another word for
    /// empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub standing: String,
    /// Why, and the park or summit, such as `new park, US-9998`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl BandMarker {
    /// The word in [`sources`](Self::sources) for an app of this station.
    pub const SUITE: &'static str = "suite";

    fn problem(&self) -> bool {
        let long = |text: &str, most: usize| {
            text.chars().count() > most || text.chars().any(char::is_control)
        };
        self.call.trim().is_empty()
            || self.freq_hz == 0
            || self.sources.len() > 8
            || long(&self.call, 20)
            || long(&self.mode, 16)
            || long(&self.standing, 16)
            || long(&self.note, 80)
            || self.sources.iter().any(|s| s.is_empty() || long(s, 16))
    }
}

/// The stations to mark now, from the logger only. Each list takes the place
/// of the one before. The logger sends it on a change and at least every 5
/// seconds, and an empty one when no spot may show, such as in an unassisted
/// entry.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BandMarkers {
    /// The ones nearest the dial, in order of frequency.
    #[serde(default)]
    pub markers: Vec<BandMarker>,
    /// The logger's client id, set by the station.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client: String,
}

impl BandMarkers {
    /// Most markers in one list.
    pub const MAX: usize = 200;
    /// How long the logger may wait before it says the list again, in
    /// milliseconds.
    pub const REPEAT_MS: u64 = 5_000;
    /// After this long without a word a reader clears its markers, in
    /// milliseconds.
    pub const OVER_MS: u64 = 15_000;

    /// Why the station should not relay it, if anything.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        if self.markers.len() > Self::MAX {
            return Some("there are too many band markers");
        }
        self.markers
            .iter()
            .any(BandMarker::problem)
            .then_some("a band marker lacks its call or frequency, or has a field that is too long")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SuiteEvent;

    #[test]
    fn they_are_read_and_checked() {
        let json = r#"{"type":"band_markers","list":{"markers":[{"call":"K1ABC",
            "freq_hz":14025000,"heard_ms":1,"sources":["rbn"],"later":1}]}}"#;
        let SuiteEvent::BandMarkers { list } = serde_json::from_str(json).unwrap() else {
            panic!("not band markers");
        };
        assert_eq!(list.problem(), None);
        assert!(list.markers[0].standing.is_empty());
        type Change = fn(&mut BandMarker);
        let changes: [Change; 7] = [
            |m| m.call.clear(),
            |m| m.freq_hz = 0,
            |m| m.note = "x".repeat(81),
            |m| m.note = "a\nb".into(),
            |m| m.sources = vec![String::new()],
            |m| m.sources = vec!["rbn".into(); 9],
            |m| m.standing = "x".repeat(17),
        ];
        for change in changes {
            let mut l = list.clone();
            change(&mut l.markers[0]);
            assert!(l.problem().is_some(), "{l:?}");
        }
        let many = vec![list.markers[0].clone(); BandMarkers::MAX + 1];
        let many = BandMarkers {
            markers: many,
            ..BandMarkers::default()
        };
        assert!(many.problem().is_some());
        let none = r#"{"type":"band_markers","list":{}}"#;
        assert!(serde_json::from_str::<SuiteEvent>(none).is_ok());
    }

    #[test]
    fn the_longest_list_fits_in_a_frame() {
        // Four bytes for each character, which no real list comes near.
        let word = |n: usize| "\u{1F4FB}".repeat(n);
        let marker = BandMarker {
            call: word(20),
            freq_hz: u64::MAX,
            mode: word(16),
            heard_ms: i64::MIN,
            sources: vec![word(16); 8],
            standing: word(16),
            note: word(80),
        };
        let list = BandMarkers {
            markers: vec![marker; BandMarkers::MAX],
            client: String::new(),
        };
        assert_eq!(list.problem(), None);
        assert!(crate::encode_frame(&SuiteEvent::BandMarkers { list }).is_ok());
    }
}
