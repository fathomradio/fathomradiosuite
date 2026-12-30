// SPDX-License-Identifier: GPL-2.0-or-later

//! Wires that keep a station from keying its simulated radio.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use fathom_ipc::{
    open, ConnectOptions, ReleaseReason, Session, StationLink, SuiteEvent, SuitePeer,
};
use fathom_rig::ptt::FakePtt;
use fathom_rig::rigctld::fake::FakeRigctld;
use fathom_rig::{Backend, RigOptions};
use fathom_stationd::interlock::{End, Input, InterlockConfig, Simulated, Wire};
use fathom_stationd::{start_with, Config, Running};

fn station(end: End, wire: &Simulated, armed: bool) -> (FakeRigctld, FakePtt, Running) {
    let rig = FakeRigctld::start();
    let ptt = FakePtt::new();
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        rig: RigOptions {
            passive_rx: !armed,
            backend: Backend::Rigctld { addr: rig.addr() },
        },
        passive_rx: !armed,
        interlocks: vec![InterlockConfig {
            name: "Amplifier".into(),
            end,
            wire: Wire::Simulated(wire.clone()),
        }],
        ..Config::default()
    };
    let running = start_with(config, Some(Box::new(ptt.clone()))).unwrap();
    (rig, ptt, running)
}

struct App(Session);

impl App {
    fn new(addr: SocketAddr) -> Self {
        let options = ConnectOptions {
            addr,
            peer: SuitePeer::FathomCw,
            version: "0.1.0".into(),
            client: "cw".into(),
            timeout: Duration::from_secs(2),
        };
        let StationLink::Live(session) = open(&options).unwrap() else {
            panic!("the station did not answer");
        };
        Self(session)
    }

    fn hear<T>(&mut self, what: impl Fn(&SuiteEvent) -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(8);
        loop {
            assert!(Instant::now() < end, "the station did not say it");
            let event = self.0.recv_timeout(Duration::from_millis(50)).unwrap();
            if let Some(found) = event.as_ref().and_then(&what) {
                return found;
            }
        }
    }

    fn lease(&mut self) -> u64 {
        let (client, hold_ms) = ("cw".to_string(), 60_000);
        let ask = SuiteEvent::PttRequest { client, hold_ms };
        self.0.send(&ask).unwrap();
        self.hear(|e| match e {
            SuiteEvent::PttGrant { lease, .. } => Some(*lease),
            _ => None,
        })
    }

    fn key(&mut self, lease: u64) -> Result<(), String> {
        let client = "cw".to_string();
        self.0.send(&SuiteEvent::PttKey { client, lease }).unwrap();
        self.hear(|e| match e {
            SuiteEvent::PttState { keyed: true, .. } => Some(Ok(())),
            SuiteEvent::Fault { text } => Some(Err(text.clone())),
            _ => None,
        })
    }

    fn unkey(&mut self, lease: u64) {
        let client = "cw".to_string();
        self.0
            .send(&SuiteEvent::PttUnkey { client, lease })
            .unwrap();
        self.hear(|e| matches!(e, SuiteEvent::PttState { keyed: false, .. }).then_some(()));
    }

    fn ready(&mut self) -> Vec<bool> {
        let client = "cw".to_string();
        self.0
            .send(&SuiteEvent::DiagnosticsRequest { client })
            .unwrap();
        self.hear(|e| match e {
            SuiteEvent::Diagnostics { report } => {
                Some(report.interlocks.iter().map(|i| i.ready).collect())
            }
            _ => None,
        })
    }
}

#[test]
fn an_interlock_that_opens_ends_the_transmission_and_the_turn() {
    let wire = Simulated::new();
    let (_rig, ptt, running) = station(End::Contact(Input::Dsr), &wire, true);
    let mut app = App::new(running.addr());
    assert_eq!(app.ready(), [false]);
    let lease = app.lease();
    assert_eq!(app.key(lease).unwrap_err(), "Amplifier is not ready");
    assert!(!ptt.log().iter().any(|(on, _)| *on), "never told to key");

    wire.set_input(true);
    assert_eq!(app.ready(), [true]);
    app.key(lease).unwrap();
    assert!(ptt.is_keyed());
    wire.set_input(false);
    let reason = app.hear(|e| match e {
        SuiteEvent::PttReleased { reason, .. } => Some(*reason),
        _ => None,
    });
    assert_eq!(reason, ReleaseReason::Shutdown);
    let text = app.hear(|e| match e {
        SuiteEvent::Fault { text } => Some(text.clone()),
        _ => None,
    });
    assert_eq!(text, "stopped transmitting: Amplifier is not ready");
    assert!(!ptt.is_keyed());

    // Its turn is over: nothing goes out again by itself.
    wire.set_input(true);
    let client = "cw".to_string();
    app.0.send(&SuiteEvent::PttKey { client, lease }).unwrap();
    app.hear(|e| matches!(e, SuiteEvent::PttDeny { .. }).then_some(()));
    assert!(!ptt.is_keyed());
}

#[test]
fn stations_of_two_computers_take_turns_over_a_cable() {
    let (near, far) = Simulated::cable();
    let (_rig, first, one) = station(End::OtherComputer, &near, true);
    let mut a = App::new(one.addr());
    let mine = a.lease();
    let why = a.key(mine).unwrap_err();
    assert!(why.contains("station or the cable is off"), "{why}");

    let (_rig, second, two) = station(End::OtherComputer, &far, true);
    let mut b = App::new(two.addr());
    let theirs = b.lease();
    a.key(mine).unwrap();
    assert!(b.key(theirs).is_err());
    a.unkey(mine);
    b.key(theirs).unwrap();
    assert!(!first.is_keyed() && second.is_keyed());
    assert!(a.key(mine).is_err());
}

#[test]
fn a_receive_only_station_leaves_the_wires_alone() {
    let wire = Simulated::new();
    let (_rig, _ptt, running) = station(End::OtherComputer, &wire, false);
    assert!(App::new(running.addr()).ready().is_empty());
    assert!(!wire.output());
}
