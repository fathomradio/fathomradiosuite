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
