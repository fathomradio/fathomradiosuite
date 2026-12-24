// SPDX-License-Identifier: MIT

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
