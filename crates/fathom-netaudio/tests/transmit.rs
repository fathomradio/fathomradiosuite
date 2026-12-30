// SPDX-License-Identifier: GPL-2.0-or-later

//! Sound for a network radio leaves only while a station has the radio keyed.
//! The radio, its push-to-talk and the sound input are pretend.

use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use fathom_ipc::{open, ConnectOptions, Session, StationLink, SuiteEvent, SuitePeer};
use fathom_netaudio::card::Ear;
use fathom_netaudio::rtp::Packet;
use fathom_netaudio::run::{SendTo, Tcp};
use fathom_netaudio::transmit::{transmit, Way};
use fathom_netaudio::Coding;
use fathom_rig::ptt::FakePtt;
use fathom_stationd::{start_with, Config, Running};

const HERE: Ipv4Addr = Ipv4Addr::LOCALHOST;
const RATE: u32 = 8_000;

/// Counts its samples, in real time. None is zero.
struct Counter {
    began: Instant,
    at: u64,
}

impl Ear for Counter {
    fn rate(&self) -> u32 {
        RATE
    }

    fn read(&mut self, out: &mut Vec<f32>) -> Result<(), String> {
        let now = self.began.elapsed().as_millis() as u64 * u64::from(RATE) / 1_000;
        out.extend((self.at..now).map(|n| (n % 30_000 + 1) as f32 / 32_768.0));
        self.at = now;
        Ok(())
    }
}

struct Rig {
    station: Option<Running>,
    ptt: FakePtt,
    app: Session,
    lease: u64,
}

impl Rig {
    fn new() -> Self {
        let ptt = FakePtt::new();
        let mut config = Config {
            listen: SocketAddr::from((HERE, 0)),
            passive_rx: false,
            ..Config::default()
        };
        config.rig.passive_rx = false;
        let station = start_with(config, Some(Box::new(ptt.clone()))).unwrap();
        let options = ConnectOptions {
            addr: station.addr(),
            peer: SuitePeer::FathomDigital,
            client: "app".into(),
            ..ConnectOptions::default()
        };
        let StationLink::Live(mut app) = open(&options).unwrap() else {
            panic!("no station")
        };
        app.send(&SuiteEvent::PttRequest {
            client: "app".into(),
            hold_ms: 20_000,
        })
        .unwrap();
        let lease = loop {
            match app.recv_timeout(Duration::from_secs(5)).unwrap() {
                Some(SuiteEvent::PttGrant { lease, .. }) => break lease,
                Some(_) => {}
                None => panic!("no lease"),
            }
        };
        Self {
            station: Some(station),
            ptt,
            app,
            lease,
        }
    }

    fn key(&mut self, on: bool) {
        let (client, lease) = ("app".to_string(), self.lease);
        self.app
            .send(&if on {
                SuiteEvent::PttKey { client, lease }
            } else {
                SuiteEvent::PttUnkey { client, lease }
            })
            .unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        while self.ptt.is_keyed() != on {
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(2));
        }
    }
}

struct Sending {
    stop: Arc<AtomicBool>,
    said: Arc<Mutex<Vec<String>>>,
    thread: Option<thread::JoinHandle<Result<(), String>>>,
}

impl Sending {
    fn start(way: Way, station: SocketAddr) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let said = Arc::new(Mutex::new(Vec::new()));
        let (s, w) = (Arc::clone(&stop), Arc::clone(&said));
        let thread = thread::spawn(move || {
            let ear = Counter {
                began: Instant::now(),
                at: 0,
            };
            transmit(ear, way, station, &s, |_| {}, &mut |text| {
                w.lock().unwrap().push(text)
            })
        });
        let sending = Self {
            stop,
            said,
            thread: Some(thread),
        };
        sending.until("says when to send");
        sending
    }

    fn until(&self, what: &str) {
        let end = Instant::now() + Duration::from_secs(10);
        while !self.said.lock().unwrap().iter().any(|l| l.contains(what)) {
            assert!(Instant::now() < end, "{:?}", self.said.lock().unwrap());
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn end(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.thread.take().unwrap().join().unwrap().unwrap();
    }
}

/// The packets of a time: sequence, timestamp, marker and samples.
fn hear(socket: &UdpSocket, long: Duration) -> Vec<(u16, u32, bool, Vec<i16>)> {
    let end = Instant::now() + long;
    let mut buffer = [0; 2_000];
    let mut all = Vec::new();
    while Instant::now() < end {
        if let Ok(n) = socket.recv(&mut buffer) {
            let p = Packet::read(&buffer[..n]).unwrap();
            assert_eq!(p.payload_type, 11);
            let samples = p.payload.chunks(2);
            let samples = samples.map(|b| i16::from_be_bytes([b[0], b[1]])).collect();
            all.push((p.sequence, p.timestamp, p.marker, samples));
        }
    }
    all
}

#[test]
fn rtp_leaves_only_while_the_station_has_the_radio_keyed() {
    let mut rig = Rig::new();
    let radio = UdpSocket::bind((HERE, 0)).unwrap();
    radio
        .set_read_timeout(Some(Duration::from_millis(10)))
        .unwrap();
    let to = |ip: Ipv4Addr| Way::Rtp {
        to: SendTo {
            own: HERE.into(),
            to: ip.into(),
            port: radio.local_addr().unwrap().port(),
            name: "Test".into(),
            announce: false,
            coding: Coding::L16,
            stream: SocketAddr::from((HERE, 0)),
        },
        payload_type: 11,
    };
    let station = rig.station.as_ref().unwrap().addr();
    let sending = Sending::start(to(HERE), station);
    assert_eq!(hear(&radio, Duration::from_millis(400)).len(), 0, "unkeyed");
    rig.key(true);
    let first = hear(&radio, Duration::from_millis(600));
    assert!((20..=32).contains(&first.len()), "{}", first.len());
    let samples: Vec<i16> = first.iter().flat_map(|p| p.3.clone()).collect();
    assert!(
        samples.windows(2).all(|w| w[1] == w[0] + 1),
        "nothing is missing"
    );
    // What the input held before the key is not sent.
    assert!(samples[0] > 2_000, "{}", samples[0]);
    rig.key(false);
    hear(&radio, Duration::from_millis(60));
    assert_eq!(hear(&radio, Duration::from_millis(400)).len(), 0, "unkeyed");
    rig.key(true);
    let second = hear(&radio, Duration::from_millis(300));
    let (last, next) = (first.last().unwrap(), &second[0]);
    assert!(next.2, "a new start is marked");
    // The time between stays in the timestamps, as it does in the samples.
    let away = next.1.wrapping_sub(first[0].1);
    assert_eq!(away, (next.3[0] - first[0].3[0]) as u32);
    assert!(next.3[0] > *last.3.last().unwrap() + 3_000);
    // Without the station nobody can say that it is keyed.
    drop(rig.station.take());
    hear(&radio, Duration::from_millis(100));
    assert_eq!(hear(&radio, Duration::from_millis(300)).len(), 0, "alone");
    sending.until("there is no station");
    sending.end();
    // To one radio, and only in a private network.
    for ip in [[239, 255, 1, 2], [192, 0, 2, 1]] {
        let ear = Counter {
            began: Instant::now(),
            at: 0,
        };
        let never = AtomicBool::new(false);
        let done = transmit(ear, to(ip.into()), station, &never, |_| {}, &mut |_| {});
        assert!(done.is_err(), "{ip:?}");
    }
}

#[test]
fn plain_tcp_does_the_same() {
    let mut rig = Rig::new();
    let radio = TcpListener::bind((HERE, 0)).unwrap();
    let way = Way::Tcp(Tcp {
        at: radio.local_addr().unwrap(),
        waits: false,
        big: false,
        stream: SocketAddr::from((HERE, 0)),
    });
    let sending = Sending::start(way, rig.station.as_ref().unwrap().addr());
    rig.key(true);
    let (mut from, _) = radio.accept().unwrap();
    thread::sleep(Duration::from_millis(300));
    rig.key(false);
    thread::sleep(Duration::from_millis(100));
    from.set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    let (mut all, mut buffer) = (Vec::new(), [0; 65_536]);
    while let Ok(n @ 1..) = from.read(&mut buffer) {
        all.extend_from_slice(&buffer[..n]);
    }
    let heard = all.len() / 2;
    assert!((1_600..=4_000).contains(&heard), "{heard} samples");
    sending.end();
}
