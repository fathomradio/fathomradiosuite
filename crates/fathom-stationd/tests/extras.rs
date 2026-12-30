// SPDX-License-Identifier: GPL-2.0-or-later

//! The meter, the clarifier, the antenna and the kept frequencies on the
//! panel, with a simulated radio.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use fathom_ipc::{open, ConnectOptions, Session, StationLink, SuiteEvent};
use fathom_rig::rigctld::fake::FakeRigctld;
use fathom_rig::{Backend, RigOptions};
use fathom_stationd::extras::sockets;
use fathom_stationd::{start_with, Config, Running};
use serde_json::Value;

struct Bench {
    rig: FakeRigctld,
    station: Running,
    dir: std::path::PathBuf,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn bench(name: &str, passive: bool) -> Bench {
    let rig = FakeRigctld::start();
    {
        let mut state = rig.state();
        state.frequency = 14_025_000;
        state.mode = "CW".into();
        state.strength = Some(-30);
        state.rit = Some(0);
        state.antenna = Some(1);
    }
    let dir = std::env::temp_dir().join(format!("fathom-extras-{name}-{}", std::process::id()));
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        panel: Some("127.0.0.1:0".parse().unwrap()),
        rig: RigOptions {
            passive_rx: passive,
            backend: Backend::Rigctld { addr: rig.addr() },
        },
        passive_rx: passive,
        open_audio: false,
        memories: Some(dir.join("memories.json")),
        antennas: sockets("1=Vertical,2=Beam").unwrap(),
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    Bench { rig, station, dir }
}

impl Bench {
    fn http(&self, request: &str, body: &str) -> (String, String) {
        let addr = self.station.panel_addr().unwrap();
        let mut stream = TcpStream::connect(addr).unwrap();
        let length = body.len();
        write!(
            stream,
            "{request} HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\n\r\n{body}"
        )
        .unwrap();
        let mut said = String::new();
        stream.read_to_string(&mut said).unwrap();
        let (head, body) = said.split_once("\r\n\r\n").unwrap();
        (head[9..12].into(), body.into())
    }

    fn press(&self, body: &str) -> String {
        self.http("POST /radio", body).0
    }

    /// The page as the operator sees it.
    fn page(&self) -> Value {
        serde_json::from_str(&self.http("GET /status.json", "").1).unwrap_or_default()
    }

    fn keep(&self, name: &str, hz: u64) {
        self.rig.state().frequency = hz;
        until("the dial is read", || {
            self.page()["report"]["rig"]["freq_hz"] == hz
        });
        let body = format!(r#"{{"do":"keep","name":"{name}"}}"#);
        assert_eq!(self.http("POST /memories", &body).0, "200");
    }

    fn app(&self) -> Session {
        let options = ConnectOptions {
            addr: self.station.addr(),
            client: "app".into(),
            timeout: Duration::from_secs(2),
            ..ConnectOptions::default()
        };
        match open(&options).unwrap() {
            StationLink::Live(session) => session,
            StationLink::Standalone { reason } => panic!("{reason}"),
        }
    }
}

fn until(what: &str, mut is: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(12);
    while !is() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn key(app: &mut Session) {
    let client = "app".to_string();
    app.send(&SuiteEvent::PttRequest {
        client: client.clone(),
        hold_ms: 5_000,
    })
    .unwrap();
    let end = Instant::now() + Duration::from_secs(8);
    loop {
        assert!(Instant::now() < end, "no lease");
        let got = app.recv_timeout(Duration::from_millis(100)).unwrap();
        if let Some(SuiteEvent::PttGrant { lease, .. }) = got {
            app.send(&SuiteEvent::PttKey { client, lease }).unwrap();
            return;
        }
    }
}

fn asked(bench: &Bench, command: &str) -> usize {
    let state = bench.rig.state();
    state.commands.iter().filter(|c| *c == command).count()
}

#[test]
fn they_are_read_while_somebody_looks_and_set_from_the_panel() {
    let bench = bench("set", true);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(asked(&bench, "l STRENGTH"), 0, "nobody looks");
    until("they are shown", || {
        let page = bench.page();
        let x = &page["report"]["extras"];
        x["signal_db"] == -30 && x["rit_hz"] == 0 && x["antenna"] == "Vertical"
    });

    assert_eq!(bench.press(r#"{"do":"rit","hz":-120}"#), "204");
    until("the clarifier is set", || {
        bench.page()["report"]["extras"]["rit_hz"] == -120
    });
    assert_eq!(bench.press(r#"{"do":"rit","hz":20000}"#), "204");
    until("too much is refused", || {
        bench.page()["beside"]["said"] == "the clarifier goes to 9999 Hz"
    });
    assert_eq!(bench.press(r#"{"do":"antenna","name":"Beam"}"#), "204");
    until("the antenna is switched", || {
        bench.page()["report"]["extras"]["antenna"] == "Beam"
    });
    assert_eq!(bench.rig.state().antenna, Some(2));

    let state = bench.rig.state();
    let ptt = |c: &String| c.starts_with('t') || c.starts_with('T');
    assert!(!state.commands.iter().any(ptt), "{:?}", state.commands);
}

#[test]
fn what_a_radio_does_not_have_is_soon_not_asked_for() {
    let bench = bench("none", true);
    {
        let mut state = bench.rig.state();
        state.rit = None;
        state.antenna = None;
    }
    until("it was asked", || {
        bench.page();
        asked(&bench, "l STRENGTH") >= 6
    });
    assert_eq!((asked(&bench, "j"), asked(&bench, "y 0")), (3, 3));
    let page = bench.page();
    let x = &page["report"]["extras"];
    assert_eq!(x["signal_db"], -30);
    assert!(x["rit_hz"].is_null() && x["antennas"].is_null());
}

#[test]
fn a_radio_that_does_not_say_its_antenna_can_switch() {
    let bench = bench("unsaid", true);
    bench.rig.state().antenna = Some(0);
    until("the names are offered", || {
        let x = bench.page()["report"]["extras"].clone();
        x["antennas"][1] == "Beam" && x["antenna"].is_null()
    });
    assert_eq!(bench.press(r#"{"do":"antenna","name":"Vertical"}"#), "204");
    until("it is switched", || {
        bench.page()["report"]["extras"]["antenna"] == "Vertical"
    });
}

#[test]
fn the_antenna_stays_while_the_radio_transmits() {
    let bench = bench("busy", false);
    let mut app = bench.app();
    key(&mut app);
    until("it transmits", || bench.rig.state().ptt);
    assert_eq!(bench.press(r#"{"do":"antenna","name":"Beam"}"#), "204");
    until("it is refused", || {
        bench.page()["beside"]["said"] == "the transmitter is in use"
    });
    assert_eq!(bench.rig.state().antenna, Some(1));
    // And when somebody keyed the radio itself.
    drop(app);
    until("it receives", || !bench.rig.state().ptt);
    bench.rig.state().hand_keyed = true;
    assert_eq!(bench.press(r#"{"do":"antenna","name":"Beam"}"#), "204");
    until("it is refused again", || {
        bench.page()["beside"]["said"] == "the radio transmits"
    });
    assert_eq!(bench.rig.state().antenna, Some(1));
}

#[test]
fn a_scan_steps_waits_at_a_signal_and_ends_for_an_app() {
    let bench = bench("scan", false);
    assert_eq!(
        bench.press(r#"{"do":"scan","dwell_s":1,"above_db":null}"#),
        "409"
    );
    bench.keep("low", 7_030_000);
    bench.keep("high", 21_030_000);
    let at = |hz: u64| bench.rig.state().frequency == hz;

    // One press goes to one of them.
    assert_eq!(bench.press(r#"{"do":"go","name":"low"}"#), "204");
    until("it is tuned", || at(7_030_000));
    assert_eq!(bench.press(r#"{"do":"go","name":"gone"}"#), "409");

    bench.rig.state().strength = Some(3);
    assert_eq!(
        bench.press(r#"{"do":"scan","dwell_s":1,"above_db":0}"#),
        "204"
    );
    until("a signal holds it", || {
        bench.page()["beside"]["held"] == true
    });
    let held = bench.rig.state().frequency;
    std::thread::sleep(Duration::from_secs(4));
    assert!(at(held), "the signal is still there");
    bench.rig.state().strength = Some(-40);
    until("it goes on", || !at(held));
    until("and round", || at(held));

    // An app that wants to transmit has the radio to itself.
    let mut app = bench.app();
    key(&mut app);
    until("the scan ends", || bench.page()["beside"]["scan"].is_null());
    until("it transmits", || bench.rig.state().ptt);
    let there = bench.rig.state().frequency;
    std::thread::sleep(Duration::from_millis(2500));
    assert!(at(there) && bench.page()["beside"]["scan"].is_null());
    let said = bench.page()["beside"]["said"].to_string();
    assert!(said.contains("wanted for something else"), "{said}");
    // It does not begin while the app holds the transmitter.
    assert_eq!(
        bench.press(r#"{"do":"scan","dwell_s":1,"above_db":null}"#),
        "204"
    );
    until("it is refused", || {
        bench.page()["beside"]["said"] == "the radio is in use"
    });
}

#[test]
fn a_hand_on_the_dial_ends_a_scan() {
    let bench = bench("hand", true);
    bench.keep("low", 7_030_000);
    bench.keep("high", 21_030_000);
    assert_eq!(
        bench.press(r#"{"do":"scan","dwell_s":30,"above_db":null}"#),
        "204"
    );
    until("it runs", || bench.page()["beside"]["scan"] == "low");
    std::thread::sleep(Duration::from_millis(1200));
    bench.rig.state().frequency = 7_041_000;
    until("it ends", || {
        bench.page()["beside"]["said"] == "The scan ended: the dial was turned"
    });
    assert_eq!(bench.rig.state().frequency, 7_041_000);
}

#[test]
fn the_dial_is_turned_from_the_panel_but_not_under_a_transmission() {
    let bench = bench("dial", false);
    until("the dial is read", || {
        bench.page()["report"]["rig"]["freq_hz"] != 0
    });
    let tune =
        |hz: u64, mode: &str| bench.press(&format!(r#"{{"do":"tune","freq_hz":{hz}{mode}}}"#));
    let at = |hz: u64| bench.rig.state().frequency == hz;
    assert_eq!(tune(7_030_100, ""), "204");
    until("it is tuned", || at(7_030_100));
    assert_eq!(tune(14_200_000, r#","mode":"USB""#), "204");
    until("with the mode", || {
        at(14_200_000) && bench.rig.state().mode == "USB"
    });
    assert_eq!(tune(14, ""), "409");
    assert_eq!(tune(14_200_000, r#","mode":"T 1""#), "409");

    let mut app = bench.app();
    key(&mut app);
    until("it transmits", || bench.rig.state().ptt);
    assert_eq!(tune(14_300_000, ""), "204");
    until("it is refused", || {
        bench.page()["beside"]["said"] == "the transmitter is in use"
    });
    assert!(at(14_200_000));
}

#[test]
fn the_radio_says_what_it_can_do_and_is_not_asked_for_the_rest() {
    let bench = bench("can", false);
    until("it is told", || {
        let page = bench.page();
        let can = &page["report"]["extras"]["can"];
        can["tells"] == serde_json::json!(["STRENGTH"])
            && can["modes"][0] == "CW"
            && can["sets"].is_null()
    });
    std::thread::sleep(Duration::from_millis(1200));
    let state = bench.rig.state();
    let times = |c: &str| state.commands.iter().filter(|x| *x == c).count();
    assert_eq!((times("l ?"), times("l VD_METER")), (1, 0));
}

#[test]
fn the_recordings_of_the_apps_are_listed_and_never_touched() {
    use fathom_recordings::{add, Kind, Recording};
    let dir = std::env::temp_dir().join(format!("fathom-recorded-{}", std::process::id()));
    let library = dir.join("library");
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join("pass.wav");
    std::fs::write(&wav, b"RIFF").unwrap();
    add(&library, &Recording::new(&wav, Kind::Audio)).unwrap();
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        panel: Some("127.0.0.1:0".parse().unwrap()),
        passive_rx: true,
        open_audio: false,
        recordings: Some(library),
        ..Config::default()
    };
    let bench = Bench {
        rig: FakeRigctld::start(),
        station: start_with(config, None).unwrap(),
        dir,
    };
    // It says where files are, so a plain look at the address gets nothing.
    assert_eq!(bench.http("GET /recordings", "").0, "404");
    let (status, list) = bench.http("POST /recordings", r#"{"do":"list"}"#);
    let list: Value = serde_json::from_str(&list).unwrap();
    assert_eq!((status.as_str(), &list[0]["bytes"]), ("200", &4.into()));
    let forget = format!(r#"{{"do":"forget","id":{}}}"#, list[0]["id"]);
    let (status, rest) = bench.http("POST /recordings", &forget);
    assert_eq!((status.as_str(), rest.as_str()), ("200", "[]"));
    let (status, _) = bench.http("POST /recordings", r#"{"do":"forget","id":"../pass"}"#);
    assert_eq!(status, "409");
    assert!(wav.is_file());
}
