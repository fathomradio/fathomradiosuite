// SPDX-License-Identifier: GPL-2.0-or-later

//! Exercise the same one-shot diagnostic an operator runs before starting the station.

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::Command;
use std::time::{Duration, Instant};

use fathom_rig::native::{Model, Options, Port};
use fathom_stationd::{start, Config};

#[test]
fn one_shot_reports_only_a_confirmed_dial() {
    for valid in [true, false] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let fake = std::thread::spawn(move || {
            let (mut port, _) = listener.accept().unwrap();
            port.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut request = [0; 3];
            port.read_exact(&mut request).unwrap();
            assert_eq!(&request, b"FA;");
            if valid {
                port.write_all(b"FA00014074000;").unwrap();
                port.read_exact(&mut request).unwrap();
                assert_eq!(&request, b"MD;");
                port.write_all(b"MD2;").unwrap();
            } else {
                port.write_all(b"?;").unwrap();
            }
            assert_eq!(port.read(&mut request).unwrap(), 0);
        });
        let out = Command::new(env!("CARGO_BIN_EXE_fathom-stationd"))
            .args([
                "check-native",
                "--native",
                "ts-590sg",
                "--cat-bridge",
                &addr.to_string(),
            ])
            .output()
            .unwrap();
        assert_eq!(out.status.success(), valid);
        if valid {
            assert!(String::from_utf8_lossy(&out.stdout).contains("14074000 Hz  USB  passive"));
        } else {
            assert!(out.stdout.is_empty());
            assert!(String::from_utf8_lossy(&out.stderr).contains("reading frequency"));
        }
        fake.join().unwrap();
    }
}

/// An IC-7300 that sends its band scope once it is asked to, and the switches
/// it was left with.
fn icom(listener: TcpListener) -> std::thread::JoinHandle<(u8, u8)> {
    std::thread::spawn(move || {
        let (mut port, _) = listener.accept().unwrap();
        port.set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let (mut on, mut data) = (0, 0);
        let mut got = Vec::new();
        let mut buffer = [0; 64];
        loop {
            match port.read(&mut buffer) {
                Ok(0) => return (on, data),
                Ok(n) => got.extend_from_slice(&buffer[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(_) => return (on, data),
            }
            while let Some(end) = got.iter().position(|b| *b == 0xfd) {
                let frame: Vec<u8> = got.drain(..=end).collect();
                let reply: Vec<u8> = match &frame[4..frame.len() - 1] {
                    [0x03] => vec![0x03, 0x00, 0x40, 0x07, 0x14, 0x00],
                    [0x04] => vec![0x04, 0x01, 0x01],
                    [0x27, 0x10] => vec![0x27, 0x10, on],
                    [0x27, 0x10, to] => {
                        on = *to;
                        vec![0xfb]
                    }
                    [0x27, 0x11, to] => {
                        data = *to;
                        vec![0xfb]
                    }
                    _ => vec![0xfa],
                };
                send(&mut port, &reply);
            }
            if (on, data) == (1, 1) {
                // 14.000 to 14.350 MHz in eleven parts.
                send(
                    &mut port,
                    b"\x27\x00\x00\x01\x11\x01\x00\x00\x00\x14\x00\x00\x00\x35\x14\x00\x00",
                );
                for part in [2, 3, 4, 5, 6, 7, 8, 9, 0x10, 0x11] {
                    let points = if part == 0x11 { 25 } else { 50 };
                    let head = [0x27, 0x00, 0x00, part, 0x11];
                    send(&mut port, &[&head[..], &vec![80; points]].concat());
                }
            }
        }
    })
}

fn send(port: &mut TcpStream, body: &[u8]) {
    let _ = port.write_all(&[&[0xfe, 0xfe, 0xe0, 0x94], body, &[0xfd]].concat());
}

#[test]
fn check_native_reads_one_line_of_the_scope_and_switches_it_off_again() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let radio = icom(listener);
    let out = Command::new(env!("CARGO_BIN_EXE_fathom-stationd"))
        .args(["check-native", "--native", "ic-7300", "--scope"])
        .args(["--cat-bridge", &addr])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        said.contains("band scope  14000000 to 14350000 Hz  475 points"),
        "{said}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(radio.join().unwrap(), (0, 0));
}

#[test]
fn the_panel_shows_the_scope_and_the_station_leaves_it_as_it_was() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let native = Options {
        model: Model::Ic7300,
        port: Port::Bridge(listener.local_addr().unwrap()),
        civ_address: None,
    };
    let radio = icom(listener);
    let running = start(Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        panel: Some("127.0.0.1:0".parse().unwrap()),
        native: Some(native),
        scope: true,
        ..Config::default()
    })
    .unwrap();
    let panel = running.panel_addr().unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let status = get(panel, "/status.json");
        let scope = get(panel, "/scope.json");
        // The dial is read between the frames of the scope. The first report
        // can be older than both.
        if scope.contains(r#""low_hz":14000000,"high_hz":14350000,"top":160,"levels":[80,80"#)
            && status.contains(r#""freq_hz":14074000"#)
            && status.contains(r#""answering":true"#)
        {
            break;
        }
        assert!(Instant::now() < until, "{status}{scope}");
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(running);
    assert_eq!(radio.join().unwrap(), (0, 0));
}

fn get(addr: SocketAddr, path: &str) -> String {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(stream, "GET {path} HTTP/1.1\r\nHost: {addr}\r\n\r\n").unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    reply
}
