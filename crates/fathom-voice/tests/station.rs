// SPDX-License-Identifier: GPL-2.0-or-later

//! The sender against a real station with a pretend radio and sound card.

use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fathom_audio::SpscRing;
use fathom_client::{Identity, LeasePtt, SuitePeer};
use fathom_rig::ptt::FakePtt;
use fathom_rig::PttSwitch;
use fathom_stationd::{start_with, Config};
use fathom_voice::{Heard, Open, Setup, Sound, Source, Voice};

struct Quiet;
impl Open for Quiet {
    fn fault(&self) -> Option<String> {
        None
    }
}

/// A card that takes nothing, so a message would go on until it is stopped.
struct Stuck;
impl Sound for Stuck {
    fn input(&self, _: &str, _: Arc<SpscRing<f32>>) -> Result<(u32, Box<dyn Open>), String> {
        Err("no microphone".into())
    }
    fn output(&self, _: &str, _: Arc<SpscRing<f32>>) -> Result<(u32, Box<dyn Open>), String> {
        Ok((48_000, Box::new(Quiet)))
    }
}

struct Station(std::net::SocketAddr, Identity);
impl Source for Station {
    fn take(&mut self) -> io::Result<PttSwitch> {
        let longest = Duration::from_secs(30);
        PttSwitch::new(
            Box::new(LeasePtt::request(self.0, &self.1, longest)?),
            longest,
        )
    }
}

fn wav() -> Vec<u8> {
    let mut out = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    out.extend(16_000_u32.to_le_bytes());
    out.extend(32_000_u32.to_le_bytes());
    out.extend([2, 0, 16, 0]);
    out.extend(b"data");
    out.extend(32_000_u32.to_le_bytes());
    out.extend([0; 32_000]);
    out
}

fn until(ms: u64, mut done: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

#[test]
fn the_stations_lease_watchdog_and_passive_receive_rule_it() {
    let folder = std::env::temp_dir().join(format!("fathom-voice-it-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("cq.wav"), wav()).unwrap();
    for passive in [false, true] {
        let radio = FakePtt::new();
        let mut config = Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            max_key: Duration::from_millis(600),
            ..Config::default()
        };
        config.passive_rx = passive;
        config.rig.passive_rx = passive;
        let station = start_with(config, Some(Box::new(radio.clone()))).unwrap();
        let who = Identity::new(SuitePeer::FathomLogger, "fathom-voice", "0.1.0");
        let setup = Setup {
            messages: folder.clone(),
            output: "rig".into(),
            mic: None,
            most_s: 60,
            monitor: None,
            live: false,
        };
        let mut voice = Voice::new(setup, Stuck, Station(station.addr(), who));
        voice.hear(
            Heard::Rig {
                hz: 14_250_000,
                mode: "USB".into(),
                live: true,
            },
            Instant::now(),
        );
        let ask = |id: &str| Heard::Play {
            client: "logger".into(),
            id: id.into(),
            name: "cq".into(),
        };
        voice.hear(ask("1"), Instant::now());
        if passive {
            assert!(voice.state().problem.contains("did not grant"));
            assert!(!radio.log().iter().any(|(on, _)| *on));
            continue;
        }
        assert!(until(2_000, || radio.is_keyed()));
        voice.hear(
            Heard::Stop {
                client: "logger".into(),
                id: "1".into(),
            },
            Instant::now(),
        );
        assert!(until(1_000, || !radio.is_keyed()), "stopped");

        voice.hear(ask("2"), Instant::now());
        assert!(until(2_000, || radio.is_keyed()));
        assert!(until(3_000, || !voice.step(Instant::now())), "watchdog");
        assert!(!radio.is_keyed());
        assert!(voice.state().problem.contains("station ended"));
        let keys = radio.log().iter().filter(|(on, _)| *on).count();
        assert!(!until(500, || voice.step(Instant::now())));
        assert_eq!(radio.log().iter().filter(|(on, _)| *on).count(), keys);
    }
    std::fs::remove_dir_all(folder).unwrap();
}
