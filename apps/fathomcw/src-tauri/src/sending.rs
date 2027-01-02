//! The Send panel's keyer. It starts unarmed each time the panel opens, and
//! closing the panel, reloading the page or leaving FathomCW stops at once
//! and unkeys. Sending goes only through the station owner on this computer.

use std::sync::Arc;
use std::time::Duration;

use fathom_client::{
    identity_of, ChosenRadio, RadioChoices, StationAt, StationIdentity, SuitePeer,
};
use fathom_core::SendSpeed;
use fathomcw_keyer::{
    install_tx_release, key_ports, open_output, outputs, KeyOn, Keyer, KeyerConfig, Message,
    SendStatus, Sending, ToneOut,
};
use serde::Deserialize;
use tauri::State;

/// Longest key-down the panel can ask for, seconds.
const MAX_KEY_S: u64 = 600;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendSettings {
    /// Sound card output that feeds the radio, or the system's own.
    output: Option<String>,
    /// Serial port whose control line closes the radio's key, or none for the
    /// tone on the sound card.
    #[serde(default)]
    key_port: Option<String>,
    #[serde(default)]
    key_line: KeyOn,
    char_wpm: f32,
    overall_wpm: f32,
    pitch_hz: f32,
    level: f32,
    lead_ms: u64,
    tail_ms: u64,
    max_key_s: u64,
}

impl SendSettings {
    fn config(&self) -> Result<KeyerConfig, String> {
        if !(1..=MAX_KEY_S).contains(&self.max_key_s) {
            return Err(format!("the time limit must be 1 to {MAX_KEY_S} s"));
        }
        if self.lead_ms.max(self.tail_ms) > 2_000 {
            return Err("the times before and after must be at most 2000 ms".into());
        }
        Ok(KeyerConfig {
            speed: SendSpeed::farnsworth(self.char_wpm, self.overall_wpm),
            pitch_hz: self.pitch_hz,
            level: self.level,
            lead: Duration::from_millis(self.lead_ms),
            tail: Duration::from_millis(self.tail_ms),
            max_key: Duration::from_secs(self.max_key_s),
        })
    }
}

/// Start the keyer unarmed. It also takes the messages other apps ask for.
fn open(
    sending: &Sending,
    settings: &SendSettings,
    at: impl Into<StationAt>,
    card: impl FnMut() -> Result<Box<dyn ToneOut>, String> + Send + 'static,
) -> Result<(), String> {
    // A crash or a kill unkeys before the process ends.
    install_tx_release();
    sending.open(settings.config()?, at, true, card, |line| {
        log::info!("CW sending: {line}");
    })
}

/// Sound card outputs, for the panel's list.
#[tauri::command]
pub async fn send_outputs() -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(outputs)
        .await
        .map_err(|err| err.to_string())?
}

/// Serial ports the radio's key could be on, for the panel's list.
#[tauri::command]
pub async fn send_key_ports() -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(key_ports)
        .await
        .map_err(|err| err.to_string())?
}

/// Start the keyer unarmed, with these settings.
#[tauri::command]
pub async fn send_open(
    state: State<'_, Sending>,
    radio: State<'_, Arc<ChosenRadio>>,
    settings: SendSettings,
) -> Result<(), String> {
    let sending = state.inner().clone();
    let radio = Arc::clone(&radio);
    tauri::async_runtime::spawn_blocking(move || {
        let device = settings.output.clone().filter(|name| !name.is_empty());
        let (port, on) = (settings.key_port.clone(), settings.key_line);
        open(&sending, &settings, radio, move || {
            open_output(port.as_deref(), on, device.as_deref())
        })
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn send_close(state: State<'_, Sending>) -> Result<(), String> {
    let sending = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || sending.close())
        .await
        .map_err(|err| err.to_string())
}

/// Which radios this computer has, and the one that FathomCW uses.
#[tauri::command(async)]
pub fn radios_look(radio: State<'_, Arc<ChosenRadio>>) -> RadioChoices {
    radio.look()
}

/// The callsign and grid that the operator wrote on the station panel. None
/// without a station.
#[tauri::command(async)]
pub fn station_identity(radio: State<'_, Arc<ChosenRadio>>) -> Option<StationIdentity> {
    identity_of(radio.station().ok()?, SuitePeer::FathomCw).ok()?
}

/// Send to this radio from now on, or to the usual station.
#[tauri::command(async)]
pub fn radios_choose(
    radio: State<'_, Arc<ChosenRadio>>,
    state: State<'_, Sending>,
    name: Option<String>,
) -> Result<(), String> {
    if state.status().armed {
        return Err(
            "Transmitting is allowed. Press Stop transmitting before you change the radio".into(),
        );
    }
    radio.choose(name.as_deref())
}

#[tauri::command]
pub fn send_arm(state: State<'_, Sending>, on: bool) {
    state.with(|keyer| keyer.arm(on));
}

#[tauri::command]
pub fn send_text(state: State<'_, Sending>, text: String, label: String) {
    state.with(|keyer| {
        keyer.send(Message {
            text,
            label,
            ..Message::default()
        });
    });
}

/// Stop at once and drop everything waiting. It stays armed.
#[tauri::command]
pub fn send_stop(state: State<'_, Sending>) {
    state.with(Keyer::stop);
}

/// Speed from now on, also of the message being sent.
#[tauri::command]
pub fn send_speed(
    state: State<'_, Sending>,
    char_wpm: f32,
    overall_wpm: f32,
) -> Result<(), String> {
    let mut result = Ok(());
    state.with(|keyer| result = keyer.set_speed(SendSpeed::farnsworth(char_wpm, overall_wpm)));
    result
}

#[tauri::command]
pub fn send_status(state: State<'_, Sending>) -> SendStatus {
    state.status()
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, SocketAddr};

    use super::*;
    use std::io;
    use std::time::Instant;

    use fathom_client::{Identity, LeasePtt, SuitePeer};
    use fathom_rig::ptt::FakePtt;
    use fathom_rig::Ptt;
    use fathom_stationd::{start_with, Config};

    /// A sound card that plays in real time to nowhere.
    struct Silent(Instant);

    impl ToneOut for Silent {
        fn rate(&self) -> u32 {
            8_000
        }

        fn queued(&mut self) -> io::Result<usize> {
            let left = self.0.saturating_duration_since(Instant::now());
            Ok((left.as_secs_f64() * 8_000.0) as usize)
        }

        fn write(&mut self, samples: &[f32]) -> io::Result<()> {
            self.0 = self.0.max(Instant::now())
                + Duration::from_secs_f64(samples.len() as f64 / 8_000.0);
            Ok(())
        }
    }

    fn settings() -> SendSettings {
        SendSettings {
            output: None,
            key_port: None,
            key_line: KeyOn::Dtr,
            char_wpm: 40.0,
            overall_wpm: 40.0,
            pitch_hz: 600.0,
            level: 0.5,
            lead_ms: 50,
            tail_ms: 50,
            max_key_s: 20,
        }
    }

    fn start(sending: &Sending, addr: SocketAddr) {
        let card = || Ok(Box::new(Silent(Instant::now())) as Box<dyn ToneOut>);
        open(sending, &settings(), addr, card).unwrap();
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(8);
        while !done() {
            assert!(Instant::now() < deadline, "waited for {what}");
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    fn typed(text: &str) -> Message {
        Message {
            text: text.into(),
            ..Message::default()
        }
    }

    #[test]
    fn only_an_armed_panel_keys_and_closing_it_unkeys() {
        let ptt = FakePtt::new();
        let config = Config {
            listen: (Ipv4Addr::LOCALHOST, 0).into(),
            passive_rx: false,
            max_key: Duration::from_secs(20),
            max_lease: Duration::from_secs(20),
            ..Config::default()
        };
        let station = start_with(config, Some(Box::new(ptt.clone()) as Box<dyn Ptt>)).unwrap();
        // The station itself unkeys once when it starts.
        let keyed = || ptt.log().iter().filter(|(on, _)| *on).count();
        let sending = Sending::default();
        assert_eq!(sending.status(), SendStatus::default());
        start(&sending, station.addr());
        until("the station", || sending.status().connected);

        // Unarmed: shown, and nothing reaches the transmitter.
        sending.with(|k| k.send(typed("CQ")));
        until("a line", || {
            sending
                .status()
                .lines
                .contains(&"transmitting is off, not sent: CQ".into())
        });
        assert_eq!(keyed(), 0);

        // Armed: one message keys once, and the next is counted as waiting.
        sending.with(|k| k.arm(true));
        until("armed", || sending.status().armed);
        sending.with(|k| k.send(typed("CQ CQ CQ CQ CQ CQ CQ CQ CQ CQ DE N0CALL")));
        sending.with(|k| k.send(typed("TU")));
        until("keyed", || ptt.is_keyed());
        until("one waiting", || sending.status().waiting == 1);
        assert!(sending.status().sending.unwrap().starts_with("CQ CQ"));

        // Stop ends it at once and stays armed.
        sending.with(Keyer::stop);
        until("unkeyed", || !ptt.is_keyed());
        until("nothing waiting", || {
            let s = sending.status();
            s.sending.is_none() && s.waiting == 0
        });
        assert!(sending.status().armed);

        // So does closing the panel in the middle of a message, for good.
        sending.with(|k| k.send(typed("CQ CQ CQ CQ CQ CQ CQ CQ CQ CQ DE N0CALL")));
        until("keyed again", || ptt.is_keyed());
        sending.close();
        until("unkeyed again", || !ptt.is_keyed());
        assert_eq!(sending.status(), SendStatus::default());
        start(&sending, station.addr());
        assert!(!sending.status().armed);
        let who = Identity::new(SuitePeer::FathomDigital, "digital", "0.1.0");
        until("the lease", || {
            LeasePtt::request(station.addr(), &who, Duration::from_secs(1)).is_ok()
        });
        assert_eq!(keyed(), 2);
    }

    #[test]
    fn bad_settings_start_nothing() {
        let sending = Sending::default();
        let nowhere = SocketAddr::from((Ipv4Addr::LOCALHOST, 9));
        for bad in [
            SendSettings {
                max_key_s: 0,
                ..settings()
            },
            SendSettings {
                max_key_s: 601,
                ..settings()
            },
            SendSettings {
                lead_ms: 2_001,
                ..settings()
            },
            SendSettings {
                char_wpm: 0.0,
                ..settings()
            },
            SendSettings {
                level: 2.0,
                ..settings()
            },
        ] {
            assert!(open(&sending, &bad, nowhere, || Err("no".into())).is_err());
            assert!(!sending.status().open);
        }
    }
}
