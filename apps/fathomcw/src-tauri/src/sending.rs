//! The Send panel's keyer. It starts unarmed each time the panel opens, and
//! closing the panel, reloading the page or leaving FathomCW stops at once
//! and unkeys. Sending goes only through the station owner on this computer.

use std::collections::VecDeque;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use fathom_core::SendSpeed;
use fathomcw_keyer::{
    install_tx_release, open_card, outputs, Event, Keyer, KeyerConfig, Message, Requests,
    StationSource, ToneOut,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tauri::State;

/// Where the station owner listens unless it was told otherwise.
const STATION_PORT: u16 = 7311;
/// Lines kept for the panel.
const LINES: usize = 50;
/// Longest key-down the panel can ask for, seconds.
const MAX_KEY_S: u64 = 600;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendSettings {
    /// Sound card output that feeds the radio, or the system's own.
    output: Option<String>,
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

/// What the panel shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendStatus {
    pub open: bool,
    pub armed: bool,
    pub connected: bool,
    /// The last word from the station.
    pub station: String,
    /// The message on the air.
    pub sending: Option<String>,
    pub waiting: usize,
    /// What happened, newest last.
    pub lines: VecDeque<String>,
}

impl SendStatus {
    fn note(&mut self, line: String) {
        log::info!("CW sending: {line}");
        self.lines.push_back(line);
        if self.lines.len() > LINES {
            self.lines.pop_front();
        }
    }

    fn hear(&mut self, event: &Event) {
        match event {
            Event::Armed => self.armed = true,
            Event::Disarmed => self.armed = false,
            Event::Queued(_) => self.waiting += 1,
            Event::Sending(m) => {
                self.waiting = self.waiting.saturating_sub(1);
                self.sending = Some(m.to_string());
            }
            // One that never started was still waiting.
            Event::Sent(_) | Event::Stopped(..) if self.sending.take().is_none() => {
                self.waiting = self.waiting.saturating_sub(1);
            }
            _ => {}
        }
        // The next line says what became of it.
        if !matches!(event, Event::Queued(_)) {
            self.note(event.to_string());
        }
    }
}

/// Dropping it stops at once, unkeys, then leaves the station.
struct Running {
    keyer: Keyer,
    _requests: Requests,
}

#[derive(Clone, Default)]
pub struct Sending {
    running: Arc<Mutex<Option<Running>>>,
    /// Of the keyer now running. Each has its own, so a late word from one
    /// that was closed changes nothing.
    current: Arc<Mutex<Arc<Mutex<SendStatus>>>>,
}

impl Sending {
    fn open(
        &self,
        settings: &SendSettings,
        addr: SocketAddr,
        card: impl FnMut() -> Result<Box<dyn ToneOut>, String> + Send + 'static,
    ) -> Result<(), String> {
        let config = settings.config()?;
        self.close();
        // A crash or a kill unkeys before the process ends.
        install_tx_release();
        let who = fathomcw_keyer::identity();
        let source = StationSource {
            addr,
            who: who.clone(),
        };
        let mut running = self.running.lock();
        // Another open got here first. Two keyers must never run.
        drop(running.take());
        let status = Arc::new(Mutex::new(SendStatus {
            open: true,
            station: "looking for the station".into(),
            ..SendStatus::default()
        }));
        let heard = Arc::clone(&status);
        let keyer = Keyer::start(config, Box::new(source), card, move |event| {
            heard.lock().hear(&event);
        })?;
        let said = Arc::clone(&status);
        let requests = Requests::start(addr, who, &keyer, move |what| {
            let mut status = said.lock();
            status.connected = what == "connected to the station";
            status.station = what.into();
            status.note(format!("station: {what}"));
        })
        .map_err(|err| err.to_string())?;
        *running = Some(Running {
            keyer,
            _requests: requests,
        });
        *self.current.lock() = status;
        Ok(())
    }

    /// Stop at once, unkey and forget the messages.
    pub fn close(&self) {
        let running = self.running.lock().take();
        drop(running);
        *self.current.lock() = Arc::default();
    }

    fn status(&self) -> SendStatus {
        let current = Arc::clone(&self.current.lock());
        let status = current.lock().clone();
        status
    }

    fn with(&self, act: impl FnOnce(&Keyer)) {
        if let Some(running) = &*self.running.lock() {
            act(&running.keyer);
        }
    }
}

/// Sound card outputs, for the panel's list.
#[tauri::command]
pub async fn send_outputs() -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(outputs)
        .await
        .map_err(|err| err.to_string())?
}

/// Start the keyer unarmed, with these settings.
#[tauri::command]
pub async fn send_open(state: State<'_, Sending>, settings: SendSettings) -> Result<(), String> {
    let sending = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let device = settings.output.clone().filter(|name| !name.is_empty());
        let addr = (Ipv4Addr::LOCALHOST, STATION_PORT).into();
        sending.open(&settings, addr, move || open_card(device.as_deref()))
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

/// Speed from the next message on.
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
            char_wpm: 40.0,
            overall_wpm: 40.0,
            pitch_hz: 600.0,
            level: 0.5,
            lead_ms: 50,
            tail_ms: 50,
            max_key_s: 20,
        }
    }

    fn open(sending: &Sending, addr: SocketAddr) {
        let card = || Ok(Box::new(Silent(Instant::now())) as Box<dyn ToneOut>);
        sending.open(&settings(), addr, card).unwrap();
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
        open(&sending, station.addr());
        until("the station", || sending.status().connected);

        // Unarmed: shown, and nothing reaches the transmitter.
        sending.with(|k| k.send(typed("CQ")));
        until("a line", || {
            sending
                .status()
                .lines
                .contains(&"not armed, not sent: CQ".into())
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
        open(&sending, station.addr());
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
        let nowhere = (Ipv4Addr::LOCALHOST, 9).into();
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
            assert!(sending.open(&bad, nowhere, || Err("no".into())).is_err());
            assert!(!sending.status().open);
        }
    }
}
