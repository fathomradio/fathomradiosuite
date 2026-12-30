// SPDX-License-Identifier: GPL-2.0-or-later

//! The operator's rules, with a simulated radio.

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
        state.power = Some(80);
        state.antenna = Some(1);
    }
    let dir = std::env::temp_dir().join(format!("fathom-rules-{name}-{}", std::process::id()));
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        panel: Some("127.0.0.1:0".parse().unwrap()),
        rig: RigOptions {
            passive_rx: passive,
            backend: Backend::Rigctld { addr: rig.addr() },
        },
        passive_rx: passive,
        open_audio: false,
        rules: Some(dir.join("rules.json")),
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

    fn rule(&self, rule: &str) {
        let body = format!(r#"{{"do":"keep","rule":{rule},"was":null}}"#);
        let (status, said) = self.http("POST /rules", &body);
        assert_eq!(status, "200", "{said}");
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

const HIGH: &str = r#"{"name":"High bands","on":true,"when":{"is":"dial","bands":["20 m","15 m"]},"then":{"antenna":"Beam","power":50}}"#;
const LOW: &str = r#"{"name":"Low bands","on":true,"when":{"is":"dial","bands":["40 m"],"modes":["cw"]},"then":{"antenna":"Vertical"}}"#;
const SWR: &str = r#"{"name":"High SWR","on":true,"when":{"is":"meter","meter":"swr","above":true,"limit":3},"then":{"stop":true}}"#;

#[test]
fn the_antenna_and_the_power_follow_the_band() {
    let bench = bench("band", false);
    bench.rule(HIGH);
    bench.rule(LOW);
    until("the rule for where the dial is", || {
        let state = bench.rig.state();
        state.antenna == Some(2) && state.power == Some(50)
    });
    bench.rig.state().frequency = 7_020_000;
    until("the dial was turned", || {
        bench.rig.state().antenna == Some(1)
    });
    // No rule has a power for this band.
    assert_eq!(bench.rig.state().power, Some(50));

    // The operator may choose another one. The rule waits for the next band.
    bench.http("POST /radio", r#"{"do":"antenna","name":"Beam"}"#);
    until("the operator's antenna", || {
        bench.rig.state().antenna == Some(2)
    });
    bench.rig.state().frequency = 7_025_000;
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(bench.rig.state().antenna, Some(2));
    bench.rig.state().frequency = 14_020_000;
    until("the other band", || {
        bench.page()["report"]["rig"]["freq_hz"] == 14_020_000
    });
    bench.rig.state().frequency = 7_020_000;
    until("and back", || bench.rig.state().antenna == Some(1));
    let page = bench.page();
    let events = page["report"]["events"].to_string();
    assert!(events.contains("Low bands: antenna Vertical"), "{events}");
    assert!(!bench.rig.state().commands.iter().any(|c| c == "T 1"));
}

#[test]
fn a_key_right_after_a_move_goes_out_on_the_right_antenna() {
    let bench = bench("order", false);
    bench.rule(HIGH);
    bench.rule(LOW);
    until("it is set", || bench.rig.state().antenna == Some(2));
    let mut app = bench.app();
    let freq_hz = 7_020_000;
    let (mode, passband_hz) = (Some("CW".into()), None);
    app.send(&SuiteEvent::SetDial {
        freq_hz,
        mode,
        passband_hz,
    })
    .unwrap();
    assert_eq!(key(&mut app), Ok(()));
    let state = bench.rig.state();
    let at = |c: &str| state.commands.iter().rposition(|x| x == c).expect(c);
    assert!(at("F 7020000") < at("Y 1 0") && at("Y 1 0") < at("T 1"));
}

#[test]
fn nothing_is_sent_while_the_antenna_cannot_be_chosen() {
    let bench = bench("stuck", false);
    bench.rule(HIGH);
    until("it is set", || bench.rig.state().antenna == Some(2));
    bench.rig.state().refuse = Some("Y 1 0".into());
    bench.rule(LOW);
    bench.rig.state().frequency = 7_020_000;
    until("the panel says so", || {
        let page = bench.page();
        let problem = page["rules"][1]["problem"].to_string();
        problem.contains("the antenna Vertical is not chosen")
    });
    let mut app = bench.app();
    let why = key(&mut app).unwrap_err();
    assert!(why.contains("rule Low bands"), "{why}");
    assert!(!bench.rig.state().commands.iter().any(|c| c == "T 1"));
    // It is tried again, and then the station may transmit.
    bench.rig.state().refuse = None;
    until("it works", || bench.rig.state().antenna == Some(1));
    until("the panel is quiet", || {
        bench.page()["rules"][1]["problem"].is_null()
    });
    app.send(&SuiteEvent::PttRelease {
        client: "app".into(),
        lease: 1,
    })
    .unwrap();
    assert_eq!(key(&mut app), Ok(()));
}

#[test]
fn a_high_swr_stops_until_the_operator_allows_it() {
    let bench = bench("swr", false);
    bench.rig.state().meters = vec![("SWR", 1.2), ("VD_METER", 13.8)];
    bench.rule(SWR);
    let mut app = bench.app();
    assert_eq!(key(&mut app), Ok(()));
    until("it is read", || {
        let page = bench.page();
        let meters = &page["report"]["meters"];
        meters["swr_hundredths"] == 120 && meters["supply_mv"] == 13_800
    });
    assert!(bench.rig.state().ptt);
    bench.rig.state().meters[0].1 = 6.0;
    let since = Instant::now();
    until("it is unkeyed", || !bench.rig.state().ptt);
    assert!(since.elapsed() < Duration::from_millis(1500));
    until("the panel says why", || {
        let page = bench.page();
        page["report"]["tx_stopped"] == true
            && page["report"]["events"]
                .to_string()
                .contains("High SWR: the SWR was 6.0")
    });
    bench.rig.state().meters[0].1 = 1.1;
    std::thread::sleep(Duration::from_millis(700));
    assert!(!bench.rig.state().ptt, "nothing starts again by itself");
    let mut other = bench.app();
    assert!(key(&mut other).unwrap_err().contains("the operator"));
    assert_eq!(bench.http("POST /transmit", r#"{"do":"allow"}"#).0, "204");
    until("it may again", || {
        bench.page()["report"]["tx_stopped"] != true
    });
    assert_eq!(key(&mut other), Ok(()));
}

#[test]
fn a_receiver_switches_too_and_says_what_it_cannot_do() {
    let bench = bench("receive", true);
    bench.rule(HIGH);
    until("the antenna", || bench.rig.state().antenna == Some(2));
    until("the power is left alone", || {
        let page = bench.page();
        page["rules"][0]["problem"]
            .to_string()
            .contains("only receives")
    });
    assert_eq!(bench.rig.state().power, Some(80));
    let state = bench.rig.state();
    let ptt = |c: &String| c.starts_with('t') || c.starts_with('T');
    assert!(!state.commands.iter().any(ptt), "{:?}", state.commands);
}

#[test]
fn a_radio_without_the_meter_is_told_apart_from_a_good_one() {
    let bench = bench("nometer", false);
    bench.rule(SWR);
    let mut app = bench.app();
    assert_eq!(key(&mut app), Ok(()));
    until("it is said", || {
        bench.page()["rules"][0]["problem"]
            .to_string()
            .contains("Nothing is watched")
    });
    let asked = |b: &Bench| {
        b.rig
            .state()
            .commands
            .iter()
            .filter(|c| *c == "l SWR")
            .count()
    };
    let before = asked(&bench);
    std::thread::sleep(Duration::from_millis(900));
    assert_eq!(asked(&bench), before);
}
