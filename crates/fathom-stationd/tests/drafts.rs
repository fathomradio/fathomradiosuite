// SPDX-License-Identifier: GPL-2.0-or-later

//! Draft requests (API 1.9) reach 1.9 clients only, with the sender's real
//! client id, and log nothing at the station. A malformed one is answered
//! with a fault to its sender.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use fathom_ipc::{
    encode_frame, open, ApiVersion, ConnectOptions, Decoder, DraftRequest, Session, StationLink,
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

fn request() -> DraftRequest {
    DraftRequest {
        request_id: "draft-1".into(),
        call: "K1ABC".into(),
        freq_hz: 7_030_100,
        mode: "CW".into(),
        utc_ms: Some(1_760_000_000_000),
        note: "CQ DE K1ABC K".into(),
        client: "someone-else".into(),
        ..DraftRequest::default()
    }
}

#[test]
fn a_draft_reaches_the_logger_and_nothing_is_logged() {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    let mut cw = connect(station.addr(), SuitePeer::FathomCw, "cw");
    let mut logger = connect(station.addr(), SuitePeer::FathomLogger, "logger");
    let mut older = older_client(station.addr(), ApiVersion::new(1, 8));
    let mut reader = Decoder::new();
    assert!(old_events(&mut older, &mut reader, 300)
        .iter()
        .any(|e| matches!(e, SuiteEvent::Welcome { .. })));

    cw.send(&SuiteEvent::DraftRequest { request: request() })
        .unwrap();
    let got = wait_for(&mut logger, |e| {
        assert!(!matches!(e, SuiteEvent::QsoLogged { .. }));
        matches!(e, SuiteEvent::DraftRequest { .. })
    });
    let expected = DraftRequest {
        client: "cw".into(),
        ..request()
    };
    assert_eq!(got, Some(SuiteEvent::DraftRequest { request: expected }));
    assert!(!old_events(&mut older, &mut reader, 300)
        .iter()
        .any(|e| matches!(
            e,
            SuiteEvent::DraftRequest { .. } | SuiteEvent::Unknown | SuiteEvent::QsoLogged { .. }
        )));

    cw.send(&SuiteEvent::DraftRequest {
        request: DraftRequest {
            freq_hz: 0,
            ..request()
        },
    })
    .unwrap();
    assert_eq!(
        wait_for(&mut cw, |e| matches!(e, SuiteEvent::Fault { .. })),
        Some(SuiteEvent::Fault {
            text: "draft request needs a frequency".into()
        })
    );
}
