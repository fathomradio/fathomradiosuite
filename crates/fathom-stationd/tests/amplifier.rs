// SPDX-License-Identifier: GPL-2.0-or-later

//! The amplifier and the radio's tuner, with a simulated radio and amplifier.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use fathom_ipc::{open, ConnectOptions, Session, StationLink, SuiteEvent};
use fathom_rig::ampctld::fake::FakeAmpctld;
use fathom_rig::rigctld::fake::FakeRigctld;
use fathom_rig::{Backend, RigOptions};
use fathom_stationd::{start_with, Config, Running};
use serde_json::Value;

struct Bench {
    rig: FakeRigctld,
    amp: FakeAmpctld,
    station: Running,
    dir: std::path::PathBuf,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn bench(name: &str, passive: bool) -> Bench {
    let amp = FakeAmpctld::start();
    {
        let mut state = amp.state();
        state.status = 2;
        state.levels = vec![
            ("SWR", "1.300000".into()),
            ("PWRFORWARD", "612".into()),
            ("FAULT", String::new()),
        ];
    }
    let rig = FakeRigctld::start();
    {
        let mut state = rig.state();
        state.frequency = 14_025_000;
        state.mode = "CW".into();
        state.tuner = Some(false);
    }
    let dir = std::env::temp_dir().join(format!("fathom-amplifier-{name}-{}", std::process::id()));
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        panel: Some("127.0.0.1:0".parse().unwrap()),
        rig: RigOptions {
            passive_rx: passive,
            backend: Backend::Rigctld { addr: rig.addr() },
        },
        passive_rx: passive,
        open_audio: false,
        ampctld: Some(amp.addr()),
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    Bench {
        rig,
        amp,
        station,
        dir,
    }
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

    fn press(&self, what: &str) {
        assert_eq!(self.http("POST /radio", what).0, "204");
    }

    fn amplifier(&self) -> Value {
        self.page()["report"]["amplifier"].clone()
    }

    /// The page as the operator sees it.
    fn page(&self) -> Value {
        serde_json::from_str(&self.http("GET /status.json", "").1).unwrap_or_default()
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

/// Ask for the transmitter and key. What came of it.
fn key(app: &mut Session) -> Result<(), String> {
    let client = "app".to_string();
    let ask = SuiteEvent::PttRequest {
        client: client.clone(),
        hold_ms: 20_000,
    };
    app.send(&ask).unwrap();
    let end = Instant::now() + Duration::from_secs(8);
    loop {
        assert!(Instant::now() < end, "no answer");
        match app.recv_timeout(Duration::from_millis(100)).unwrap() {
            Some(SuiteEvent::PttGrant { lease, .. }) => {
                let client = client.clone();
                app.send(&SuiteEvent::PttKey { client, lease }).unwrap();
            }
            Some(SuiteEvent::PttState { keyed: true, .. }) => return Ok(()),
            Some(SuiteEvent::PttDeny { holder, .. }) => return Err(holder),
            Some(SuiteEvent::Fault { text }) => return Err(text),
            _ => {}
        }
    }
}

fn dial(app: &mut Session, freq_hz: u64) {
    app.send(&SuiteEvent::SetDial {
        freq_hz,
        mode: Some("CW".into()),
        passband_hz: None,
    })
    .unwrap();
}

const OPERATE: &str = r#"{"do":"amplifier","operate":true}"#;
const STANDBY: &str = r#"{"do":"amplifier","operate":false}"#;

#[test]
fn it_is_shown_follows_the_band_and_obeys_only_the_operator() {
    let bench = bench("follow", false);
    until("it is shown", || {
        bench.amplifier()
            == serde_json::json!({ "state": "standby", "power_w": 612, "swr_hundredths": 130 })
    });
    until("the band", || bench.amp.state().frequency == 14_025_000);
    let mut app = bench.app();
    // A small step is no news for it.
    dial(&mut app, 14_026_000);
    dial(&mut app, 7_020_000);
    until("the next band", || bench.amp.state().frequency == 7_020_000);
    assert_eq!(bench.amp.state().commands, ["F 14025000", "F 7020000"]);

    bench.press(OPERATE);
    until("it operates", || bench.amplifier()["state"] == "operate");
    bench.amp.state().levels[2].1 = "Too hot".into();
    until("what it says", || bench.amplifier()["fault"] == "Too hot");
    bench.press(STANDBY);
    until("it is past the line", || {
        bench.amplifier()["state"] == "standby"
    });
}

#[test]
fn no_key_goes_into_an_amplifier_on_another_band() {
    let bench = bench("band", false);
    until("the band", || bench.amp.state().frequency == 14_025_000);
    bench.press(OPERATE);
    until("it operates", || bench.amplifier()["state"] == "operate");
    let mut app = bench.app();
    dial(&mut app, 7_020_000);
    assert_eq!(key(&mut app), Ok(()));
    assert_eq!(bench.amp.state().frequency, 7_020_000);

    // While it is keyed the operator cannot put it in the line again.
    bench.press(STANDBY);
    until("past the line", || bench.amplifier()["state"] == "standby");
    bench.press(OPERATE);
    until("why not", || {
        bench.page()["beside"]["said"] == "the radio transmits"
    });
    assert_eq!(bench.amp.state().status, 2);
}

#[test]
fn one_that_answers_no_more_does_not_hold_up_the_station() {
    let bench = bench("away", false);
    bench.amp.state().status = 4;
    until("it operates", || bench.amplifier()["state"] == "operate");
    bench.amp.state().stall = true;
    let mut app = bench.app();
    dial(&mut app, 7_020_000);
    let since = Instant::now();
    until("the dial moves all the same", || {
        bench.rig.state().frequency == 7_020_000
    });
    assert!(since.elapsed() < Duration::from_secs(1));
    // Where it is, is not known for some seconds.
    let why = key(&mut app).unwrap_err();
    assert!(why.contains("not on 40 m yet"), "{why}");
    until("the panel says so", || {
        bench.amplifier()["problem"] == "ampctld does not answer"
    });
}

#[test]
fn one_that_takes_no_band_is_the_operators_to_look_after() {
    let bench = bench("fixed", false);
    bench.amp.state().fixed = true;
    bench.amp.state().status = 4;
    until("it is told", || {
        bench.amplifier()["problem"] == "it does not take the band from here"
    });
    let tries = bench.amp.state().commands.len();
    assert_eq!(tries, 3);
    assert_eq!(key(&mut bench.app()), Ok(()));
}

#[test]
fn a_receiver_leaves_it_and_the_tuner_alone() {
    let bench = bench("receive", true);
    until("it is shown", || bench.amplifier()["state"] == "standby");
    bench.press(OPERATE);
    until("why not", || {
        bench.page()["beside"]["said"] == "this station only receives"
    });
    bench.press(r#"{"do":"tuner","on":true}"#);
    until("why not", || {
        let said = bench.page()["beside"]["said"].to_string();
        said.contains("the tuner is left alone")
    });
    assert!(bench.amp.state().commands.is_empty());
    assert_eq!(bench.rig.state().tuner, Some(false));
}

#[test]
fn the_tuner_is_switched_and_never_asked_to_tune() {
    let bench = bench("tuner", false);
    let tuner = || bench.page()["report"]["extras"]["tuner"].clone();
    until("it is shown", || tuner() == false);
    bench.press(r#"{"do":"tuner","on":true}"#);
    until("it is in the line", || tuner() == true);

    bench.http("POST /transmit", r#"{"do":"stop"}"#);
    bench.press(r#"{"do":"tuner","on":false}"#);
    until("out is always allowed", || tuner() == false);
    bench.press(r#"{"do":"tuner","on":true}"#);
    until("why not", || {
        bench.page()["beside"]["said"] == "transmitting is stopped. Allow it first"
    });
    let state = bench.rig.state();
    let sent = |c: &String| c.starts_with("U TUNER") || c.starts_with("G ") || c == "T 1";
    let sent: Vec<_> = state.commands.iter().filter(|c| sent(c)).collect();
    assert_eq!(sent, ["U TUNER 1", "U TUNER 0"]);
}
