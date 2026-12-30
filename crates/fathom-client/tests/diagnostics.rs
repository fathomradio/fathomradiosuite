// SPDX-License-Identifier: GPL-2.0-or-later

//! The versioned API, the station report and CAT health, against a running
//! station over the fake rigctld. Nothing here keys a radio: the station
//! keys the fake, which only records the command.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use fathom_client::{
    connect, ApiVersion, Identity, LeasePtt, Session, StationLink, SuiteEvent, SuitePeer,
};
use fathom_ipc::Decoder;
use fathom_rig::rigctld::fake::FakeRigctld;
use fathom_rig::{Backend, RigOptions};
use fathom_stationd::{start, Config, Running};

fn station(fake: &FakeRigctld, armed: bool) -> Running {
    start(Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        rig: RigOptions {
            passive_rx: !armed,
            backend: Backend::Rigctld { addr: fake.addr() },
        },
        passive_rx: !armed,
        max_key: Duration::from_secs(30),
        ..Config::default()
    })
    .unwrap()
}

fn session(addr: SocketAddr, peer: SuitePeer, client: &str) -> Session {
    match connect(addr, &Identity::new(peer, client, "0.3.0")).unwrap() {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => panic!("standalone: {reason}"),
    }
}

fn wait_for(
    session: &mut Session,
    wait: Duration,
    pred: impl Fn(&SuiteEvent) -> bool,
) -> Option<SuiteEvent> {
    let end = Instant::now() + wait;
    while Instant::now() < end {
        if let Ok(Some(event)) = session.recv_timeout(Duration::from_millis(50)) {
            if pred(&event) {
                return Some(event);
            }
        }
    }
    None
}

#[test]
fn the_report_lists_clients_the_lease_and_cat_health() {
    let fake = FakeRigctld::start();
    let running = station(&fake, true);
    let mut watch = session(running.addr(), SuitePeer::FathomLogger, "logger-desk");
    assert_eq!(watch.peer_api(), ApiVersion::CURRENT);
    let lease = LeasePtt::request(
        running.addr(),
        &Identity::new(SuitePeer::FathomModem, "modem", "0.2.0"),
        Duration::from_secs(10),
    )
    .unwrap();
    // Give the station a poll or two.
    thread::sleep(Duration::from_millis(1200));
    let report = watch.report(Duration::from_secs(2)).unwrap();
    assert_eq!(report.api, ApiVersion::CURRENT);
    assert!(report.armed);
    assert_eq!(report.rig.freq_hz, 14_100_000);
    assert!(
        report.cat.answering && !report.cat.stale,
        "{:?}",
        report.cat
    );
    assert_eq!(report.cat.radio, "rigctld");
    let held = report.lease.as_ref().expect("a lease is held");
    assert_eq!(held.client, "modem-tx");
    assert!(!held.keyed);
    let peers: Vec<(SuitePeer, &str)> = report
        .clients
        .iter()
        .map(|c| (c.peer, c.version.as_str()))
        .collect();
    assert!(
        peers.contains(&(SuitePeer::FathomLogger, "0.3.0")),
        "{peers:?}"
    );
    assert!(
        peers.contains(&(SuitePeer::FathomModem, "0.2.0")),
        "{peers:?}"
    );
    let redacted = serde_json::to_string(&report.redacted()).unwrap();
    assert!(!redacted.contains("logger-desk"), "{redacted}");
    assert!(
        !redacted.contains(&fake.addr().port().to_string()),
        "{redacted}"
    );
    drop(lease);
    // Asking for the report does not touch the radio's PTT.
    assert!(!fake.state().commands.iter().any(|c| c == "t"));
}

#[test]
fn an_unplugged_radio_goes_stale_and_comes_back() {
    let fake = FakeRigctld::start();
    let running = station(&fake, false);
    let mut watch = session(running.addr(), SuitePeer::FathomLogger, "logger");
    let fresh = wait_for(
        &mut watch,
        Duration::from_secs(3),
        |e| matches!(e, SuiteEvent::CatHealth { health } if !health.stale),
    );
    assert!(fresh.is_some(), "no fresh CAT health");
    fake.state().stall = true;
    let start = Instant::now();
    let stale = wait_for(
        &mut watch,
        Duration::from_secs(10),
        |e| matches!(e, SuiteEvent::CatHealth { health } if health.stale && !health.answering),
    );
    assert!(
        stale.is_some(),
        "the station did not report the radio stale"
    );
    let after = start.elapsed();
    // Two seconds without an answer, whatever the radio's I/O timeout.
    assert!(after < Duration::from_secs(4), "stale after {after:?}");
    let report = watch.report(Duration::from_secs(2)).unwrap();
    assert!(report.cat.stale);
    fake.state().stall = false;
    let back = wait_for(
        &mut watch,
        Duration::from_secs(10),
        |e| matches!(e, SuiteEvent::CatHealth { health } if !health.stale && health.answering),
    );
    assert!(back.is_some(), "the station did not report the radio back");
}

/// Hello by hand, as a 1.0 client did: no `api` field.
fn raw_hello(addr: SocketAddr, api: Option<&str>) -> TcpStream {
    let mut stream = TcpStream::connect(addr).unwrap();
    let api = api.map_or(String::new(), |a| format!(r#","api":{a}"#));
    let json = format!(
        r#"{{"type":"hello","peer":"fathom_cw","version":"0.1.0","client":"old-cw"{api}}}"#
    );
    let mut bytes = Vec::from(&b"FIPC"[..]);
    bytes.push(1);
    bytes.push(0);
    bytes.extend_from_slice(&(json.len() as u32).to_be_bytes());
    bytes.extend_from_slice(json.as_bytes());
    stream.write_all(&bytes).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    stream
}

/// Every event read in `wait`, and whether the station closed the connection.
fn read_events(stream: &mut TcpStream, wait: Duration) -> (Vec<SuiteEvent>, bool) {
    let mut decoder = Decoder::new();
    let mut events = Vec::new();
    let end = Instant::now() + wait;
    let mut buf = [0u8; 8192];
    while Instant::now() < end {
        match stream.read(&mut buf) {
            Ok(0) => return (events, true),
            Ok(n) => events.extend(decoder.push(&buf[..n]).unwrap()),
            Err(_) => {}
        }
    }
    (events, false)
}

#[test]
fn a_one_point_oh_client_gets_no_new_events() {
    let fake = FakeRigctld::start();
    let running = station(&fake, false);
    let mut old = raw_hello(running.addr(), None);
    let (events, closed) = read_events(&mut old, Duration::from_millis(600));
    assert!(!closed);
    assert!(matches!(
        events.first(),
        Some(SuiteEvent::Welcome {
            api: Some(ApiVersion::CURRENT),
            ..
        })
    ));
    fake.state().stall = true;
    let (events, _) = read_events(&mut old, Duration::from_secs(6));
    fake.state().stall = false;
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, SuiteEvent::CatHealth { .. })),
        "{events:?}"
    );
    // The station still lists it, as a 1.0 client.
    let mut watch = session(running.addr(), SuitePeer::FathomLogger, "logger");
    let report = watch.report(Duration::from_secs(2)).unwrap();
    let cw = report
        .clients
        .iter()
        .find(|c| c.client == "old-cw")
        .expect("old client listed");
    assert_eq!(cw.api, ApiVersion::ORIGINAL);
}

#[test]
fn a_client_of_another_major_version_is_turned_away() {
    let fake = FakeRigctld::start();
    let running = station(&fake, false);
    let mut next = raw_hello(running.addr(), Some(r#"{"major":2,"minor":0}"#));
    let (events, closed) = read_events(&mut next, Duration::from_secs(2));
    assert!(closed, "{events:?}");
    match events.as_slice() {
        [SuiteEvent::Fault { text }] => assert!(text.contains("2.0"), "{text}"),
        other => panic!("{other:?}"),
    }
}

/// A station that answers like a 1.0 station, or like a 2.0 one.
fn fake_station(api: Option<ApiVersion>) -> SocketAddr {
    let server = fathom_ipc::Server::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = server.local_addr().unwrap();
    thread::spawn(move || {
        let mut session = server.accept().unwrap();
        let _ = session.recv_timeout(Duration::from_secs(2));
        let _ = session.send(&SuiteEvent::Welcome {
            version: "0.1.0".into(),
            api,
        });
        let _ = session.recv_timeout(Duration::from_secs(2));
    });
    addr
}

#[test]
fn a_station_of_another_major_version_is_standalone() {
    let addr = fake_station(Some(ApiVersion::new(2, 0)));
    match connect(addr, &Identity::new(SuitePeer::FathomCw, "cw", "0.1.0")).unwrap() {
        StationLink::Standalone { reason } => {
            assert!(
                reason.contains("2.0") && reason.contains(&ApiVersion::CURRENT.to_string()),
                "{reason}"
            );
        }
        StationLink::Live(_) => panic!("a 2.0 station was accepted"),
    }
}

#[test]
fn a_one_point_oh_station_has_no_report() {
    let addr = fake_station(None);
    let mut session = session(addr, SuitePeer::FathomCw, "cw");
    assert_eq!(session.peer_api(), ApiVersion::ORIGINAL);
    let err = session.report(Duration::from_millis(200)).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::Unsupported);
}

#[test]
fn native_cat_confirms_dial_changes_and_refuses_the_lease() {
    use fathom_rig::native::{Model, Options, Port};
    use std::io::{BufRead, BufReader};
    let bridge = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = bridge.local_addr().unwrap();
    let rig = thread::spawn(move || {
        // The cable is pulled after a reading, twice, and put back.
        for _ in 0..2 {
            let (mut stream, _) = bridge.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut cmd = [0; 3];
            for reply in ["FA00003573000;", "MD1;"] {
                stream.read_exact(&mut cmd).unwrap();
                stream.write_all(reply.as_bytes()).unwrap();
            }
        }
        let (stream, _) = bridge.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut wire = BufReader::new(stream);
        let mut freq = "FA00007100000;";
        let mut mode = "MD1;";
        let mut cmd = Vec::new();
        loop {
            cmd.clear();
            if wire.read_until(b';', &mut cmd).unwrap() == 0 {
                break;
            }
            match cmd.as_slice() {
                b"FA;" => wire.get_mut().write_all(freq.as_bytes()).unwrap(),
                b"MD;" => wire.get_mut().write_all(mode.as_bytes()).unwrap(),
                b"FA00014074000;" => freq = "FA00014074000;",
                b"MD2;" => mode = "MD2;",
                _ => panic!("unexpected CAT command {cmd:?}"),
            }
        }
        assert_eq!(mode, "MD2;");
    });
    let running = start(Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        native: Some(Options {
            model: Model::Ts590Sg,
            port: Port::Bridge(addr),
            civ_address: None,
        }),
        ..Config::default()
    })
    .unwrap();
    let mut client = session(running.addr(), SuitePeer::FathomLogger, "logger");
    let wait = Duration::from_secs(8);
    for (hz, mode) in [(7_100_000, "LSB"), (14_074_000, "USB")] {
        if hz == 14_074_000 {
            client
                .send(&SuiteEvent::SetDial {
                    freq_hz: hz,
                    mode: Some(mode.into()),
                    passband_hz: None,
                })
                .unwrap();
        }
        wait_for(&mut client, wait, |event| {
            let SuiteEvent::RigState { snapshot } = event else {
                return false;
            };
            snapshot.freq_hz == hz
                && snapshot.mode == mode
                && snapshot.radio == "fathomrig/ts-590sg"
        })
        .expect("verified dial snapshot");
    }
    let identity = Identity::new(SuitePeer::FathomModem, "modem", "0.2.0");
    let err = LeasePtt::request(running.addr(), &identity, wait).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
    drop(client);
    drop(running);
    rig.join().unwrap();
}

#[test]
fn a_client_waiting_to_send_hello_gets_no_dial_broadcast() {
    let running = start(Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        ..Config::default()
    })
    .unwrap();
    let mut pending = TcpStream::connect(running.addr()).unwrap();
    pending
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    // A later connection completing the handshake ensures the first was accepted.
    let mut active = session(running.addr(), SuitePeer::FathomLogger, "logger");
    active
        .send(&SuiteEvent::SetDial {
            freq_hz: 7_030_000,
            mode: None,
            passband_hz: None,
        })
        .unwrap();
    wait_for(
        &mut active,
        Duration::from_secs(2),
        |event| matches!(event, SuiteEvent::RigState { snapshot } if snapshot.freq_hz == 7_030_000),
    )
    .expect("active client receives the update");
    let (events, closed) = read_events(&mut pending, Duration::from_millis(200));
    assert!(!closed);
    assert!(events.is_empty(), "before hello: {events:?}");
}

#[test]
fn the_report_carries_the_clock_reference() {
    let fake = FakeRigctld::start();
    let manual = start(Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        clock: fathom_stationd::ClockConfig::Manual { offset_ms: -1200 },
        rig: RigOptions {
            passive_rx: true,
            backend: Backend::Rigctld { addr: fake.addr() },
        },
        ..Config::default()
    })
    .unwrap();
    let mut watch = session(manual.addr(), SuitePeer::FathomLogger, "clock-watch");
    let clock = watch
        .report(Duration::from_secs(2))
        .unwrap()
        .clock
        .expect("a configured clock is reported");
    assert_eq!(clock.source, fathom_ipc::ClockSource::Manual);
    assert_eq!(clock.offset_ms, Some(-1200));

    let missing = start(Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        clock: fathom_stationd::ClockConfig::Gps {
            device: "/dev/fathom-no-such-gps".into(),
            baud: 9600,
            delay_ms: None,
            grid: false,
        },
        ..Config::default()
    })
    .unwrap();
    let mut watch = session(missing.addr(), SuitePeer::FathomLogger, "clock-watch");
    let report = watch.report(Duration::from_secs(2)).unwrap();
    let clock = report.clock.clone().expect("a configured GPS is reported");
    assert_eq!(clock.source, fathom_ipc::ClockSource::Gps);
    assert_eq!(clock.offset_ms, None);
    assert!(clock.stale);
    assert!(clock.note.unwrap().contains("did not open"));
    // The support bundle keeps the state and drops the device path.
    let redacted = serde_json::to_string(&report.redacted()).unwrap();
    assert!(!redacted.contains("fathom-no-such-gps"), "{redacted}");

    let none = station(&fake, false);
    let mut watch = session(none.addr(), SuitePeer::FathomLogger, "clock-watch");
    assert_eq!(watch.report(Duration::from_secs(2)).unwrap().clock, None);
}
