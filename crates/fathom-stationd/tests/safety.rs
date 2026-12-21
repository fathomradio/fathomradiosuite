// SPDX-License-Identifier: MIT

//! Station rules: one PTT lease, loopback only, passive receive, standalone fallback.

use std::net::{TcpListener, UdpSocket};
use std::thread;
use std::time::{Duration, Instant};

use fathom_ipc::wsjtx::{self, Status, WsjtxMessage};
use fathom_ipc::{
    open, probe, ConnectOptions, Probe, ReleaseReason, RigHub, Session, StationLink, SuiteEvent,
    SuitePeer,
};
use fathom_rig::ptt::{FakePtt, Ptt};
use fathom_rig::rigctld::fake::FakeRigctld;
use fathom_rig::{Backend, RigOptions, RigctldConfig};
use fathom_stationd::{start_with, Config};

fn idle() -> Config {
    Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        ..Config::default()
    }
}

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

fn wait_for(session: &mut Session, pred: impl Fn(&SuiteEvent) -> bool) -> SuiteEvent {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if Instant::now() >= deadline {
            panic!("timed out waiting for an event");
        }
        match session.recv_timeout(Duration::from_millis(50)).unwrap() {
            Some(event) if pred(&event) => return event,
            Some(_) => continue,
            None => continue,
        }
    }
}

fn wait_until(mut pred: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if pred() {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("condition was not met");
}

#[test]
fn a_missing_station_is_standalone_and_the_app_keeps_its_own_hub() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    let options = ConnectOptions {
        addr,
        peer: SuitePeer::FathomCw,
        client: "cw".into(),
        timeout: Duration::from_millis(300),
        ..ConnectOptions::default()
    };
    match open(&options).unwrap() {
        StationLink::Standalone { reason } => assert!(!reason.is_empty(), "{reason}"),
        StationLink::Live(_) => panic!("nothing is listening"),
    }
    assert!(matches!(probe(&options).unwrap(), Probe::Absent { .. }));
    let mut hub = RigHub::new();
    hub.claim(SuitePeer::FathomCw).unwrap();
    assert_eq!(hub.owner(), Some(SuitePeer::FathomCw));
}

#[test]
fn the_listener_refuses_a_non_loopback_address() {
    let mut config = idle();
    config.listen = "0.0.0.0:7311".parse().unwrap();
    assert!(start_with(config, None).is_err());

    let mut config = idle();
    config.listen = "192.0.2.1:7311".parse().unwrap();
    assert!(start_with(config, None).is_err());

    let mut config = idle();
    config.wsjtx = Some("192.0.2.1:2237".parse().unwrap());
    assert!(start_with(config, None).is_err());

    let mut config = idle();
    config.rig = RigOptions {
        passive_rx: true,
        backend: Backend::Rigctld {
            addr: "192.0.2.1:4532".parse().unwrap(),
        },
    };
    assert!(start_with(config, None).is_err());
}

#[test]
fn managed_rigctld_stays_off_unless_the_operator_asks() {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        manage_rigctld: false,
        rig: RigOptions {
            passive_rx: true,
            backend: Backend::ManagedRigctld(RigctldConfig {
                program: "/bin/sh".into(),
                ..RigctldConfig::default()
            }),
        },
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    assert!(
        station.radio_reason().contains("off"),
        "{}",
        station.radio_reason()
    );
}

#[test]
fn passive_receive_does_not_send_ptt_or_retune_from_a_datagram() {
    let rig = FakeRigctld::start();
    let mut config = idle();
    config.passive_rx = true;
    config.rig = RigOptions {
        passive_rx: true,
        backend: Backend::Rigctld { addr: rig.addr() },
    };
    config.wsjtx = Some("127.0.0.1:0".parse().unwrap());
    let station = start_with(config, None).unwrap();
    wait_until(|| rig.state().commands.iter().any(|command| command == "f"));

    let mut client = connect(station.addr(), SuitePeer::FathomDigital, "digital");
    client
        .send(&SuiteEvent::PttRequest {
            client: "digital".into(),
            hold_ms: 5_000,
        })
        .unwrap();
    match wait_for(&mut client, |event| {
        matches!(event, SuiteEvent::PttDeny { .. })
    }) {
        SuiteEvent::PttDeny { holder, .. } => assert_eq!(holder, "passive receive"),
        other => panic!("expected a deny, got {other:?}"),
    }
    client
        .send(&SuiteEvent::PttKey {
            client: "digital".into(),
            lease: 1,
        })
        .unwrap();
    client
        .send(&SuiteEvent::SetDial {
            freq_hz: 7_074_000,
            mode: None,
            passband_hz: None,
        })
        .unwrap();
    wait_until(|| rig.state().frequency == 7_074_000);

    let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
    let mut status = Status::empty("WSJT-X", 10_138_700, "FT8");
    status.transmitting = true;
    status.tx_enabled = true;
    status.de_call = "N0CALL".into();
    wsjtx::send_message(
        &sender,
        station.wsjtx_addr().unwrap(),
        &WsjtxMessage::Status(status),
    )
    .unwrap();
    match wait_for(&mut client, |event| {
        matches!(event, SuiteEvent::Dial { .. })
    }) {
        SuiteEvent::Dial {
            freq_hz, source, ..
        } => {
            assert_eq!(freq_hz, 10_138_700);
            assert_eq!(source, SuitePeer::WsjtX);
        }
        other => panic!("expected a dial observation, got {other:?}"),
    }
    thread::sleep(Duration::from_millis(200));
    let state = rig.state();
    assert_eq!(state.frequency, 7_074_000);
    assert!(!state.ptt);
    assert!(state.commands.iter().all(|command| {
        let verb = command.split_whitespace().next().unwrap_or("");
        verb != "t" && verb != "T"
    }));
    assert!(!station.is_keyed());
}

#[test]
fn one_client_holds_the_lease_and_disconnect_unkeys() {
    let fake = FakePtt::new();
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        passive_rx: false,
        max_key: Duration::from_secs(30),
        max_lease: Duration::from_secs(30),
        ..Config::default()
    };
    let station = start_with(config, Some(Box::new(fake.clone()) as Box<dyn Ptt>)).unwrap();
    let mut cw = connect(station.addr(), SuitePeer::FathomCw, "cw");
    let mut modem = connect(station.addr(), SuitePeer::FathomModem, "modem");
    cw.send(&SuiteEvent::Claim {
        peer: SuitePeer::FathomCw,
        client: "cw".into(),
    })
    .unwrap();
    match wait_for(&mut cw, |event| {
        matches!(event, SuiteEvent::ClaimDenied { .. })
    }) {
        SuiteEvent::ClaimDenied { owner, .. } => assert_eq!(owner, SuitePeer::Station),
        other => panic!("expected claim denied, got {other:?}"),
    }

    cw.send(&SuiteEvent::PttRequest {
        client: "cw".into(),
        hold_ms: 10_000,
    })
    .unwrap();
    let lease = match wait_for(&mut cw, |event| {
        matches!(event, SuiteEvent::PttGrant { .. })
    }) {
        SuiteEvent::PttGrant { lease, client, .. } => {
            assert_eq!(client, "cw");
            lease
        }
        other => panic!("expected a grant, got {other:?}"),
    };
    modem
        .send(&SuiteEvent::PttRequest {
            client: "modem".into(),
            hold_ms: 10_000,
        })
        .unwrap();
    match wait_for(&mut modem, |event| {
        matches!(event, SuiteEvent::PttDeny { .. })
    }) {
        SuiteEvent::PttDeny { holder, .. } => assert_eq!(holder, "cw"),
        other => panic!("expected a deny, got {other:?}"),
    }

    cw.send(&SuiteEvent::PttKey {
        client: "cw".into(),
        lease,
    })
    .unwrap();
    wait_until(|| fake.is_keyed() && station.is_keyed());
    modem
        .send(&SuiteEvent::PttKey {
            client: "modem".into(),
            lease,
        })
        .unwrap();
    match wait_for(&mut modem, |event| {
        matches!(event, SuiteEvent::PttDeny { .. } | SuiteEvent::Fault { .. })
    }) {
        SuiteEvent::PttDeny { .. } | SuiteEvent::Fault { .. } => {}
        other => panic!("the second client keyed, got {other:?}"),
    }
    assert!(fake.is_keyed());

    drop(cw);
    wait_until(|| !fake.is_keyed() && !station.is_keyed());
    assert_eq!(station.watchdog_trips(), 0);
}

#[test]
fn same_name_sessions_cannot_share_a_transmit_lease() {
    let fake = FakePtt::new();
    let station = start_with(
        Config {
            passive_rx: false,
            ..idle()
        },
        Some(Box::new(fake.clone())),
    )
    .unwrap();
    let mut owner = connect(station.addr(), SuitePeer::FathomCw, "cw");
    let mut observer = connect(station.addr(), SuitePeer::FathomCw, "cw");
    let request = SuiteEvent::PttRequest {
        client: "cw".into(),
        hold_ms: 10_000,
    };
    owner.send(&request).unwrap();
    let grant = |s: &mut Session| match wait_for(s, |e| matches!(e, SuiteEvent::PttGrant { .. })) {
        SuiteEvent::PttGrant { lease, .. } => lease,
        _ => unreachable!(),
    };
    let lease = grant(&mut owner);
    assert_eq!(grant(&mut observer), lease);
    let key = SuiteEvent::PttKey {
        client: "cw".into(),
        lease,
    };
    observer.send(&key).unwrap();
    let response = wait_for(&mut observer, |e| {
        matches!(
            e,
            SuiteEvent::PttState { .. } | SuiteEvent::Fault { .. } | SuiteEvent::PttDeny { .. }
        )
    });
    assert!(!matches!(
        response,
        SuiteEvent::PttState { keyed: true, .. }
    ));
    assert!(!fake.is_keyed());
    owner.send(&key).unwrap();
    wait_until(|| fake.is_keyed());
    for event in [
        request.clone(),
        SuiteEvent::PttUnkey {
            client: "cw".into(),
            lease,
        },
        SuiteEvent::PttRelease {
            client: "cw".into(),
            lease,
        },
    ] {
        observer.send(&event).unwrap();
        wait_for(&mut observer, |e| {
            matches!(e, SuiteEvent::PttDeny { .. } | SuiteEvent::Fault { .. })
        });
    }
    drop(observer);
    owner.send(&request).unwrap();
    assert_eq!(grant(&mut owner), lease);
    assert!(fake.is_keyed());
    drop(owner);
    wait_until(|| !fake.is_keyed());
}

#[test]
fn the_watchdog_unkeys_a_lease_that_outruns_it() {
    let fake = FakePtt::new();
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        passive_rx: false,
        max_key: Duration::from_millis(150),
        max_lease: Duration::from_secs(30),
        ..Config::default()
    };
    let station = start_with(config, Some(Box::new(fake.clone()) as Box<dyn Ptt>)).unwrap();
    let mut cw = connect(station.addr(), SuitePeer::FathomCw, "cw");
    cw.send(&SuiteEvent::PttRequest {
        client: "cw".into(),
        hold_ms: 30_000,
    })
    .unwrap();
    let lease = match wait_for(&mut cw, |event| {
        matches!(event, SuiteEvent::PttGrant { .. })
    }) {
        SuiteEvent::PttGrant { lease, .. } => lease,
        other => panic!("expected a grant, got {other:?}"),
    };
    cw.send(&SuiteEvent::PttKey {
        client: "cw".into(),
        lease,
    })
    .unwrap();
    wait_until(|| fake.is_keyed());
    thread::sleep(Duration::from_millis(800));
    assert!(!fake.is_keyed(), "watchdog left the radio keyed");
    assert!(!station.is_keyed());
    assert!(station.watchdog_trips() >= 1);
    match wait_for(&mut cw, |event| {
        matches!(event, SuiteEvent::PttReleased { .. })
    }) {
        SuiteEvent::PttReleased {
            reason: ReleaseReason::Watchdog,
            ..
        } => {}
        other => panic!("expected a watchdog release, got {other:?}"),
    }
}

#[test]
fn split_is_published_to_the_other_client() {
    let station = start_with(idle(), None).unwrap();
    let mut logger = connect(station.addr(), SuitePeer::FathomLogger, "logger");
    let mut cw = connect(station.addr(), SuitePeer::FathomCw, "cw");
    cw.send(&SuiteEvent::SetSplit {
        enabled: true,
        tx_freq_hz: Some(14_075_000),
    })
    .unwrap();
    match wait_for(
        &mut logger,
        |event| matches!(event, SuiteEvent::RigState { snapshot } if snapshot.split),
    ) {
        SuiteEvent::RigState { snapshot } => {
            assert!(snapshot.split);
            assert_eq!(snapshot.tx_freq_hz, 14_075_000);
            assert_eq!(snapshot.owner, SuitePeer::Station);
        }
        other => panic!("expected rig state, got {other:?}"),
    }
}

#[test]
fn datagrams_sent_to_a_decoder_never_key_or_tune_and_a_reply_is_only_a_spot() {
    use fathom_ipc::wsjtx::{Color, Configure, HighlightCallsign, Reply};

    let rig = FakeRigctld::start();
    let mut config = idle();
    config.passive_rx = false;
    config.rig = RigOptions {
        passive_rx: false,
        backend: Backend::Rigctld { addr: rig.addr() },
    };
    config.wsjtx = Some("127.0.0.1:0".parse().unwrap());
    let station = start_with(config, None).unwrap();
    wait_until(|| rig.state().commands.iter().any(|command| command == "f"));
    let mut logger = connect(station.addr(), SuitePeer::FathomLogger, "logger");

    let id = String::from("WSJT-X");
    let inbound = [
        WsjtxMessage::HaltTx {
            id: id.clone(),
            auto_only: false,
        },
        WsjtxMessage::FreeText {
            id: id.clone(),
            text: "TNX 73".into(),
            send: true,
        },
        WsjtxMessage::Location {
            id: id.clone(),
            location: "FN31".into(),
        },
        WsjtxMessage::HighlightCallsign(HighlightCallsign {
            id: id.clone(),
            call: "K1AMXT".into(),
            background: Color::rgb(255, 255, 0),
            foreground: Color::INVALID,
            highlight_last: false,
        }),
        WsjtxMessage::Replay { id: id.clone() },
        WsjtxMessage::SwitchConfiguration {
            id: id.clone(),
            configuration: "Portable".into(),
        },
        WsjtxMessage::Configure(Configure {
            id: id.clone(),
            mode: "FT4".into(),
            freq_tolerance: u32::MAX,
            submode: String::new(),
            fast_mode: false,
            tr_period: u32::MAX,
            rx_df: 1_000,
            dx_call: "W1AMXY".into(),
            dx_grid: "FN31".into(),
            generate_messages: true,
        }),
        WsjtxMessage::Reply(Reply {
            id,
            millis: 60_000,
            snr: -9,
            delta_time: 0.2,
            delta_freq: 1_200,
            mode: "~".into(),
            message: "K1ABC N0CALL FN31".into(),
            low_confidence: false,
            modifiers: 0,
        }),
    ];
    let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
    let before = rig.state().commands.len();
    for message in &inbound {
        wsjtx::send_message(&sender, station.wsjtx_addr().unwrap(), message).unwrap();
    }

    // The Reply, sent last, arrives as a spot to review. Nothing before it
    // reaches the bus, and no event asks for transmit or a new dial.
    let deadline = Instant::now() + Duration::from_secs(2);
    let spot = loop {
        assert!(Instant::now() < deadline, "no spot for the reply");
        match logger.recv_timeout(Duration::from_millis(50)).unwrap() {
            Some(SuiteEvent::Spot { spot }) => break spot,
            Some(
                event @ (SuiteEvent::PttRequest { .. }
                | SuiteEvent::PttGrant { .. }
                | SuiteEvent::PttKey { .. }
                | SuiteEvent::PttState { .. }
                | SuiteEvent::Qsy { .. }
                | SuiteEvent::SetDial { .. }
                | SuiteEvent::MessageRequest { .. }),
            ) => panic!("a datagram produced {event:?}"),
            _ => {}
        }
    };
    assert_eq!(spot.peer, SuitePeer::WsjtX);
    assert_eq!(spot.comment, "K1ABC N0CALL FN31");
    // The sender of a directed message is the second call.
    assert_eq!(spot.call, "N0CALL");

    thread::sleep(Duration::from_millis(200));
    let state = rig.state();
    assert!(!state.ptt);
    assert!(!station.is_keyed());
    for command in &state.commands[before..] {
        let verb = command.split_whitespace().next().unwrap_or("");
        assert!(
            !matches!(verb, "t" | "T" | "F" | "M" | "\\set_ptt" | "\\set_freq"),
            "a datagram sent {command:?} to the radio"
        );
    }
}
