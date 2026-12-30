// SPDX-License-Identifier: GPL-2.0-or-later

//! Both ends on this computer: a stream goes over the network and comes back.

use std::io::{Read, Write};
use std::net::{
    IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathom_netaudio::net::Own;
use fathom_netaudio::rtp::Packet;
use fathom_netaudio::run::{tcp_send, Receive, Receiver, SendTo, Sender, Tcp, TcpReceiver};
use fathom_netaudio::vban;
use fathom_netaudio::{to_octets, Coding, Format};
use fathom_stream::{
    Block, Event, Payload, StreamClient, StreamOffer, StreamRequest, StreamServer,
};

const HERE: Ipv4Addr = Ipv4Addr::LOCALHOST;
const ANY: SocketAddr = SocketAddr::V4(SocketAddrV4::new(HERE, 0));
const RATE: u32 = 12_000;

/// Sample `i` of the test signal, which 16 bits hold exactly. Never zero.
fn sample(i: u64) -> f32 {
    (i % 20_000 + 1) as f32 / 32_768.0
}

fn block(start: u64, len: u64) -> Block {
    Block {
        epoch: 1,
        start_sample: start,
        center_hz: None,
        utc_ns: None,
        gain_db: None,
        clipped: 0,
        discontinuity: start == 0,
        payload: Payload::Audio,
        values: (start..start + len).map(sample).collect(),
    }
}

fn client(at: SocketAddr) -> StreamClient {
    let mut request = StreamRequest::new("test", Payload::Audio);
    request.queue_blocks = 256;
    StreamClient::connect(at, &request, Duration::from_secs(5)).unwrap()
}

fn read(client: &mut StreamClient, samples: usize) -> Vec<Block> {
    let mut all: Vec<Block> = Vec::new();
    while all.iter().map(|b| b.values.len()).sum::<usize>() < samples {
        match client.next_event().unwrap() {
            Some(Event::Block(b)) => all.push(b),
            other => panic!("{other:?}"),
        }
    }
    all
}

struct Running {
    stop: Arc<AtomicBool>,
    said: Arc<Mutex<Vec<String>>>,
    thread: Option<JoinHandle<()>>,
}

impl Running {
    fn start(
        work: impl FnOnce(&AtomicBool, &mut (dyn FnMut(String) + Send)) + Send + 'static,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let said = Arc::new(Mutex::new(Vec::new()));
        let (s, w) = (Arc::clone(&stop), Arc::clone(&said));
        let thread = Some(thread::spawn(move || {
            work(&s, &mut |text| w.lock().unwrap().push(text))
        }));
        Self { stop, said, thread }
    }
    fn until(&self, what: &str) {
        let end = Instant::now() + Duration::from_secs(20);
        while !self
            .said
            .lock()
            .unwrap()
            .iter()
            .any(|line| line.contains(what))
        {
            assert!(
                Instant::now() < end,
                "never said {what}: {:?}",
                self.said.lock().unwrap()
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let ended = self.thread.take().unwrap().join();
        if !thread::panicking() {
            ended.unwrap();
        }
    }
}

fn receiver(own: Own, coding: Coding, rate: u32, channels: u16) -> Receiver {
    Receiver::bind(Receive {
        own,
        port: 0,
        group: None,
        from: None,
        payload_type: 96,
        format: Format::new(coding, rate, channels).unwrap(),
        channel: channels - 1,
        stream: ANY,
    })
    .unwrap()
}

#[test]
fn a_stream_crosses_the_network_whole_and_a_gap_keeps_its_length() {
    crosses(HERE.into());
    // Not every computer has IPv6.
    if UdpSocket::bind((Ipv6Addr::LOCALHOST, 0)).is_ok() {
        crosses("::1".parse().unwrap());
    }
}

fn crosses(own: Own) {
    let source = StreamServer::bind(ANY, vec![StreamOffer::new(Payload::Audio, RATE)]).unwrap();
    let mut receiver = receiver(own, Coding::L24, RATE, 1);
    let (port, stream) = (receiver.port(), receiver.stream());
    let mut heard = client(stream);
    let into = Running::start(move |stop, say| {
        receiver.run(stop, say).unwrap();
    });
    let sender = Sender::open(SendTo {
        own,
        to: own.ip,
        port,
        name: "Test".into(),
        announce: false,
        coding: Coding::L24,
        stream: source.local_addr(),
    })
    .unwrap();
    assert_eq!(
        (sender.session().format.rate, sender.session().packet_ms),
        (RATE, Some(20))
    );
    let out = Running::start(move |stop, say| {
        sender.run(stop, say).unwrap();
    });
    // 1000 samples leave a part of a packet held when 3000 are missing.
    source.publish(block(0, 1_000)).unwrap();
    source.publish(block(4_000, 5_000)).unwrap();
    source.publish(block(9_000, 1_080)).unwrap();
    let blocks = read(&mut heard, 10_000);
    into.until(&format!("Hearing {}", own.ip));
    drop(out);
    let mut next = 0;
    for (i, b) in blocks.iter().enumerate() {
        assert_eq!((b.start_sample, b.discontinuity), (next, i == 0));
        next += b.values.len() as u64;
    }
    let values: Vec<f32> = blocks.into_iter().flat_map(|b| b.values).collect();
    for (i, value) in values.iter().enumerate() {
        let wanted = if (1_000..4_000).contains(&i) {
            0.0
        } else {
            sample(i as u64)
        };
        assert_eq!(*value, wanted, "sample {i}");
    }
}

#[test]
fn the_chosen_channel_is_heard_with_a_lost_packet_and_strangers_left_out() {
    let mut receiver = receiver(HERE.into(), Coding::L16, 8_000, 2);
    let port = receiver.port();
    let mut heard = client(receiver.stream());
    let running = Running::start(move |stop, say| {
        receiver.run(stop, say).unwrap();
    });
    let socket = UdpSocket::bind((HERE, 0)).unwrap();
    let send = |payload_type, ssrc, n: u16, level: f32| {
        let payload = to_octets(&[[-0.5, level]; 160].concat(), Coding::L16, true);
        let packet = Packet {
            payload_type,
            marker: false,
            sequence: n,
            timestamp: u32::from(n) * 160,
            ssrc,
            payload: &payload,
        };
        socket.send_to(&packet.write(), (HERE, port)).unwrap();
    };
    socket.send_to(b"hello", (HERE, port)).unwrap();
    send(0, 5, 1, 0.9);
    running.until("sends payload type 0, and 96 is expected");
    for n in [1, 2, 4, 5] {
        send(96, 5, n, 0.25);
        send(96, 6, n, 0.9);
    }
    let values: Vec<f32> = read(&mut heard, 800)
        .into_iter()
        .flat_map(|b| b.values)
        .collect();
    assert_eq!(values[..320], [0.25; 320]);
    assert_eq!(values[320..480], [0.0; 160]);
    assert_eq!(values[480..], [0.25; 320]);
}

#[test]
fn plain_tcp_goes_both_ways_and_comes_back_after_a_break() {
    let server = TcpListener::bind((HERE, 0)).unwrap();
    let at = server.local_addr().unwrap();
    let format = Format::new(Coding::L16, 8_000, 2).unwrap();
    let mut receiver = TcpReceiver::bind(
        Tcp {
            at,
            waits: false,
            big: false,
            stream: ANY,
        },
        format,
        0,
    )
    .unwrap();
    let mut heard = client(receiver.stream());
    let running = Running::start(move |stop, say| receiver.run(stop, say));
    for (epoch, level) in [(1, 0.5), (2, 0.25)] {
        let (mut to, _) = server.accept().unwrap();
        let bytes = to_octets(&[[level, -1.0]; 400].concat(), Coding::L16, false);
        // Cut in the middle of a sample.
        to.write_all(&bytes[..801]).unwrap();
        thread::sleep(Duration::from_millis(50));
        to.write_all(&bytes[801..]).unwrap();
        let blocks = read(&mut heard, 320);
        assert!(
            blocks
                .iter()
                .all(|b| b.epoch == epoch && b.values.iter().all(|v| *v == level)),
            "{blocks:?}"
        );
        assert!(blocks[0].discontinuity);
        drop(to);
        running.until("closed the connection");
    }
    drop(running);

    let source = StreamServer::bind(ANY, vec![StreamOffer::new(Payload::Audio, RATE)]).unwrap();
    let from = source.local_addr();
    let sending = Running::start(move |stop, say| {
        tcp_send(
            &Tcp {
                at,
                waits: false,
                big: true,
                stream: from,
            },
            stop,
            |rate| assert_eq!(rate, RATE),
            say,
        )
        .unwrap();
    });
    assert!(source.wait_for_clients(1, Duration::from_secs(5)));
    source.publish(block(0, 500)).unwrap();
    let (mut to, _) = server.accept().unwrap();
    let mut bytes = vec![0; 1_000];
    to.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, to_octets(&block(0, 500).values, Coding::L16, true));
    sending.until("Sending to 127.0.0.1");
}

#[test]
fn far_addresses_and_open_streams_are_refused() {
    let far = IpAddr::from([8, 8, 8, 8]);
    let good = Receive {
        own: HERE.into(),
        port: 0,
        group: None,
        from: None,
        payload_type: 96,
        format: Format::new(Coding::L16, 8_000, 1).unwrap(),
        channel: 0,
        stream: ANY,
    };
    for bad in [
        Receive {
            own: Ipv4Addr::UNSPECIFIED.into(),
            ..good.clone()
        },
        Receive {
            own: Own {
                ip: far,
                network: 0,
            },
            ..good.clone()
        },
        Receive {
            from: Some(far),
            ..good.clone()
        },
        Receive {
            group: Some([224, 1, 1, 1].into()),
            ..good.clone()
        },
        Receive {
            stream: "0.0.0.0:0".parse().unwrap(),
            ..good.clone()
        },
    ] {
        assert!(Receiver::bind(bad.clone()).is_err(), "{bad:?}");
    }
    let source = StreamServer::bind(ANY, vec![StreamOffer::new(Payload::Audio, RATE)]).unwrap();
    let to = |ip, announce| SendTo {
        own: HERE.into(),
        to: ip,
        port: 5_004,
        name: String::new(),
        announce,
        coding: Coding::L24,
        stream: source.local_addr(),
    };
    assert!(Sender::open(to(far, false)).is_err());
    assert!(
        Sender::open(to(HERE.into(), true)).is_err(),
        "one receiver is not announced"
    );
    assert!(Sender::open(to([239, 255, 1, 2].into(), true)).is_ok());
}

#[test]
fn a_sound_server_can_come_to_this_computer() {
    let free = || TcpListener::bind((HERE, 0)).unwrap().local_addr().unwrap();
    let way = |at, stream| Tcp {
        at,
        waits: true,
        big: false,
        stream,
    };
    let format = Format::new(Coding::L16, 8_000, 1).unwrap();
    let mut receiver = TcpReceiver::bind(way(ANY, ANY), format, 0).unwrap();
    let own = receiver.own().unwrap();
    let mut heard = client(receiver.stream());
    let running = Running::start(move |stop, say| receiver.run(stop, say));
    for level in [0.5, 0.25] {
        let mut server = TcpStream::connect(own).unwrap();
        server
            .write_all(&to_octets(&[level; 320], Coding::L16, false))
            .unwrap();
        let blocks = read(&mut heard, 320);
        assert!(blocks.iter().all(|b| b.values.iter().all(|v| *v == level)));
        drop(server);
        running.until("Waiting again");
    }
    drop(running);

    let source = StreamServer::bind(ANY, vec![StreamOffer::new(Payload::Audio, RATE)]).unwrap();
    let (at, from) = (free(), source.local_addr());
    let sending = Running::start(move |stop, say| {
        tcp_send(&way(at, from), stop, |_| (), say).unwrap();
    });
    assert!(source.wait_for_clients(1, Duration::from_secs(5)));
    let mut server = (0..50)
        .find_map(|_| {
            thread::sleep(Duration::from_millis(20));
            TcpStream::connect(at).ok()
        })
        .unwrap();
    source.publish(block(0, 500)).unwrap();
    let mut bytes = vec![0; 1_000];
    server.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, to_octets(&block(0, 500).values, Coding::L16, false));
    sending.until("Sending to 127.0.0.1");
}

/// Telephone audio: a stream of 48000 Hz goes out as G.711 with 8000 Hz.
#[test]
fn a_stream_crosses_as_g711_at_its_own_rate() {
    for (coding, kind) in [(Coding::Pcmu, 0), (Coding::Pcma, 8)] {
        let offer = StreamOffer::new(Payload::Audio, 48_000);
        let source = StreamServer::bind(ANY, vec![offer]).unwrap();
        let format = Format::new(coding, 8_000, 1).unwrap();
        let mut receiver = Receiver::bind(Receive {
            own: HERE.into(),
            port: 0,
            group: None,
            from: None,
            payload_type: format.payload_type(),
            format,
            channel: 0,
            stream: ANY,
        })
        .unwrap();
        let port = receiver.port();
        let mut heard = client(receiver.stream());
        let _into = Running::start(move |stop, say| {
            receiver.run(stop, say).unwrap();
        });
        let sender = Sender::open(SendTo {
            own: HERE.into(),
            to: HERE.into(),
            port,
            name: "Test".into(),
            announce: false,
            coding,
            stream: source.local_addr(),
        })
        .unwrap();
        let session = sender.session();
        assert_eq!((session.payload_type, session.format), (kind, format));
        let _out = Running::start(move |stop, say| {
            sender.run(stop, say).unwrap();
        });
        let tone = |i: u64, rate: f64| {
            (0.5 * (std::f64::consts::TAU * 700.0 * i as f64 / rate).sin()) as f32
        };
        for start in [0, 4_800, 14_400] {
            source
                .publish(Block {
                    values: (start..start + 4_800).map(|i| tone(i, 48_000.0)).collect(),
                    ..block(start, 0)
                })
                .unwrap();
        }
        let values: Vec<f32> = read(&mut heard, 3_000)
            .into_iter()
            .flat_map(|b| b.values)
            .collect();
        for (i, value) in values.iter().enumerate() {
            // Near the ends of the audio the filter is not full.
            if (40..1_560).contains(&i) || (2_440..3_000).contains(&i) {
                assert!((value - tone(i as u64, 8_000.0)).abs() < 0.02, "{i}");
            } else if (1_600..2_400).contains(&i) {
                assert!(value.abs() < 0.001, "{i}");
            }
        }
    }
}

fn vban_receive(name: &str) -> vban::Receive {
    vban::Receive {
        own: HERE.into(),
        port: 0,
        name: name.into(),
        from: None,
        rate: RATE,
        channel: 0,
        stream: ANY,
    }
}

#[test]
fn a_stream_crosses_as_vban_and_a_gap_keeps_its_length() {
    let source = StreamServer::bind(ANY, vec![StreamOffer::new(Payload::Audio, RATE)]).unwrap();
    let mut receiver = vban::Receiver::bind(vban_receive("Radio one")).unwrap();
    let port = receiver.port();
    let mut heard = client(receiver.stream());
    let into = Running::start(move |stop, say| {
        receiver.run(stop, say).unwrap();
    });
    let sender = vban::Sender::open(vban::SendTo {
        own: HERE.into(),
        to: HERE.into(),
        port,
        name: "Radio one".into(),
        coding: Coding::L16,
        stream: source.local_addr(),
    })
    .unwrap();
    let _out = Running::start(move |stop, say| {
        sender.run(stop, say).unwrap();
    });
    source.publish(block(0, 1_000)).unwrap();
    source.publish(block(4_000, 6_240)).unwrap();
    let values: Vec<f32> = read(&mut heard, 10_240)
        .into_iter()
        .flat_map(|b| b.values)
        .collect();
    into.until("Hearing `Radio one` from 127.0.0.1");
    for (i, value) in values.iter().enumerate() {
        let silent = (1_000..4_000).contains(&i);
        let wanted = if silent { 0.0 } else { sample(i as u64) };
        assert_eq!(*value, wanted, "sample {i}");
    }
}

/// A packet of 12000 Hz with 16-bit samples, made without the code under test.
fn vban_packet(name: &[u8], number: u32, samples: &[[i16; 2]]) -> Vec<u8> {
    let mut out = b"VBAN".to_vec();
    out.extend([1, samples.len() as u8 - 1, 1, 1]);
    out.extend(name);
    out.resize(24, 0);
    out.extend(number.to_le_bytes());
    out.extend(samples.iter().flatten().flat_map(|v| v.to_le_bytes()));
    out
}

#[test]
fn vban_says_what_does_not_match_and_a_lost_packet_is_silence() {
    let mut want = vban_receive("Radio");
    want.channel = 1;
    let mut receiver = vban::Receiver::bind(want).unwrap();
    let port = receiver.port();
    let mut heard = client(receiver.stream());
    let running = Running::start(move |stop, say| {
        receiver.run(stop, say).unwrap();
    });
    let socket = UdpSocket::bind((HERE, 0)).unwrap();
    let send = |bytes: &[u8]| socket.send_to(bytes, (HERE, port)).unwrap();
    let good = vban_packet(b"Radio", 1, &[[0, 0]; 100]);
    let with = |at: usize, value: u8| {
        let mut bytes = good.clone();
        bytes[at] = value;
        bytes
    };
    send(b"hello");
    send(&vban_packet(b"Other", 1, &[[0, 0]; 100]));
    running.until("sends the stream `Other`, and `Radio` is expected");
    send(&with(4, 3));
    running.until("`Radio` at 48000 Hz, and 12000 is expected");
    let mut mono = with(6, 0);
    mono.truncate(28 + 200);
    send(&mono);
    running.until("`Radio` with 1 channel, and channel 2 is expected");
    send(&with(7, 0x11));
    running.until("`Radio` with compressed audio");
    for n in [10, 11, 12, 14, 15] {
        send(&vban_packet(b"Radio", n, &[[-9, 8_192]; 100]));
    }
    let values: Vec<f32> = read(&mut heard, 600)
        .into_iter()
        .flat_map(|b| b.values)
        .collect();
    assert_eq!(values[..300], [0.25; 300]);
    assert_eq!(values[300..400], [0.0; 100]);
    assert_eq!(values[400..], [0.25; 200]);
}

#[test]
fn vban_streams_are_listed_and_far_addresses_are_refused() {
    // Any free port: the list does not say which one it got.
    let port = UdpSocket::bind((HERE, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let running = Running::start(move |stop, say| {
        vban::streams(HERE.into(), port, stop, &mut |found| say(found.to_string())).unwrap();
    });
    let socket = UdpSocket::bind((HERE, 0)).unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    while running.said.lock().unwrap().len() < 2 && Instant::now() < end {
        for name in [&b"One"[..], b"Tw\x1bo"] {
            let _ = socket.send_to(&vban_packet(name, 1, &[[0, 0]; 9]), (HERE, port));
        }
        thread::sleep(Duration::from_millis(20));
    }
    // The first packet may come before the port is open.
    let mut said = running.said.lock().unwrap().clone();
    said.sort();
    assert_eq!(
        said,
        [
            "127.0.0.1: `One`, 16-bit at 12000 Hz, 2 channels",
            "127.0.0.1: `Two`, 16-bit at 12000 Hz, 2 channels"
        ]
    );

    let far = IpAddr::from([8, 8, 8, 8]);
    let mut bad = vban_receive("Radio");
    bad.from = Some(far);
    assert!(vban::Receiver::bind(bad).is_err());
    let mut bad = vban_receive("Radio");
    bad.rate = 12_345;
    assert!(vban::Receiver::bind(bad).is_err());
    let source = StreamServer::bind(ANY, vec![StreamOffer::new(Payload::Audio, RATE)]).unwrap();
    let to = |to, coding| vban::SendTo {
        own: HERE.into(),
        to,
        port: vban::PORT,
        name: "Radio".into(),
        coding,
        stream: source.local_addr(),
    };
    assert!(vban::Sender::open(to(far, Coding::L16)).is_err());
    assert!(vban::Sender::open(to(HERE.into(), Coding::Pcmu)).is_err());
    assert!(vban::Sender::open(to(HERE.into(), Coding::L24)).is_ok());
}
