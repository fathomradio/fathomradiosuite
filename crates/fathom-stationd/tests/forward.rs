// SPDX-License-Identifier: GPL-2.0-or-later

//! Copies of decoder datagrams: reports go on as they came, requests and
//! contacts stay, and two stations that send to each other fall silent.

use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

use fathom_ipc::wsjtx::{self, Decode, Heartbeat, Reply, WsjtxMessage};
use fathom_stationd::{start, Config, ForwardTo, Running};

fn station(udp: SocketAddr, to: &[SocketAddr]) -> Running {
    start(Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        wsjtx: Some(udp),
        forward: to
            .iter()
            .map(|to| ForwardTo::parse(&to.to_string()).unwrap())
            .collect(),
        ..Config::default()
    })
    .unwrap()
}

fn listener() -> UdpSocket {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket
        .set_read_timeout(Some(Duration::from_millis(700)))
        .unwrap();
    socket
}

/// Everything that arrives until it is quiet.
fn all(socket: &UdpSocket) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf = [0; 2_048];
    while let Ok((n, _)) = socket.recv_from(&mut buf) {
        out.push(buf[..n].to_vec());
        assert!(out.len() < 100, "it never stops");
    }
    out
}

fn beat(id: &str) -> WsjtxMessage {
    WsjtxMessage::Heartbeat(Heartbeat {
        id: id.into(),
        max_schema: 3,
        version: String::new(),
        revision: String::new(),
    })
}

#[test]
fn reports_go_on_and_requests_do_not() {
    let (clock, display) = (listener(), listener());
    let to = [clock.local_addr().unwrap(), display.local_addr().unwrap()];
    let station = station("127.0.0.1:0".parse().unwrap(), &to);
    let udp = station.wsjtx_addr().unwrap();
    let decoder = UdpSocket::bind("127.0.0.1:0").unwrap();
    let decode = WsjtxMessage::Decode(Decode {
        id: "decoder".into(),
        message: "CQ K1ABC FN31".into(),
        new: true,
        millis: 0,
        snr: -10,
        delta_time: 0.1,
        delta_freq: 1_500,
        mode: "~".into(),
        low_confidence: false,
        off_air: false,
    });
    let requests = [
        // This one would make a decoder answer.
        WsjtxMessage::Reply(Reply {
            id: "decoder".into(),
            message: "CQ K1ABC FN31".into(),
            millis: 0,
            snr: -10,
            delta_time: 0.1,
            delta_freq: 1_500,
            mode: "~".into(),
            low_confidence: false,
            modifiers: 0,
        }),
        WsjtxMessage::LoggedAdif {
            id: "decoder".into(),
            adif: "<CALL:5>K1ABC <EOR>".into(),
        },
    ];
    for message in [&beat("decoder"), &decode, &requests[0], &requests[1]] {
        wsjtx::send_message(&decoder, udp, message).unwrap();
    }
    // Not a decoder's datagram at all.
    decoder.send_to(b"hello", udp).unwrap();
    let expected = [wsjtx::encode(&beat("decoder")), wsjtx::encode(&decode)];
    assert_eq!(all(&clock), expected);
    assert_eq!(all(&display), expected);
}

#[test]
fn two_stations_that_send_to_each_other_fall_silent() {
    // A port that is free now is still free a moment later.
    let free = || listener().local_addr().unwrap();
    let (a, b, display) = (free(), free(), listener());
    let _first = station(a, &[b, display.local_addr().unwrap()]);
    let _second = station(b, &[a]);
    let decoder = UdpSocket::bind("127.0.0.1:0").unwrap();
    wsjtx::send_message(&decoder, a, &beat("one")).unwrap();
    assert_eq!(all(&display).len(), 1);
}

/// Two stations stand for the station and another program at one group.
#[cfg(target_os = "linux")]
#[test]
fn a_group_is_heard_by_several_programs_on_this_computer() {
    let free = UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    let group: SocketAddr = format!("239.255.77.7:{port}").parse().unwrap();
    let (clock, display) = (listener(), listener());
    let _one = station(group, &[clock.local_addr().unwrap()]);
    let _two = station(group, &[display.local_addr().unwrap()]);
    let decoder = UdpSocket::bind("0.0.0.0:0").unwrap();
    socket2::SockRef::from(&decoder)
        .set_multicast_if_v4(&std::net::Ipv4Addr::LOCALHOST)
        .unwrap();
    let bytes = wsjtx::encode(&beat("decoder"));
    decoder.send_to(&bytes, group).unwrap();
    let once = [bytes];
    assert_eq!(all(&clock), once);
    assert_eq!(all(&display), once);
}
