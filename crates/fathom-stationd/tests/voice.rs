// SPDX-License-Identifier: GPL-2.0-or-later

//! Voice sending: the station relays its state and the arming, and keys
//! nothing for either.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use fathom_ipc::{
    open, BandMarker, BandMarkers, ConnectOptions, ContestState, MessagePhase, MessageState,
    Session, SignalAt, SignalsHeard, StationLink, SuiteEvent, SuitePeer, VoiceState, VoxArm,
    VoxState,
};
use fathom_stationd::{start_with, Config};

fn connect(addr: SocketAddr, client: &str) -> Session {
    connect_as(SuitePeer::FathomLogger, addr, client)
}

fn connect_as(peer: SuitePeer, addr: SocketAddr, client: &str) -> Session {
    let options = ConnectOptions {
        addr,
        peer,
        version: "0.1.0".into(),
        client: client.into(),
        timeout: Duration::from_secs(2),
    };
    match open(&options).unwrap() {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => panic!("no station: {reason}"),
    }
}

/// The first event `pick` takes, within `ms`. Nothing may be keyed meanwhile.
fn hear<T>(session: &mut Session, ms: u64, pick: impl Fn(&SuiteEvent) -> Option<T>) -> Option<T> {
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        if let Some(event) = session.recv_timeout(Duration::from_millis(20)).unwrap() {
            assert!(!matches!(event, SuiteEvent::PttState { keyed: true, .. }));
            if let Some(found) = pick(&event) {
                return Some(found);
            }
        }
    }
    None
}

#[test]
fn state_and_arming_reach_the_other_side_with_the_true_sender() {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    let mut logger = connect(station.addr(), "logger");
    let mut voice = connect(station.addr(), "fathom-voice");

    let armed = |arm: VoxArm| SuiteEvent::VoxArm { arm };
    logger
        .send(&armed(VoxArm {
            on: true,
            client: "someone-else".into(),
            ..VoxArm::default()
        }))
        .unwrap();
    let got = hear(&mut voice, 2_000, |e| match e {
        SuiteEvent::VoxArm { arm } => Some(arm.clone()),
        _ => None,
    });
    assert_eq!(got.unwrap().client, "logger");

    voice
        .send(&SuiteEvent::VoiceState {
            state: VoiceState {
                vox: VoxState::Armed,
                ..VoiceState::default()
            },
        })
        .unwrap();
    let got = hear(&mut logger, 2_000, |e| match e {
        SuiteEvent::VoiceState { state } => Some(state.clone()),
        _ => None,
    })
    .unwrap();
    assert_eq!(
        (got.vox, got.client.as_str()),
        (VoxState::Armed, "fathom-voice")
    );

    let done = |request_id: &str| SuiteEvent::MessageState {
        state: MessageState {
            request_id: request_id.into(),
            phase: MessagePhase::Sent,
            client: "someone-else".into(),
            ..MessageState::default()
        },
    };
    voice.send(&done("m1")).unwrap();
    let got = hear(&mut logger, 2_000, |e| match e {
        SuiteEvent::MessageState { state } => Some(state.clone()),
        _ => None,
    })
    .unwrap();
    assert_eq!(
        (got.request_id.as_str(), got.phase, got.client.as_str()),
        ("m1", MessagePhase::Sent, "fathom-voice")
    );
    voice.send(&done(" ")).unwrap();
    assert!(
        hear(&mut voice, 2_000, |e| matches!(e, SuiteEvent::Fault { .. })
            .then_some(()))
        .is_some()
    );

    // What is out of range goes back to who sent it, and nowhere else.
    logger
        .send(&armed(VoxArm {
            on: true,
            hang_ms: 60_000,
            ..VoxArm::default()
        }))
        .unwrap();
    assert!(hear(&mut logger, 2_000, |e| matches!(
        e,
        SuiteEvent::Fault { .. }
    )
    .then_some(()))
    .is_some());
    assert!(
        hear(&mut voice, 300, |e| matches!(e, SuiteEvent::VoxArm { .. })
            .then_some(()))
        .is_none()
    );
}

#[test]
fn only_the_logger_says_which_contest_it_is() {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    let mut logger = connect(station.addr(), "logger");
    let mut cw = connect_as(SuitePeer::FathomCw, station.addr(), "cw");
    let event = |unassisted| SuiteEvent::ContestState {
        state: ContestState {
            contest: "CQ-WW-CW".into(),
            exchange: "05".into(),
            unassisted,
            client: "someone-else".into(),
        },
    };
    let state = |e: &SuiteEvent| match e {
        SuiteEvent::ContestState { state } => Some(state.clone()),
        _ => None,
    };
    logger.send(&event(true)).unwrap();
    let got = hear(&mut cw, 2_000, state).unwrap();
    assert!(got.unassisted && got.client == "logger" && got.contest == "CQ-WW-CW");
    cw.send(&event(false)).unwrap();
    assert!(
        hear(&mut cw, 2_000, |e| matches!(e, SuiteEvent::Fault { .. })
            .then_some(()))
        .is_some()
    );
    let own = hear(&mut logger, 300, |e| state(e).filter(|s| !s.unassisted));
    assert!(own.is_none(), "nobody else switches it off");
}

#[test]
fn only_the_logger_marks_stations() {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    let mut logger = connect(station.addr(), "logger");
    let mut cw = connect_as(SuitePeer::FathomCw, station.addr(), "cw");
    let event = |call: &str| SuiteEvent::BandMarkers {
        list: BandMarkers {
            markers: vec![BandMarker {
                call: call.into(),
                freq_hz: 14_025_000,
                heard_ms: 1,
                sources: vec!["rbn".into()],
                note: "new park, US-9998".into(),
                ..BandMarker::default()
            }],
            client: "someone-else".into(),
        },
    };
    let list = |e: &SuiteEvent| match e {
        SuiteEvent::BandMarkers { list } => Some(list.clone()),
        _ => None,
    };
    let fault = |e: &SuiteEvent| matches!(e, SuiteEvent::Fault { .. }).then_some(());
    logger.send(&event("K1ABC")).unwrap();
    let got = hear(&mut cw, 2_000, list).unwrap();
    assert!(got.client == "logger" && got.markers[0].call == "K1ABC");
    cw.send(&event("K1ABD")).unwrap();
    assert!(hear(&mut cw, 2_000, fault).is_some());
    logger.send(&event("")).unwrap();
    let bad = |e: &SuiteEvent| list(e).filter(|l| l.markers[0].call.is_empty());
    assert!(
        hear(&mut logger, 2_000, fault).is_some(),
        "a marker needs a call"
    );
    assert!(hear(&mut cw, 300, bad).is_none(), "and is not passed on");
}

#[test]
fn a_receiver_tells_where_it_hears_something() {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    let mut logger = connect(station.addr(), "logger");
    let mut sdr = connect_as(SuitePeer::FathomSdr, station.addr(), "sdr");
    let event = |freq_hz: u64| SuiteEvent::SignalsHeard {
        heard: SignalsHeard {
            low_hz: 14_000_000,
            high_hz: 14_096_000,
            signals: vec![SignalAt {
                freq_hz,
                snr_db: Some(12.0),
                ..SignalAt::default()
            }],
            client: "someone-else".into(),
            ..SignalsHeard::default()
        },
    };
    let heard = |e: &SuiteEvent| match e {
        SuiteEvent::SignalsHeard { heard } => Some(heard.clone()),
        _ => None,
    };
    sdr.send(&event(14_025_000)).unwrap();
    let got = hear(&mut logger, 2_000, heard).unwrap();
    assert!(got.client == "sdr" && got.signals[0].freq_hz == 14_025_000);
    sdr.send(&event(7_025_000)).unwrap();
    let fault = |e: &SuiteEvent| matches!(e, SuiteEvent::Fault { .. }).then_some(());
    assert!(hear(&mut sdr, 2_000, fault).is_some(), "out of its range");
    assert!(hear(&mut logger, 300, heard).is_none(), "and not passed on");
}
