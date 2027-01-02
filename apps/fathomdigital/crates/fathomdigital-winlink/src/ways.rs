//! The ways to a gateway. Opening one is what makes a connection, or keys a
//! radio, so it happens only when the operator asks.
//!
//! - [`internet`]: the network's own servers over TCP, or a relay.
//! - [`packet`]: AX.25 through a TNC program with the AGWPE interface, after
//!   "AGWPE TCP/IP API Tutorial" (Pedro E. Colla, LU7DID, and SV2AGW, 2000).
//! - [`modem`]: a session of `FathomModem` over its native port.
//!
//! A TNC and the modem have to be on this computer.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use fathomdigital_files::link::{self, Link};
use serde_json::{json, Value};

use crate::message::is_call;
use crate::wire::{Pipe, Wire};

/// The network's servers, as Pat 0.19 calls them.
pub const SERVER: &str = "cms.winlink.org:8772";
/// The same for everyone. It is no secret and is not the account's password.
const DOOR: &str = "CMSTelnet";
/// What a server is called in a session.
pub const SERVER_CALL: &str = "WL2K";

const TIMEOUT: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(50);
/// How long a radio may take until the other station answers a call.
const CALLING: Duration = Duration::from_secs(120);
/// How long to wait for a station to call, at most.
const WAITING: Duration = Duration::from_secs(60 * 60);
const HANG_UP: Duration = Duration::from_secs(20);
/// Give up when nothing moved for this long.
pub const PATIENCE_INTERNET: Duration = Duration::from_secs(90);
pub const PATIENCE_RADIO: Duration = Duration::from_secs(300);

/// Read what is there within [`POLL`].
fn read_some(stream: &mut TcpStream, gone: &str) -> Result<Vec<u8>, String> {
    let mut buffer = [0; 4096];
    match stream.read(&mut buffer) {
        Ok(0) => Err(gone.into()),
        Ok(count) => Ok(buffer[..count].to_vec()),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
            ) =>
        {
            Ok(Vec::new())
        }
        Err(e) => Err(format!("{gone}: {e}")),
    }
}

fn dial(addr: &SocketAddr, name: &str) -> Result<TcpStream, String> {
    let why = |e: io::Error| format!("{name}: {e}");
    let stream = TcpStream::connect_timeout(addr, TIMEOUT).map_err(why)?;
    stream.set_read_timeout(Some(POLL)).map_err(why)?;
    stream.set_write_timeout(Some(TIMEOUT)).map_err(why)?;
    Ok(stream)
}

struct Tcp(TcpStream);

impl Pipe for Tcp {
    fn read(&mut self) -> Result<Vec<u8>, String> {
        read_some(&mut self.0, "the server closed the connection")
    }

    fn write(&mut self, data: &[u8]) -> Result<usize, String> {
        let part = &data[..data.len().min(4096)];
        self.0
            .write_all(part)
            .map_err(|e| format!("the connection broke: {e}"))?;
        Ok(part.len())
    }
}

/// Connect to `server` over TCP and get past its door.
///
/// # Errors
///
/// There is no answer, or `stop` was set.
pub fn internet<'a>(server: &str, call: &str, stop: &'a AtomicBool) -> Result<Wire<'a>, String> {
    let found = server
        .to_socket_addrs()
        .map_err(|e| format!("{server}: {e}"))?;
    let mut last = format!("{server} has no address");
    for addr in found {
        match dial(&addr, server) {
            Ok(stream) => {
                let mut wire = Wire::new(Box::new(Tcp(stream)), stop, PATIENCE_INTERNET);
                for (prompt, answer) in [("callsign", call), ("password", DOOR)] {
                    // A prompt may end its line or not.
                    wire.until(|got| {
                        let text: Vec<u8> = got.iter().map(u8::to_ascii_lowercase).collect();
                        let text = String::from_utf8_lossy(&text);
                        let asked = text.find(prompt).is_some_and(|at| text[at..].contains(':'));
                        asked.then(|| got.clear())
                    })?;
                    wire.say(answer)?;
                }
                return Ok(wire);
            }
            Err(why) => last = why,
        }
    }
    Err(last)
}

fn local(addr: SocketAddr) -> Result<(), String> {
    if addr.ip().is_loopback() {
        Ok(())
    } else {
        Err(format!("{addr} is not on this computer"))
    }
}

const HEAD: usize = 36;
/// Data in one frame. Every station takes this much.
const FRAME: usize = 128;
/// Frames given to the TNC that have not gone out yet, at most. What is with
/// the TNC cannot be stopped.
const MOST_FRAMES: usize = 8;

#[derive(Debug, PartialEq, Eq)]
struct Frame {
    port: u8,
    kind: u8,
    from: String,
    data: Vec<u8>,
}

/// One frame of the AGWPE interface.
fn frame(port: u8, kind: u8, from: &str, to: &str, data: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0; HEAD];
    bytes[0] = port;
    bytes[4] = kind;
    if matches!(kind, b'C' | b'v' | b'D') {
        bytes[6] = 0xf0;
    }
    for (at, call) in [(8, from), (18, to)] {
        bytes[at..at + call.len().min(9)].copy_from_slice(&call.as_bytes()[..call.len().min(9)]);
    }
    bytes[28..32].copy_from_slice(&(data.len() as u32).to_le_bytes());
    bytes.extend(data);
    bytes
}

struct Agw {
    stream: TcpStream,
    got: Vec<u8>,
    /// Frames that came and were not looked at yet.
    ready: VecDeque<Frame>,
    port: u8,
    call: String,
    to: String,
    up: bool,
    /// Frames that have not gone out, by the TNC's last count and ours since.
    queued: usize,
    asked: Instant,
}

impl Agw {
    fn send(&mut self, kind: u8, data: &[u8]) -> Result<(), String> {
        let bytes = frame(self.port, kind, &self.call, &self.to, data);
        self.write_all(&bytes)
    }

    /// Hang up on a station that is not to be answered.
    fn refuse(&mut self, port: u8, other: &str) -> Result<(), String> {
        let bytes = frame(port, b'd', &self.call, other, &[]);
        self.write_all(&bytes)
    }

    fn write_all(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.stream
            .write_all(bytes)
            .map_err(|e| format!("the TNC program went away: {e}"))
    }

    /// The next frame, if there is one within a moment.
    fn next(&mut self) -> Result<Option<Frame>, String> {
        if self.ready.is_empty() {
            self.look()?;
        }
        Ok(self.ready.pop_front())
    }

    fn look(&mut self) -> Result<(), String> {
        let came = read_some(&mut self.stream, "the TNC program closed the connection")?;
        self.got.extend(came);
        while let Some(length) = self.got.get(28..32) {
            let length = u32::from_le_bytes(length.try_into().expect("four bytes")) as usize;
            if length > 1 << 20 {
                return Err("this is not the AGWPE port of a TNC program".into());
            }
            if self.got.len() < HEAD + length {
                break;
            }
            let bytes: Vec<u8> = self.got.drain(..HEAD + length).collect();
            let call = bytes[8..18].split(|b| *b == 0).next().unwrap_or_default();
            self.ready.push_back(Frame {
                port: bytes[0],
                kind: bytes[4],
                from: String::from_utf8_lossy(call).trim().to_ascii_uppercase(),
                data: bytes[HEAD..].to_vec(),
            });
        }
        Ok(())
    }

    fn wait(
        &mut self,
        limit: Duration,
        stop: &AtomicBool,
        mut done: impl FnMut(&Frame) -> Option<Result<(), String>>,
    ) -> Result<(), String> {
        let until = Instant::now() + limit;
        while Instant::now() < until {
            if stop.load(std::sync::atomic::Ordering::SeqCst) {
                return Err("stopped".into());
            }
            if let Some(frame) = self.next()? {
                if let Some(result) = done(&frame) {
                    return result;
                }
            }
        }
        Err("no answer".into())
    }
}

impl Agw {
    /// Connect to the TNC program, and tell it our callsign.
    fn open(tnc: SocketAddr, port: u8, call: &str, stop: &AtomicBool) -> Result<Self, String> {
        local(tnc)?;
        for_packet(call)?;
        let mut agw = Self {
            stream: dial(&tnc, &format!("TNC at {tnc}"))?,
            got: Vec::new(),
            ready: VecDeque::new(),
            port,
            call: call.into(),
            to: String::new(),
            up: false,
            queued: 0,
            asked: Instant::now(),
        };
        agw.send(b'X', &[])?;
        agw.wait(TIMEOUT, stop, |f| {
            (f.kind == b'X').then(|| match f.data.first() {
                Some(1) => Ok(()),
                _ => Err("the TNC program does not take this callsign".into()),
            })
        })
        .map_err(|why| format!("TNC at {tnc}: {why}"))?;
        Ok(agw)
    }
}

impl Pipe for Agw {
    fn read(&mut self) -> Result<Vec<u8>, String> {
        if self.queued > 0 && self.asked.elapsed() > Duration::from_millis(500) {
            self.asked = Instant::now();
            self.send(b'Y', &[])?;
        }
        let mut data = Vec::new();
        self.look()?;
        while let Some(frame) = self.ready.pop_front() {
            match frame.kind {
                b'C' if frame.from != self.to => self.refuse(frame.port, &frame.from)?,
                b'D' if frame.from == self.to => data.extend(frame.data),
                b'Y' => {
                    if let Some(count) = frame.data.first_chunk() {
                        self.queued = u32::from_le_bytes(*count) as usize;
                    }
                }
                b'd' if frame.from == self.to || frame.from == self.call => {
                    self.up = false;
                }
                _ => {}
            }
        }
        // What came before the end is still worth reading.
        if self.up || !data.is_empty() {
            Ok(data)
        } else {
            Err("the other station disconnected".into())
        }
    }

    fn write(&mut self, data: &[u8]) -> Result<usize, String> {
        if self.queued >= MOST_FRAMES {
            return Ok(0);
        }
        let part = &data[..data.len().min(FRAME)];
        self.send(b'D', part)?;
        self.queued += 1;
        Ok(part.len())
    }

    fn waiting(&self) -> usize {
        self.queued * FRAME
    }

    fn close(&mut self) {
        if std::mem::take(&mut self.up) && self.send(b'd', &[]).is_ok() {
            let _ = self.wait(HANG_UP, &AtomicBool::new(false), |f| {
                (f.kind == b'd').then_some(Ok(()))
            });
        }
    }
}

impl Drop for Agw {
    fn drop(&mut self) {
        if self.up {
            let _ = self.send(b'd', &[]);
        }
    }
}

fn for_packet(call: &str) -> Result<(), String> {
    if !is_call(call) || call.contains('/') || call.len() > 9 {
        return Err(format!("{call:?} is no callsign for packet radio"));
    }
    Ok(())
}

/// Wait for a station that calls `call` by packet radio, on the radio `port`
/// of the TNC program at `tnc`. From here on the TNC answers a call by itself.
/// Returns who it was.
///
/// # Errors
///
/// The TNC does not do it, nobody called, or `stop` was set.
pub fn packet_call<'a>(
    tnc: SocketAddr,
    port: u8,
    call: &str,
    stop: &'a AtomicBool,
) -> Result<(Wire<'a>, String), String> {
    let mut agw = Agw::open(tnc, port, call, stop)?;
    let until = Instant::now() + WAITING;
    while Instant::now() < until {
        if stop.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("stopped".into());
        }
        let Some(frame) = agw.next()? else { continue };
        if frame.kind != b'C' {
            continue;
        }
        if frame.port != port {
            // The operator did not allow that radio.
            agw.refuse(frame.port, &frame.from)?;
            continue;
        }
        let other = frame.from;
        agw.to.clone_from(&other);
        agw.up = true;
        return Ok((Wire::new(Box::new(agw), stop, PATIENCE_RADIO), other));
    }
    Err("nobody called".into())
}

/// Call `to` by packet radio through the TNC program at `tnc`. `port` counts
/// its radios from 0, and `via` names digipeaters. This keys the radio.
///
/// # Errors
///
/// The TNC does not do it, nobody answers, or `stop` was set.
pub fn packet<'a>(
    tnc: SocketAddr,
    port: u8,
    call: &str,
    to: &str,
    via: &[String],
    stop: &'a AtomicBool,
) -> Result<Wire<'a>, String> {
    for one in [to].into_iter().chain(via.iter().map(String::as_str)) {
        for_packet(one)?;
    }
    if via.len() > 7 {
        return Err("at most seven digipeaters are possible".into());
    }
    let mut agw = Agw::open(tnc, port, call, stop)?;
    agw.to = to.into();
    if via.is_empty() {
        agw.send(b'C', &[])?;
    } else {
        let mut path = vec![via.len() as u8];
        for one in via {
            path.extend(one.as_bytes());
            path.resize(path.len() + 10 - one.len(), 0);
        }
        agw.send(b'v', &path)?;
    }
    // From here on the TNC calls, and it has to be told to stop.
    agw.up = true;
    let other = to.to_string();
    agw.wait(CALLING, stop, |f| {
        let words = String::from_utf8_lossy(&f.data).to_ascii_uppercase();
        match f.kind {
            b'C' if words.contains("CONNECTED WITH") && words.contains(&other) => Some(Ok(())),
            b'd' => Some(Err("no connection".into())),
            _ => None,
        }
    })
    .map_err(|why| format!("{to}: {why}"))?;
    Ok(Wire::new(Box::new(agw), stop, PATIENCE_RADIO))
}

struct Modem {
    link: Link,
    up: bool,
    given: u64,
    unconfirmed: u64,
}

/// Bytes the modem holds at most, so that it always has enough for its next
/// transmission.
const MODEM_ROOM: u64 = 16 << 10;

impl Modem {
    /// What an event says, or why the session is over.
    fn event(&mut self, event: &Value) -> Result<Vec<u8>, String> {
        match event["event"].as_str().unwrap_or_default() {
            "received" => return Ok(link::bytes(event)),
            "acknowledged" => {
                let total = event["total"].as_u64().unwrap_or(0);
                self.unconfirmed = self.given.saturating_sub(total);
            }
            "disconnected" => {
                self.up = false;
                return Err("the other station disconnected".into());
            }
            "failed" => {
                self.up = false;
                return Err(match event["reason"].as_str() {
                    Some("no_answer") => "no answer".into(),
                    _ => "the link was lost".into(),
                });
            }
            "aborted" => {
                self.up = false;
                return Err("the modem was stopped".into());
            }
            _ => {}
        }
        Ok(Vec::new())
    }
}

impl Pipe for Modem {
    fn read(&mut self) -> Result<Vec<u8>, String> {
        match self.link.next(POLL)? {
            Some(event) => self.event(&event),
            None => Ok(Vec::new()),
        }
    }

    fn write(&mut self, data: &[u8]) -> Result<usize, String> {
        let room = MODEM_ROOM.saturating_sub(self.unconfirmed) as usize;
        let part = &data[..data.len().min(room)];
        if !part.is_empty() {
            self.link
                .ask(json!({"op": "write", "base64": link::base64(part)}))?;
            self.given += part.len() as u64;
            self.unconfirmed += part.len() as u64;
        }
        Ok(part.len())
    }

    fn waiting(&self) -> usize {
        self.unconfirmed as usize
    }

    fn close(&mut self) {
        if self.up && self.link.ask(json!({"op": "disconnect"})).is_ok() {
            let until = Instant::now() + HANG_UP;
            while self.up && Instant::now() < until {
                if self.read().is_err() {
                    break;
                }
            }
        }
    }
}

impl Drop for Modem {
    fn drop(&mut self) {
        if self.up {
            let _ = self.link.ask(json!({"op": "abort"}));
        }
    }
}

/// A connection to the modem at `addr`, which has to run as `call`.
fn modem_as(addr: SocketAddr, call: &str) -> Result<Link, String> {
    let mut link = Link::open(addr)?;
    let hello = link.ask(json!({"op": "hello"}))?;
    let plain = |call: &str| call.split('-').next().unwrap_or_default().to_string();
    let theirs = hello["call"].as_str().unwrap_or_default();
    if plain(theirs) != plain(call) {
        return Err(format!("the modem runs as {theirs}, not as {call}"));
    }
    Ok(link)
}

/// Wait for a station that calls the modem at `addr`. The modem answers one
/// call by itself, and this talks to the station then. Returns who it was.
///
/// # Errors
///
/// The modem is not there or runs under another callsign, nobody called, or
/// `stop` was set.
pub fn modem_call<'a>(
    addr: SocketAddr,
    call: &str,
    stop: &'a AtomicBool,
) -> Result<(Wire<'a>, String), String> {
    let mut link = modem_as(addr, call)?;
    link.answer(true)?;
    let until = Instant::now() + WAITING;
    while Instant::now() < until {
        if stop.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("stopped".into());
        }
        let Some(event) = link.next(POLL)? else {
            continue;
        };
        // A session that another program here started is not ours.
        if event["event"] == json!("connected") && event["caller"] == json!(false) {
            let other = event["remote"].as_str().unwrap_or_default();
            let other = other.to_ascii_uppercase();
            // Nobody after this one.
            link.answer(false)?;
            let modem = Modem {
                link,
                up: true,
                given: 0,
                unconfirmed: 0,
            };
            return Ok((Wire::new(Box::new(modem), stop, PATIENCE_RADIO), other));
        }
    }
    Err("nobody called".into())
}

/// Call `to` through the modem at `addr`. This keys the radio.
///
/// # Errors
///
/// The modem is not there, runs under another callsign, or gets no answer, or
/// `stop` was set.
pub fn modem<'a>(
    addr: SocketAddr,
    call: &str,
    to: &str,
    stop: &'a AtomicBool,
) -> Result<Wire<'a>, String> {
    let mut link = modem_as(addr, call)?;
    link.ask(json!({"op": "connect", "to": to}))?;
    let mut modem = Modem {
        link,
        up: true,
        given: 0,
        unconfirmed: 0,
    };
    let until = Instant::now() + CALLING;
    loop {
        if stop.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("stopped".into());
        }
        if Instant::now() > until {
            return Err(format!("{to}: no answer"));
        }
        let Some(event) = modem.link.next(POLL)? else {
            continue;
        };
        if event["event"] == json!("connected") {
            if event["caller"] == json!(true) {
                return Ok(Wire::new(Box::new(modem), stop, PATIENCE_RADIO));
            }
            // Another station came first. That session is not ours to end.
            modem.up = false;
            return Err("another station has just called".into());
        }
        modem.event(&event).map_err(|why| format!("{to}: {why}"))?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_has_the_published_layout() {
        let bytes = frame(1, b'D', "N0CALL-1", "K1ABC", b"hi");
        assert_eq!(bytes.len(), HEAD + 2);
        assert_eq!((bytes[0], bytes[4], bytes[6]), (1, b'D', 0xf0));
        assert_eq!(&bytes[8..18], b"N0CALL-1\0\0");
        assert_eq!(&bytes[18..28], b"K1ABC\0\0\0\0\0");
        assert_eq!(&bytes[28..], b"\x02\0\0\0\0\0\0\0hi");
    }

    #[test]
    fn a_tnc_has_to_be_on_this_computer() {
        let stop = AtomicBool::new(false);
        let far = "192.0.2.1:8000".parse().unwrap();
        let why = packet(far, 0, "N0CALL", "K1ABC", &[], &stop).err().unwrap();
        assert!(why.contains("not on this computer"));
        assert!(modem(far, "N0CALL", "K1ABC", &stop).is_err());
    }
}
