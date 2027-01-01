//! Receiving through `rtl_tcp`, with a made-up server on this computer.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Carriers that are always on, in a little noise, Hz.
const CARRIERS: [f64; 5] = [
    603_000.0,
    1_413_000.0,
    7_110_000.0,
    14_050_000.0,
    14_060_000.0,
];

/// What the server was told, command by command, in order.
type Told = Arc<Mutex<Vec<(u8, u32)>>>;

fn header(tuner: u32, gains: u32) -> Vec<u8> {
    let mut about = b"RTL0".to_vec();
    about.extend(tuner.to_be_bytes());
    about.extend(gains.to_be_bytes());
    about
}

/// Serves one program as `rtl_tcp` does: samples in transfers of 262144
/// bytes, each sent when its last sample was taken. It ends the connection
/// after `transfers` of them and waits for the next program.
fn server(transfers: usize) -> (SocketAddr, Told) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let told = Told::default();
    let list = Arc::clone(&told);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            stream.write_all(&header(6, 29)).unwrap();
            let mut commands = stream.try_clone().unwrap();
            let to = Arc::clone(&list);
            thread::spawn(move || {
                let mut command = [0; 5];
                while commands.read_exact(&mut command).is_ok() {
                    let value = u32::from_be_bytes(command[1..].try_into().unwrap());
                    to.lock().unwrap().push((command[0], value));
                }
            });
            // The setup arrives before the first transfer is full.
            thread::sleep(Duration::from_millis(200));
            // One that only looked is gone again.
            if !list.lock().unwrap().is_empty() {
                serve(&mut stream, &list, transfers);
            }
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
    });
    (addr, told)
}

fn serve(stream: &mut TcpStream, told: &Told, transfers: usize) {
    let last = |number: u8| {
        let told = told.lock().unwrap();
        let found = told.iter().rev().find(|(command, _)| *command == number);
        f64::from(found.unwrap().1)
    };
    let rate = last(2);
    let mut noise = 0x9e37_79b9_7f4a_7c15u64;
    let began = Instant::now();
    for n in 0..transfers {
        let mut bytes = Vec::with_capacity(262_144);
        // A new frequency takes effect in the middle of a transfer.
        for part in 0..16 {
            let taken = n * 131_072 + (part + 1) * 8_192;
            let due = Duration::from_secs_f64(taken as f64 / rate);
            thread::sleep(due.saturating_sub(began.elapsed()));
            let center = last(1);
            let heard: Vec<f64> = CARRIERS
                .iter()
                .filter(|hz| (*hz - center).abs() < rate / 2.0)
                .map(|hz| std::f64::consts::TAU * (hz - center) / rate)
                .collect();
            for sample in taken - 8_192..taken {
                let mut iq = [0.0; 2];
                for step in &heard {
                    let (q, i) = (step * sample as f64).sin_cos();
                    iq = [iq[0] + 40.0 * i, iq[1] + 40.0 * q];
                }
                bytes.extend(iq.map(|x| {
                    noise ^= noise << 13;
                    noise ^= noise >> 7;
                    noise ^= noise << 17;
                    let hiss = (noise >> 40) as f64 / f64::from(1 << 24) - 0.5;
                    (x + hiss * 8.0 + 127.5).round() as u8
                }));
            }
        }
        if stream.write_all(&bytes).is_err() {
            return;
        }
    }
}

fn command(args: &[&str]) -> Command {
    let home = std::env::temp_dir().join(format!("fathomsdr-rtl-home-{}", std::process::id()));
    let mut command = Command::new(env!("CARGO_BIN_EXE_fathomsdr"));
    command
        .args(args)
        .env("HOME", &home)
        .env("XDG_DATA_HOME", &home)
        .env("LOCALAPPDATA", &home);
    command
}

fn run(args: &[&str]) -> Output {
    command(args).output().unwrap()
}

/// Run with `lines` written to its standard input, each after its seconds of
/// 16-bit audio at 8000 Hz from the one before.
fn run_asked(args: &[&str], lines: &[(f64, &str)]) -> Output {
    let mut child = command(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut to = child.stdin.take().unwrap();
    let mut from = child.stdout.take().unwrap();
    let rest = thread::spawn(move || child.wait_with_output().unwrap());
    let mut heard = Vec::new();
    let mut due = 0.0;
    for (seconds, line) in lines {
        due += seconds * 16_000.0;
        while (heard.len() as f64) < due {
            let mut part = [0; 800];
            match from.read(&mut part).unwrap() {
                0 => break,
                n => heard.extend_from_slice(&part[..n]),
            }
        }
        to.write_all(format!("{line}\n").as_bytes()).unwrap();
    }
    from.read_to_end(&mut heard).unwrap();
    drop(to);
    let out = rest.join().unwrap();
    Output {
        stdout: heard,
        ..out
    }
}

/// How loud a tone is in 16-bit audio, against all there is.
fn share(audio: &[u8], rate: f64, hz: f64) -> f64 {
    let (mut i, mut q, mut all) = (0.0, 0.0, 0.0);
    let samples = audio.as_chunks::<2>().0;
    for (n, s) in samples.iter().enumerate() {
        let s = f64::from(i16::from_le_bytes(*s));
        let (sin, cos) = (std::f64::consts::TAU * hz * n as f64 / rate).sin_cos();
        (i, q, all) = (i + s * cos, q + s * sin, all + s * s);
    }
    2.0 * (i * i + q * q) / (all * samples.len() as f64)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fathomsdr-rtl-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_receiver_is_set_up_and_recorded_at_the_right_frequency() {
    let dir = scratch("record");
    let meta = dir.join("night.sigmf-meta");
    let meta = meta.to_str().unwrap();
    let (addr, told) = server(100);
    let from = format!("live:rtl={addr}");
    // At this rate the server hands over half a second at once.
    let out = run(&[
        "record",
        &from,
        meta,
        "--center",
        "7100000",
        "--rate-in",
        "250000",
        "--gain",
        "30",
        "--ppm",
        "-2",
        "--bias-tee",
        "on",
        "--seconds",
        "2.5",
    ]);
    let (seen, said) = (text(&out.stdout), text(&out.stderr));
    assert!(out.status.success(), "{said}");
    assert!(said.contains("R828D tuner | gain 29.7 dB"), "{said}");
    assert!(said.contains("voltage on the antenna socket"), "{said}");
    assert!(seen.contains("0 gaps | 0 clipped"), "{seen}\n{said}");

    thread::sleep(Duration::from_millis(100));
    assert_eq!(
        *told.lock().unwrap(),
        [
            (0x02, 250_000),
            (0x08, 0),
            (0x09, 0),
            (0x05, -2i32 as u32),
            (0x01, 7_100_000),
            (0x03, 1),
            (0x04, 297),
            (0x0e, 1),
            // Off again when the program ends.
            (0x0e, 0),
        ]
    );

    let seen = text(&run(&["inspect", meta]).stdout);
    assert!(
        seen.contains("cu8 | 250000 samples/s | 1 captures"),
        "{seen}"
    );
    assert!(seen.contains("7100000 Hz | gain 29.7 dB"), "{seen}");

    // The carrier is above the centre, and nothing is on the other side.
    let heard = |hz: &str| {
        let out = run(&["scan", meta, &format!("{hz}:2000:cw")]);
        text(&out.stdout).contains("| open RX")
    };
    assert!(heard("7110000"));
    assert!(!heard("7090000"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_receiver_that_goes_away_ends_with_the_reason() {
    let (addr, told) = server(20);
    let from = format!("live:rtl={addr}");
    let args = ["pipe", &from, "7110000:500:cw"];
    let how = [
        "--center",
        "7100000",
        "--rate-in",
        "2400000",
        "--direct",
        "q",
    ];
    let out = run(&[&args[..], &how].concat());
    let said = text(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{said}");
    assert!(said.contains("ended the connection"), "{said}");
    assert!(said.contains("automatic gain"), "{said}");
    assert!(!out.stdout.is_empty());
    let told = told.lock().unwrap();
    // The tuner sets its gain, and the antenna socket is left as it was.
    assert!(told.contains(&(0x09, 2)) && told.contains(&(0x03, 0)));
    assert!(!told.iter().any(|(command, _)| *command == 0x0e));
}

/// A server that sends `about` to one program and then nothing.
fn silent(about: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.write_all(&about).unwrap();
        let _ = stream.read_to_end(&mut Vec::new());
    });
    format!("live:rtl={addr}")
}

#[test]
fn what_cannot_be_received_is_refused() {
    let nobody = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        format!("live:rtl={}", listener.local_addr().unwrap())
    };
    let r820t = || silent(header(5, 29));
    for (from, center, rate, more, why) in [
        (nobody, "7e6", "250000", &[][..], "Start rtl_tcp first"),
        (r820t(), "7e6", "500000", &[], "from 900001 to 3200000"),
        (r820t(), "2e9", "250000", &[], "up to 1766000000 Hz"),
        (
            r820t(),
            "50e6",
            "250000",
            &["--direct", "q"],
            "up to 28800000 Hz with --direct",
        ),
        (
            r820t(),
            "7e6",
            "250000",
            &["--direct", "q", "--gain", "20"],
            "goes around",
        ),
        (
            silent(b"SSH-2.0-other".to_vec()),
            "7e6",
            "250000",
            &[],
            "is not rtl_tcp",
        ),
        (
            silent(Vec::new()),
            "7e6",
            "250000",
            &[],
            "is another one using it?",
        ),
        ("live:rtlx".into(), "7e6", "250000", &[], "no receiver rtlx"),
        ("live:rtl=nowhere".into(), "7e6", "250000", &[], "HOST:PORT"),
        (
            "live:test".into(),
            "7e6",
            "250000",
            &["--bias-tee", "on"],
            "is for live:rtl",
        ),
        (
            "live:rtl".into(),
            "7e6",
            "250000",
            &["--ppm", "1.5"],
            "whole number",
        ),
    ] {
        let args = [
            "pipe",
            &from,
            "7e6:500:cw",
            "--center",
            center,
            "--rate-in",
            rate,
        ];
        let out = run(&[&args[..], more].concat());
        let said = text(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{why}");
        assert!(said.contains(why), "{why}: {said}");
    }
}

/// The voltage must not stay on when the operator stops the program.
#[cfg(unix)]
#[test]
fn an_interrupt_takes_the_voltage_off() {
    let (addr, told) = server(100);
    let mut child = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .args([
            "pipe",
            &format!("live:rtl={addr}"),
            "7110000:500:cw",
            "--center",
            "7100000",
            "--rate-in",
            "1000000",
            "--bias-tee",
            "on",
        ])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    thread::sleep(Duration::from_secs(1));
    let id = child.id().to_string();
    assert!(Command::new("kill")
        .args(["-INT", &id])
        .status()
        .unwrap()
        .success());
    assert_eq!(child.wait().unwrap().code(), Some(130));
    thread::sleep(Duration::from_millis(100));
    let told = told.lock().unwrap();
    assert!(told.contains(&(0x0e, 1)));
    assert_eq!(told.last(), Some(&(0x0e, 0)));
}

#[test]
fn a_search_moves_the_receiver_through_the_whole_band() {
    let (addr, told) = server(200);
    let from = format!("live:rtl={addr}");
    let out = run(&["stations", &from, "am", "--rate-in", "1024000"]);
    let (seen, said) = (text(&out.stdout), text(&out.stderr));
    assert!(out.status.success(), "{said}");
    let lines: Vec<&str> = seen.lines().collect();
    assert!(lines[0].starts_with("603 kHz"), "{seen}");
    assert!(lines[1].starts_with("1413 kHz"), "{seen}");
    assert_eq!(lines[2], "2 found", "{seen}");
    let tuned = told.lock().unwrap().iter().filter(|(c, _)| *c == 1).count();
    assert_eq!(tuned, 2);
    assert!(said.contains("2 of 2"), "{said}");
    assert!(!said.contains("lost"), "{said}");
}

#[test]
fn a_scan_moves_to_memories_far_apart() {
    let (addr, told) = server(200);
    let from = format!("live:rtl={addr}");
    let out = run(&[
        "scan",
        &from,
        "7109000:2700:usb",
        "14050000:500:cw",
        "14070000:500:cw",
        "21050000:500:cw",
        "--tunes",
        "--hang",
        "0.1",
        "--rate-in",
        "1024000",
        "--seconds",
        "4",
    ]);
    let (seen, said) = (text(&out.stdout), text(&out.stderr));
    assert!(out.status.success(), "{said}");
    assert!(seen.contains("in 3 captures"), "{seen}");
    // A carrier that is always on holds the scan, so it stays at the first.
    assert!(seen.contains("open RX 1 7109000 Hz USB"), "{seen}");
    assert!(!seen.contains("skip"), "{seen}");
    assert_eq!(
        told.lock().unwrap().iter().filter(|(c, _)| *c == 1).count(),
        1
    );

    let (addr, told) = server(200);
    let from = format!("live:rtl={addr}");
    let args = [
        "scan",
        &from,
        "3550000:500:cw",
        "10110000:500:cw",
        "14050000:500:cw",
    ];
    let how = ["--tunes", "--rate-in", "1024000", "--seconds", "4"];
    let out = run(&[&args[..], &how].concat());
    let (seen, said) = (text(&out.stdout), text(&out.stderr));
    let order = ["tune RX 1", "tune RX 2", "tune RX 3", "open RX 3"];
    let places: Vec<_> = order.iter().map(|what| seen.find(what)).collect();
    assert!(places.iter().all(Option::is_some), "{seen}{said}");
    assert!(places.is_sorted(), "{seen}");
    // The centre is beside the signal.
    let tuned = told
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|(c, _)| *c == 1)
        .unwrap()
        .1;
    assert!(tuned.abs_diff(14_050_000) > 10_000, "{tuned}");
}

#[test]
fn a_receiver_is_tuned_beside_what_is_heard() {
    let dir = scratch("beside");
    let wav = dir.join("carrier.wav");
    let from = format!("live:rtl={}", server(100).0);
    let args = ["audio", &from, "7109000:2700:usb", wav.to_str().unwrap()];
    let how = ["--rate-in", "1024000"];
    let out = run(&[&args[..], &how].concat());
    assert!(text(&out.stderr).contains("say how long"));
    let (addr, told) = server(100);
    let from = format!("live:rtl={addr}");
    let args = ["audio", &from, "7109000:2700:usb", wav.to_str().unwrap()];
    let out = run(&[&args[..], &how, &["--seconds", "1"]].concat());
    let (seen, said) = (text(&out.stdout), text(&out.stderr));
    assert!(out.status.success(), "{said}");
    assert!(seen.contains("| complete |"), "{seen}");
    assert!(told.lock().unwrap().contains(&(0x01, 7_365_000)));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_dial_turned_out_of_the_capture_takes_it_along() {
    let (addr, told) = server(200);
    let from = format!("live:rtl={addr}");
    let args = ["pipe", &from, "7109000:2700:usb", "--center", "7100000"];
    let how = [
        "--rate-in",
        "1024000",
        "--seconds",
        "6",
        "--control",
        "stdin",
    ];
    let out = run_asked(
        &[&args[..], &how].concat(),
        &[
            (1.2, "dial 7109500"),
            (0.3, "dial 2000000000"),
            (0.1, "gain 99"),
            (0.1, "dail 7"),
            (0.3, "dial 14049000"),
            (2.0, "mute"),
        ],
    );
    let said = text(&out.stderr);
    assert!(out.status.success(), "{said}");
    // Inside the capture nothing moves, and what cannot be is refused.
    let tuned = |told: &Told| -> Vec<u32> {
        let told = told.lock().unwrap();
        let of = told.iter().filter(|(command, _)| *command == 1);
        of.map(|(_, hz)| *hz).collect()
    };
    assert_eq!(tuned(&told), [7_100_000, 14_305_000], "{said}");
    assert!(said.contains("dial 7109500 Hz\n"), "{said}");
    assert!(
        said.contains("not changed: this receiver tunes up to"),
        "{said}"
    );
    assert!(said.contains("gain 49.6 dB"), "{said}");
    assert!(said.contains("write gain DB, gain auto"), "{said}");
    assert!(said.contains("moves to 14305000 Hz"), "{said}");
    assert!(!said.contains("| unavailable"), "{said}");

    // The tone is at 1000 Hz, then at 500, and at 1000 again on the other
    // band. The last of it is silent.
    assert!(said.contains("mono at 8000 Hz"), "{said}");
    let rate = 8_000.0;
    let bytes = |seconds: f64| (seconds * rate) as usize * 2;
    let audio = &out.stdout;
    let end = audio.len();
    assert!(share(&audio[bytes(0.1)..bytes(0.5)], rate, 1_000.0) > 0.8);
    assert!(audio[end - bytes(0.5)..].iter().all(|b| *b == 0));
    let heard: Vec<bool> = audio
        .chunks_exact(bytes(0.1))
        .map(|part| share(part, rate, 500.0) > 0.8)
        .collect();
    assert!(heard.iter().any(|h| *h) && !heard[0], "{heard:?}");
    let last = heard.iter().rposition(|h| *h).unwrap();
    let after = &audio[(last + 3) * bytes(0.1)..][..bytes(0.5)];
    assert!(share(after, rate, 1_000.0) > 0.8);
}

#[test]
fn a_receiver_is_found_again_where_it_was_also_behind_a_converter() {
    let dir = scratch("last");
    let meta = dir.join("night.sigmf-meta");
    let meta = meta.to_str().unwrap();
    // The carrier at 14.05 MHz is on the air at 4.05 MHz.
    let (addr, told) = server(100);
    let from = format!("live:rtl={addr}");
    let more = [
        "--rate-in",
        "1024000",
        "--gain",
        "20",
        "--converter",
        "10000000",
    ];
    let last = ["--center", "last", "--seconds", "1"];
    let out = run(&[&["record", &from, meta], &last[..], &more].concat());
    assert!(text(&out.stderr).contains("was not used before"));
    let seen = text(&run(&["inputs", &from]).stdout);
    assert!(seen.contains("R828D tuner"), "{seen}");
    assert!(seen.contains("gain 0 to 49.6 dB in 29 steps"), "{seen}");
    assert!(seen.contains("not used before"), "{seen}");
    assert!(told.lock().unwrap().is_empty());

    let args = ["pipe", &from, "4050000:500:cw", "--seconds", "1"];
    let out = run(&[&args[..], &more].concat());
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(told.lock().unwrap().contains(&(1, 14_306_000)));
    let seen = text(&run(&["inputs", &from]).stdout);
    let used = "last used at 4306000 Hz, 1024000 samples a second, gain 19.7 dB";
    assert!(seen.contains(used), "{seen}");

    let out = run(&[&["record", &from, meta], &last[..], &more].concat());
    assert!(out.status.success(), "{}", text(&out.stderr));
    let seen = text(&run(&["inspect", meta]).stdout);
    assert!(seen.contains("4306000 Hz | gain 19.7 dB"), "{seen}");
    let seen = text(&run(&["scan", meta, "4050000:2000:cw"]).stdout);
    assert!(seen.contains("| open RX"), "{seen}");

    for (more, why) in [
        (&["--converter", "-9e6"][..], "would be at -"),
        (&["--converter", "1e9", "--direct", "q"], "goes around"),
        (&["--control", "yes"], "--control takes stdin"),
    ] {
        let args = ["pipe", &from, "7e6:500:cw", "--rate-in", "1024000"];
        let out = run(&[&args[..], more].concat());
        assert_eq!(out.status.code(), Some(2), "{why}");
        assert!(text(&out.stderr).contains(why), "{}", text(&out.stderr));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
