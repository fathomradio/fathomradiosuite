// SPDX-License-Identifier: GPL-2.0-or-later

//! Spots and contacts relayed from WSJT-X carry stable event IDs (API 1.2).

use std::net::UdpSocket;
use std::time::{Duration, Instant};

use fathom_ipc::wsjtx::{self, Decode, QsoLogged, WsjtxMessage, WsjtxTime};
use fathom_ipc::{
    open, ConnectOptions, DecodeNotice, DecoderSetup, DecoderState, Session, StationLink,
    SuiteEvent, SuitePeer,
};
use fathom_stationd::{start_with, Config};

const TIME_ON_MS: i64 = 1_797_536_655_000; // 2026-12-17 19:44:15 UTC

fn connect(addr: std::net::SocketAddr) -> Session {
    match open(&ConnectOptions {
        addr,
        peer: SuitePeer::FathomLogger,
        version: "0.1.0".into(),
        client: "logger".into(),
        timeout: Duration::from_secs(2),
    })
    .unwrap()
    {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => panic!("station did not answer: {reason}"),
    }
}

fn next_contact(session: &mut Session) -> fathom_ipc::QsoNotice {
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if let Some(SuiteEvent::QsoLogged { qso }) =
            session.recv_timeout(Duration::from_millis(50)).unwrap()
        {
            return qso;
        }
    }
    panic!("timed out waiting for a contact");
}

fn logged(call: &str, time_on_ms: i64) -> WsjtxMessage {
    let time = WsjtxTime::from_unix_millis(time_on_ms);
    WsjtxMessage::QsoLogged(QsoLogged {
        id: "WSJT-X".into(),
        time_off: WsjtxTime::from_unix_millis(time_on_ms + 60_000),
        dx_call: call.into(),
        dx_grid: "FN31".into(),
        tx_hz: 14_074_000,
        mode: "FT8".into(),
        report_sent: "-06".into(),
        report_received: "+02".into(),
        tx_power: String::new(),
        comments: String::new(),
        name: String::new(),
        time_on: time,
        operator_call: String::new(),
        my_call: "N0CALL".into(),
        my_grid: "FN31".into(),
        exchange_sent: String::new(),
        exchange_received: String::new(),
        propagation: String::new(),
    })
}

#[test]
fn both_wsjtx_datagrams_for_one_contact_share_an_id() {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        wsjtx: Some("127.0.0.1:0".parse().unwrap()),
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    let mut logger = connect(station.addr());
    let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
    let udp = station.wsjtx_addr().unwrap();

    wsjtx::send_message(&sender, udp, &logged("K1ABC", TIME_ON_MS)).unwrap();
    let from_type5 = next_contact(&mut logger);

    let adif = "<CALL:5>K1ABC <GRIDSQUARE:4>FN31 <MODE:3>FT8 <QSO_DATE:8>20261217 \
                <TIME_ON:6>194415 <RST_SENT:3>-06 <RST_RCVD:3>+02 <EOR>";
    wsjtx::send_message(
        &sender,
        udp,
        &WsjtxMessage::LoggedAdif {
            id: "WSJT-X".into(),
            adif: adif.into(),
        },
    )
    .unwrap();
    let from_type12 = next_contact(&mut logger);

    assert!(from_type5.event_id.starts_with("wsjtx-qso-"));
    assert_eq!(from_type5.event_id, from_type12.event_id);
    assert_eq!(from_type5.utc_ms, Some(TIME_ON_MS));
    assert_eq!(from_type12.utc_ms, Some(TIME_ON_MS));
    assert_eq!(from_type5.time_on, "20261217 194415");
    assert_eq!(
        from_type12.time_on, "20261217 194415",
        "ADIF date and time joined"
    );

    // A different minute is a different contact.
    wsjtx::send_message(&sender, udp, &logged("K1ABC", TIME_ON_MS + 120_000)).unwrap();
    assert_ne!(next_contact(&mut logger).event_id, from_type5.event_id);
}

#[test]
fn relayed_decodes_get_fresh_ids() {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        wsjtx: Some("127.0.0.1:0".parse().unwrap()),
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    let mut logger = connect(station.addr());
    let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
    let decode = |message: &str| {
        WsjtxMessage::Decode(Decode {
            id: "WSJT-X".into(),
            new: true,
            millis: 71_055_000,
            snr: -10,
            delta_time: 0.1,
            delta_freq: 1_200,
            mode: "~".into(),
            message: message.into(),
            low_confidence: false,
            off_air: false,
        })
    };
    let mut ids = Vec::new();
    for text in ["K1ABC N0CALL FN31", "K1ABC N0CALL FN31"] {
        wsjtx::send_message(&sender, station.wsjtx_addr().unwrap(), &decode(text)).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            assert!(Instant::now() < deadline, "no spot");
            if let Some(SuiteEvent::Spot { spot }) =
                logger.recv_timeout(Duration::from_millis(50)).unwrap()
            {
                assert_eq!(spot.event_id.len(), 32);
                assert!(spot.utc_ms.is_some());
                ids.push(spot.event_id);
                break;
            }
        }
    }
    // Two receptions are two observations, even with the same text.
    assert_ne!(ids[0], ids[1]);
}

#[test]
fn a_decode_keeps_its_program_its_slot_and_its_mode() {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        wsjtx: Some("127.0.0.1:0".parse().unwrap()),
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    let mut logger = connect(station.addr());
    let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
    let send = |message: &WsjtxMessage| {
        wsjtx::send_message(&sender, station.wsjtx_addr().unwrap(), message).unwrap();
    };
    let mut events = |count: usize| {
        let mut found = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(2);
        while found.len() < count {
            assert!(Instant::now() < deadline, "only {found:?}");
            if let Some(
                event @ (SuiteEvent::Spot { .. }
                | SuiteEvent::Decode { .. }
                | SuiteEvent::DecoderState { .. }),
            ) = logger.recv_timeout(Duration::from_millis(50)).unwrap()
            {
                found.push(event);
            }
        }
        found
    };
    // Two programs, each on its own dial.
    let mut state = wsjtx::Status::empty("one", 14_074_000, "FT8");
    state.dx_call = "K1ABC".into();
    send(&WsjtxMessage::Status(state.clone()));
    // The same again is no news.
    send(&WsjtxMessage::Status(state));
    send(&WsjtxMessage::Status(wsjtx::Status::empty(
        "two", 7_047_500, "FT4",
    )));
    let decode = |id: &str, message: &str, new| {
        WsjtxMessage::Decode(Decode {
            id: id.into(),
            new,
            millis: 71_055_000,
            snr: -10,
            delta_time: -0.25,
            delta_freq: 1_200,
            mode: "~".into(),
            message: message.into(),
            low_confidence: true,
            off_air: false,
        })
    };
    send(&decode("one", "K1ABC N0CALL FN31", true));
    let got = events(4);
    assert!(
        matches!(&got[0], SuiteEvent::DecoderState { state } if state.dx_call == "K1ABC" && state.period_s == 0)
    );
    assert!(matches!(&got[1], SuiteEvent::DecoderState { state } if state.dial_hz == 7_047_500));
    let (SuiteEvent::Spot { spot }, SuiteEvent::Decode { decode: heard }) = (&got[2], &got[3])
    else {
        panic!("{got:?}")
    };
    assert_eq!((spot.freq_hz, spot.mode.as_str()), (14_075_200, "FT8"));
    assert_eq!(heard.event_id, spot.event_id);
    assert_eq!(
        (heard.call.as_str(), heard.to.as_str(), heard.grid.as_str()),
        ("N0CALL", "K1ABC", "FN31")
    );
    assert_eq!((heard.dial_hz, heard.dt_ms), (14_074_000, -250));
    assert!(heard.doubtful && !heard.repeated);
    assert_eq!(heard.utc_ms.rem_euclid(86_400_000), 71_055_000);

    // Free text and an old decode sent again are not spots.
    send(&decode("two", "TNX BOB 73 GL", true));
    send(&decode("one", "CQ K1ABC FN31", false));
    send(&WsjtxMessage::Close { id: "two".into() });
    let got = events(3);
    assert!(
        matches!(&got[0], SuiteEvent::Decode { decode } if decode.call.is_empty() && decode.mode == "FT4")
    );
    assert!(matches!(&got[1], SuiteEvent::Decode { decode } if decode.repeated));
    assert!(matches!(&got[2], SuiteEvent::DecoderState { state } if state.closed));
}

#[test]
fn a_decoder_is_filled_in_only_while_it_is_not_set_to_transmit() {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        wsjtx: Some("127.0.0.1:0".parse().unwrap()),
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    let mut logger = connect(station.addr());
    let program = UdpSocket::bind("127.0.0.1:0").unwrap();
    program
        .set_read_timeout(Some(Duration::from_millis(300)))
        .unwrap();
    let status = |tx_enabled, transmitting| {
        let mut state = wsjtx::Status::empty("one", 14_074_000, "FT8");
        (state.tx_enabled, state.transmitting) = (tx_enabled, transmitting);
        let message = WsjtxMessage::Status(state);
        wsjtx::send_message(&program, station.wsjtx_addr().unwrap(), &message).unwrap();
    };
    fn told<T>(logger: &mut Session, pick: impl Fn(SuiteEvent) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            assert!(Instant::now() < deadline, "not told");
            let event = logger.recv_timeout(Duration::from_millis(50)).unwrap();
            if let Some(found) = event.and_then(&pick) {
                return found;
            }
        }
    }
    let state = |event| match event {
        SuiteEvent::DecoderState { state } => Some(state),
        _ => None,
    };
    let fault = |event| match event {
        SuiteEvent::Fault { text } => Some(text),
        _ => None,
    };
    let ask = |program: &str, call: &str| SuiteEvent::DecoderSetup {
        request: DecoderSetup {
            request_id: "s1".into(),
            program: program.into(),
            call: call.into(),
            grid: "FN31".into(),
        },
    };

    logger.send(&ask("one", "K1ABC")).unwrap();
    assert!(told(&mut logger, fault).contains("not running"));

    status(false, false);
    told(&mut logger, state);
    logger.send(&ask("one", "k1abc")).unwrap();
    let (message, _) = wsjtx::recv_message(&program).unwrap();
    let WsjtxMessage::Configure(got) = message else {
        panic!("{message:?}")
    };
    assert_eq!(
        (got.dx_call.as_str(), got.dx_grid.as_str()),
        ("K1ABC", "FN31")
    );
    assert!(got.generate_messages && got.mode.is_empty());
    assert_eq!((got.rx_df, got.tr_period), (u32::MAX, u32::MAX));

    // It would change what goes out.
    for (enabled, sending) in [(true, false), (true, true), (false, true)] {
        status(enabled, sending);
        told(&mut logger, state);
        logger.send(&ask("one", "K1ABD")).unwrap();
        assert!(told(&mut logger, fault).contains("set to transmit"));
    }
    status(false, false);
    told(&mut logger, state);
    logger.send(&ask("two", "K1ABD")).unwrap();
    assert!(told(&mut logger, fault).contains("not running"));
    logger.send(&ask("one", "K1 ABD")).unwrap();
    assert!(told(&mut logger, fault).contains("letters"));
    assert!(
        wsjtx::recv_message(&program).is_err(),
        "one datagram in all"
    );
}

/// An app that decodes by itself is heard like any decoder program.
#[test]
fn an_apps_own_decodes_reach_the_others_under_its_own_name() {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    let mut logger = connect(station.addr());
    let mut digital = match open(&ConnectOptions {
        addr: station.addr(),
        peer: SuitePeer::FathomDigital,
        version: "0.1.0".into(),
        client: "digital".into(),
        timeout: Duration::from_secs(2),
    })
    .unwrap()
    {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => panic!("{reason}"),
    };
    let state = DecoderState {
        program: "someone else".into(),
        dial_hz: 14_074_000,
        mode: "FT8".into(),
        period_s: 15,
        ..DecoderState::default()
    };
    digital.send(&SuiteEvent::DecoderState { state }).unwrap();
    let heard = DecodeNotice {
        event_id: "ft8-1".into(),
        utc_ms: 1_800_000_000_000,
        program: "someone else".into(),
        message: "CQ N0CALL FN31".into(),
        mode: "FT8".into(),
        freq_hz: 14_075_200,
        dial_hz: 14_074_000,
        snr: -12,
        call: "N0CALL".into(),
        grid: "FN31".into(),
        ..DecodeNotice::default()
    };
    let played = DecodeNotice {
        event_id: "ft8-2".into(),
        playback: true,
        ..heard.clone()
    };
    let bad = DecodeNotice {
        event_id: "ft8-3".into(),
        message: "two\nlines".into(),
        ..heard.clone()
    };
    for decode in [bad, heard, played] {
        digital.send(&SuiteEvent::Decode { decode }).unwrap();
    }
    let mut digital = Some(digital);
    let mut got = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut gone = false;
    while Instant::now() < deadline && !gone {
        let Some(event) = logger.recv_timeout(Duration::from_millis(50)).unwrap() else {
            continue;
        };
        match event {
            SuiteEvent::DecoderState { state } => {
                assert_eq!(state.program, "fathomdigital");
                gone = state.closed;
                got.push(format!("state {}", state.dial_hz));
            }
            SuiteEvent::Spot { spot } => {
                assert_eq!(
                    (spot.peer, spot.call.as_str()),
                    (SuitePeer::FathomDigital, "N0CALL")
                );
                got.push(format!("spot {}", spot.event_id));
            }
            SuiteEvent::Decode { decode } => {
                assert_eq!(decode.program, "fathomdigital");
                got.push(format!("decode {}", decode.event_id));
                if decode.playback {
                    // It leaves without a word.
                    let mut session = digital.take().unwrap();
                    session.silence();
                    drop(session);
                }
            }
            _ => {}
        }
    }
    assert_eq!(
        got,
        [
            "state 14074000",
            "spot ft8-1",
            "decode ft8-1",
            "decode ft8-2",
            "state 14074000"
        ]
    );
}

/// Two windows of one app at once, each with the name of its instance.
#[test]
fn instances_of_one_app_are_told_apart() {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        ..Config::default()
    };
    let station = start_with(config, None).unwrap();
    let mut logger = connect(station.addr());
    let mut open_one = |client: &str, said: &str, dial_hz| {
        let link = open(&ConnectOptions {
            addr: station.addr(),
            peer: SuitePeer::FathomDigital,
            version: "0.1.0".into(),
            client: client.into(),
            timeout: Duration::from_secs(2),
        });
        let StationLink::Live(mut session) = link.unwrap() else {
            panic!("no station");
        };
        let state = DecoderState {
            program: said.into(),
            dial_hz,
            mode: "FT8".into(),
            period_s: 15,
            ..DecoderState::default()
        };
        session.send(&SuiteEvent::DecoderState { state }).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        let program = loop {
            assert!(Instant::now() < deadline, "the station said nothing");
            match logger.recv_timeout(Duration::from_millis(50)).unwrap() {
                Some(SuiteEvent::DecoderState { state }) if state.dial_hz == dial_hz => {
                    break state.program;
                }
                _ => {}
            }
        };
        (session, program)
    };
    let (_forty, name) = open_one("a", "fathomdigital 40 m", 7_074_000);
    assert_eq!(name, "fathomdigital 40 m");
    let (_twenty, name) = open_one("b", "fathomdigital 20 m", 14_074_000);
    assert_eq!(name, "fathomdigital 20 m");
    // Another app's name, and what is no name of an instance.
    for (n, said) in ["fathomcw 40 m", "fathomdigital  40 m", "fathomdigital a\nb"]
        .into_iter()
        .enumerate()
    {
        let (_other, name) = open_one(&format!("c{n}"), said, 21_074_000 + n as u64);
        assert_eq!(name, "fathomdigital", "{said:?}");
    }
}
