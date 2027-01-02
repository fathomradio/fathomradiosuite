// SPDX-License-Identifier: GPL-2.0-or-later

//! Voice sending (station API 1.13): what the program that sends an
//! operator's voice is doing, and arming its voice keying.
//!
//! The station relays both and keys nothing for either. The sender takes the
//! transmit lease like any other transmission.

use serde::{Deserialize, Serialize};

/// Whether speaking keys the radio.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoxState {
    /// It does not.
    #[default]
    Off,
    /// It would.
    Armed,
    /// It does now.
    Open,
}

/// What the voice sender is doing. It tells this on every change and at
/// least every 5 seconds, so silence for 15 seconds means it is gone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceState {
    /// The message that goes out now. Empty for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sending: String,
    /// The request it came from.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub request_id: String,
    pub vox: VoxState,
    /// It is armed for holding a key, not for speaking (API 1.27).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_hand: bool,
    /// It knows [`VoxArm::by_hand`]. Without this an app must not ask for it:
    /// an older sender or station would take it for keying by voice.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub takes_hand: bool,
    /// It sends the live voice of a device, as [`VoiceSound`] (API 1.45).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub takes_sound: bool,
    /// One request can name several messages, which it plays as one (API
    /// 1.48). An older sender refuses such a request.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub takes_parts: bool,
    /// It has a microphone, so voice keying can be armed.
    #[serde(default)]
    pub microphone: bool,
    /// The sound card it plays to the radio on. Other apps must not play
    /// received sound there.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub output: String,
    /// Why the last thing asked for did not happen, or ended early.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub problem: String,
    /// The sender's client id, set by the station.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client: String,
}

impl VoiceState {
    /// Why the station should not relay it, if anything.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        let mut texts = [&self.sending, &self.request_id, &self.output, &self.problem].into_iter();
        let odd = |t: &String| t.chars().count() > 300 || t.chars().any(char::is_control);
        texts
            .any(odd)
            .then_some("voice state has a field that is too long or has a control character")
    }
}

/// A piece of an operator's live voice, from a microphone that is not on this
/// computer (API 1.45). The first piece of a `request_id` is the operator's
/// press, and the last one the release.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceSound {
    /// One for each press. What ended is never taken up again.
    pub request_id: String,
    /// Counts from 0, without a gap.
    pub n: u32,
    /// One channel of 16-bit samples at [`VoiceSound::RATE`], little-endian,
    /// in Base64 with padding (RFC 4648).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sound: String,
    /// The operator let go.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub last: bool,
    /// Who speaks, for the owner's display.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// The asking client's id, set by the station.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client: String,
}

impl VoiceSound {
    /// Samples a second.
    pub const RATE: u32 = 8_000;
    /// The most samples in a piece: half a second.
    pub const MOST: usize = 4_000;

    /// The samples, or `None` when `sound` is not what it should be.
    #[must_use]
    pub fn samples(&self) -> Option<Vec<i16>> {
        let bytes = from_base64(&self.sound)?;
        (bytes.len() & 1 == 0).then(|| {
            let pairs = bytes.chunks(2);
            pairs.map(|b| i16::from_le_bytes([b[0], b[1]])).collect()
        })
    }

    /// Put `samples` into the piece.
    #[must_use]
    pub fn with_samples(mut self, samples: &[i16]) -> Self {
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        self.sound = to_base64(&bytes);
        self
    }

    /// Why the station should not relay it, if anything.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        let odd = |t: &String| t.chars().count() > 300 || t.chars().any(char::is_control);
        if self.request_id.trim().is_empty() {
            return Some("voice sound needs a request_id");
        }
        if odd(&self.request_id) || odd(&self.label) {
            return Some("voice sound has a field that is too long or has a control character");
        }
        match self.samples() {
            None => Some("voice sound is not 16-bit sound in Base64"),
            Some(s) if s.len() > Self::MOST => Some("voice sound is longer than half a second"),
            Some(s) if s.is_empty() && !self.last => Some("voice sound is empty"),
            Some(_) => None,
        }
    }
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn to_base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let at = |i: usize| u32::from(three.get(i).copied().unwrap_or(0));
        let all = at(0) << 16 | at(1) << 8 | at(2);
        for i in 0..4 {
            let six = (all >> (18 - 6 * i)) & 63;
            out.push(if i <= three.len() {
                char::from(BASE64[six as usize])
            } else {
                '='
            });
        }
    }
    out
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    if text.len() & 3 != 0 {
        return None;
    }
    let body = text.trim_end_matches('=');
    if text.len() - body.len() > 2 {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut all, mut bits) = (0_u32, 0);
    for c in body.bytes() {
        let six = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        all = all << 6 | u32::from(six);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((all >> bits) as u8);
            all &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Arm or disarm voice keying, from an explicit action of the operator. The
/// app that armed it renews it every few seconds while it stays armed. The
/// sender disarms after 15 seconds without a renewal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoxArm {
    pub on: bool,
    /// Keeps it armed. A renewal never arms what has been disarmed.
    pub renew: bool,
    /// Speech is louder than this, in dB below the end of the scale.
    pub threshold_db: f32,
    /// How long after the last word the radio stays keyed.
    pub hang_ms: u32,
    /// Gain on the microphone.
    pub gain_db: f32,
    /// The operator holds a key or a pedal to talk. The microphone is on the
    /// air while [`VoxArm::talk`] is renewed, however loud it is. Only for a
    /// sender whose state says [`VoiceState::takes_hand`] (API 1.27).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub by_hand: bool,
    /// The key is held now. Say so again several times a second, and send a
    /// renewal without it as soon as it is let go. The sender unkeys one
    /// second after the last.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub talk: bool,
    /// The asking client's id, set by the station.
    pub client: String,
}

impl Default for VoxArm {
    fn default() -> Self {
        Self {
            on: false,
            renew: false,
            threshold_db: -30.0,
            hang_ms: 600,
            gain_db: 0.0,
            by_hand: false,
            talk: false,
            client: String::new(),
        }
    }
}

impl VoxArm {
    /// Why it should not be sent, if anything.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        let fits = (-60.0..=-3.0).contains(&self.threshold_db)
            && (100..=3_000).contains(&self.hang_ms)
            && (-20.0..=20.0).contains(&self.gain_db);
        (self.on && !fits).then_some(
            "vox needs a threshold of -60 to -3 dB, a hang of 100 to 3000 ms and a gain of -20 to 20 dB",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SuiteEvent;

    #[test]
    fn sound_goes_into_text_and_back() {
        // The examples of RFC 4648, section 10.
        for (plain, coded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(to_base64(plain.as_bytes()), coded);
            assert_eq!(from_base64(coded).unwrap(), plain.as_bytes());
        }
        let piece = VoiceSound {
            request_id: "v1".into(),
            ..VoiceSound::default()
        };
        assert_eq!(piece.problem(), Some("voice sound is empty"));
        let samples = [0, 1, -1, i16::MAX, i16::MIN];
        let full = piece.clone().with_samples(&samples);
        assert_eq!(
            (full.samples().unwrap(), full.problem()),
            (samples.to_vec(), None)
        );
        let last = VoiceSound {
            last: true,
            ..piece.clone()
        };
        assert_eq!(last.problem(), None);
        for sound in ["A", "Zg==", "Zm8=Zm8=", "Z===", "????", "Zm 9"] {
            let odd = VoiceSound {
                sound: sound.into(),
                ..piece.clone()
            };
            assert!(odd.problem().is_some(), "{sound}");
        }
        let long = piece.with_samples(&vec![0; VoiceSound::MOST + 1]);
        assert!(long.problem().is_some());
        assert!(full.clone().problem().is_none());
        assert!(VoiceSound {
            request_id: String::new(),
            ..full
        }
        .problem()
        .is_some());
    }

    #[test]
    fn both_read_back_and_fill_in_what_is_missing() {
        let json = r#"{"type":"vox_arm","arm":{"on":true}}"#;
        let SuiteEvent::VoxArm { arm } = serde_json::from_str(json).unwrap() else {
            panic!("not an arm");
        };
        assert!(arm.on && arm.hang_ms == 600 && arm.problem().is_none());
        for bad in [
            VoxArm {
                threshold_db: f32::NAN,
                ..arm.clone()
            },
            VoxArm {
                hang_ms: 60_000,
                ..arm.clone()
            },
            VoxArm {
                gain_db: 40.0,
                ..arm.clone()
            },
        ] {
            assert!(bad.problem().is_some());
            assert!(
                VoxArm { on: false, ..bad }.problem().is_none(),
                "off is off"
            );
        }
        let state = VoiceState {
            vox: VoxState::Open,
            ..VoiceState::default()
        };
        let json = serde_json::to_string(&SuiteEvent::VoiceState {
            state: state.clone(),
        })
        .unwrap();
        assert_eq!(
            json,
            r#"{"type":"voice_state","state":{"vox":"open","microphone":false}}"#
        );
        assert_eq!(
            serde_json::from_str::<SuiteEvent>(&json).unwrap(),
            SuiteEvent::VoiceState {
                state: state.clone()
            }
        );
        assert!(VoiceState {
            problem: "a\nb".into(),
            ..state
        }
        .problem()
        .is_some());
    }
}
