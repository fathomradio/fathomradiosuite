//! A made-up KiwiSDR on this computer, for the tests here and in the apps, so
//! that nobody's receiver is ever asked.
#![allow(clippy::missing_panics_doc)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use tungstenite::handshake::server::{Request, Response};
use tungstenite::{Message, WebSocket};

/// Carriers that are always on, Hz.
pub const CARRIERS: [f64; 4] = [603_000.0, 7_102_000.0, 14_050_000.0, 14_060_000.0];
/// What its clock really gives when it is meant to give 12000.
const RATE: f64 = 12_001.135;
const PACKET: usize = 512;

/// Everything it was told, the first line being what was asked for.
pub type Told = Arc<Mutex<Vec<String>>>;

/// One more carrier, Hz, and whether it is on at a time in seconds.
pub type Keyed = (f64, fn(f64) -> bool);

#[derive(Clone, Copy)]
pub struct Kiwi {
    pub password: &'static str,
    /// Said instead of letting anybody in.
    pub refusal: &'static str,
    pub offset_khz: f64,
    /// Packets until it ends the connection.
    pub packets: usize,
    /// Number of a packet that is lost, and of one that is overloaded.
    pub lost: usize,
    pub overloaded: usize,
    pub keyed: Option<Keyed>,
}

/// Open to everybody, with nothing wrong.
pub const KIWI: Kiwi = Kiwi {
    password: "",
    refusal: "",
    offset_khz: 0.0,
    packets: usize::MAX,
    lost: usize::MAX,
    overloaded: usize::MAX,
    keyed: None,
};

/// Run it until the program ends. One program is served at a time.
///
/// # Panics
///
/// It does not check what it is sent, like everything here.
#[must_use]
pub fn serve(kiwi: Kiwi) -> (SocketAddr, Told) {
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
            let bytes = packet(number, flags, center_hz, level, kiwi.keyed);
            if socket.send(Message::binary(bytes)).is_err() {
                return;
            }
        }
        number += 1;
    }
}

fn packet(number: usize, flags: u8, center_hz: f64, level: f64, keyed: Option<Keyed>) -> Vec<u8> {
    let mut bytes = b"SND".to_vec();
    bytes.push(flags);
    bytes.extend((number as u32).to_le_bytes());
    bytes.extend(500u16.to_be_bytes());
    bytes.extend([0; 10]);
    let always: fn(f64) -> bool = |_| true;
    let all = CARRIERS.map(|hz| (hz, always)).into_iter().chain(keyed);
    let heard: Vec<_> = all
        .map(|(hz, on)| (hz - center_hz, on))
        .filter(|(hz, _)| hz.abs() < RATE / 2.0)
        .collect();
    let mut noise = number as u64 + 0x9e37_79b9_7f4a_7c15;
    for n in number * PACKET..(number + 1) * PACKET {
        let mut iq = [0.0; 2];
        let at = n as f64 / RATE;
        for (hz, _) in heard.iter().filter(|(_, on)| on(at)) {
            let turns = (hz * at).fract();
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

/// What it was told, without what is said every second.
#[must_use]
pub fn lines(told: &Told) -> Vec<String> {
    thread::sleep(Duration::from_millis(100));
    let told = told.lock().unwrap();
    let kept = told.iter().filter(|line| *line != "SET keepalive");
    kept.cloned().collect()
}

/// The frequencies it was tuned to, kHz.
#[must_use]
pub fn tuned(told: &Told) -> Vec<String> {
    let of = |line: String| Some(line.split_once("freq=")?.1.to_owned());
    lines(told).into_iter().filter_map(of).collect()
}

/// Answers each program with one line of HTTP.
#[must_use]
pub fn answers(lines: String) -> SocketAddr {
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
