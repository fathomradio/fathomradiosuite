// SPDX-License-Identifier: GPL-2.0-or-later

//! The radio's transmit power (station API 1.33), on a simulated radio.

use std::time::Duration;

use fathom_ipc::{radio_power, ConnectOptions, StationLink, SuiteEvent, SuitePeer};
use fathom_rig::rigctld::fake::FakeRigctld;
use fathom_rig::{Backend, RigOptions};
use fathom_stationd::{start_with, Config, Running};

fn station(rig: &FakeRigctld, passive: bool) -> Running {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        rig: RigOptions {
            passive_rx: passive,
            backend: Backend::Rigctld { addr: rig.addr() },
        },
        passive_rx: passive,
        ..Config::default()
    };
    start_with(config, None).unwrap()
}

/// The radio's power, and how often it was told one.
fn at(rig: &FakeRigctld) -> (Option<u8>, usize) {
    let state = rig.state();
    let told = state.commands.iter().filter(|c| c.starts_with("L "));
    (state.power, told.count())
}

#[test]
fn it_is_read_and_set_on_request_and_never_while_the_transmitter_is_in_use() {
    let rig = FakeRigctld::start();
    rig.state().power = Some(20);
    let station = station(&rig, false);
    let ask = |percent| radio_power(station.addr(), SuitePeer::FathomDigital, percent).unwrap();
    let seen = ask(None);
    assert_eq!((seen.percent, seen.problem.as_str()), (Some(20), ""));
    assert_eq!(seen.keyed_by, "rigctld, as it was started");
    assert_eq!(at(&rig).1, 0, "reading sets nothing");
    assert_eq!(ask(Some(35)).percent, Some(35));
    assert_eq!(at(&rig), (Some(35), 1));
    // An armed station makes sure once that the radio is not keyed.
    let ptt: Vec<_> = rig
        .state()
        .commands
        .iter()
        .filter(|c| c.starts_with('T'))
        .cloned()
        .collect();
    assert!(ptt.iter().all(|c| c == "T 0"), "{ptt:?}");

    // Keyed by hand.
    rig.state().hand_keyed = true;
    assert_eq!(ask(Some(90)).problem, "the radio transmits");
    rig.state().hand_keyed = false;

    // Another app holds the transmitter.
    let options = ConnectOptions {
        addr: station.addr(),
        peer: SuitePeer::FathomModem,
        client: "modem".into(),
        ..ConnectOptions::default()
    };
    let StationLink::Live(mut modem) = fathom_ipc::open(&options).unwrap() else {
        panic!("no station");
    };
    modem
        .send(&SuiteEvent::PttRequest {
            client: "modem".into(),
            hold_ms: 10_000,
        })
        .unwrap();
    let mut granted = false;
    while !granted {
        let event = modem.recv_timeout(Duration::from_secs(5)).unwrap();
        granted = matches!(event.expect("a lease"), SuiteEvent::PttGrant { .. });
    }
    assert_eq!(ask(Some(90)).problem, "the transmitter is in use");
    assert_eq!(at(&rig), (Some(35), 1));

    // A plugin is refused without asking the radio.
    let options = ConnectOptions {
        peer: SuitePeer::Plugin,
        client: "plugin".into(),
        ..options
    };
    let StationLink::Live(mut plugin) = fathom_ipc::open(&options).unwrap() else {
        panic!("no station");
    };
    let request = fathom_ipc::PowerRequest {
        request_id: "1".into(),
        percent: Some(100),
    };
    plugin.send(&SuiteEvent::PowerRequest { request }).unwrap();
    loop {
        match plugin.recv_timeout(Duration::from_secs(5)).unwrap() {
            Some(SuiteEvent::Fault { .. }) => break,
            Some(SuiteEvent::PowerAnswer { answer }) => panic!("{answer:?}"),
            Some(_) => {}
            None => panic!("no answer"),
        }
    }
    assert_eq!(at(&rig).1, 1);
}

#[test]
fn a_station_that_only_receives_leaves_it_alone_and_asks_nothing_about_ptt() {
    let rig = FakeRigctld::start();
    rig.state().power = Some(50);
    let station = station(&rig, true);
    let ask = |percent| radio_power(station.addr(), SuitePeer::FathomDigital, percent).unwrap();
    let seen = ask(None);
    assert_eq!((seen.percent, seen.keyed_by.as_str()), (Some(50), ""));
    assert!(ask(Some(5)).problem.contains("only receives"));
    assert_eq!(at(&rig), (Some(50), 0));
    // A radio that does not tell it is not told one either.
    rig.state().power = None;
    assert!(ask(None).problem.contains("does not tell"));
    let asked = |c: &String| c == "t" || c.starts_with("T ");
    assert!(!rig.state().commands.iter().any(asked));
}
