//! Receiving from a KiwiSDR, with a made-up one on this computer. Nobody's
//! receiver is ever asked.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use tungstenite::handshake::server::{Request, Response};
use tungstenite::{Message, WebSocket};

/// Carriers that are always on, Hz.
const CARRIERS: [f64; 4] = [603_000.0, 7_102_000.0, 14_050_000.0, 14_060_000.0];
/// What its clock really gives when it is meant to give 12000.
const RATE: f64 = 12_001.135;
const PACKET: usize = 512;

/// Everything it was told, the first line being what was asked for.
type Told = Arc<Mutex<Vec<String>>>;

#[derive(Clone, Copy)]
struct Kiwi {
    password: &'static str,
    /// Said instead of letting anybody in.
    refusal: &'static str,
    offset_khz: f64,
    /// Packets until it ends the connection.
    packets: usize,
    /// Number of a packet that is lost, and of one that is overloaded.
    lost: usize,
    overloaded: usize,
}

const KIWI: Kiwi = Kiwi {
    password: "",
    refusal: "",
    offset_khz: 0.0,
    packets: usize::MAX,
    lost: usize::MAX,
    overloaded: usize::MAX,
};

fn serve(kiwi: Kiwi) -> (SocketAddr, Told) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let told = Told::default();
    let list = Arc::clone(&told);
    thread::spawn(move || {
        for stream in listener.incoming() {
            one(stream.unwrap(), kiwi, &list);
        }
    });
    (addr, told)
}

fn one(stream: TcpStream, kiwi: Kiwi, told: &Told) {
    let asked = |request: &Request, answer: Response| {
        let name = request.headers()["user-agent"].to_str().unwrap();
        let line = format!("{} {name}", request.uri().path());
        told.lock().unwrap().push(line);
        Ok(answer)
    };
    let Ok(mut socket) = tungstenite::accept_hdr(stream, asked) else {
        return;
    };
    let wait = Some(Duration::from_millis(1));
    socket.get_ref().set_read_timeout(wait).unwrap();
    let say = |socket: &mut WebSocket<TcpStream>, words: &str| {
        // One byte that means nothing is between the tag and the words.
        let _ = socket.send(Message::binary(format!("MSG {words}").into_bytes()));
    };
    let (mut started, mut center_hz, mut next_hz, mut level) = (None, 0.0, None, 0.1);
    let mut number = 0;
    loop {
        match socket.read() {
            Ok(Message::Text(words)) => {
                told.lock().unwrap().push(words.to_string());
                let value = |name: &str| {
                    let mut pairs = words.split(' ').filter_map(|w| w.split_once('='));
                    pairs.find(|(n, _)| *n == name).map(|(_, v)| v.to_owned())
                };
                let hz = |v: String| v.parse::<f64>().unwrap() * 1_000.0;
                if words.starts_with("SET auth") {
                    if !kiwi.refusal.is_empty() {
                        say(&mut socket, kiwi.refusal);
                    } else if value("p").unwrap() != kiwi.password {
                        say(&mut socket, "badp=1");
                    } else {
                        say(&mut socket, "badp=0");
                        let offset = kiwi.offset_khz;
                        let about = format!("version_maj=1 version_min=702 freq_offset={offset}");
                        say(&mut socket, &about);
                        say(&mut socket, "center_freq=15000000 bandwidth=30000000");
                        say(&mut socket, "audio_init=0 audio_rate=12000");
                        say(&mut socket, &format!("sample_rate={RATE:.6}"));
                    }
                } else if words.starts_with("SET AR OK") {
                    started = Some(Instant::now());
                } else if words.starts_with("SET mod=iq") {
                    next_hz = value("freq").map(hz);
                } else if let Some(db) = value("manGain").filter(|_| words.contains("agc=0")) {
                    level = 0.001 * 10f64.powf(db.parse::<f64>().unwrap() / 20.0);
                }
            }
            Ok(Message::Close(_)) => {
                told.lock().unwrap().push("closed".into());
                let _ = socket.flush();
                return;
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(err))
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return,
        }
        let Some(started) = started else { continue };
        let due = Duration::from_secs_f64(((number + 1) * PACKET) as f64 / RATE);
        if started.elapsed() < due {
            continue;
        }
        if number == kiwi.packets {
            return;
        }
        if number != kiwi.lost {
            // Before it was told a frequency it is still in somebody's AM.
            let mut flags = if center_hz == 0.0 { 0 } else { 0x08 };
            flags |= if number == kiwi.overloaded { 0x02 } else { 0 };
            // A change is heard from the next packet on, and said there.
            if let Some(hz) = next_hz.take() {
                (center_hz, flags) = (hz, flags | 0x0c);
            }
            let bytes = packet(number, flags, center_hz, level);
            if socket.send(Message::binary(bytes)).is_err() {
                return;
            }
        }
        number += 1;
    }
}

fn packet(number: usize, flags: u8, center_hz: f64, level: f64) -> Vec<u8> {
    let mut bytes = b"SND".to_vec();
    bytes.push(flags);
    bytes.extend((number as u32).to_le_bytes());
    bytes.extend(500u16.to_be_bytes());
    bytes.extend([0; 10]);
    let heard = CARRIERS.map(|hz| hz - center_hz);
    let mut noise = number as u64 + 0x9e37_79b9_7f4a_7c15;
    for n in number * PACKET..(number + 1) * PACKET {
        let mut iq = [0.0; 2];
        for hz in heard.iter().filter(|hz| hz.abs() < RATE / 2.0) {
            let turns = (hz * n as f64 / RATE).fract();
            let (q, i) = (std::f64::consts::TAU * turns).sin_cos();
            iq = [iq[0] + level * i, iq[1] + level * q];
        }
        for x in iq {
            noise ^= noise << 13;
            noise ^= noise >> 7;
            noise ^= noise << 17;
            let hiss = ((noise >> 40) as f64 / f64::from(1 << 24) - 0.5) * 0.01;
            bytes.extend((((x + hiss) * 32_767.0) as i16).to_be_bytes());
        }
    }
    bytes
}

fn command(args: &[&str]) -> Command {
    let home = std::env::temp_dir().join(format!("fathomsdr-kiwi-home-{}", std::process::id()));
    let mut command = Command::new(env!("CARGO_BIN_EXE_fathomsdr"));
    command
        .args(args)
        .env_remove("FATHOMSDR_KIWI_PASSWORD")
        .env("HOME", &home)
        .env("XDG_DATA_HOME", &home)
        .env("LOCALAPPDATA", &home);
    command
}

fn run(args: &[&str]) -> Output {
    command(args).output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// What it was told, without what is said every second.
fn lines(told: &Told) -> Vec<String> {
    thread::sleep(Duration::from_millis(100));
    let told = told.lock().unwrap();
    let kept = told.iter().filter(|line| *line != "SET keepalive");
    kept.cloned().collect()
}

/// The frequencies it was tuned to, kHz.
fn tuned(told: &Told) -> Vec<String> {
    let of = |line: String| Some(line.split_once("freq=")?.1.to_owned());
    lines(told).into_iter().filter_map(of).collect()
}

#[test]
fn a_kiwisdr_is_recorded_at_the_right_frequency_and_left_again() {
    let dir = std::env::temp_dir().join(format!("fathomsdr-kiwi-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let meta = dir.join("night.sigmf-meta");
    let meta = meta.to_str().unwrap();
    let (addr, told) = serve(KIWI);
    let from = format!("live:kiwi={addr}");
    let args = ["record", &from, meta, "--center", "7100000"];
    let out = run(&[&args[..], &["--gain", "40", "--seconds", "3"]].concat());
    let (seen, said) = (text(&out.stdout), text(&out.stderr));
    assert!(out.status.success(), "{said}");
    let first = "software 1.702 | 12000 samples/s | gain 40.0 dB";
    assert!(said.contains(first), "{said}");
    assert!(seen.contains("0 gaps | 0 clipped"), "{seen}\n{said}");

    let all = told.lock().unwrap().clone();
    let kept = all.iter().filter(|line| *line == "SET keepalive").count();
    assert!((2..=5).contains(&kept), "{kept}");
    let told = lines(&told);
    assert!(told[0].ends_with("/SND FathomSDR"), "{told:?}");
    assert_eq!(
        told[1..],
        [
            "SET auth t=kiwi p=",
            "SET ident_user=FathomSDR",
            "SET AR OK in=12000 out=44100",
            "SET squelch=0 max=0",
            "SET compression=0",
            "SET agc=0 hang=0 thresh=-100 slope=6 decay=1000 manGain=40",
            "SET mod=iq low_cut=-6000 high_cut=6000 freq=7100.000",
            "closed",
        ]
    );

    let seen = text(&run(&["inspect", meta]).stdout);
    assert!(seen.contains("ci16_le | 12000 samples/s"), "{seen}");
    assert!(seen.contains("7100000 Hz | gain 40.0 dB"), "{seen}");
    // The carrier is above the centre, and nothing is on the other side.
    let heard = |hz: &str| {
        let out = run(&["scan", meta, &format!("{hz}:500:cw")]);
        text(&out.stdout).contains("| open RX")
    };
    assert!(heard("7102000"));
    assert!(!heard("7098000"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn losses_an_overload_and_the_end_are_told() {
    let (addr, _) = serve(Kiwi {
        packets: 80,
        lost: 30,
        overloaded: 50,
        ..KIWI
    });
    let from = format!("live:kiwi={addr}");
    let out = run(&["pipe", &from, "7102000:500:cw"]);
    let said = text(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{said}");
    assert!(said.contains("automatic gain"), "{said}");
    assert_eq!(said.matches("samples were lost").count(), 1, "{said}");
    assert_eq!(said.matches("is overloaded").count(), 1, "{said}");
    assert!(said.contains("ended the connection"), "{said}");
    assert!(!out.stdout.is_empty());
}

#[test]
fn a_broadcast_station_is_heard_as_wide_as_there_is_room() {
    let (addr, told) = serve(KIWI);
    let from = format!("live:kiwi={addr}");
    let wav = std::env::temp_dir().join(format!("fathomsdr-kiwi-{}.wav", std::process::id()));
    let args = ["broadcast", &from, "603000", wav.to_str().unwrap()];
    let out = run(&[&args[..], &["--seconds", "1"]].concat());
    let said = text(&out.stderr);
    assert!(out.status.success(), "{said}");
    assert!(said.contains("the filter is 6000 Hz wide"), "{said}");
    assert_eq!(tuned(&told), ["603.000"]);
    let out = run(&[&args[..], &["--seconds", "1", "--width", "9000"]].concat());
    assert!(text(&out.stderr).contains("too narrow"));
    let _ = std::fs::remove_file(wav);
}

/// Answers each program with one line of HTTP.
fn answers(lines: String) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let _ = write!(stream, "{lines}\r\nContent-Length: 0\r\n\r\n");
        }
    });
    addr
}

#[test]
fn a_receiver_that_does_not_let_us_in_says_why() {
    let refuses = |refusal| serve(Kiwi { refusal, ..KIWI }).0;
    for (addr, more, why) in [
        (refuses("too_busy=4"), &[][..], "is full"),
        (
            refuses("redirect=http%3A%2F%2Fother.example%3A8073"),
            &[],
            "suggests http%3A%2F%2Fother.example%3A8073",
        ),
        (refuses("down"), &[], "switched off by its owner"),
        (refuses("badp=5"), &[], "one connection from each address"),
        (refuses("ip_limit=60,127.0.0.1"), &[], "all the time"),
        (refuses("nothing=1"), &[], "does not say why"),
        (
            serve(KIWI).0,
            &["--center", "31e6"],
            "from 0 to 30000000 Hz",
        ),
        (serve(KIWI).0, &["--gain", "130"], "from 0 to 120 dB"),
        (
            serve(KIWI).0,
            &["--rate-in", "12000"],
            "leave --rate-in out",
        ),
        (serve(KIWI).0, &["--ppm", "1"], "--ppm is for live:rtl"),
        (
            answers("HTTP/1.1 404 Not Found".into()),
            &[],
            "has no receiver behind it",
        ),
        (answers("HTTP/1.1 200 OK".into()), &[], "is not a KiwiSDR"),
        (answers("SSH-2.0-other".into()), &[], "is not a KiwiSDR"),
    ] {
        let from = format!("live:kiwi={addr}");
        let out = run(&[&["pipe", &from, "7e6:500:cw"][..], more].concat());
        let said = text(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{why}: {said}");
        assert!(said.contains(why), "{why}: {said}");
    }
    let said = text(&run(&["inputs", "live:kiwi"]).stderr);
    assert!(said.contains("say where the KiwiSDR is"), "{said}");
}

#[test]
fn a_password_opens_it_and_is_never_shown() {
    let (addr, told) = serve(Kiwi {
        password: "se%20cret",
        offset_khz: 116_000.0,
        ..KIWI
    });
    let from = format!("live:kiwi={addr}");
    let said = text(&run(&["inputs", &from]).stderr);
    assert!(said.contains("wants a password"), "{said}");
    let ask = |password| {
        let mut command = command(&["inputs", &from]);
        let out = command.env("FATHOMSDR_KIWI_PASSWORD", password).output();
        let out = out.unwrap();
        text(&out.stdout) + &text(&out.stderr)
    };
    let said = ask("wrong");
    assert!(said.contains("wants a password"), "{said}");
    assert!(!said.contains("wrong"), "{said}");
    let said = ask("se cret");
    assert!(!said.contains("cret"), "{said}");
    // Its owner has a converter before it.
    assert!(
        said.contains("tunes from 116000000 to 146000000 Hz"),
        "{said}"
    );
    assert!(said.contains("not used before"), "{said}");
    // Nor is it sent to where somebody else says.
    let relay = answers(format!("HTTP/1.1 307 Moved\r\nLocation: http://{addr}/"));
    let before = lines(&told).len();
    let mut asked = command(&["inputs", &format!("live:kiwi={relay}")]);
    let out = asked.env("FATHOMSDR_KIWI_PASSWORD", "x").output().unwrap();
    assert!(text(&out.stderr).contains("unless you name it yourself"));
    assert_eq!(lines(&told).len(), before);
    let told = lines(&told);
    assert!(told.contains(&"SET auth t=prot p=se%20cret".into()));
    assert!(tuned_none(&told), "{told:?}");
}

fn tuned_none(told: &[String]) -> bool {
    !told.iter().any(|line| line.contains("SET mod"))
}

#[test]
fn a_scan_moves_it_and_it_is_found_there_again() {
    let (addr, told) = serve(KIWI);
    // Also by way of a relay, which sends us on.
    let relay = answers(format!("HTTP/1.1 307 Moved\r\nLocation: http://{addr}/"));
    let from = format!("live:kiwi={relay}");
    let args = ["scan", &from, "3550000:500:cw", "14050000:500:cw"];
    let out = run(&[&args[..], &["--tunes", "--seconds", "4"]].concat());
    let (seen, said) = (text(&out.stdout), text(&out.stderr));
    assert!(out.status.success(), "{said}");
    assert!(seen.contains("open RX 2 14050000 Hz"), "{seen}{said}");
    assert!(!seen.contains("open RX 1"), "{seen}");
    assert!(!said.contains("lost"), "{said}");
    assert!(tuned(&told).len() >= 2, "{:?}", tuned(&told));

    // A dial turned past the edge takes it along.
    let (addr, told) = serve(KIWI);
    let from = format!("live:kiwi={addr}");
    let args = ["pipe", &from, "7101000:2700:usb", "--center", "7100000"];
    let how = ["--seconds", "4", "--control", "stdin"];
    let mut child = command(&[&args[..], &how].concat())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut keys = child.stdin.take().unwrap();
    thread::sleep(Duration::from_millis(1_200));
    keys.write_all(b"gain 50\ndial 50000000\ndial 14049000\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    drop(keys);
    let said = text(&out.stderr);
    assert!(out.status.success(), "{said}");
    assert!(said.contains("gain 50.0 dB"), "{said}");
    assert!(said.contains("tunes from 0 to 30000000 Hz"), "{said}");
    // There is no room beside a signal this wide.
    assert_eq!(tuned(&told), ["7100.000", "14049.000"], "{said}");
    let samples = out.stdout.as_chunks::<2>().0;
    let end: Vec<f64> = samples[samples.len() - 4_096..]
        .iter()
        .map(|s| f64::from(i16::from_le_bytes(*s)))
        .collect();
    let crossings = end.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0));
    let rate: f64 = said
        .split_once("mono at ")
        .and_then(|(_, rest)| rest.split(' ').next()?.parse().ok())
        .unwrap();
    let hz = crossings.count() as f64 * rate / 2.0 / end.len() as f64;
    assert!((hz - 1_000.0).abs() < 5.0, "{hz}\n{said}");

    let seen = text(&run(&["inputs", &from]).stdout);
    let last = "last used at 14049000 Hz, 12000 samples a second, gain 50.0 dB";
    assert!(seen.contains(last), "{seen}");
    let args = ["pipe", &from, "14050000:500:cw", "--center", "last"];
    let out = run(&[&args[..], &["--seconds", "1"]].concat());
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(tuned(&told).last().unwrap(), "14049.000");
}
