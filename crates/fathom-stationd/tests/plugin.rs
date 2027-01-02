// SPDX-License-Identifier: GPL-2.0-or-later

//! A plugin (API 1.23) may listen, report and ask the operator. It never
//! keys, tunes or writes a contact, and it cannot speak in an app's name.
//! The sample in `examples/plugin` works with a real station, and says what
//! is wrong with one it cannot use.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use fathom_ipc::{
    encode_frame, open, ActivityNotice, ApiVersion, ConnectOptions, MapNotice, QsoNotice,
    RigSnapshot, Session, SpotNotice, StationLink, SuiteEvent, SuitePeer,
};
use fathom_rig::ptt::{FakePtt, Ptt};
use fathom_rig::rigctld::fake::FakeRigctld;
use fathom_rig::{Backend, RigOptions};
use fathom_stationd::{start_with, Config};

fn connect(addr: SocketAddr, peer: SuitePeer, client: &str) -> Session {
    match open(&ConnectOptions {
        addr,
        peer,
        version: "0.1.0".into(),
        client: client.into(),
        timeout: Duration::from_secs(2),
    })
    .unwrap()
    {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => panic!("station did not answer: {reason}"),
    }
}

fn next<T>(session: &mut Session, pick: impl Fn(SuiteEvent) -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(3);
    loop {
        assert!(Instant::now() < end, "it never came");
        let got = session.recv_timeout(Duration::from_millis(50)).unwrap();
        if let Some(found) = got.and_then(&pick) {
            return found;
        }
    }
}

fn point(source: &str) -> SuiteEvent {
    SuiteEvent::MapObservation {
        observation: MapNotice {
            event_id: "p1".into(),
            layer: "notes".into(),
            label: "Club".into(),
            source: source.into(),
            locator: "FN31".into(),
            ..MapNotice::default()
        },
    }
}

#[test]
fn a_plugin_reports_under_its_own_name_and_controls_nothing() {
    let rig = FakeRigctld::start();
    let ptt = FakePtt::new();
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        passive_rx: false,
        rig: RigOptions {
            passive_rx: false,
            backend: Backend::Rigctld { addr: rig.addr() },
        },
        ..Config::default()
    };
    let station = start_with(config, Some(Box::new(ptt.clone()) as Box<dyn Ptt>)).unwrap();
    let mut app = connect(station.addr(), SuitePeer::FathomLogger, "logger");
    let mut plugin = connect(station.addr(), SuitePeer::Plugin, "Dial \u{7}Note");
    let snapshot = next(&mut plugin, |e| match e {
        SuiteEvent::RigState { snapshot } if snapshot.freq_hz > 0 => Some(snapshot),
        _ => None,
    });

    let client = || "dial-note".to_string();
    for refused in [
        SuiteEvent::PttRequest {
            client: client(),
            hold_ms: 1_000,
        },
        SuiteEvent::PttKey {
            client: client(),
            lease: 1,
        },
        SuiteEvent::SetDial {
            freq_hz: 14_000_000,
            mode: None,
            passband_hz: None,
        },
        SuiteEvent::Qsy {
            freq_hz: 14_000_000,
            mode: None,
            call: "K1ABC".into(),
        },
        SuiteEvent::SetSplit {
            enabled: true,
            tx_freq_hz: None,
        },
        SuiteEvent::RigState {
            snapshot: snapshot.clone(),
        },
        SuiteEvent::QsoLogged {
            qso: QsoNotice {
                call: "K1ABC".into(),
                freq_hz: 7_030_000,
                mode: "CW".into(),
                grid: String::new(),
                time_on: "2026-12-20T18:00:00Z".into(),
                rst_sent: "599".into(),
                rst_rcvd: "599".into(),
                adif: String::new(),
                event_id: "q1".into(),
                utc_ms: None,
            },
        },
        SuiteEvent::ClearDecodes { window: 0 },
    ] {
        plugin.send(&refused).unwrap();
        let text = next(&mut plugin, |e| match e {
            SuiteEvent::Fault { text } => Some(text),
            _ => None,
        });
        assert!(text.contains("docs/plugins.md"), "{text}");
    }
    // An app is asked for its lease, and is not refused by its name.
    assert!(SuitePeer::FathomCw.may_send(&SuiteEvent::PttRequest {
        client: client(),
        hold_ms: 1,
    }));

    plugin.send(&point("fathomsatellite")).unwrap();
    plugin
        .send(&SuiteEvent::Activity {
            activity: ActivityNotice {
                event_id: "a1".into(),
                kind: "note".into(),
                state: "started".into(),
                text: "Watching the dial".into(),
                call: String::new(),
                utc_ms: 1_797_782_400_000,
                freq_hz: None,
                source: "fathomlogger".into(),
            },
        })
        .unwrap();
    plugin
        .send(&SuiteEvent::Spot {
            spot: SpotNotice {
                call: "K1ABC".into(),
                freq_hz: 7_030_000,
                mode: "CW".into(),
                snr: 3,
                grid: String::new(),
                comment: String::new(),
                peer: SuitePeer::FathomCw,
                event_id: "s1".into(),
                utc_ms: None,
            },
        })
        .unwrap();
    // In the order they were sent, and nothing that was refused before them.
    let mut heard = Vec::new();
    while heard.len() < 3 {
        heard.push(next(&mut app, |e| match e {
            SuiteEvent::MapObservation { observation } => Some(observation.source),
            SuiteEvent::Activity { activity } => Some(activity.source),
            SuiteEvent::Spot { spot } => Some(spot.peer.as_str().to_string()),
            SuiteEvent::QsoLogged { .. }
            | SuiteEvent::Qsy { .. }
            | SuiteEvent::ClearDecodes { .. } => Some("refused".into()),
            _ => None,
        }));
    }
    assert_eq!(heard, ["plugin_dial_note", "plugin_dial_note", "plugin"]);
    assert!(!ptt.is_keyed());
    let now = app.report(Duration::from_secs(2)).unwrap();
    assert_eq!(now.rig.freq_hz, snapshot.freq_hz);
    assert_eq!(now.rig.split, snapshot.split);
    assert!(now.lease.is_none());
}

/// The sample, run as its guide says. Python 3 is needed to build a plugin
/// this way, so its absence fails the test rather than skipping it.
#[cfg(unix)]
fn sample(port: u16, seconds: &str) -> Child {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugin");
    Command::new("python3")
        .arg("-B")
        .arg(folder.join("dial_note.py"))
        .args(["--port", &port.to_string(), "--seconds", seconds])
        .args(["--place", "FN31", "Club station"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("python3")
}

#[cfg(unix)]
fn text(out: &Output) -> (String, String, Option<i32>) {
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code(),
    )
}

#[cfg(unix)]
#[test]
fn the_sample_works_with_a_real_station() {
    let rig = FakeRigctld::start();
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        passive_rx: true,
        rig: RigOptions {
            passive_rx: true,
            backend: Backend::Rigctld { addr: rig.addr() },
        },
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    let mut app = connect(station.addr(), SuitePeer::FathomLogger, "logger");
    let child = sample(station.addr().port(), "3");
    let seen = next(&mut app, |e| match e {
        SuiteEvent::MapObservation { observation } => Some(observation),
        _ => None,
    });
    assert_eq!(seen.source, "plugin_dial_note");
    assert_eq!(seen.locator, "FN31");
    app.send(&SuiteEvent::SetDial {
        freq_hz: 7_030_000,
        mode: Some("CW".into()),
        passband_hz: None,
    })
    .unwrap();
    let (said, wrong, code) = text(&child.wait_with_output().unwrap());
    assert_eq!((wrong.as_str(), code), ("", Some(0)), "{said}");
    assert!(
        said.starts_with(&format!("station API {}", ApiVersion::CURRENT)),
        "{said}"
    );
    assert!(said.contains("7.030000 MHz CW"), "{said}");
}

/// A station that reads one hello and answers with these bytes.
#[cfg(unix)]
fn stand_in(answer: Vec<u8>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut hello = [0; 1_024];
        let _ = stream.read(&mut hello);
        // In two parts, as a network may deliver it.
        let (one, two) = answer.split_at(answer.len() / 2);
        let _ = stream.write_all(one);
        thread::sleep(Duration::from_millis(30));
        let _ = stream.write_all(two);
        thread::sleep(Duration::from_millis(300));
    });
    port
}

#[cfg(unix)]
#[test]
fn the_sample_meets_other_api_versions() {
    let welcome = |major, minor| {
        encode_frame(&SuiteEvent::Welcome {
            version: "9".into(),
            api: Some(ApiVersion::new(major, minor)),
        })
        .unwrap()
    };
    // A later one of the same major version, with an event nobody knows yet.
    let mut later = welcome(1, 99);
    let body = br#"{"type":"from_the_future","x":1}"#;
    later.extend(b"FIPC\x01\x00");
    later.extend(u32::try_from(body.len()).unwrap().to_be_bytes());
    later.extend(body);
    later.extend(
        encode_frame(&SuiteEvent::RigState {
            snapshot: RigSnapshot {
                owner: SuitePeer::Station,
                freq_hz: 14_074_000,
                mode: "USB".into(),
                radio: String::new(),
                split: false,
                tx_freq_hz: 0,
                passband_hz: 0,
                cw_pitch_hz: None,
            },
        })
        .unwrap(),
    );
    let out = sample(stand_in(later), "0.25").wait_with_output().unwrap();
    let (said, wrong, _) = text(&out);
    assert_eq!(said, "station API 1.99\n14.074000 MHz USB\n", "{wrong}");

    let refused = |answer: Vec<u8>| {
        let out = sample(stand_in(answer), "5").wait_with_output().unwrap();
        let (said, wrong, code) = text(&out);
        assert_eq!((said.as_str(), code), ("", Some(1)));
        wrong
    };
    // Another major version, one that turns it away, and one from before
    // plugins, which hangs up on a name it does not know.
    assert!(refused(welcome(2, 0)).contains("speaks API 2.0"));
    let fault = encode_frame(&SuiteEvent::Fault {
        text: "too many clients".into(),
    });
    assert!(refused(fault.unwrap()).contains("too many clients"));
    assert!(refused(Vec::new()).contains("need station API 1.23"));
}
