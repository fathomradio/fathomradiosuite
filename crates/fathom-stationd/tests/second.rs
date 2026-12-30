// SPDX-License-Identifier: GPL-2.0-or-later

//! The radio's second dial, on a simulated radio.

use std::time::{Duration, Instant};

use fathom_ipc::{
    open, report_of, ConnectOptions, SecondDial, Session, StationLink, SuiteEvent, SuitePeer,
};
use fathom_rig::rigctld::fake::FakeRigctld;
use fathom_rig::{Backend, RigOptions};
use fathom_stationd::{start_with, Config, RadiosConfig, Running};

struct Bench {
    rig: FakeRigctld,
    station: Running,
    dir: std::path::PathBuf,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn config(rig: &FakeRigctld, passive: bool) -> Config {
    Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        rig: RigOptions {
            passive_rx: passive,
            backend: Backend::Rigctld { addr: rig.addr() },
        },
        passive_rx: passive,
        second_vfo: "VFOB".into(),
        ..Config::default()
    }
}

/// The station keys through the radio itself, so the order on the wire counts.
fn bench(name: &str) -> Bench {
    let rig = FakeRigctld::start();
    {
        let mut state = rig.state();
        state.frequency = 14_025_000;
        state.mode = "CW".into();
        state.tx_frequency = 7_030_000;
        state.mode_b = "USB".into();
    }
    let dir = std::env::temp_dir().join(format!("fathom-second-{name}-{}", std::process::id()));
    let config = Config {
        radios: Some(RadiosConfig::new(&dir, name)),
        ..config(&rig, false)
    };
    let station = start_with(config, None).unwrap();
    Bench { rig, station, dir }
}

impl Bench {
    fn second(&self) -> SecondDial {
        let report = report_of(self.station.addr(), SuitePeer::FathomCw);
        report.unwrap().unwrap().second.unwrap()
    }

    fn app(&self) -> Session {
        let options = ConnectOptions {
            addr: self.station.addr(),
            client: "app".into(),
            timeout: Duration::from_secs(2),
            ..ConnectOptions::default()
        };
        match open(&options).unwrap() {
            StationLink::Live(session) => session,
            StationLink::Standalone { reason } => panic!("{reason}"),
        }
    }
}

fn until(what: &str, mut is: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(8);
    while !is() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn hear<T>(app: &mut Session, what: impl Fn(&SuiteEvent) -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(8);
    loop {
        assert!(Instant::now() < end, "the station did not say it");
        if let Some(got) = app
            .recv_timeout(Duration::from_millis(100))
            .unwrap()
            .as_ref()
            .and_then(&what)
        {
            return got;
        }
    }
}

fn key(app: &mut Session) -> u64 {
    let client = "app".to_string();
    app.send(&SuiteEvent::PttRequest {
        client: client.clone(),
        hold_ms: 5_000,
    })
    .unwrap();
    let lease = hear(app, |e| match e {
        SuiteEvent::PttGrant { lease, .. } => Some(*lease),
        _ => None,
    });
    app.send(&SuiteEvent::PttKey { client, lease }).unwrap();
    lease
}

#[test]
fn it_is_read_set_and_swapped_and_the_first_stays_selected() {
    let bench = bench("read");
    until("it is read", || bench.second().freq_hz == 7_030_000);
    let second = bench.second();
    assert_eq!((second.vfo.as_str(), second.mode.as_str()), ("VFOB", "USB"));
    assert!(second.problem.is_none() && !second.selected);
    assert!(!bench.rig.state().on_b);

    let mut app = bench.app();
    app.send(&SuiteEvent::SetSecond {
        freq_hz: 21_030_000,
        mode: Some("CW".into()),
    })
    .unwrap();
    until("it is set", || bench.second().freq_hz == 21_030_000);
    {
        let state = bench.rig.state();
        assert_eq!((state.frequency, state.mode.as_str()), (14_025_000, "CW"));
        assert_eq!(state.mode_b, "CW");
        assert!(!state.on_b);
    }
    app.send(&SuiteEvent::SwapDials).unwrap();
    until("the first dial moved", || {
        bench.rig.state().frequency == 21_030_000
    });
    until("both are told", || bench.second().freq_hz == 14_025_000);
    let dial = report_of(bench.station.addr(), SuitePeer::FathomCw);
    assert_eq!(dial.unwrap().unwrap().rig.freq_hz, 21_030_000);
    assert!(!bench.rig.state().on_b);
}

#[test]
fn nothing_is_selected_while_the_radio_transmits() {
    let bench = bench("keyed");
    until("it is read", || bench.second().freq_hz == 7_030_000);
    // A hand key: the station can only ask.
    bench.rig.state().hand_keyed = true;
    std::thread::sleep(Duration::from_millis(200));
    bench.rig.state().commands.clear();
    let mut app = bench.app();
    app.send(&SuiteEvent::SwapDials).unwrap();
    let why = hear(&mut app, |e| match e {
        SuiteEvent::Fault { text } => Some(text.clone()),
        _ => None,
    });
    assert_eq!(why, "the radio transmits");
    std::thread::sleep(Duration::from_millis(3500));
    let state = bench.rig.state();
    assert!(
        !state
            .commands
            .iter()
            .any(|c| c.starts_with(['V', 'G', 'F'])),
        "{:?}",
        state.commands
    );
    drop(state);
    bench.rig.state().hand_keyed = false;

    // An app holds the transmitter.
    key(&mut app);
    until("it is keyed", || bench.rig.state().ptt);
    bench.rig.state().commands.clear();
    app.send(&SuiteEvent::SwapDials).unwrap();
    let why = hear(&mut app, |e| match e {
        SuiteEvent::Fault { text } => Some(text.clone()),
        _ => None,
    });
    assert_eq!(why, "the transmitter is in use");
    std::thread::sleep(Duration::from_millis(3500));
    let state = bench.rig.state();
    assert!(!state.commands.iter().any(|c| c.starts_with('V')));
}

#[test]
fn it_never_keys_or_tunes_while_the_other_one_is_left_selected() {
    let bench = bench("astray");
    until("it is read", || bench.second().freq_hz == 7_030_000);
    bench.rig.state().refuse = Some("V VFOA".into());
    until("the problem is told", || {
        bench
            .second()
            .problem
            .is_some_and(|p| p.contains("could not be selected again"))
    });
    assert!(bench.rig.state().on_b);
    bench.rig.state().commands.clear();
    let mut app = bench.app();
    app.send(&SuiteEvent::Qsy {
        freq_hz: 3_530_000,
        mode: None,
        call: String::new(),
    })
    .unwrap();
    hear(&mut app, |e| {
        matches!(e, SuiteEvent::Fault { .. }).then_some(())
    });
    key(&mut app);
    std::thread::sleep(Duration::from_millis(800));
    {
        let state = bench.rig.state();
        assert!(!state.ptt);
        assert!(
            !state
                .commands
                .iter()
                .any(|c| c == "T 1" || c.starts_with('F')),
            "{:?}",
            state.commands
        );
        assert_eq!(state.tx_frequency, 7_030_000);
    }
    // It is brought home as soon as the radio takes the command.
    bench.rig.state().refuse = None;
    until("the first one is selected", || !bench.rig.state().on_b);
}

#[test]
fn a_mode_that_is_refused_leaves_the_second_dial_where_it_was() {
    let bench = bench("refused");
    until("it is read", || bench.second().freq_hz == 7_030_000);
    bench.rig.state().refuse = Some("M FM 0".into());
    let mut app = bench.app();
    app.send(&SuiteEvent::SetSecond {
        freq_hz: 145_500_000,
        mode: Some("FM".into()),
    })
    .unwrap();
    hear(&mut app, |e| {
        matches!(e, SuiteEvent::Fault { .. }).then_some(())
    });
    let state = bench.rig.state();
    assert_eq!(state.tx_frequency, 7_030_000);
    assert!(!state.on_b);
}

#[test]
fn passive_receive_never_reads_it() {
    let rig = FakeRigctld::start();
    let err = start_with(config(&rig, true), None).err().unwrap();
    assert!(err.to_string().contains("--arm-tx"), "{err}");
    assert!(rig.state().commands.is_empty());
}
