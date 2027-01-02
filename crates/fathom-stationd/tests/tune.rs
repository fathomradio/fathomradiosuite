// SPDX-License-Identifier: GPL-2.0-or-later

//! Tuning requests with an answer, the CW pitch and the data input (API 1.49).

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::thread;
use std::time::{Duration, Instant};

use fathom_client::{Identity, LeasePtt, TxAudio};
use fathom_ipc::{
    open, tune_radio, ConnectOptions, Session, StationLink, SuiteEvent, SuitePeer, TuneRequest,
};
use fathom_rig::ptt::Ptt;
use fathom_rig::rigctld::fake::FakeRigctld;
use fathom_rig::{Backend, RigOptions};
use fathom_stationd::{start, Config, Running};

fn station(rig: &FakeRigctld, passive_rx: bool) -> Running {
    start(Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        rig: RigOptions {
            passive_rx,
            backend: Backend::Rigctld { addr: rig.addr() },
        },
        passive_rx,
        ..Config::default()
    })
    .unwrap()
}

fn watcher(addr: SocketAddr) -> Session {
    let options = ConnectOptions {
        addr,
        peer: SuitePeer::FathomLogger,
        client: "logger".into(),
        ..ConnectOptions::default()
    };
    match open(&options).unwrap() {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => panic!("no station: {reason}"),
    }
}

/// What a click on a CW signal at 7030 kHz asks for, with a pitch of 600 Hz.
fn click() -> TuneRequest {
    let dials = [("LSB", 7_030_600), ("USB", 7_029_400)];
    TuneRequest {
        freq_hz: 7_030_000,
        by_mode: dials.map(|(m, hz)| (m.to_string(), hz)).into(),
        ..TuneRequest::default()
    }
}

fn tune(station: &Running, request: TuneRequest) -> fathom_ipc::TuneAnswer {
    tune_radio(station.addr(), SuitePeer::FathomCw, request).unwrap()
}

#[test]
fn the_dial_fits_the_mode_that_the_band_brings() {
    let rig = FakeRigctld::start();
    {
        let mut state = rig.state();
        state.frequency = 14_030_000;
        state.mode = "USB".into();
        state.band_memory = Some("LSB".into());
    }
    let station = station(&rig, true);
    let answer = tune(&station, click());
    assert_eq!(answer.problem, "");
    assert_eq!((answer.freq_hz, answer.mode.as_str()), (7_030_600, "LSB"));
    assert_eq!(rig.state().frequency, 7_030_600);

    // A mode that is asked for decides the dial.
    let wanted = TuneRequest {
        mode: Some("CW".into()),
        ..click()
    };
    let answer = tune(&station, wanted);
    assert_eq!((answer.freq_hz, answer.mode.as_str()), (7_030_000, "CW"));
    assert!(!rig.state().commands.iter().any(|c| c.starts_with('T')));
}

#[test]
fn only_the_app_that_asked_gets_the_answer() {
    let rig = FakeRigctld::start();
    let station = station(&rig, true);
    let mut logger = watcher(station.addr());
    rig.state().refuse = Some("F 7030000".into());
    let plain = TuneRequest {
        by_mode: BTreeMap::new(),
        ..click()
    };
    let answer = tune(&station, plain.clone());
    assert!(!answer.problem.is_empty());
    assert_eq!(answer.freq_hz, 0);
    rig.state().refuse = None;
    assert_eq!(tune(&station, plain).freq_hz, 7_030_000);
    let until = Instant::now() + Duration::from_millis(300);
    while Instant::now() < until {
        let event = logger.recv_timeout(Duration::from_millis(20)).unwrap();
        assert!(!matches!(event, Some(SuiteEvent::TuneAnswer { .. })));
    }
}

#[test]
fn the_pitch_is_reported_when_the_radio_tells_it() {
    let rig = FakeRigctld::start();
    rig.state().cw_pitch = Some(650);
    let told = station(&rig, true);
    let mut logger = watcher(told.addr());
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        assert!(Instant::now() < until, "no pitch");
        if let Some(SuiteEvent::RigState { snapshot }) =
            logger.recv_timeout(Duration::from_millis(50)).unwrap()
        {
            if snapshot.cw_pitch_hz == Some(650) {
                break;
            }
        }
    }

    // One that does not is asked once.
    let silent = FakeRigctld::start();
    let _station = station(&silent, true);
    thread::sleep(Duration::from_millis(1300));
    let state = silent.state();
    let asked = state.commands.iter().filter(|c| *c == "l CWPITCH").count();
    assert_eq!(asked, 1, "{:?}", state.commands);
}

#[test]
fn a_lease_keys_with_the_audio_it_asked_for_and_the_next_one_as_usual() {
    let rig = FakeRigctld::start();
    let station = station(&rig, false);
    let who = |name: &str| Identity::new(SuitePeer::FathomDigital, name, "0");
    let hold = Duration::from_secs(10);
    let keys = || {
        let state = rig.state();
        let keys = state.commands.iter().filter(|c| c.starts_with("T "));
        keys.filter(|c| *c != "T 0").cloned().collect::<Vec<_>>()
    };
    let mut data = LeasePtt::request(station.addr(), &who("digital"), hold)
        .unwrap()
        .with_audio(TxAudio::Data);
    data.set(true).unwrap();
    data.set(false).unwrap();
    assert_eq!(keys(), ["T 3"]);
    drop(data);
    let until = Instant::now() + Duration::from_secs(2);
    let mut usual = loop {
        match LeasePtt::request(station.addr(), &who("cw"), hold) {
            Ok(lease) => break lease,
            Err(err) => assert!(Instant::now() < until, "{err}"),
        }
    };
    usual.set(true).unwrap();
    usual.set(false).unwrap();
    assert_eq!(keys(), ["T 3", "T 1"]);
}
