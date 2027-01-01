//! A KiwiSDR, a shortwave receiver that is reached over the network.
//!
//! It is asked for one channel of I/Q, about 12 kHz wide, over a WebSocket.
//! Both sides send words as `SET name=value` and `MSG name=value`, and the
//! samples come in packets with a number and flags before them. Nothing in
//! the protocol can transmit.
//!
//! Many of these receivers are open to the public and belong to somebody
//! else. So this says which program it is, takes one channel, and never
//! connects again by itself.
//!
//! The protocol has no specification apart from its source. This follows
//! `kiwi/client.py` and `kiwirecorder.py` of kiwiclient 1.12,
//! <https://github.com/jks-prv/kiwiclient> at commit 0ceb35e,
//! GPL-2.0-or-later:
//!
//! Copyright (C) 2017 Dmitry Janushkevich
//! Copyright (C) 2017-2026 John Seamons, ZL4VO/KF6VO
//! Copyright (C) 2017-2026 Christoph Mayer, DL1CH
//! Copyright (C) 2020-2026 Rik van Riel
//! Copyright (C) 2021-2026 additional contributors

use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{channel, sync_channel, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::mpsc::{TryRecvError, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tungstenite::client::IntoClientRequest;
use tungstenite::http::header::{HeaderValue, LOCATION, USER_AGENT};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Error, HandshakeError, Message, WebSocket};

use crate::steady::Steady;
use crate::{Iq, LiveRead, LiveSource, Native};

/// Who connects.
#[derive(Debug, Clone, Copy)]
pub struct Visitor<'a> {
    /// What the program is called in the receiver's list of listeners. ASCII.
    pub name: &'static str,
    /// The environment variable that holds the password, which others on this
    /// computer would see as an argument.
    pub password_in: &'a str,
}

impl Visitor<'_> {
    fn password(&self) -> Result<String, String> {
        match std::env::var(self.password_in) {
            Ok(password) => Ok(password),
            Err(std::env::VarError::NotPresent) => Ok(String::new()),
            Err(_) => Err(format!("{} is not text", self.password_in)),
        }
    }
}

const USUAL_PORT: u16 = 8073;
const CONNECT: Duration = Duration::from_secs(5);
/// How long it may take until the receiver has let us in.
const LET_IN: Duration = Duration::from_secs(10);
/// How long it may take to answer a goodbye.
const LEAVE: Duration = Duration::from_millis(500);
/// It ends a connection that says nothing.
const KEEP_ALIVE: Duration = Duration::from_secs(1);
/// How often to look for something to send.
const LOOK: Duration = Duration::from_millis(50);
/// Packets that may wait, some 8 seconds of them.
const WAITING: usize = 200;
/// A receiver that never says that it has tuned is believed after this.
const TUNED_WITHIN: Duration = Duration::from_secs(2);
/// What a receiver covers when it does not say.
const USUAL_TOP_HZ: f64 = 30e6;
/// More than any list of settings it sends at the start.
const LONGEST: usize = 8 << 20;
const MOVES: usize = 3;
const GAINS: std::ops::RangeInclusive<f64> = 0.0..=120.0;

// Flags before the samples. The first is on the first packet after a change
// of frequency.
const NEW_FREQUENCY: u8 = 0x04;
const OVERLOADED: u8 = 0x02;
const IS_IQ: u8 = 0x08;
const LITTLE_ENDIAN: u8 = 0x80;
/// The flags, the number of the packet and the signal strength.
const HEAD: usize = 7;
/// And the time by satellite, which comes before I/Q.
const TIME: usize = 10;

/// What the receiver has said about itself.
#[derive(Default)]
struct About {
    /// Samples a second it is meant to have, and has by its own count.
    nominal: Option<f64>,
    measured: Option<f64>,
    top_hz: Option<f64>,
    /// How far the owner's converter moves signals.
    offset_hz: f64,
    version: [Option<u32>; 2],
}

impl About {
    /// The lowest and the highest frequency.
    fn range_hz(&self) -> (f64, f64) {
        let top = self.top_hz.unwrap_or(USUAL_TOP_HZ);
        (self.offset_hz, self.offset_hz + top)
    }

    fn version(&self) -> String {
        match self.version {
            [Some(major), Some(minor)] => format!("software {major}.{minor}"),
            _ => "software unknown".into(),
        }
    }
}

struct Packet {
    number: u32,
    flags: u8,
    samples: Vec<Iq>,
}

/// An open connection, and who is at the other end of it.
struct Link {
    socket: WebSocket<TcpStream>,
    addr: String,
    about: About,
    password_in: String,
    /// How long a connection takes, which is there and back.
    away: Duration,
}

impl Link {
    fn open(addr: &str, visitor: &Visitor<'_>) -> Result<Self, String> {
        let password = visitor.password()?;
        let (socket, addr, away) = connect(addr, visitor.name, password.is_empty())?;
        let mut link = Self {
            socket,
            addr,
            about: About::default(),
            password_in: visitor.password_in.into(),
            away,
        };
        let kind = if password.is_empty() { "kiwi" } else { "prot" };
        link.send(&format!("SET auth t={kind} p={}", escaped(&password)))?;
        link.send(&format!("SET ident_user={}", visitor.name))?;
        let until = Instant::now() + LET_IN;
        while link.about.measured.is_none() || link.about.nominal.is_none() {
            if Instant::now() > until {
                return Err(link.says("does not let us in and does not say why"));
            }
            link.hear()?;
        }
        Ok(link)
    }

    fn says(&self, what: &str) -> String {
        format!("the KiwiSDR at {} {what}", self.addr)
    }

    fn send(&mut self, words: &str) -> Result<(), String> {
        match self.socket.send(Message::text(words)) {
            Ok(()) => Ok(()),
            Err(err) => Err(self.broken(&err)),
        }
    }

    fn broken(&self, err: &Error) -> String {
        match err {
            Error::ConnectionClosed
            | Error::AlreadyClosed
            | Error::Protocol(tungstenite::error::ProtocolError::ResetWithoutClosingHandshake) => {
                self.ended()
            }
            Error::Io(io)
                if matches!(
                    io.kind(),
                    ErrorKind::ConnectionReset | ErrorKind::BrokenPipe | ErrorKind::UnexpectedEof
                ) =>
            {
                self.ended()
            }
            _ => self.says(&format!("cannot be understood: {err}")),
        }
    }

    fn ended(&self) -> String {
        self.says("ended the connection. Its owner can limit how long one may listen")
    }

    /// Wait a moment for the next message, and take what it says.
    fn hear(&mut self) -> Result<Option<Packet>, String> {
        let message = match self.socket.read() {
            Ok(Message::Binary(bytes)) => bytes.to_vec(),
            Ok(Message::Text(text)) => text.as_bytes().to_vec(),
            Ok(Message::Close(_)) => return Err(self.ended()),
            Ok(_) => return Ok(None),
            Err(Error::Io(err))
                if matches!(
                    err.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) =>
            {
                return Ok(None)
            }
            Err(err) => return Err(self.broken(&err)),
        };
        match message.split_at_checked(3) {
            Some((b"MSG", words)) => {
                let words = String::from_utf8_lossy(words.get(1..).unwrap_or_default());
                for word in words.split(' ') {
                    let (name, value) = word.split_once('=').unwrap_or((word, ""));
                    self.told(name, value)?;
                }
                Ok(None)
            }
            Some((b"SND", body)) => Ok(packet(body)),
            _ => Ok(None),
        }
    }

    fn told(&mut self, name: &str, value: &str) -> Result<(), String> {
        let number = || value.parse::<f64>().ok().filter(|n| n.is_finite());
        let why = match name {
            "audio_rate" => {
                self.about.nominal = number();
                // Asked for before it gives any samples.
                return self.send(&format!("SET AR OK in={value} out=44100"));
            }
            "sample_rate" => {
                self.about.measured = number();
                return Ok(());
            }
            "bandwidth" => {
                self.about.top_hz = number().filter(|hz| *hz > 0.0);
                return Ok(());
            }
            "freq_offset" => {
                let hz = number().unwrap_or(0.0) * 1_000.0;
                if self.about.measured.is_some() && hz != self.about.offset_hz {
                    return Err(self.says("now counts its frequencies differently. Start again"));
                }
                self.about.offset_hz = hz;
                return Ok(());
            }
            "version_maj" => {
                self.about.version[0] = value.parse().ok();
                return Ok(());
            }
            "version_min" => {
                self.about.version[1] = value.parse().ok();
                return Ok(());
            }
            "too_busy" => "is full, or its owner lets no more programs like this one in".into(),
            "redirect" => format!(
                "is full. Its owner suggests {}, which you can name instead",
                plain(value)
            ),
            "badp" => match value {
                "0" => return Ok(()),
                "1" => format!(
                    "wants a password, or has another one. Put it in {}. It may also \
                     be that all channels without one are taken",
                    self.password_in
                ),
                "2" => "is still starting. Try again in a moment".into(),
                "5" => "takes one connection from each address, and there is one already".into(),
                "6" => "is updating its data. Try again in a minute".into(),
                _ => format!("refuses us with the number {}", plain(value)),
            },
            "down" => "is switched off by its owner for now".into(),
            "exclusive_use" => "is in use by somebody who has all of it".into(),
            "ip_limit" => "has given this address all the time its owner allows in a day".into(),
            "password_timeout" => "waited too long for a password".into(),
            "kiwi_kick" => "ended the connection for its owner".into(),
            _ => return Ok(()),
        };
        Err(self.says(&why))
    }

    /// Say goodbye, so that the channel is free for others at once. A
    /// connection closed with packets unread is cut, and the word is lost
    /// with it. So they are read until the receiver answers.
    fn leave(&mut self) {
        let _ = self.socket.close(None);
        let until = Instant::now() + LEAVE;
        while Instant::now() < until {
            match self.socket.read() {
                Ok(_) => {}
                Err(Error::Io(err))
                    if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(_) => break,
            }
        }
    }

    /// Listen until nobody wants it any more, and say why it ended otherwise.
    fn run(mut self, asked: &Receiver<String>, to: &SyncSender<Result<Packet, String>>) {
        let mut said = Instant::now();
        let ended = loop {
            loop {
                match asked.try_recv() {
                    Ok(words) => {
                        if let Err(why) = self.send(&words) {
                            let _ = to.send(Err(why));
                            return;
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.leave();
                        return;
                    }
                }
            }
            if said.elapsed() >= KEEP_ALIVE {
                said = Instant::now();
                if let Err(why) = self.send("SET keepalive") {
                    break why;
                }
            }
            match self.hear() {
                Ok(None) => {}
                // Without room it is left out, and the next number tells.
                Ok(Some(packet)) => {
                    if let Err(TrySendError::Disconnected(_)) = to.try_send(Ok(packet)) {
                        self.leave();
                        return;
                    }
                }
                Err(why) => break why,
            }
        };
        let _ = to.send(Err(ended));
    }
}

/// What comes after `SND`. None when it is not I/Q: the first packets can
/// still be from whoever had the channel before.
fn packet(body: &[u8]) -> Option<Packet> {
    let (head, rest) = body.split_at_checked(HEAD)?;
    let flags = head[0];
    if flags & IS_IQ == 0 {
        return None;
    }
    let samples = rest.get(TIME..)?;
    let part = |bytes: [u8; 2]| {
        let value = if flags & LITTLE_ENDIAN == 0 {
            i16::from_be_bytes(bytes)
        } else {
            i16::from_le_bytes(bytes)
        };
        f32::from(value) / 32_768.0
    };
    let samples = samples.as_chunks::<4>().0;
    Some(Packet {
        number: u32::from_le_bytes([head[1], head[2], head[3], head[4]]),
        flags,
        samples: samples
            .iter()
            .map(|s| [part([s[0], s[1]]), part([s[2], s[3]])])
            .collect(),
    })
}

/// Only what can be printed: it comes from somebody else.
fn plain(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_graphic)
        .take(200)
        .collect()
}

/// A password in a line of words.
fn escaped(text: &str) -> String {
    let each = text.bytes().map(|b| {
        if b.is_ascii_alphanumeric() {
            char::from(b).to_string()
        } else {
            format!("%{b:02X}")
        }
    });
    each.collect()
}

/// `HOST:PORT` of what the operator or a receiver wrote.
fn host_port(text: &str, usual: u16) -> Result<String, String> {
    let wrong = || format!("{}: write a KiwiSDR as HOST or HOST:PORT", plain(text));
    let text = text.strip_prefix("http://").unwrap_or(text);
    let text = text.split(['/', '?']).next().unwrap_or_default();
    let fits = |c: char| c.is_ascii_alphanumeric() || ".-_:[]".contains(c);
    if text.is_empty() || !text.chars().all(fits) {
        return Err(wrong());
    }
    let after = text.rsplit(']').next().unwrap_or_default();
    match after.split_once(':') {
        None => Ok(format!("{text}:{usual}")),
        Some((_, port)) if port.parse::<u16>().is_ok_and(|port| port > 0) => Ok(text.into()),
        Some(_) => Err(wrong()),
    }
}

/// Connect, also where a receiver behind a relay sends us on to when
/// `follows` allows it.
fn connect(
    addr: &str,
    name: &'static str,
    follows: bool,
) -> Result<(WebSocket<TcpStream>, String, Duration), String> {
    let mut addr = host_port(addr, USUAL_PORT)?;
    for _ in 0..MOVES {
        let (stream, away) = reach(&addr)?;
        // A number of its own for each connection.
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let number = now.map_or(0, |d| d.as_secs()) + u64::from(std::process::id());
        let mut request = format!("ws://{addr}/{number}/SND")
            .into_client_request()
            .map_err(|err| format!("{addr}: {err}"))?;
        let headers = request.headers_mut();
        headers.insert(USER_AGENT, HeaderValue::from_static(name));
        let config = WebSocketConfig::default()
            .max_message_size(Some(LONGEST))
            .max_frame_size(Some(LONGEST));
        let why = match tungstenite::client::client_with_config(request, stream, Some(config)) {
            Ok((socket, _)) => {
                let set = socket.get_ref().set_read_timeout(Some(LOOK));
                set.map_err(|err| format!("{addr}: {err}"))?;
                return Ok((socket, addr, away));
            }
            Err(HandshakeError::Failure(Error::Http(answer))) => {
                let to = answer
                    .headers()
                    .get(LOCATION)
                    .and_then(|to| to.to_str().ok());
                match (answer.status().as_u16(), to) {
                    (301 | 302 | 307 | 308, Some(to)) if to.starts_with("http://") => {
                        let to = host_port(to, 80)?;
                        if !follows {
                            return Err(format!(
                                "{addr} sends us on to {to}. The password is not sent there \
                                 unless you name it yourself"
                            ));
                        }
                        addr = to;
                        continue;
                    }
                    (404 | 502..=504, _) => "has no receiver behind it now".to_owned(),
                    (number, _) => format!("is not a KiwiSDR. It answers with {number}"),
                }
            }
            Err(HandshakeError::Interrupted(_)) => "does not answer".into(),
            Err(HandshakeError::Failure(err)) => format!("is not a KiwiSDR: {err}"),
        };
        return Err(format!("what is at {addr} {why}"));
    }
    Err(format!("{addr} sends us on and on"))
}

fn reach(addr: &str) -> Result<(TcpStream, Duration), String> {
    let all = addr
        .to_socket_addrs()
        .map_err(|err| format!("{addr}: {err}"))?;
    let mut why = "no such address".to_owned();
    for one in all {
        let began = Instant::now();
        match TcpStream::connect_timeout(&one, CONNECT) {
            Ok(stream) => {
                let away = began.elapsed();
                let set = stream
                    .set_nodelay(true)
                    .and_then(|()| stream.set_read_timeout(Some(CONNECT)))
                    .and_then(|()| stream.set_write_timeout(Some(CONNECT)));
                set.map_err(|err| format!("{addr}: {err}"))?;
                return Ok((stream, away));
            }
            Err(err) => why = err.to_string(),
        }
    }
    Err(format!("no KiwiSDR at {addr}: {why}"))
}

pub struct KiwiSource {
    /// Dropped first, which ends the thread.
    to: Option<Sender<String>>,
    from: Option<Receiver<Result<Packet, String>>>,
    thread: Option<JoinHandle<()>>,
    about: String,
    range_hz: (f64, f64),
    offset_hz: f64,
    rate: f64,
    steady: Steady,
    /// Samples to hand out, and how many of them are gone.
    ready: Vec<Iq>,
    given: usize,
    center_hz: f64,
    /// Was told where to listen.
    tuned: bool,
    gain_db: Option<f64>,
    /// Number of the packet before, unless the next one starts afresh.
    before: Option<u32>,
    /// Changes of frequency the receiver has not confirmed, and the last one.
    moving: u32,
    moved: Instant,
    overloaded: bool,
    at_once: usize,
}

impl KiwiSource {
    /// Connect to the receiver at `addr`, `HOST` or `HOST:PORT`. It gives
    /// samples once [`start`](Self::start) has told it where to listen.
    ///
    /// # Errors
    ///
    /// It cannot be reached, is none, or does not let us in, in words for the
    /// operator.
    pub fn open(addr: &str, visitor: &Visitor<'_>) -> Result<Self, String> {
        let link = Link::open(addr, visitor)?;
        let about = &link.about;
        let (rate, steady) = about
            .nominal
            .filter(|rate| rate.fract() == 0.0 && *rate >= 8_000.0)
            .zip(about.measured)
            .and_then(|(to, from)| Some((to, Steady::new(from, to)?)))
            .ok_or_else(|| link.says("gives samples at a rate that makes no sense"))?;
        let (to, asked) = channel();
        let (packets, from) = sync_channel(WAITING);
        let mut source = Self {
            to: Some(to),
            from: Some(from),
            thread: None,
            about: format!("KiwiSDR at {} | {}", link.addr, link.about.version()),
            range_hz: link.about.range_hz(),
            offset_hz: link.about.offset_hz,
            rate,
            steady,
            ready: Vec::new(),
            given: 0,
            center_hz: 0.0,
            tuned: false,
            gain_db: None,
            before: None,
            moving: 0,
            moved: Instant::now(),
            overloaded: false,
            // What is on its way, and what it has gathered for a packet.
            at_once: (rate * (link.away.as_secs_f64().min(1.0) + 0.1)) as usize,
        };
        source.thread = Some(thread::spawn(move || link.run(&asked, &packets)));
        Ok(source)
    }

    /// Listen at `center_hz`.
    ///
    /// # Errors
    ///
    /// It does not tune there, or has no such gain.
    pub fn start(&mut self, center_hz: f64, gain_db: Option<f64>) -> Result<(), String> {
        for words in ["SET squelch=0 max=0", "SET compression=0"] {
            self.send(words.into());
        }
        self.set_gain(gain_db)?;
        self.tune(center_hz)
    }

    /// Lines about the receiver, its address first.
    pub fn about(&self) -> [String; 4] {
        let (low, high) = self.range_hz;
        [
            self.about.clone(),
            format!("tunes from {low} to {high} Hz"),
            format!("{} samples a second, and no other rate", self.rate),
            format!(
                "gain {} to {} dB in steps of 1, or automatic",
                GAINS.start(),
                GAINS.end()
            ),
        ]
    }

    /// A connection that has ended says why when it is read.
    fn send(&self, words: String) {
        if let Some(to) = &self.to {
            let _ = to.send(words);
        }
    }

    /// Take a packet into `ready`, unless it is from before a change.
    fn take(&mut self, packet: &Packet) -> LiveRead {
        self.overloaded |= packet.flags & OVERLOADED != 0;
        if self.moving > 0 {
            self.moving -= u32::from(packet.flags & NEW_FREQUENCY != 0);
            if self.moving > 0 && self.moved.elapsed() < TUNED_WITHIN {
                return LiveRead::Nothing;
            }
            self.moving = 0;
            self.before = None;
        }
        let follows = |before: u32| before.wrapping_add(1) == packet.number;
        let lost = self.before.is_some_and(|before| !follows(before));
        if lost || self.before.is_none() {
            self.steady.restart();
        }
        self.before = Some(packet.number);
        self.ready.clear();
        self.given = 0;
        self.steady.push(&packet.samples, &mut self.ready);
        if lost {
            LiveRead::Lost
        } else {
            LiveRead::Samples(0)
        }
    }
}

impl Drop for KiwiSource {
    fn drop(&mut self) {
        self.to = None;
        self.from = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl LiveSource for KiwiSource {
    fn sample_rate(&self) -> f64 {
        self.rate
    }

    fn center_hz(&self) -> f64 {
        self.center_hz
    }

    fn gain_db(&self) -> Option<f64> {
        self.gain_db
    }

    fn read(&mut self, buf: &mut [Iq], timeout: Duration) -> Result<LiveRead, String> {
        let until = Instant::now() + timeout;
        while self.given == self.ready.len() {
            let left = until.saturating_duration_since(Instant::now());
            let from = self.from.as_ref().ok_or("the receiver has ended")?;
            let packet = match from.recv_timeout(left) {
                Ok(packet) => packet?,
                Err(RecvTimeoutError::Timeout) => return Ok(LiveRead::Nothing),
                Err(RecvTimeoutError::Disconnected) => return Err("the receiver has ended".into()),
            };
            if self.take(&packet) == LiveRead::Lost {
                return Ok(LiveRead::Lost);
            }
        }
        let left = &self.ready[self.given..];
        let count = left.len().min(buf.len());
        buf[..count].copy_from_slice(&left[..count]);
        self.given += count;
        Ok(LiveRead::Samples(count))
    }

    fn at_once(&self) -> usize {
        self.at_once
    }

    fn overloaded(&mut self) -> bool {
        std::mem::take(&mut self.overloaded)
    }

    fn tune(&mut self, center_hz: f64) -> Result<(), String> {
        let whole = center_hz.round();
        let (low, high) = self.range_hz;
        if !(low..=high).contains(&whole) {
            return Err(format!("this receiver tunes from {low} to {high} Hz"));
        }
        if self.tuned && whole == self.center_hz {
            // It would not confirm what is no change.
            return Ok(());
        }
        self.tuned = true;
        // Everything it samples. It takes a little off the edges itself.
        let edge = self.rate / 2.0;
        let khz = (whole - self.offset_hz) / 1_000.0;
        self.send(format!(
            "SET mod=iq low_cut=-{edge:.0} high_cut={edge:.0} freq={khz:.3}"
        ));
        self.center_hz = whole;
        self.moving += 1;
        self.moved = Instant::now();
        // What is left is from the old frequency.
        self.given = self.ready.len();
        Ok(())
    }

    fn set_gain(&mut self, gain_db: Option<f64>) -> Result<(), String> {
        if gain_db.is_some_and(|db| !GAINS.contains(&db)) {
            return Err(format!(
                "the gain of a KiwiSDR is from {} to {} dB",
                GAINS.start(),
                GAINS.end()
            ));
        }
        let gain_db = gain_db.map(f64::round);
        // The rest is how its automatic gain works, as it has it itself.
        self.send(format!(
            "SET agc={} hang=0 thresh=-100 slope=6 decay=1000 manGain={:.0}",
            u8::from(gain_db.is_none()),
            gain_db.unwrap_or(50.0)
        ));
        self.gain_db = gain_db;
        Ok(())
    }

    fn native(&self) -> Native {
        Native::I16
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_gets_the_usual_port_and_nothing_else_in_it() {
        for (text, full) in [
            ("kiwi.example", "kiwi.example:8073"),
            ("kiwi.example:8074", "kiwi.example:8074"),
            ("http://kiwi.example:8073/?f=7100usb", "kiwi.example:8073"),
            ("[::1]", "[::1]:8073"),
            ("[::1]:80", "[::1]:80"),
        ] {
            assert_eq!(host_port(text, 8073).as_deref(), Ok(full));
        }
        for text in [
            "",
            "kiwi example",
            "kiwi:0",
            "kiwi:port",
            "https://k",
            "a@b",
        ] {
            assert!(host_port(text, 8073).is_err(), "{text}");
        }
    }

    #[test]
    fn a_password_stays_one_word() {
        assert_eq!(escaped("a b=%\n"), "a%20b%3D%25%0A");
    }

    #[test]
    fn a_short_packet_is_not_read_past_its_end() {
        let mut body = vec![IS_IQ, 1, 2, 0, 0, 0, 0];
        assert!(packet(&body[..4]).is_none());
        assert!(packet(&body).is_none());
        body.extend([0; TIME]);
        body.extend([0x40, 0, 0xc0, 0, 9]);
        let read = packet(&body).unwrap();
        assert_eq!((read.number, &read.samples[..]), (513, &[[0.5, -0.5]][..]));
        body[0] = 0;
        assert!(packet(&body).is_none());
    }
}
