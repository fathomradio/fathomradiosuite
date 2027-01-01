// SPDX-License-Identifier: GPL-2.0-or-later

//! The tracking lease (API 1.10) against a stand-in radio and rotator: only
//! the operator grants it, everything it stands on ends it, and it never
//! comes back.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use fathom_ipc::{
    open, ActivityNotice, Band, ConnectOptions, DecoderWanted, DialStep, PointRequest, PointStep,
    Session, StationLink, SuiteEvent, SuitePeer, TrackingEnd, TrackingGrant, TrackingRequest,
    TrackingStep, UplinkStep,
};
use fathom_rig::pstrotator::fake::FakePstRotator;
use fathom_rig::rigctld::fake::FakeRigctld;
use fathom_rig::rotctld::fake::FakeRotctld;
use fathom_rig::{Backend, RigOptions};
use fathom_stationd::{start, Config, RotatorConfig, RotatorLink, Running};

struct Shack {
    station: Running,
    radio: FakeRigctld,
    rotator: FakeRotctld,
}

const DOWN: u64 = 435_640_000;

fn shack(armed: bool) -> Shack {
    let rotator = FakeRotctld::start();
    let link = RotatorLink::Rotctld(rotator.addr());
    shack_with(armed, rotator, link)
}

fn shack_with(armed: bool, rotator: FakeRotctld, link: RotatorLink) -> Shack {
    let radio = FakeRigctld::start();
    radio.state().frequency = 145_800_000;
    let station = start(Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        panel: Some("127.0.0.1:0".parse().unwrap()),
        passive_rx: !armed,
        rig: RigOptions {
            passive_rx: !armed,
            backend: Backend::Rigctld { addr: radio.addr() },
        },
        rotator: Some(RotatorConfig {
            link,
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
        uplink: None,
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
        ..TrackingStep::default()
    };
    session.send(&SuiteEvent::TrackingStep { step }).unwrap();
}

fn point(session: &mut Session, lease: u64, azimuth_deg: f64, elevation_deg: f64) {
    let step = TrackingStep {
        lease,
        point: Some(PointStep {
            azimuth_deg,
            elevation_deg,
        }),
        ..TrackingStep::default()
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
    // A poll can say so while the step before is still on its way, and a step
    // that comes then is skipped. An app sends the next one, as here.
    until(|| {
        tune(&mut app, lease, DOWN + 5_000, DOWN + 4_900);
        shack.radio.state().frequency == DOWN + 4_900
    });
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
fn pstrotator_turns_under_a_lease_and_stops_with_it() {
    let program = FakePstRotator::start();
    program.state().position = (190.0, Some(10.0));
    let link = RotatorLink::PstRotator(program.addr());
    let shack = shack_with(false, FakeRotctld::start(), link);
    let mut app = join(&shack, "tracker");
    assert!(program.state().commands.is_empty());
    let lease = lend(&shack, &mut app, request()).lease;
    point(&mut app, lease, 200.4, 20.0);
    until(|| program.state().commands.len() == 1);
    drop(app);
    until(|| program.state().commands.len() == 2);
    assert_eq!(
        program.state().commands,
        [
            "<PST><TRACK>0</TRACK><AZIMUTH>200</AZIMUTH><ELEVATION>20</ELEVATION></PST>",
            "<PST><STOP>1</STOP></PST>"
        ]
    );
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

#[test]
fn a_wanted_decoder_is_relayed_and_checked() {
    let shack = shack(false);
    let mut satellite = join(&shack, "satellite");
    let mut digital = join(&shack, "digital");
    let wanted = DecoderWanted {
        event_id: "p1".into(),
        mode: "packet-1200".into(),
        target: "TEST-1".into(),
        on: true,
        source: "fathomsatellite".into(),
    };
    let mut bad = wanted.clone();
    bad.mode = "Packet 1200".into();
    for wanted in [bad, wanted.clone()] {
        satellite
            .send(&SuiteEvent::DecoderWanted { wanted })
            .unwrap();
    }
    let got = hear(&mut digital, |e| match e {
        SuiteEvent::DecoderWanted { wanted } => Some(wanted.clone()),
        _ => None,
    });
    assert_eq!(got, wanted);
    hear(&mut satellite, |e| {
        matches!(e, SuiteEvent::Fault { text } if text.contains("lowercase")).then_some(())
    });
}

const UP: u64 = 145_960_000;

/// A pass with an uplink and without the rotator.
fn duplex() -> TrackingRequest {
    TrackingRequest {
        rotator: false,
        uplink: Some(Band {
            low_hz: UP - 40_000,
            high_hz: UP + 40_000,
        }),
        ..request()
    }
}

fn uplink(session: &mut Session, lease: u64, from_hz: Option<u64>, to_hz: u64, tone: Option<u32>) {
    let step = TrackingStep {
        lease,
        uplink: Some(UplinkStep {
            from_hz,
            to_hz,
            mode: Some("LSB".into()),
            tone_dhz: tone,
        }),
        ..TrackingStep::default()
    };
    session.send(&SuiteEvent::TrackingStep { step }).unwrap();
}

fn transmits_on(session: &mut Session, hz: u64) {
    hear(session, |e| {
        matches!(e, SuiteEvent::RigState { snapshot } if snapshot.split && snapshot.tx_freq_hz == hz)
            .then_some(())
    });
}

/// The transmit side before a lease: another satellite's, with a tone off.
fn before(shack: &Shack) {
    let mut radio = shack.radio.state();
    radio.frequency = DOWN;
    radio.tx_frequency = 146_520_000;
    radio.tx_mode = "FM".into();
    radio.tones = [(1000, true), (885, false)];
}

fn put_back(shack: &Shack) -> bool {
    let radio = shack.radio.state();
    !radio.split
        && !radio.on_b
        && radio.tx_frequency == 146_520_000
        && radio.tx_mode == "FM"
        && radio.tones == [(1000, true), (885, false)]
}

#[test]
fn an_uplink_is_set_only_when_allowed_and_put_back_at_the_end() {
    let shack = shack(true);
    before(&shack);
    std::thread::sleep(Duration::from_millis(700));
    let mut app = join(&shack, "tracker");
    // Without an uplink in the request, a step for one ends the lease.
    let mut plain = request();
    plain.rotator = false;
    let lease = lend(&shack, &mut app, plain).lease;
    uplink(&mut app, lease, None, UP, None);
    assert!(ended(&mut app).reason.contains("uplink outside"));

    let grant = lend(&shack, &mut app, duplex());
    assert_eq!(grant.uplink, duplex().uplink);
    let lease = grant.lease;
    let status = page(&shack, "GET", "/status.json", "", "");
    assert!(
        status.contains(r#""uplink":{"low_hz":145920000"#),
        "{status}"
    );
    uplink(&mut app, lease, None, UP, Some(670));
    transmits_on(&mut app, UP);
    {
        let radio = shack.radio.state();
        assert_eq!(radio.tx_mode, "LSB");
        assert_eq!(radio.tones, [(1000, true), (670, true)], "only the uplink");
        assert!(radio.split && !radio.on_b && radio.frequency == DOWN);
    }
    // The next one follows, and sets neither the tone nor the mode again.
    let sent = shack.radio.state().commands.len();
    uplink(&mut app, lease, Some(UP), UP - 300, Some(670));
    transmits_on(&mut app, UP - 300);
    assert!(shack.radio.state().commands[sent..]
        .iter()
        .all(|c| !c.starts_with(['V', 'C', 'X', 'S'])));
    // The operator turns the transmit dial: it stays, and the app hears it.
    shack.radio.state().tx_frequency = UP + 2_000;
    uplink(&mut app, lease, Some(UP - 300), UP - 400, Some(670));
    transmits_on(&mut app, UP + 2_000);
    assert_eq!(shack.radio.state().tx_frequency, UP + 2_000);
    // The dial moved too, so nothing is set from an old one.
    shack.radio.state().frequency = DOWN + 5_000;
    let step = TrackingStep {
        lease,
        dial: Some(DialStep {
            from_hz: DOWN,
            to_hz: DOWN - 50,
            mode: None,
        }),
        uplink: Some(UplinkStep {
            from_hz: Some(UP + 2_000),
            to_hz: UP,
            ..UplinkStep::default()
        }),
        ..TrackingStep::default()
    };
    app.send(&SuiteEvent::TrackingStep { step }).unwrap();
    dial(&mut app, DOWN + 5_000);
    assert_eq!(shack.radio.state().tx_frequency, UP + 2_000);

    app.send(&SuiteEvent::TrackingRelease {
        request_id: "pass-1".into(),
    })
    .unwrap();
    until(|| put_back(&shack));
    hear(&mut app, |e| {
        matches!(e, SuiteEvent::RigState { snapshot } if !snapshot.split).then_some(())
    });
    // Over is over.
    uplink(&mut app, lease, None, UP, None);
    std::thread::sleep(Duration::from_millis(200));
    assert!(put_back(&shack));
    let commands = shack.radio.state().commands.clone();
    assert!(
        commands.iter().all(|c| !c.starts_with('T') || c == "T 0"),
        "never keyed"
    );
}

#[test]
fn nothing_about_the_uplink_changes_while_the_radio_transmits() {
    let shack = shack(true);
    before(&shack);
    std::thread::sleep(Duration::from_millis(700));
    let mut app = join(&shack, "tracker");
    let lease = lend(&shack, &mut app, duplex()).lease;
    let changes = |shack: &Shack| {
        let commands = shack.radio.state().commands.clone();
        commands
            .iter()
            .filter(|c| c.starts_with(['S', 'I', 'X', 'V', 'C', 'U']))
            // `U ?` asks for a list.
            .filter(|c| !c.ends_with('?'))
            .count()
    };
    // Keyed by hand, which only the radio can tell.
    shack.radio.state().hand_keyed = true;
    uplink(&mut app, lease, None, UP, Some(670));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(changes(&shack), 0);
    shack.radio.state().hand_keyed = false;
    uplink(&mut app, lease, None, UP, Some(670));
    transmits_on(&mut app, UP);
    // The operator stops it in the middle of an over.
    shack.radio.state().hand_keyed = true;
    let set = changes(&shack);
    click(&shack, "stop", lease);
    assert_eq!(ended(&mut app).lease, Some(lease));
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(changes(&shack), set);
    // Until then the uplink is not lent again.
    ask(&mut app, duplex());
    assert!(ended(&mut app).reason.contains("still being put back"));
    shack.radio.state().hand_keyed = false;
    until(|| put_back(&shack));
}

#[test]
fn a_key_pressed_at_the_radio_is_told_while_something_is_lent() {
    let asked = |shack: &Shack| {
        let state = shack.radio.state();
        state.commands.iter().filter(|c| *c == "t").count()
    };
    let keyed = |event: &SuiteEvent| match event {
        SuiteEvent::RadioKeyed { on } => Some(*on),
        _ => None,
    };
    let shack = shack(true);
    let mut app = join(&shack, "satellite");
    // Two polls and more, with nothing lent.
    std::thread::sleep(Duration::from_millis(1_200));
    assert_eq!(asked(&shack), 0);
    let grant = lend(&shack, &mut app, request());
    until(|| asked(&shack) > 1);
    shack.radio.state().hand_keyed = true;
    assert!(hear(&mut app, keyed));
    shack.radio.state().hand_keyed = false;
    assert!(!hear(&mut app, keyed));
    shack.radio.state().hand_keyed = true;
    assert!(hear(&mut app, keyed));
    // Nobody knows after the lease, so it does not stay on.
    click(&shack, "stop", grant.lease);
    let mut last = true;
    hear(&mut app, |event| {
        last = keyed(event).unwrap_or(last);
        matches!(event, SuiteEvent::TrackingEnd { .. }).then_some(())
    });
    assert!(!last);
    std::thread::sleep(Duration::from_millis(100));
    let before = asked(&shack);
    std::thread::sleep(Duration::from_millis(1_200));
    assert_eq!(asked(&shack), before);
}

#[test]
fn a_passive_station_never_asks_whether_the_radio_transmits() {
    let shack = shack(false);
    let mut app = join(&shack, "satellite");
    lend(&shack, &mut app, request());
    shack.radio.state().hand_keyed = true;
    std::thread::sleep(Duration::from_millis(1_200));
    assert!(!shack.radio.state().commands.iter().any(|c| c == "t"));
}

#[test]
fn a_lost_app_and_a_stopping_station_put_the_uplink_back() {
    for lose_app in [true, false] {
        let shack = shack(true);
        before(&shack);
        std::thread::sleep(Duration::from_millis(700));
        let mut app = join(&shack, "tracker");
        let lease = lend(&shack, &mut app, duplex()).lease;
        uplink(&mut app, lease, None, UP, Some(670));
        transmits_on(&mut app, UP);
        if lose_app {
            drop(app);
            until(|| put_back(&shack));
        } else {
            let Shack {
                station,
                radio,
                rotator,
            } = shack;
            drop(station);
            let radio = radio.state();
            assert!(!radio.split && radio.tx_frequency == 146_520_000);
            drop(rotator);
        }
    }
}

#[test]
fn an_uplink_needs_a_station_that_may_transmit() {
    let shack = shack(false);
    let mut app = join(&shack, "tracker");
    ask(&mut app, duplex());
    assert!(ended(&mut app).reason.contains("only receives"));
    for (receive, up, why) in [
        (None, duplex().uplink, "beside its uplink"),
        (
            duplex().receive,
            Some(Band {
                low_hz: 1,
                high_hz: 2_000_000,
            }),
            "at most 1 MHz",
        ),
    ] {
        let wanted = TrackingRequest {
            receive,
            uplink: up,
            ..request()
        };
        assert!(wanted.problem().unwrap().contains(why));
    }
    assert!(!shack
        .radio
        .state()
        .commands
        .iter()
        .any(|c| c == "t" || c == "s"));
}

/// The same against Hamlib itself, with its dummy radio. Nothing is on the
/// air. `cargo test -p fathom-stationd --test tracking -- --ignored`
#[test]
#[ignore = "needs rigctld on this computer"]
fn hamlibs_own_dummy_radio_takes_an_uplink_and_has_its_own_back() {
    struct Dummy(std::process::Child);
    impl Drop for Dummy {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let _dummy = Dummy(
        std::process::Command::new("rigctld")
            .args(["-m", "1", "-P", "RIG", "-T", "127.0.0.1", "-t"])
            .arg(port.to_string())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    until(|| fathom_rig::rigctld::answers(addr));
    let mut radio = fathom_rig::rigctld::Client::connect(addr).unwrap();
    radio.set_frequency(DOWN).unwrap();
    let mut state = || {
        ["s", "f", "v", "c", "u TONE"].map(|c| {
            let lines = if c == "s" { 2 } else { 1 };
            let said = radio.command(c, lines).unwrap().join(" ");
            // Hamlib calls the same VFO `Main` once split has been used.
            // With split off the dummy reports None initially and the
            // receive VFO after release. Still check the active VFO via v.
            if c == "s" && said == "0 None" {
                "0 VFOA".to_string()
            } else {
                said.replace("Main", "VFOA")
            }
        })
    };
    let before = state();
    let station = start(Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        panel: Some("127.0.0.1:0".parse().unwrap()),
        passive_rx: false,
        rig: RigOptions {
            passive_rx: false,
            backend: Backend::Rigctld { addr },
        },
        ..Config::default()
    })
    .unwrap();
    // Only the station of this one is used.
    let shack = Shack {
        station,
        radio: FakeRigctld::start(),
        rotator: FakeRotctld::start(),
    };
    until(|| page(&shack, "GET", "/status.json", "", "").contains(r#""answering":true"#));
    let mut app = join(&shack, "tracker");
    let lease = lend(&shack, &mut app, duplex()).lease;
    uplink(&mut app, lease, None, UP, Some(670));
    transmits_on(&mut app, UP);
    uplink(&mut app, lease, Some(UP), UP - 300, Some(670));
    transmits_on(&mut app, UP - 300);
    let during = state();
    assert!(during[0].starts_with('1'), "{during:?}");
    assert_eq!(during[1..], before[1..], "the receiving VFO is untouched");
    app.send(&SuiteEvent::TrackingRelease {
        request_id: "pass-1".into(),
    })
    .unwrap();
    until(|| state() == before);
}

/// Ask to point the antenna, and wait until the panel shows it.
fn aim(shack: &Shack, app: &mut Session, id: &str, azimuth_deg: f64) -> serde_json::Value {
    let before = pointing(shack)["id"].as_u64();
    let request = PointRequest {
        request_id: id.into(),
        target: "K1ABC".into(),
        azimuth_deg,
        ..PointRequest::default()
    };
    app.send(&SuiteEvent::PointRequest { request }).unwrap();
    until(|| !matches!(pointing(shack)["id"].as_u64(), id if id == before || id.is_none()));
    pointing(shack)
}

fn pointing(shack: &Shack) -> serde_json::Value {
    let got = page(shack, "GET", "/status.json", "", "");
    let body = got.split_once("\r\n\r\n").unwrap().1;
    let status: serde_json::Value = serde_json::from_str(body).unwrap();
    status["report"]["pointing"].clone()
}

fn press(shack: &Shack, what: &str, id: &serde_json::Value) {
    let origin = format!(
        "Origin: http://{}\r\nContent-Type: application/json\r\n",
        shack.station.panel_addr().unwrap()
    );
    let body = format!(r#"{{"do":"{what}","id":{id}}}"#);
    let reply = page(shack, "POST", "/point", &origin, &body);
    assert!(reply.starts_with("HTTP/1.1 204"), "{reply}");
}

#[test]
fn a_pointing_request_turns_the_antenna_once_and_only_after_the_press() {
    let shack = shack(false);
    let mut app = join(&shack, "map");
    let shown = aim(&shack, &mut app, "p1", 90.0);
    assert_eq!(shown["client"], "map");
    assert_eq!(shown["to"]["azimuth_deg"], 90.0);
    // Shown, and nothing more. A page from elsewhere cannot answer.
    let foreign = "Origin: http://example.com\r\nContent-Type: application/json\r\n";
    let body = format!(r#"{{"do":"turn","id":{}}}"#, shown["id"]);
    assert!(page(&shack, "POST", "/point", foreign, &body).starts_with("HTTP/1.1 403"));
    std::thread::sleep(Duration::from_millis(700));
    assert!(shack.rotator.state().commands.is_empty());

    press(&shack, "turn", &shown["id"]);
    until(|| pointing(&shack)["over"] == true);
    assert_eq!(pointing(&shack)["note"], "The antenna is there");
    assert_eq!(shack.rotator.state().commands[0], "P 90.00 0.00");
    // The same press again does nothing.
    let sent = shack.rotator.state().commands.len();
    press(&shack, "turn", &shown["id"]);
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(shack.rotator.state().commands.len(), sent);

    // Ignored.
    let shown = aim(&shack, &mut app, "p2", 180.0);
    press(&shack, "ignore", &shown["id"]);
    until(|| pointing(&shack).is_null());
    assert_eq!(shack.rotator.state().commands.len(), sent);
}

#[test]
fn a_turn_stops_on_the_press_on_a_lost_rotator_and_for_a_lease() {
    let shack = shack(false);
    shack.rotator.state().stuck = true;
    let mut app = join(&shack, "map");
    let turning = |app: &mut Session, id: &str| {
        let shown = aim(&shack, app, id, 90.0);
        press(&shack, "turn", &shown["id"]);
        until(|| pointing(&shack)["turning"] == true);
        until(|| {
            shack
                .rotator
                .state()
                .commands
                .last()
                .is_some_and(|c| c.starts_with("P 90"))
        });
        shown["id"].clone()
    };
    let stopped = || {
        until(|| {
            shack
                .rotator
                .state()
                .commands
                .last()
                .is_some_and(|c| c == "S")
        })
    };
    let id = turning(&mut app, "p1");
    press(&shack, "stop", &id);
    stopped();
    assert_eq!(pointing(&shack)["note"], "You stopped it");

    // The stop of the whole station, from any app.
    turning(&mut app, "p1b");
    let stop = SuiteEvent::StationStop {
        client: String::new(),
        by: "Phone".into(),
    };
    app.send(&stop).unwrap();
    stopped();
    until(|| pointing(&shack)["turning"] != true);

    // An app cannot take the rotator while the operator turns it.
    turning(&mut app, "p2");
    let only = TrackingRequest {
        receive: None,
        ..request()
    };
    ask(&mut app, only);
    assert!(ended(&mut app).reason.contains("the operator is turning"));

    shack.rotator.state().stall = true;
    until_long(|| pointing(&shack)["over"] == true);
    shack.rotator.state().stall = false;
    stopped();
}

/// A silent rotator is given a few seconds.
fn until_long(mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < end, "it never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A GS-232B controller behind a local bridge. It gets there at once.
fn gs232() -> (SocketAddr, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = std::sync::Arc::clone(&told);
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut out = stream.try_clone().unwrap();
        let mut at = "AZ=010  EL=000".to_string();
        for command in std::io::BufRead::split(std::io::BufReader::new(stream), b'\r') {
            let Ok(command) = command.map(|c| String::from_utf8(c).unwrap()) else {
                return;
            };
            if command == "C2" {
                out.write_all(format!("{at}\r\n").as_bytes()).unwrap();
                continue;
            }
            if let Some((az, el)) = command.strip_prefix('W').and_then(|w| w.split_once(' ')) {
                at = format!("AZ={az}  EL={el}");
            }
            kept.lock().unwrap().push(command);
        }
    });
    (addr, told)
}

#[test]
fn a_controller_on_the_stations_own_port_turns_after_the_press_and_is_stopped() {
    let (addr, told) = gs232();
    let radio = FakeRigctld::start();
    let station = start(Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        panel: Some("127.0.0.1:0".parse().unwrap()),
        rig: RigOptions {
            passive_rx: true,
            backend: Backend::Rigctld { addr: radio.addr() },
        },
        rotator: Some(RotatorConfig {
            link: RotatorLink::Port(format!("gs232b:{addr}").parse().unwrap()),
            limits: fathom_ipc::RotatorLimits::default(),
        }),
        ..Config::default()
    })
    .unwrap();
    let shack = Shack {
        station,
        radio,
        // Not used by this one.
        rotator: FakeRotctld::start(),
    };
    until(|| page(&shack, "GET", "/status.json", "", "").contains(r#""rotator":{"#));
    let mut app = join(&shack, "map");
    let shown = aim(&shack, &mut app, "p1", 90.0);
    assert!(told.lock().unwrap().is_empty());
    press(&shack, "turn", &shown["id"]);
    until(|| pointing(&shack)["over"] == true);
    assert_eq!(pointing(&shack)["note"], "The antenna is there");
    until(|| *told.lock().unwrap() == ["W090 000", "S"]);
}
