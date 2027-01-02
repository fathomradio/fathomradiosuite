use serde::{Deserialize, Serialize};

use fathomdigital_core::ModeSummary;

/// What the UI sends. The server does not accept a PTT message.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    ListModes,
    Select { mode_id: String },
    SetDial { hz: u64 },
    TransmitText { text: String },
}

/// What the session answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    Modes { modes: Vec<ModeSummary> },
    Selected { mode_id: String },
    Dial { hz: u64 },
    AudioReady { samples: usize },
    Error { message: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_roundtrip_through_json() {
        let msg = ClientMessage::TransmitText {
            text: "1011".into(),
        };
        let json = serde_json::to_string(&msg).unwrap();
        assert_eq!(serde_json::from_str::<ClientMessage>(&json).unwrap(), msg);
    }
}
