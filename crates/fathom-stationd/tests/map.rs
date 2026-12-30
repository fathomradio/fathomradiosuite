// SPDX-License-Identifier: GPL-2.0-or-later

//! Map observations (API 1.3) reach 1.3 clients only, and a malformed one is
//! answered with a fault to its sender.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use fathom_ipc::{
    encode_frame, open, ConnectOptions, Decoder, MapNotice, Session, StationLink, SuiteEvent,
    SuitePeer,
};
use fathom_stationd::{start_with, Config};

fn connect(addr: std::net::SocketAddr, peer: SuitePeer, client: &str) -> Session {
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

fn notice() -> MapNotice {
    MapNotice {
        event_id: "aprs-1".into(),
        layer: "aprs".into(),
        label: "N0CALL-9".into(),
        utc_ms: Some(1_797_782_400_000),
        lat: Some(41.5),
        lon: Some(-73.0),
        precision_km: Some(0.02),
        locator: String::new(),
        freq_hz: Some(144_390_000),
        predicted: false,
        source: "fathomdigital".into(),
        ..MapNotice::default()
    }
}

fn wait_for(
    session: &mut Session,
    mut want: impl FnMut(&SuiteEvent) -> bool,
) -> Option<SuiteEvent> {
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if let Some(event) = session.recv_timeout(Duration::from_millis(50)).unwrap() {
            if want(&event) {
                return Some(event);
            }
        }
    }
    None
}

/// A 1.0 client: a hello with no API version, read by hand.
fn old_client(addr: std::net::SocketAddr) -> TcpStream {
    let mut stream = TcpStream::connect(addr).unwrap();
    let hello = SuiteEvent::Hello {
        peer: SuitePeer::FathomLogger,
        version: "0.0.1".into(),
        client: "old-logger".into(),
        api: None,
    };
    stream.write_all(&encode_frame(&hello).unwrap()).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    stream
}

fn old_events(stream: &mut TcpStream, reader: &mut Decoder, for_ms: u64) -> Vec<SuiteEvent> {
    let mut out = Vec::new();
    let deadline = Instant::now() + Duration::from_millis(for_ms);
    let mut buf = [0u8; 4096];
    while Instant::now() < deadline {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => out.extend(reader.push(&buf[..n]).unwrap()),
            Err(_) => {}
        }
    }
    out
}

#[test]
fn map_observations_reach_only_new_clients() {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    let mut digital = connect(station.addr(), SuitePeer::FathomDigital, "digital");
    let mut map = connect(station.addr(), SuitePeer::FathomLogger, "map");
    let mut old = old_client(station.addr());
    let mut reader = Decoder::new();
    assert!(old_events(&mut old, &mut reader, 300)
        .iter()
        .any(|e| matches!(e, SuiteEvent::Welcome { .. })));

    digital
        .send(&SuiteEvent::MapObservation {
            observation: notice(),
        })
        .unwrap();
    let got = wait_for(&mut map, |e| matches!(e, SuiteEvent::MapObservation { .. }));
    assert_eq!(
        got,
        Some(SuiteEvent::MapObservation {
            observation: notice()
        })
    );
    // The 1.0 client hears nothing it could not read.
    assert!(!old_events(&mut old, &mut reader, 300)
        .iter()
        .any(|e| matches!(e, SuiteEvent::MapObservation { .. } | SuiteEvent::Unknown)));

    // Half a coordinate is refused back to the sender and relayed to no one.
    let mut bad = notice();
    bad.event_id = "aprs-2".into();
    bad.lon = None;
    digital
        .send(&SuiteEvent::MapObservation { observation: bad })
        .unwrap();
    let fault = wait_for(&mut digital, |e| matches!(e, SuiteEvent::Fault { .. }));
    assert_eq!(
        fault,
        Some(SuiteEvent::Fault {
            text: "map observation needs both latitude and longitude".into()
        })
    );
    assert_eq!(
        wait_for(&mut map, |e| matches!(e, SuiteEvent::MapObservation { .. })),
        None
    );
}

#[test]
fn paths_and_footprints_are_relayed_intact() {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    let mut satellite = connect(station.addr(), SuitePeer::FathomSatellite, "satellite");
    let mut map = connect(station.addr(), SuitePeer::FathomLogger, "map");

    let pass = MapNotice {
        event_id: "pass:25544:1".into(),
        layer: "satellite".into(),
        label: "ISS (ZARYA) max 49°".into(),
        lat: Some(52.0),
        lon: Some(179.5),
        path: vec![[50.0, 178.0], [52.0, 179.5], [54.0, -178.0]],
        footprint_km: Some(2_200.0),
        predicted: true,
        source: "fathomsatellite".into(),
        ..MapNotice::default()
    };
    satellite
        .send(&SuiteEvent::MapObservation {
            observation: pass.clone(),
        })
        .unwrap();
    assert_eq!(
        wait_for(&mut map, |e| matches!(e, SuiteEvent::MapObservation { .. })),
        Some(SuiteEvent::MapObservation {
            observation: pass.clone()
        })
    );

    // A footprint with no centre is refused back to the sender.
    let bad = MapNotice {
        event_id: "pass:25544:2".into(),
        lat: None,
        lon: None,
        ..pass
    };
    satellite
        .send(&SuiteEvent::MapObservation { observation: bad })
        .unwrap();
    assert_eq!(
        wait_for(&mut satellite, |e| matches!(e, SuiteEvent::Fault { .. })),
        Some(SuiteEvent::Fault {
            text: "map observation footprint needs a position".into()
        })
    );
    assert_eq!(
        wait_for(&mut map, |e| matches!(e, SuiteEvent::MapObservation { .. })),
        None
    );
}

/// What one app shows is all that another learns, as exactly as it was given,
/// and only while both are there.
#[test]
fn an_app_sees_only_what_another_shows_and_nothing_is_kept() {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    let mut digital = connect(station.addr(), SuitePeer::FathomDigital, "digital");
    let mut map = connect(station.addr(), SuitePeer::FathomLogger, "map");
    // Only an area is known. Nobody makes a point of it.
    let shown = MapNotice {
        event_id: "area-1".into(),
        locator: "FN31".into(),
        lat: None,
        lon: None,
        precision_km: None,
        ..notice()
    };
    // Dropped apps and faults must not carry anything over either.
    let mut hidden = notice();
    hidden.event_id = "hidden-1".into();
    hidden.lat = None;
    for observation in [hidden, shown.clone()] {
        let event = SuiteEvent::MapObservation { observation };
        digital.send(&event).unwrap();
    }
    let mut seen = Vec::new();
    wait_for(&mut map, |e| {
        seen.push(format!("{e:?}"));
        matches!(e, SuiteEvent::MapObservation { observation } if *observation == shown)
    })
    .expect("the area arrives as it was sent");
    assert!(seen
        .iter()
        .all(|e| !e.contains("hidden-1") && !e.contains("-73")));

    // An app that comes later is not told what was shown before.
    let mut late = connect(station.addr(), SuitePeer::FathomSatellite, "late");
    assert_eq!(
        wait_for(&mut late, |e| matches!(
            e,
            SuiteEvent::MapObservation { .. }
        )),
        None
    );
}
