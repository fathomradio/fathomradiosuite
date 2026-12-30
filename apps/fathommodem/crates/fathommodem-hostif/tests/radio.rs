// SPDX-License-Identifier: GPL-2.0-or-later

//! Two servers, each with one station on a radio, joined by fake audio
//! cables. Push-to-talk is a fake: no radio is keyed.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use fathommodem_audio::fake::cable;
use fathommodem_hostif::server::{start_on, Server, ServerConfig, StationSetup};
use fathommodem_hostif::{Engine, EngineConfig, RadioNet};
use fathommodem_link::Callsign;
use fathommodem_rig::ptt::{FakePtt, PttSwitch};
use fathommodem_rt::radio::{RadioConfig, RadioIo};
use fathommodem_sim::ChannelConfig;

fn station(
    call: &str,
    input: Box<dyn fathommodem_audio::Capture>,
    output: Box<dyn fathommodem_audio::Playback>,
    ptt: &FakePtt,
) -> Server {
    let mut engine = EngineConfig::new(Callsign::new(call).unwrap());
    engine.station.turnaround_ms = 600;
    let switch = PttSwitch::new(Box::new(ptt.clone()), Duration::from_secs(30)).unwrap();
    let mut radio = RadioConfig::new(input, output, switch);
    radio.ptt_lead = Duration::from_millis(40);
    let io = RadioIo::start(radio).unwrap();
    let net = RadioNet::new(Engine::new(engine).unwrap(), io, 0);
    let config = ServerConfig {
        stations: vec![StationSetup {
            engine,
            signing_key: None,
            base_port: 0,
        }],
        ..ServerConfig::new(engine, 0, ChannelConfig::clean(fathommodem_phy::AUDIO_RATE))
    };
    start_on(config, Box::new(net)).unwrap()
}

fn read_until(stream: &mut TcpStream, text: &str, limit: Duration) -> String {
    let deadline = Instant::now() + limit;
    let mut got = Vec::new();
    let mut buf = [0u8; 4096];
    while !String::from_utf8_lossy(&got).contains(text) {
        assert!(
            Instant::now() < deadline,
            "waited for {text}; got {}",
            String::from_utf8_lossy(&got)
        );
        if let Ok(n) = stream.read(&mut buf) {
            assert!(n > 0, "closed while waiting for {text}");
            got.extend_from_slice(&buf[..n]);
        }
    }
    String::from_utf8_lossy(&got).into_owned()
}

#[test]
fn a_native_client_sends_a_datagram_from_one_radio_to_another() {
    let rate = 48_000;
    let latency = Duration::from_millis(60);
    let (a_out, b_in) = cable(rate, latency, 21);
    let (b_out, a_in) = cable(rate, latency, 22);
    let (pa, pb) = (FakePtt::new(), FakePtt::new());
    let a = station("N0CALL", Box::new(a_in), Box::new(a_out), &pa);
    let b = station("K1AMXT", Box::new(b_in), Box::new(b_out), &pb);
    let connect = |s: &Server| {
        let stream = TcpStream::connect(s.ports()[0].native).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_millis(50)))
            .unwrap();
        stream
    };
    let mut ca = connect(&a);
    let mut cb = connect(&b);
    // The listening station's client also watches the channel.
    cb.write_all(b"{\"op\":\"monitor\",\"on\":true}\n").unwrap();
    read_until(&mut cb, "\"busy\":false}", Duration::from_secs(5));
    let level = |text: &str| -> f64 {
        let line = text.lines().rfind(|l| l.contains("\"level\"")).unwrap();
        let (_, rest) = line.split_once("\"average_db\":").unwrap();
        rest.split(',').next().unwrap().parse().unwrap()
    };
    let idle = level(&read_until(
        &mut cb,
        "\"clipped\":false}",
        Duration::from_secs(5),
    ));
    ca.write_all(b"{\"op\":\"datagram\",\"to\":\"K1AMXT\",\"text\":\"e2e4\",\"id\":3}\n")
        .unwrap();
    read_until(&mut ca, "\"event\":\"sent\"", Duration::from_secs(15));
    let got = read_until(&mut cb, "\"event\":\"datagram\"", Duration::from_secs(15));
    assert!(got.contains("\"text\":\"e2e4\""), "{got}");
    assert!(got.contains("N0CALL"), "{got}");
    assert!(got.contains("{\"event\":\"busy\",\"busy\":true}"), "{got}");
    // The signal stood well above the quiet channel.
    let loudest = got
        .lines()
        .filter(|l| l.contains("\"level\""))
        .map(&level)
        .fold(f64::MIN, f64::max);
    assert!(loudest > idle + 20.0, "{idle} dB idle, {loudest} dB: {got}");
    if !got.contains("\"busy\":false") {
        read_until(&mut cb, "\"busy\":false", Duration::from_secs(5));
    }
    assert!(pa.log().iter().any(|e| e.0));
    assert!(!pa.is_keyed());
    assert!(pb.log().iter().all(|e| !e.0));
    a.shutdown();
    b.shutdown();
}
