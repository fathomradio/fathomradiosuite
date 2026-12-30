// SPDX-License-Identifier: GPL-2.0-or-later

//! A client that sends reports and closes at once still has every report
//! relayed, even though the station's echo to it fails. A client that says
//! bye has nothing after it relayed.

use std::time::{Duration, Instant};

use fathom_ipc::{open, ConnectOptions, Session, SpotNotice, StationLink, SuiteEvent, SuitePeer};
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

fn spot(call: &str) -> SuiteEvent {
    SuiteEvent::Spot {
        spot: SpotNotice {
            call: call.into(),
            freq_hz: 7_030_000,
            mode: "CW".into(),
            snr: 10,
            grid: "FN31".into(),
            comment: String::new(),
            peer: SuitePeer::FathomCw,
            event_id: format!("spot-{call}"),
            utc_ms: Some(1_797_782_400_000),
        },
    }
}

fn spots_heard(session: &mut Session, want: usize) -> Vec<String> {
    let mut calls = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if let Some(SuiteEvent::Spot { spot }) =
            session.recv_timeout(Duration::from_millis(50)).unwrap()
        {
            calls.push(spot.call);
            if calls.len() > want {
                break;
            }
        }
    }
    calls
}

#[test]
fn reports_sent_just_before_a_close_are_all_relayed() {
    let station = start_with(
        Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            ..Config::default()
        },
        None,
    )
    .unwrap();
    let mut logger = connect(station.addr(), SuitePeer::FathomLogger, "logger");
    let mut cw = connect(station.addr(), SuitePeer::FathomCw, "cw");
    for call in ["K1ABC", "K1AMXT", "K1AMXR", "K1AMXD", "W1AMXY"] {
        cw.send(&spot(call)).unwrap();
    }
    drop(cw);
    assert_eq!(
        spots_heard(&mut logger, 5),
        ["K1ABC", "K1AMXT", "K1AMXR", "K1AMXD", "W1AMXY"]
    );
}

#[test]
fn nothing_after_bye_is_relayed() {
    let station = start_with(
        Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            ..Config::default()
        },
        None,
    )
    .unwrap();
    let mut logger = connect(station.addr(), SuitePeer::FathomLogger, "logger");
    let mut cw = connect(station.addr(), SuitePeer::FathomCw, "cw");
    cw.send(&spot("K1ABC")).unwrap();
    cw.send(&SuiteEvent::Bye {
        client: "cw".into(),
    })
    .unwrap();
    cw.send(&spot("W1AMXY")).unwrap();
    assert_eq!(spots_heard(&mut logger, 1), ["K1ABC"]);
}
