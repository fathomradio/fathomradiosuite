// SPDX-License-Identifier: GPL-2.0-or-later

//! A GPS receiver on a pseudo-terminal, and what the apps learn from it.
#![cfg(target_os = "linux")]

use std::ffi::CStr;
use std::fs::File;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::fd::FromRawFd;
use std::time::{Duration, Instant};

use fathom_ipc::{encode_frame, ApiVersion, Decoder, SuiteEvent, SuitePeer};
use fathom_stationd::{start, ClockConfig, Config};

/// The receiver's end, and the name of the station's end.
fn terminal() -> (File, String) {
    // SAFETY: plain calls on a descriptor this function owns, and a buffer
    // that is long enough and ends in zero.
    unsafe {
        let fd = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
        assert!(fd >= 0 && libc::grantpt(fd) == 0 && libc::unlockpt(fd) == 0);
        let mut name = [0; 64];
        assert_eq!(libc::ptsname_r(fd, name.as_mut_ptr(), name.len()), 0);
        let name = CStr::from_ptr(name.as_ptr()).to_str().unwrap().to_string();
        (File::from_raw_fd(fd), name)
    }
}

fn gga(lat: &str, quality: u8) -> String {
    let body = format!("GPGGA,140307.00,{lat},N,00000.500,E,{quality},07,1.0,0.0,M,0.0,M,,");
    let sum = body.bytes().fold(0_u8, |acc, b| acc ^ b);
    format!("${body}*{sum:02X}\r\n")
}

/// An app of the given minor version, read by hand.
struct App {
    stream: TcpStream,
    decoder: Decoder,
}

fn app(addr: SocketAddr, minor: u16) -> App {
    let mut stream = TcpStream::connect(addr).unwrap();
    let hello = SuiteEvent::Hello {
        peer: SuitePeer::FathomLogger,
        version: "0.1.0".into(),
        client: format!("logger-{minor}"),
        api: Some(ApiVersion::new(1, minor)),
    };
    stream.write_all(&encode_frame(&hello).unwrap()).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_millis(20)))
        .unwrap();
    App {
        stream,
        decoder: Decoder::new(),
    }
}

/// The grids told within `wait`.
fn grids(app: &mut App, wait: Duration) -> Vec<(String, bool)> {
    let until = Instant::now() + wait;
    let mut told = Vec::new();
    let mut buffer = [0; 4096];
    while Instant::now() < until {
        let Ok(n) = app.stream.read(&mut buffer) else {
            continue;
        };
        for event in app.decoder.push(&buffer[..n]).unwrap() {
            if let SuiteEvent::StationGrid { grid, fixed } = event {
                told.push((grid, fixed));
            }
        }
    }
    told
}

fn station(device: String, grid: bool) -> fathom_stationd::Running {
    start(Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        open_audio: false,
        clock: ClockConfig::Gps {
            device,
            baud: 9600,
            delay_ms: None,
            grid,
        },
        ..Config::default()
    })
    .unwrap()
}

#[test]
fn apps_learn_the_square_and_a_lost_fix() {
    let (mut receiver, device) = terminal();
    let station = station(device, true);
    let mut old = app(station.addr(), 17);
    let mut now = app(station.addr(), 18);
    assert_eq!(grids(&mut now, Duration::from_millis(200)), []);
    receiver.write_all(gga("0000.500", 1).as_bytes()).unwrap();
    receiver.write_all(gga("0000.501", 1).as_bytes()).unwrap();
    let wait = Duration::from_millis(400);
    assert_eq!(grids(&mut now, wait), [("JJ00aa".into(), true)], "once");
    receiver.write_all(gga("0000.500", 0).as_bytes()).unwrap();
    assert_eq!(grids(&mut now, wait), [("JJ00aa".into(), false)]);
    // One that joins later is told at once.
    let mut late = app(station.addr(), 18);
    assert_eq!(grids(&mut late, wait), [("JJ00aa".into(), false)]);
    assert_eq!(
        grids(&mut old, wait),
        [],
        "an app of 1.17 knows no such event"
    );
}

#[test]
fn nothing_is_told_unless_the_operator_turned_it_on() {
    let (mut receiver, device) = terminal();
    let station = station(device, false);
    let mut now = app(station.addr(), 18);
    receiver.write_all(gga("0000.500", 1).as_bytes()).unwrap();
    assert_eq!(grids(&mut now, Duration::from_millis(500)), []);
}

fn ask(addr: SocketAddr, method: &str, path: &str, origin: &str, body: &str) -> String {
    let mut stream = TcpStream::connect(addr).unwrap();
    let length = body.len();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{origin}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\n\r\n{body}"
    )
    .unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    reply
}

#[test]
fn only_the_panel_shows_the_position_and_only_when_asked() {
    let (mut receiver, device) = terminal();
    let station = start(Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        open_audio: false,
        panel: Some("127.0.0.1:0".parse().unwrap()),
        clock: ClockConfig::Gps {
            device,
            baud: 9600,
            delay_ms: None,
            // The square is not for the apps here.
            grid: false,
        },
        ..Config::default()
    })
    .unwrap();
    let panel = station.panel_addr().unwrap();
    let own = panel.to_string();
    let show = || ask(panel, "POST", "/position", &own, r#"{"do":"show"}"#);
    assert!(show().starts_with("HTTP/1.1 404"), "nothing heard yet");
    receiver.write_all(gga("0000.500", 1).as_bytes()).unwrap();
    std::thread::sleep(Duration::from_millis(700));
    let shown = show();
    assert!(shown.starts_with("HTTP/1.1 200"), "{shown}");
    assert!(shown.contains("no-store"));
    let body: serde_json::Value =
        serde_json::from_str(shown.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert!((body["lat"].as_f64().unwrap() - 0.5 / 60.0).abs() < 1e-9);
    assert_eq!(
        (&body["altitude_m"], &body["grid"]),
        (&0.0.into(), &"JJ00aa".into())
    );

    // Another page, a plain request and another question get nothing.
    let look = r#"{"do":"show"}"#;
    assert!(ask(panel, "POST", "/position", "evil.example", look).starts_with("HTTP/1.1 403"));
    assert!(ask(panel, "GET", "/position", &own, "").starts_with("HTTP/1.1 404"));
    assert!(ask(panel, "POST", "/position", &own, "{}").starts_with("HTTP/1.1 400"));
    // And no report has it.
    for path in ["/status.json", "/report.json"] {
        let report = ask(panel, "GET", path, &own, "");
        assert!(report.starts_with("HTTP/1.1 200"), "{report}");
        for word in ["0.00833", "altitude", "JJ00"] {
            assert!(!report.contains(word), "{path} has {word}");
        }
    }
    // Gone with the fix.
    receiver.write_all(gga("0000.500", 0).as_bytes()).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(show().starts_with("HTTP/1.1 404"));
}
