// SPDX-License-Identifier: GPL-2.0-or-later

//! Lookups (API 1.32) go to the logger only, and its answer to the asking
//! connection only.

use std::net::SocketAddr;
use std::thread;
use std::time::{Duration, Instant};

use fathom_ipc::{
    look_up, open, ConnectOptions, LookupAnswer, LookupRequest, Session, StationLink, SuiteEvent,
    SuitePeer,
};
use fathom_stationd::{start_with, Config, Running};

const WAIT: Duration = Duration::from_secs(5);

fn station() -> Running {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        ..Config::default()
    };
    start_with(config, None).unwrap()
}

fn connect(addr: SocketAddr, peer: SuitePeer, client: &str) -> Session {
    let options = ConnectOptions {
        addr,
        peer,
        client: client.into(),
        ..ConnectOptions::default()
    };
    match open(&options).unwrap() {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => panic!("station did not answer: {reason}"),
    }
}

/// What came that has to do with lookups, within a moment.
fn heard(session: &mut Session, moment: Duration) -> Vec<SuiteEvent> {
    let end = Instant::now() + moment;
    let mut out = Vec::new();
    while Instant::now() < end {
        if let Some(
            event @ (SuiteEvent::LookupRequest { .. }
            | SuiteEvent::LookupAnswer { .. }
            | SuiteEvent::Fault { .. }),
        ) = session.recv_timeout(Duration::from_millis(20)).unwrap()
        {
            out.push(event);
        }
    }
    out
}

fn answer(request_id: &str) -> LookupAnswer {
    LookupAnswer {
        request_id: request_id.into(),
        call: "K1ABC".into(),
        name: "Example".into(),
        place: "Example Town".into(),
        ..LookupAnswer::default()
    }
}

#[test]
fn the_logger_answers_the_app_that_asked_and_nobody_else() {
    let station = station();
    let addr = station.addr();
    let mut other = connect(addr, SuitePeer::FathomCw, "cw");
    let mut logger = connect(addr, SuitePeer::FathomLogger, "logger");
    let asked = thread::spawn(move || look_up(addr, SuitePeer::FathomDigital, " k1abc ", WAIT));
    let end = Instant::now() + WAIT;
    let request = loop {
        assert!(Instant::now() < end, "the logger is asked");
        if let Some(SuiteEvent::LookupRequest { request }) =
            logger.recv_timeout(Duration::from_millis(50)).unwrap()
        {
            break request;
        }
    };
    assert_eq!(request.call, "K1ABC");
    // Another app cannot answer in its place.
    let mut wrong = answer(&request.request_id);
    wrong.name = "Someone Else".into();
    other
        .send(&SuiteEvent::LookupAnswer { answer: wrong })
        .unwrap();
    thread::sleep(Duration::from_millis(100));
    let right = answer(&request.request_id);
    let event = SuiteEvent::LookupAnswer {
        answer: right.clone(),
    };
    logger.send(&event).unwrap();
    assert!(asked.join().unwrap() == Ok(right));
    // A second answer goes nowhere, and nobody else heard any of it.
    logger.send(&event).unwrap();
    assert_eq!(heard(&mut other, Duration::from_millis(200)), []);
    assert_eq!(heard(&mut logger, Duration::from_millis(50)), []);
}

#[test]
fn without_a_logger_the_app_is_told_at_once() {
    let station = station();
    let began = Instant::now();
    let why = look_up(station.addr(), SuitePeer::FathomDigital, "K1ABC", WAIT).unwrap_err();
    assert!(why.contains("not open"), "{why}");
    assert!(began.elapsed() < Duration::from_secs(2));
    assert!(look_up(station.addr(), SuitePeer::FathomDigital, "?", WAIT).is_err());
}

#[test]
fn a_plugin_cannot_ask_and_the_number_that_wait_is_limited() {
    let station = station();
    let mut logger = connect(station.addr(), SuitePeer::FathomLogger, "logger");
    let mut plugin = connect(station.addr(), SuitePeer::Plugin, "plugin");
    let ask = |session: &mut Session, id: usize| {
        let request = LookupRequest {
            request_id: id.to_string(),
            call: "K1ABC".into(),
        };
        session
            .send(&SuiteEvent::LookupRequest { request })
            .unwrap();
    };
    ask(&mut plugin, 1);
    let told = heard(&mut plugin, Duration::from_millis(200));
    assert!(matches!(&told[..], [SuiteEvent::Fault { .. }]), "{told:?}");
    let mut app = connect(station.addr(), SuitePeer::FathomDigital, "digital");
    for id in 0..17 {
        ask(&mut app, id);
    }
    let told = heard(&mut app, Duration::from_millis(300));
    assert!(
        matches!(&told[..], [SuiteEvent::LookupAnswer { answer }] if answer.request_id == "16"),
        "{told:?}"
    );
    assert_eq!(heard(&mut logger, Duration::from_millis(100)).len(), 16);
}
