// SPDX-License-Identifier: GPL-2.0-or-later

//! The station that the operator picked, so that the apps can show the same.

use serde::{Deserialize, Serialize};

/// A station that the operator picked in one app (API 1.43). It is only
/// something to show. Nobody tunes, logs, calls or turns an antenna because of
/// it, and an app does not say it again when it came from another app.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Selection {
    /// Its callsign.
    pub call: String,
    /// Its grid square, when the app knows it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub grid: String,
    /// Where it was heard, in hertz.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub freq_hz: Option<u64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mode: String,
    /// The app that says so. The station fills it in.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub client: String,
}

impl Selection {
    /// Why the station should not relay it, if anything.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        let plain = |text: &str, most| {
            let ok = |b: u8| b.is_ascii_alphanumeric() || b"/-_".contains(&b);
            text.len() <= most && text.bytes().all(ok)
        };
        if self.call.is_empty() || !plain(&self.call, 20) {
            return Some("a selection needs a callsign");
        }
        (!plain(&self.grid, 10) || !plain(&self.mode, 20))
            .then_some("a selection has a grid or mode that makes no sense")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SuiteEvent;

    #[test]
    fn it_is_read_and_checked() {
        let json = r#"{"type":"station_selected","selection":{"call":"K1ABC","later":1}}"#;
        let SuiteEvent::StationSelected { selection } = serde_json::from_str(json).unwrap() else {
            panic!("another event");
        };
        assert_eq!((&*selection.call, selection.problem()), ("K1ABC", None));
        for (call, grid, mode) in [
            ("", "", ""),
            ("K1 ABC", "", ""),
            ("K1ABC\n", "", ""),
            ("K1ABC", "FN31 pr", ""),
            ("K1ABC", "", "a mode with far too many letters"),
        ] {
            let bad = Selection {
                call: call.into(),
                grid: grid.into(),
                mode: mode.into(),
                ..Selection::default()
            };
            assert!(bad.problem().is_some(), "{bad:?}");
        }
    }
}
