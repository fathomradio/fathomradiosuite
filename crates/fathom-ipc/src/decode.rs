// SPDX-License-Identifier: GPL-2.0-or-later

//! What a decoder program read off the air, and what it is doing now
//! (station API 1.11).

use serde::{Deserialize, Serialize};

fn no(value: &bool) -> bool {
    !*value
}

/// One decoded message. When it names a station, the station also sends a
/// [`SpotNotice`](crate::SpotNotice) with the same `event_id`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecodeNotice {
    /// Stable ID, the same as on the spot for this decode.
    pub event_id: String,
    /// UTC milliseconds since 1970 when the period began.
    pub utc_ms: i64,
    /// The program that decoded it, as it names itself.
    pub program: String,
    /// The text as decoded.
    pub message: String,
    /// The mode's name. Empty when the program has not said it.
    pub mode: String,
    /// The signal's frequency in hertz. Zero when the dial is not known.
    pub freq_hz: u64,
    /// The dial in hertz. Zero when it is not known.
    pub dial_hz: u64,
    /// Signal to noise in decibels.
    pub snr: i32,
    /// How far the signal was from its time slot, in milliseconds.
    pub dt_ms: i32,
    /// Who sent it. Empty when the text names no station.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub call: String,
    /// The station it was sent to. Empty for a CQ or free text.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub to: String,
    /// The locator in the text. Empty when there is none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub grid: String,
    /// A WSPR beacon's power in dBm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_dbm: Option<i32>,
    /// The decoder was not sure of the text.
    #[serde(default, skip_serializing_if = "no")]
    pub doubtful: bool,
    /// It came from a recording, not off the air.
    #[serde(default, skip_serializing_if = "no")]
    pub playback: bool,
    /// The program sent an old decode again.
    #[serde(default, skip_serializing_if = "no")]
    pub repeated: bool,
}

impl DecodeNotice {
    /// Longest text an app can send.
    pub const MOST_TEXT: usize = 200;

    /// Why an app's own decode should not be passed on, if anything (station
    /// API 1.15).
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        let empty = |text: &String| text.trim().is_empty();
        if [&self.event_id, &self.message, &self.mode]
            .into_iter()
            .any(empty)
        {
            return Some("decode needs an event_id, a message and a mode");
        }
        if self.message.chars().count() > Self::MOST_TEXT || self.message.contains(['\r', '\n']) {
            return Some("decode message must be one line of at most 200 characters");
        }
        if self.utc_ms <= 0 {
            return Some("decode needs the time it began");
        }
        let plain =
            |text: &str, also: u8| text.bytes().all(|b| b.is_ascii_alphanumeric() || b == also);
        if [&self.call, &self.to]
            .iter()
            .any(|call| call.len() > 20 || !plain(call, b'/'))
        {
            return Some("decode calls must be at most 20 letters, digits and slashes");
        }
        if ![0, 4, 6].contains(&self.grid.len()) || !plain(&self.grid, b'0') {
            return Some("decode grid must have four or six characters");
        }
        None
    }
}

/// What a decoder program is doing. Sent when it changes. It is a report:
/// nothing in it asks the station to tune or key.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecoderState {
    /// The program, as it names itself.
    pub program: String,
    /// The dial in hertz.
    pub dial_hz: u64,
    /// The mode's name.
    pub mode: String,
    /// The operator's callsign in that program.
    pub my_call: String,
    /// The operator's locator in that program.
    pub my_grid: String,
    /// The station it is set to work. Empty when there is none.
    pub dx_call: String,
    /// That station's locator.
    pub dx_grid: String,
    /// The program will transmit in its next turn.
    pub tx_enabled: bool,
    /// The program says it is transmitting.
    pub transmitting: bool,
    /// What it is sending, or will send.
    pub tx_message: String,
    /// Seconds in a period. Zero when the program does not say.
    pub period_s: u32,
    /// The program closed.
    #[serde(default, skip_serializing_if = "no")]
    pub closed: bool,
}

/// Ask a decoder program to fill in a station to work, from an explicit
/// operator action (station API 1.12). The program makes its messages ready
/// and sends nothing: the operator starts it there. The station refuses while
/// the program transmits or is set to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecoderSetup {
    /// Stable ID from the requester, the same on a retry.
    pub request_id: String,
    /// The program, as it names itself in its [`DecoderState`].
    pub program: String,
    /// The station to work.
    pub call: String,
    /// Its locator, when it sent one. Never looked up from the call. Without
    /// one the program keeps what it had.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub grid: String,
}

impl DecoderSetup {
    /// Why the request should not be sent, if anything.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        if [&self.request_id, &self.program, &self.call]
            .iter()
            .any(|field| field.trim().is_empty())
        {
            return Some("decoder setup needs a request_id, a program and a call");
        }
        let plain =
            |text: &str, also: u8| text.bytes().all(|b| b.is_ascii_alphanumeric() || b == also);
        if self.call.len() > 20 || !plain(&self.call, b'/') {
            return Some("decoder setup call must be at most 20 letters, digits and slashes");
        }
        if ![0, 4, 6].contains(&self.grid.len()) || !plain(&self.grid, b'0') {
            return Some("decoder setup grid must have four or six characters");
        }
        None
    }
}
