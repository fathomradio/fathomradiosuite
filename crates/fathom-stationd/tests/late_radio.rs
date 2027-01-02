// SPDX-License-Identifier: GPL-2.0-or-later

//! A radio that turns up after the station, and tuning that has to wait.

use std::net::{SocketAddr, TcpListener};
use std::thread;
use std::time::{Duration, Instant};

use fathom_ipc::{open, ConnectOptions, Session, StationLink, SuiteEvent, SuitePeer};
use fathom_rig::kenwood::fake::{serve, FakeKenwood};
use fathom_rig::ptt::{FakePtt, Ptt};
use fathom_rig::rigctld::fake::FakeRigctld;
use fathom_rig::{Backend, RigOptions};
use fathom_stationd::{start, start_with, Config};

fn config(backend: Backend, passive_rx: bool) -> Config {
    Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        rig: RigOptions {
            passive_rx,
            backend,
        },
        passive_rx,
        ..Config::default()
    }
}

fn connect(addr: SocketAddr, peer: SuitePeer, client: &str) -> Session {
    let options = ConnectOptions {
        addr,
        peer,
        client: client.into(),
        timeout: Duration::from_secs(2),
        ..ConnectOptions::default()
    };
    match open(&options).unwrap() {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => panic!("no station: {reason}"),
    }
}

fn wait_for<T>(session: &mut Session, mut pick: impl FnMut(SuiteEvent) -> Option<T>) -> T {
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        let event = session.recv_timeout(Duration::from_millis(50)).unwrap();
        if let Some(found) = event.and_then(&mut pick) {
            return found;
        }
    }
    panic!("timed out waiting for an event");
}

fn fault(event: SuiteEvent) -> Option<String> {
    match event {
        SuiteEvent::Fault { text } => Some(text),
        _ => None,
    }
}

fn dial(freq_hz: u64, mode: Option<&str>) -> SuiteEvent {
    SuiteEvent::SetDial {
        freq_hz,
        mode: mode.map(str::to_string),
        passband_hz: None,
    }
}

#[test]
fn a_radio_switched_on_after_the_station_is_found_and_unkeyed_first() {
    let holder = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = holder.local_addr().unwrap();
    drop(holder);
    let station = start(config(Backend::Kenwood { addr }, false)).unwrap();
    let mut app = connect(station.addr(), SuitePeer::FathomDigital, "digital");

    app.send(&dial(7_074_000, None)).unwrap();
    let why = wait_for(&mut app, fault);
    assert!(why.contains("not there"), "{why}");

    let listener = TcpListener::bind(addr).unwrap();
    let state = FakeKenwood::state_only();
    state.lock().unwrap().ptt = true;
    let radio = std::sync::Arc::clone(&state);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            serve(stream, &radio);
        }
    });
    let found = wait_for(&mut app, |event| match event {
        SuiteEvent::RigState { snapshot } if snapshot.radio == "kenwood" => Some(snapshot),
        _ => None,
    });
    assert_eq!((found.freq_hz, found.mode.as_str()), (14_025_000, "CW"));
    let state = state.lock().unwrap();
    assert!(!state.ptt, "{:?}", state.commands);
    let first = |verb: &str| state.commands.iter().position(|c| c == verb);
    assert!(first("RX") < first("FA"), "{:?}", state.commands);
}

#[test]
fn a_late_radio_hears_no_ptt_from_a_station_that_only_receives() {
    let holder = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = holder.local_addr().unwrap();
    drop(holder);
    let station = start(config(Backend::Kenwood { addr }, true)).unwrap();
    let mut app = connect(station.addr(), SuitePeer::FathomDigital, "digital");
    let listener = TcpListener::bind(addr).unwrap();
    let state = FakeKenwood::state_only();
    let radio = std::sync::Arc::clone(&state);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            serve(stream, &radio);
        }
    });
    wait_for(&mut app, |event| match event {
        SuiteEvent::RigState { snapshot } if snapshot.radio == "kenwood" => Some(()),
        _ => None,
    });
    let state = state.lock().unwrap();
    assert!(
        !state.commands.iter().any(|c| c == "RX" || c == "TX"),
        "{:?}",
        state.commands
    );
}

#[test]
fn nothing_moves_the_radio_while_an_app_transmits() {
    let rig = FakeRigctld::start();
    let fake = FakePtt::new();
    let station = start_with(
        config(Backend::Rigctld { addr: rig.addr() }, false),
        Some(Box::new(fake.clone()) as Box<dyn Ptt>),
    )
    .unwrap();
    let mut cw = connect(station.addr(), SuitePeer::FathomCw, "cw");
    let mut logger = connect(station.addr(), SuitePeer::FathomLogger, "logger");
    cw.send(&SuiteEvent::PttRequest {
        client: "cw".into(),
        hold_ms: 10_000,
    })
    .unwrap();
    let lease = wait_for(&mut cw, |event| match event {
        SuiteEvent::PttGrant { lease, .. } => Some(lease),
        _ => None,
    });

    // A turn that is held and not used moves nobody out of the way.
    logger.send(&dial(7_010_000, None)).unwrap();
    wait_for(&mut logger, |event| match event {
        SuiteEvent::RigState { snapshot } if snapshot.freq_hz == 7_010_000 => Some(()),
        _ => None,
    });

    let client = || "cw".to_string();
    cw.send(&SuiteEvent::PttKey {
        client: client(),
        lease,
    })
    .unwrap();
    wait_for(&mut cw, |event| match event {
        SuiteEvent::PttState { keyed: true, .. } => Some(()),
        _ => None,
    });
    let moves = [
        dial(7_020_000, Some("CW")),
        SuiteEvent::Qsy {
            freq_hz: 7_030_000,
            mode: None,
            call: String::new(),
        },
        SuiteEvent::SetSplit {
            enabled: true,
            tx_freq_hz: Some(7_040_000),
        },
    ];
    for order in moves {
        logger.send(&order).unwrap();
        let why = wait_for(&mut logger, fault);
        assert!(why.contains("transmits"), "{why}");
    }
    assert_eq!(rig.state().frequency, 7_010_000);
    assert!(fake.is_keyed());

    cw.send(&SuiteEvent::PttUnkey {
        client: client(),
        lease,
    })
    .unwrap();
    wait_for(&mut cw, |event| match event {
        SuiteEvent::PttState { keyed: false, .. } => Some(()),
        _ => None,
    });
    logger.send(&dial(7_020_000, None)).unwrap();
    wait_for(&mut logger, |event| match event {
        SuiteEvent::RigState { snapshot } if snapshot.freq_hz == 7_020_000 => Some(()),
        _ => None,
    });
}

#[test]
fn a_dial_on_another_band_keeps_the_mode_that_was_asked_for() {
    let rig = FakeRigctld::start();
    {
        let mut state = rig.state();
        state.frequency = 14_074_000;
        state.mode = "PKTUSB".into();
        state.band_memory = Some("LSB".into());
    }
    let station = start(config(Backend::Rigctld { addr: rig.addr() }, true)).unwrap();
    let mut app = connect(station.addr(), SuitePeer::FathomDigital, "digital");
    wait_for(&mut app, |event| match event {
        SuiteEvent::RigState { snapshot } if snapshot.freq_hz == 14_074_000 => Some(()),
        _ => None,
    });
    app.send(&dial(7_074_000, Some("PKTUSB"))).unwrap();
    // The band memory shows with the first look at the mode.
    let until = Instant::now() + Duration::from_secs(5);
    let set = |rig: &FakeRigctld| {
        let state = rig.state();
        state
            .commands
            .iter()
            .filter(|c| **c == "M PKTUSB 0")
            .count()
    };
    while set(&rig) < 2 {
        assert!(Instant::now() < until, "{:?}", rig.state().commands);
        thread::sleep(Duration::from_millis(20));
    }
    thread::sleep(Duration::from_millis(600));
    let state = rig.state();
    assert_eq!(
        (state.frequency, state.mode.as_str()),
        (7_074_000, "PKTUSB"),
        "{:?}",
        state.commands
    );
}
