// SPDX-License-Identifier: MIT

//! The tracking lease (API 1.10) against a stand-in radio and rotator: only
//! the operator grants it, everything it stands on ends it, and it never
//! comes back.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use fathom_ipc::{
    open, ActivityNotice, Band, ConnectOptions, DialStep, PointStep, Session, StationLink,
    SuiteEvent, SuitePeer, TrackingEnd, TrackingGrant, TrackingRequest, TrackingStep,
};
use fathom_rig::rigctld::fake::FakeRigctld;
use fathom_rig::rotctld::fake::FakeRotctld;
use fathom_rig::{Backend, RigOptions};
use fathom_stationd::{start, Config, RotatorConfig, Running};

struct Shack {
    station: Running,
    radio: FakeRigctld,
    rotator: FakeRotctld,
}

const DOWN: u64 = 435_640_000;

fn shack(armed: bool) -> Shack {
    let radio = FakeRigctld::start();
    radio.state().frequency = 145_800_000;
    let rotator = FakeRotctld::start();
    let station = start(Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        panel: Some("127.0.0.1:0".parse().unwrap()),
        passive_rx: !armed,
        rig: RigOptions {
            passive_rx: !armed,
            backend: Backend::Rigctld { addr: radio.addr() },
        },
        rotator: Some(RotatorConfig {
            addr: rotator.addr(),
            limits: fathom_ipc::RotatorLimits::default(),
        }),
        ..Config::default()
    })
    .unwrap();
    let shack = Shack {
        station,
        radio,
        rotator,
    };
    // Both have answered once.
    until(|| {
        let got = page(&shack, "GET", "/status.json", "", "");
        got.contains(r#""answering":true"#) && got.contains(r#""rotator":{"#)
    });
    shack
}

fn until(mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < end, "it never happened");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn page(shack: &Shack, method: &str, path: &str, headers: &str, body: &str) -> String {
    let addr: SocketAddr = shack.station.panel_addr().unwrap();
    let mut stream = TcpStream::connect(addr).unwrap();
    let length = body.len();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Length: {length}\r\n{headers}\r\n{body}"
    )
    .unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    reply
}

fn click(shack: &Shack, what: &str, lease: u64) {
    let origin = format!(
        "Origin: http://{}\r\nContent-Type: application/json\r\n",
        shack.station.panel_addr().unwrap()
    );
    let body = format!(r#"{{"do":"{what}","lease":{lease}}}"#);
    let reply = page(shack, "POST", "/tracking", &origin, &body);
    assert!(reply.starts_with("HTTP/1.1 204"), "{reply}");
}

/// The number of the request on the panel.
fn waiting(shack: &Shack) -> u64 {
    let mut lease = 0;
    until(|| {
        let got = page(shack, "GET", "/status.json", "", "");
        let body = got.split_once("\r\n\r\n").unwrap().1;
        let status: serde_json::Value = serde_json::from_str(body).unwrap();
        lease = status["report"]["tracking"]["lease"].as_u64().unwrap_or(0);
        lease > 0
    });
    lease
}

fn join(shack: &Shack, client: &str) -> Session {
    match open(&ConnectOptions {
        addr: shack.station.addr(),
        peer: SuitePeer::FathomSatellite,
        version: "0.1.0".into(),
        client: client.into(),
        timeout: Duration::from_secs(2),
    })
    .unwrap()
    {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => panic!("{reason}"),
    }
}

fn hear<T>(session: &mut Session, mut want: impl FnMut(&SuiteEvent) -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        if let Some(event) = session.recv_timeout(Duration::from_millis(50)).unwrap() {
            if let Some(found) = want(&event) {
                return found;
            }
        }
    }
    panic!("the station did not say it");
}

fn ended(session: &mut Session) -> TrackingEnd {
    hear(session, |e| match e {
        SuiteEvent::TrackingEnd { end } => Some(end.clone()),
        _ => None,
    })
}

fn dial(session: &mut Session, hz: u64) {
    hear(session, |e| {
        matches!(e, SuiteEvent::RigState { snapshot } if snapshot.freq_hz == hz).then_some(())
    });
}

fn request() -> TrackingRequest {
    TrackingRequest {
        request_id: "pass-1".into(),
        target: "RS-44".into(),
        hold_ms: 60_000,
        receive: Some(Band {
            low_hz: DOWN - 40_000,
            high_hz: DOWN + 40_000,
        }),
        rotator: true,
        client: "somebody-else".into(),
    }
}

fn ask(session: &mut Session, request: TrackingRequest) {
    session
        .send(&SuiteEvent::TrackingRequest { request })
        .unwrap();
}

/// Ask, and let the operator allow it.
fn lend(shack: &Shack, session: &mut Session, request: TrackingRequest) -> TrackingGrant {
    ask(session, request);
    let lease = waiting(shack);
    click(shack, "allow", lease);
    let grant = hear(session, |e| match e {
        SuiteEvent::TrackingGrant { grant } => Some(grant.clone()),
        _ => None,
    });
    assert_eq!(grant.lease, lease);
    grant
}

fn tune(session: &mut Session, lease: u64, from_hz: u64, to_hz: u64) {
    let dial = Some(DialStep {
        from_hz,
        to_hz,
        mode: Some("USB".into()),
    });
    let step = TrackingStep {
        lease,
        dial,
        point: None,
    };
    session.send(&SuiteEvent::TrackingStep { step }).unwrap();
}

fn point(session: &mut Session, lease: u64, azimuth_deg: f64, elevation_deg: f64) {
    let step = TrackingStep {
        lease,
        dial: None,
        point: Some(PointStep {
            azimuth_deg,
            elevation_deg,
        }),
    };
    session.send(&SuiteEvent::TrackingStep { step }).unwrap();
}

#[test]
fn a_pass_is_followed_only_after_the_operator_allows_it() {
    let shack = shack(false);
    let mut app = join(&shack, "tracker");
    // Steps before an answer do nothing, whatever number they carry.
    ask(&mut app, request());
    let lease = waiting(&shack);
    let status = page(&shack, "GET", "/status.json", "", "");
    assert!(status.contains("\"tracker\"") && !status.contains("somebody-else"));
    tune(&mut app, lease, 145_800_000, DOWN);
    point(&mut app, lease, 90.0, 10.0);
    // A click about another request is not an answer to this one.
    click(&shack, "allow", lease + 1);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(shack.radio.state().frequency, 145_800_000);
    assert!(shack.rotator.state().commands.is_empty());

    click(&shack, "allow", lease);
    let grant = hear(&mut app, |e| match e {
        SuiteEvent::TrackingGrant { grant } => Some(grant.clone()),
        _ => None,
    });
    assert_eq!(grant.limits.unwrap().azimuth_deg, (0.0, 360.0));
    tune(&mut app, lease, 145_800_000, DOWN);
    dial(&mut app, DOWN);
    point(&mut app, lease, 90.0, 10.0);
    hear(&mut app, |e| {
        matches!(e, SuiteEvent::RotatorState { state } if state.azimuth_deg == 90.0).then_some(())
    });

    // The operator turns the dial. The next step finds it moved, leaves it
    // there and says where it is.
    shack.radio.state().frequency = DOWN + 5_000;
    tune(&mut app, lease, DOWN, DOWN - 100);
    dial(&mut app, DOWN + 5_000);
    assert_eq!(shack.radio.state().frequency, DOWN + 5_000);
    tune(&mut app, lease, DOWN + 5_000, DOWN + 4_900);
    dial(&mut app, DOWN + 4_900);

    // Another app sees none of this, and cannot use the number.
    let mut other = join(&shack, "tracker");
    tune(&mut other, lease, DOWN + 4_900, DOWN);
    ask(&mut other, request());
    assert!(ended(&mut other).reason.contains("another request"));
    assert_eq!(shack.radio.state().frequency, DOWN + 4_900);

    click(&shack, "stop", lease);
    let end = ended(&mut app);
    assert_eq!((end.lease, &*end.request_id), (Some(lease), "pass-1"));
    until(|| shack.rotator.state().commands.last().unwrap() == "S");
    // Over is over.
    tune(&mut app, lease, DOWN + 4_900, DOWN);
    point(&mut app, lease, 180.0, 10.0);
    click(&shack, "allow", lease);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(shack.radio.state().frequency, DOWN + 4_900);
    assert_eq!(shack.rotator.state().commands, ["P 90.00 10.00", "S"]);
    let commands = shack.radio.state().commands.clone();
    assert!(
        commands
            .iter()
            .all(|c| !c.starts_with(['T', 't', 'S', 'I'])),
        "nothing about transmitting: {commands:?}"
    );
}

#[test]
fn everything_it_stands_on_ends_it() {
    type Act = fn(&Shack, &mut Session, u64);
    let cases: [(Act, &str); 8] = [
        (|_, app, n| tune(app, n, DOWN, DOWN + 50_000), "outside"),
        (|_, app, n| point(app, n, 361.0, 10.0), "limits"),
        (|_, app, n| point(app, n, f64::MAX, 10.0), "limits"),
        (
            |shack, _, _| shack.radio.state().frequency = 7_030_000,
            "somewhere else",
        ),
        (
            |shack, _, _| {
                let mut logger = join(shack, "logger");
                let qsy = SuiteEvent::Qsy {
                    freq_hz: 14_025_000,
                    mode: None,
                    call: "K1ABC".into(),
                };
                logger.send(&qsy).unwrap();
                std::thread::sleep(Duration::from_millis(200));
            },
            "an app tuned",
        ),
        (
            |_, app, _| {
                let request_id = "pass-1".into();
                app.send(&SuiteEvent::TrackingRelease { request_id })
                    .unwrap();
            },
            "gave it back",
        ),
        (
            |shack, _, _| shack.radio.state().stall = true,
            "the radio is not answering",
        ),
        (
            |shack, app, n| {
                shack.rotator.state().stall = true;
                // Long enough for the position to go stale.
                for _ in 0..40 {
                    let step = TrackingStep {
                        lease: n,
                        ..TrackingStep::default()
                    };
                    app.send(&SuiteEvent::TrackingStep { step }).unwrap();
                    std::thread::sleep(Duration::from_millis(100));
                }
            },
            "rotator",
        ),
    ];
    std::thread::scope(|scope| {
        for (act, why) in cases {
            scope.spawn(move || {
                let shack = shack(false);
                let mut app = join(&shack, "tracker");
                let lease = lend(&shack, &mut app, request()).lease;
                tune(&mut app, lease, 145_800_000, DOWN);
                dial(&mut app, DOWN);
                point(&mut app, lease, 90.0, 10.0);
                until(|| !shack.rotator.state().commands.is_empty());
                act(&shack, &mut app, lease);
                let end = ended(&mut app);
                assert!(end.reason.contains(why), "{why}: {}", end.reason);
                assert_eq!(end.lease, Some(lease));
                until(|| shack.rotator.state().commands.last().unwrap() == "S");
                shack.radio.state().stall = false;
                shack.rotator.state().stall = false;
                std::thread::sleep(Duration::from_millis(700));
                assert!(
                    page(&shack, "GET", "/status.json", "", "").contains("\"report\"")
                        && !page(&shack, "GET", "/status.json", "", "").contains("\"tracking\""),
                    "it does not come back"
                );
            });
        }
    });
}

#[test]
fn a_lost_app_stops_the_rotator_and_a_new_one_starts_over() {
    let shack = shack(false);
    let mut app = join(&shack, "tracker");
    let lease = lend(&shack, &mut app, request()).lease;
    point(&mut app, lease, 200.0, 20.0);
    until(|| shack.rotator.state().commands.len() == 1);
    drop(app);
    until(|| shack.rotator.state().commands.last().unwrap() == "S");

    // The same client id gets nothing back.
    let mut app = join(&shack, "tracker");
    point(&mut app, lease, 210.0, 20.0);
    ask(&mut app, request());
    let next = waiting(&shack);
    assert!(next > lease);
    click(&shack, "refuse", next);
    let end = ended(&mut app);
    assert_eq!((end.lease, &*end.reason), (None, "the operator said no"));
    assert_eq!(shack.rotator.state().commands.len(), 2);

    // Stopping the station stops the antenna.
    let lease = lend(&shack, &mut app, request()).lease;
    point(&mut app, lease, 210.0, 20.0);
    until(|| shack.rotator.state().commands.len() == 3);
    let Shack {
        station, rotator, ..
    } = shack;
    drop(station);
    assert_eq!(rotator.state().commands.last().unwrap(), "S");
}

#[test]
fn the_dial_stands_still_while_the_transmitter_is_keyed() {
    let shack = shack(true);
    let mut app = join(&shack, "tracker");
    let lease = lend(&shack, &mut app, request()).lease;
    tune(&mut app, lease, 145_800_000, DOWN);
    dial(&mut app, DOWN);
    let mut keyer = join(&shack, "keyer");
    keyer
        .send(&SuiteEvent::PttRequest {
            client: "keyer".into(),
            hold_ms: 5_000,
        })
        .unwrap();
    let ptt = hear(&mut keyer, |e| match e {
        SuiteEvent::PttGrant { lease, .. } => Some(*lease),
        _ => None,
    });
    let client = || "keyer".to_string();
    keyer
        .send(&SuiteEvent::PttKey {
            client: client(),
            lease: ptt,
        })
        .unwrap();
    until(|| shack.radio.state().ptt);
    tune(&mut app, lease, DOWN, DOWN - 200);
    point(&mut app, lease, 90.0, 10.0);
    until(|| !shack.rotator.state().commands.is_empty());
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(shack.radio.state().frequency, DOWN);
    keyer
        .send(&SuiteEvent::PttRelease {
            client: client(),
            lease: ptt,
        })
        .unwrap();
    until(|| !shack.radio.state().ptt);
    std::thread::sleep(Duration::from_millis(50));
    tune(&mut app, lease, DOWN, DOWN - 200);
    dial(&mut app, DOWN - 200);
}

#[test]
fn a_request_the_station_cannot_serve_is_refused_at_once() {
    let bare = |panel: bool| {
        start(Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            panel: panel.then(|| "127.0.0.1:0".parse().unwrap()),
            ..Config::default()
        })
        .unwrap()
    };
    for (panel, change, why) in [
        (false, None, "--panel"),
        (true, None, "the radio is not answering"),
        (true, Some(true), "no rotator"),
        (true, Some(false), "asks for nothing"),
    ] {
        let station = bare(panel);
        let StationLink::Live(mut app) = open(&ConnectOptions {
            addr: station.addr(),
            peer: SuitePeer::FathomSatellite,
            version: "0.1.0".into(),
            client: "tracker".into(),
            timeout: Duration::from_secs(2),
        })
        .unwrap() else {
            panic!("no station");
        };
        let mut wanted = request();
        if let Some(rotator) = change {
            (wanted.receive, wanted.rotator) = (None, rotator);
        }
        ask(&mut app, wanted);
        let end = ended(&mut app);
        assert!(end.reason.contains(why), "{}", end.reason);
        assert_eq!(end.lease, None);
    }
}

#[test]
fn an_answer_must_come_from_the_panel_itself() {
    let shack = shack(false);
    let mut app = join(&shack, "tracker");
    ask(&mut app, request());
    let lease = waiting(&shack);
    let addr = shack.station.panel_addr().unwrap();
    let own = format!("Origin: http://{addr}\r\n");
    let json = "Content-Type: application/json\r\n";
    let yes = format!(r#"{{"do":"allow","lease":{lease}}}"#);
    for (headers, body, status) in [
        (json.to_string(), &*yes, 403),
        (format!("Origin: http://panel.example\r\n{json}"), &yes, 403),
        (format!("Origin: null\r\n{json}"), &yes, 403),
        (format!("{own}Content-Type: text/plain\r\n"), &yes, 403),
        (format!("{own}{json}"), "{}", 400),
        (format!("{own}{json}"), &yes[..5], 400),
    ] {
        let reply = page(&shack, "POST", "/tracking", &headers, body);
        assert!(reply.starts_with(&format!("HTTP/1.1 {status}")), "{reply}");
    }
    std::thread::sleep(Duration::from_millis(200));
    tune(&mut app, lease, 145_800_000, DOWN);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(shack.radio.state().frequency, 145_800_000);
}

#[test]
fn activity_is_relayed_and_checked() {
    let shack = shack(false);
    let mut digital = join(&shack, "digital");
    let mut logger = join(&shack, "logger");
    let notice = ActivityNotice {
        event_id: "t1".into(),
        kind: "transfer".into(),
        state: "verified".into(),
        text: "File received".into(),
        call: "K1ABC".into(),
        utc_ms: 1_797_782_400_000,
        freq_hz: None,
        source: "fathomdigital".into(),
    };
    let mut bad = notice.clone();
    bad.text = "a\nb".into();
    for activity in [bad, notice.clone()] {
        digital.send(&SuiteEvent::Activity { activity }).unwrap();
    }
    let got = hear(&mut logger, |e| match e {
        SuiteEvent::Activity { activity } => Some(activity.clone()),
        _ => None,
    });
    assert_eq!(got, notice);
    hear(&mut digital, |e| {
        matches!(e, SuiteEvent::Fault { text } if text.contains("control character")).then_some(())
    });
}
