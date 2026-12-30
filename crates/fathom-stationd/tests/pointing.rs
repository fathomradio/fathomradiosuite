// SPDX-License-Identifier: GPL-2.0-or-later

//! Pointing requests (API 1.6) are relayed to 1.6 clients only, carry the
//! sender's real client id, and never move anything at the station. A
//! malformed one is answered with a fault to its sender.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use fathom_ipc::{
    encode_frame, open, ApiVersion, ConnectOptions, Decoder, PointRequest, Session, StationLink,
    SuiteEvent, SuitePeer,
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

/// A client that announces an older API, read by hand.
fn older_client(addr: std::net::SocketAddr, api: ApiVersion) -> TcpStream {
    let mut stream = TcpStream::connect(addr).unwrap();
    let hello = SuiteEvent::Hello {
        peer: SuitePeer::FathomLogger,
        version: "0.0.1".into(),
        client: "older-logger".into(),
        api: Some(api),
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

fn request() -> PointRequest {
    PointRequest {
        request_id: "point-1".into(),
        target: "K1ABC JO01".into(),
        azimuth_deg: 49.6,
        lat: Some(51.5),
        lon: Some(1.0),
        client: "someone-else".into(),
        ..PointRequest::default()
    }
}

#[test]
fn requests_reach_new_clients_with_the_real_sender() {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    let mut map = connect(station.addr(), SuitePeer::FathomLogger, "map");
    let mut rotator = connect(station.addr(), SuitePeer::FathomSatellite, "rotator");
    let mut older = older_client(station.addr(), ApiVersion::SHAPES);
    let mut reader = Decoder::new();
    assert!(old_events(&mut older, &mut reader, 300)
        .iter()
        .any(|e| matches!(e, SuiteEvent::Welcome { .. })));

    map.send(&SuiteEvent::PointRequest { request: request() })
        .unwrap();
    let got = wait_for(&mut rotator, |e| {
        matches!(e, SuiteEvent::PointRequest { .. })
    });
    let Some(SuiteEvent::PointRequest { request: got }) = got else {
        panic!("rotator heard nothing");
    };
    // The station names the sender from its connection, not from the request.
    assert_eq!(got.client, "map");
    assert_eq!(
        PointRequest {
            client: String::new(),
            ..got
        },
        PointRequest {
            client: String::new(),
            ..request()
        }
    );
    // A 1.5 client hears nothing it could not read.
    assert!(!old_events(&mut older, &mut reader, 300)
        .iter()
        .any(|e| matches!(e, SuiteEvent::PointRequest { .. } | SuiteEvent::Unknown)));
}

#[test]
fn malformed_requests_are_refused_to_the_sender() {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    let mut map = connect(station.addr(), SuitePeer::FathomLogger, "map");
    let mut rotator = connect(station.addr(), SuitePeer::FathomSatellite, "rotator");

    for (bad, why) in [
        (
            PointRequest {
                azimuth_deg: 360.0,
                ..request()
            },
            "point request azimuth must be at least 0 and under 360",
        ),
        (
            PointRequest {
                elevation_deg: Some(91.0),
                ..request()
            },
            "point request elevation must be between -90 and 90",
        ),
        (
            PointRequest {
                target: " ".into(),
                ..request()
            },
            "point request needs a request_id and a target",
        ),
        (
            PointRequest {
                lon: None,
                ..request()
            },
            "point request needs both latitude and longitude",
        ),
    ] {
        map.send(&SuiteEvent::PointRequest { request: bad })
            .unwrap();
        assert_eq!(
            wait_for(&mut map, |e| matches!(e, SuiteEvent::Fault { .. })),
            Some(SuiteEvent::Fault { text: why.into() })
        );
    }
    assert_eq!(
        wait_for(&mut rotator, |e| matches!(
            e,
            SuiteEvent::PointRequest { .. }
        )),
        None
    );
}
