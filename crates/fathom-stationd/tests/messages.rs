// SPDX-License-Identifier: GPL-2.0-or-later

//! Message requests and stops (API 1.7) are relayed to 1.7 clients only,
//! carry the sender's real client id, and never key the radio. A malformed
//! request is answered with a fault to its sender.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use fathom_ipc::{
    encode_frame, open, ApiVersion, ConnectOptions, Decoder, MessageChange, MessageKind,
    MessageRequest, MessageStop, Session, StationLink, SuiteEvent, SuitePeer,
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

fn request() -> MessageRequest {
    MessageRequest {
        request_id: "msg-1".into(),
        kind: MessageKind::Cw,
        text: "K1ABC 5NN MA".into(),
        wpm: Some(28),
        mode: "RTTY".into(),
        label: "F2".into(),
        client: "someone-else".into(),
    }
}

#[test]
fn requests_and_stops_reach_new_clients_with_the_real_sender() {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    let mut logger = connect(station.addr(), SuitePeer::FathomLogger, "logger");
    let mut keyer = connect(station.addr(), SuitePeer::FathomCw, "keyer");
    let mut older = older_client(station.addr(), ApiVersion::POINTING);
    let mut reader = Decoder::new();
    assert!(old_events(&mut older, &mut reader, 300)
        .iter()
        .any(|e| matches!(e, SuiteEvent::Welcome { .. })));

    logger
        .send(&SuiteEvent::MessageRequest { request: request() })
        .unwrap();
    let Some(SuiteEvent::MessageRequest { request: got }) = wait_for(&mut keyer, |e| {
        matches!(e, SuiteEvent::MessageRequest { .. })
    }) else {
        panic!("keyer heard nothing");
    };
    assert_eq!(got.client, "logger");
    assert_eq!(
        MessageRequest {
            client: String::new(),
            ..got
        },
        MessageRequest {
            client: String::new(),
            ..request()
        }
    );

    logger
        .send(&SuiteEvent::MessageStop {
            stop: MessageStop {
                request_id: "msg-1".into(),
                client: "someone-else".into(),
            },
        })
        .unwrap();
    assert_eq!(
        wait_for(&mut keyer, |e| matches!(e, SuiteEvent::MessageStop { .. })),
        Some(SuiteEvent::MessageStop {
            stop: MessageStop {
                request_id: "msg-1".into(),
                client: "logger".into(),
            }
        })
    );

    // A 1.6 client hears nothing it could not read, and nobody is keyed.
    let heard = old_events(&mut older, &mut reader, 300);
    assert!(!heard.iter().any(|e| matches!(
        e,
        SuiteEvent::MessageRequest { .. } | SuiteEvent::MessageStop { .. } | SuiteEvent::Unknown
    )));
    assert!(!heard
        .iter()
        .any(|e| matches!(e, SuiteEvent::PttState { keyed: true, .. })));
    assert_eq!(
        wait_for(&mut keyer, |e| matches!(
            e,
            SuiteEvent::PttState { keyed: true, .. }
        )),
        None
    );
}

#[test]
fn malformed_requests_are_refused_to_the_sender() {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    let mut logger = connect(station.addr(), SuitePeer::FathomLogger, "logger");
    let mut keyer = connect(station.addr(), SuitePeer::FathomCw, "keyer");

    for (bad, why) in [
        (
            MessageRequest {
                text: " ".into(),
                ..request()
            },
            "message request needs a request_id and text",
        ),
        (
            MessageRequest {
                text: "73 \u{263a}".into(),
                ..request()
            },
            "message request text has a character CW cannot send",
        ),
        (
            MessageRequest {
                wpm: Some(4),
                ..request()
            },
            "message request speed must be 5 to 60 wpm",
        ),
    ] {
        logger
            .send(&SuiteEvent::MessageRequest { request: bad })
            .unwrap();
        assert_eq!(
            wait_for(&mut logger, |e| matches!(e, SuiteEvent::Fault { .. })),
            Some(SuiteEvent::Fault { text: why.into() })
        );
    }
    assert_eq!(
        wait_for(&mut keyer, |e| matches!(
            e,
            SuiteEvent::MessageRequest { .. }
        )),
        None
    );
}

#[test]
fn a_change_reaches_new_clients_with_the_real_sender() {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    let mut logger = connect(station.addr(), SuitePeer::FathomLogger, "logger");
    let mut keyer = connect(station.addr(), SuitePeer::FathomCw, "keyer");
    let mut older = older_client(station.addr(), ApiVersion::SELECTIONS);
    let mut reader = Decoder::new();
    let mut change = MessageChange {
        request_id: "msg-1".into(),
        text: "K1ABD 5NN MA".into(),
        client: "someone-else".into(),
    };
    let event = |change: &MessageChange| SuiteEvent::MessageChange {
        change: change.clone(),
    };
    logger.send(&event(&change)).unwrap();
    let got = wait_for(&mut keyer, |e| {
        matches!(e, SuiteEvent::MessageChange { .. })
    });
    let id = change.client.clone();
    change.client = "logger".into();
    assert_eq!(got, Some(event(&change)), "not from {id}");
    let old = old_events(&mut older, &mut reader, 300);
    assert!(!old
        .iter()
        .any(|e| matches!(e, SuiteEvent::MessageChange { .. })));

    change.text = String::new();
    logger.send(&event(&change)).unwrap();
    assert!(wait_for(
        &mut logger,
        |e| matches!(e, SuiteEvent::Fault { text } if text.contains("message change"))
    )
    .is_some());
}
