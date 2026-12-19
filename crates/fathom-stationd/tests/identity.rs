// SPDX-License-Identifier: MIT

//! Spots and contacts relayed from WSJT-X carry stable event IDs (API 1.2).

use std::net::UdpSocket;
use std::time::{Duration, Instant};

use fathom_ipc::wsjtx::{self, Decode, QsoLogged, WsjtxMessage, WsjtxTime};
use fathom_ipc::{open, ConnectOptions, Session, StationLink, SuiteEvent, SuitePeer};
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
