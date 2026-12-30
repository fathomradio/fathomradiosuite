// SPDX-License-Identifier: GPL-2.0-or-later

//! The four things the program does, each until told to stop.

use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use fathom_stream::{
    name_stream, Block, Event, Listing, Payload, StreamClient, StreamOffer, StreamRequest,
    StreamServer,
};

use crate::assemble::{Assembler, Counts, Piece};
use crate::net::{self, Own};
use crate::rtp::Packet;
use crate::sap::{self, Announcement};
use crate::sdp::Session;
use crate::slower::Slower;
use crate::{channel_of, random, to_octets, Coding, Format, LAW_RATE};

/// Tells the operator something.
pub type Say<'a> = &'a mut (dyn FnMut(String) + Send);

pub(crate) const POLL: Duration = Duration::from_millis(200);
const CONNECT: Duration = Duration::from_secs(3);
/// Between attempts to reach a TCP sound server again.
const AGAIN: Duration = Duration::from_secs(2);
/// With nothing heard for this long, say what may be wrong.
pub(crate) const SILENT: Duration = Duration::from_secs(10);
const REPORT: Duration = Duration::from_secs(60);
/// Most octets of audio in one packet: it fits an Ethernet frame unsplit.
const MOST_OCTETS: usize = 1_400;
/// The first payload type without a fixed meaning.
pub const PAYLOAD_TYPE: u8 = 96;

/// Offers what was heard as a receive stream on this computer.
pub(crate) struct Output {
    server: StreamServer,
    rate: u32,
    epoch: u64,
    sample: u64,
    fresh: bool,
    held: Vec<f32>,
}

impl Output {
    pub(crate) fn bind(at: SocketAddr, rate: u32) -> Result<Self, String> {
        let server = StreamServer::bind(at, vec![StreamOffer::new(Payload::Audio, rate)])
            .map_err(|e| format!("no receive stream can be offered at {at}: {e}"))?;
        Ok(Self {
            server,
            rate,
            epoch: 0,
            sample: 0,
            fresh: true,
            held: Vec::new(),
        })
    }

    pub(crate) fn addr(&self) -> SocketAddr {
        self.server.local_addr()
    }

    pub(crate) fn name(&self, dir: &Path, name: &str) -> Result<Listing, String> {
        name_stream(dir, name, "fathom-netaudio", &self.server).map_err(|e| e.to_string())
    }

    /// Pass on what is held and say why it ends.
    pub(crate) fn end(&mut self, why: &str) {
        self.pass_on(1);
        self.server.end(why);
    }

    pub(crate) fn put(&mut self, piece: Piece) {
        match piece {
            Piece::Start => {
                self.pass_on(1);
                self.epoch += 1;
                self.fresh = true;
            }
            Piece::Audio(samples) => self.held.extend(samples),
            Piece::Silence(n) => self.held.resize(self.held.len() + n, 0.0),
        }
        // A sender may use very short packets, and a block for each would
        // fill the queues of the readers.
        self.pass_on((self.rate / 50).max(1) as usize);
    }

    fn pass_on(&mut self, least: usize) {
        while self.held.len() >= least {
            let most = (self.rate as usize / 4)
                .clamp(1, 65_536)
                .min(self.held.len());
            let values: Vec<f32> = self.held.drain(..most).collect();
            let samples = values.len() as u64;
            let clipped = values
                .iter()
                .filter(|v| **v <= -1.0 || **v >= 32_767.0 / 32_768.0)
                .count() as u32;
            // The block fits: its size is held above.
            let _ = self.server.publish(Block {
                epoch: self.epoch,
                start_sample: self.sample,
                center_hz: None,
                utc_ns: None,
                gain_db: None,
                clipped,
                discontinuity: std::mem::take(&mut self.fresh),
                payload: Payload::Audio,
                values,
            });
            self.sample += samples;
        }
    }
}

/// Tells the operator when nothing is heard, and now and then how it goes.
pub(crate) struct Watch {
    /// When audio last came, and whether its absence was reported.
    heard: (Instant, bool),
    reported: (Instant, u64),
    wrong_rate: bool,
}

impl Watch {
    pub(crate) fn new() -> Self {
        let now = Instant::now();
        Self {
            heard: (now, false),
            reported: (now, 0),
            wrong_rate: false,
        }
    }

    pub(crate) fn heard(&mut self, now: Instant) {
        self.heard = (now, false);
    }

    pub(crate) fn check(
        &mut self,
        counts: &Counts,
        expected: u32,
        now: Instant,
        silent: impl FnOnce() -> String,
        say: Say<'_>,
    ) {
        if !self.heard.1 && now.duration_since(self.heard.0) >= SILENT {
            self.heard.1 = true;
            say(silent());
        }
        if let Some(rate) = counts.measured_rate.filter(|_| !self.wrong_rate) {
            if (rate / f64::from(expected) - 1.0).abs() > 0.03 {
                self.wrong_rate = true;
                say(format!(
                    "The sender runs at about {rate:.0} Hz, and {expected} is expected. Start again with its rate"
                ));
            }
        }
        let lost = counts.lost + counts.others;
        let since = now.duration_since(self.reported.0);
        if since >= REPORT || (lost > self.reported.1 && since >= SILENT) {
            if counts.packets > 0 {
                say(counts_text(counts));
            }
            self.reported = (now, lost);
        }
    }
}

/// What to receive.
#[derive(Debug, Clone)]
pub struct Receive {
    /// This computer's address on the network the audio comes by.
    pub own: Own,
    pub port: u16,
    pub group: Option<IpAddr>,
    /// Hear this sender only.
    pub from: Option<IpAddr>,
    pub payload_type: u8,
    pub format: Format,
    /// Counts from 0.
    pub channel: u16,
    pub stream: SocketAddr,
}

pub struct Receiver {
    want: Receive,
    socket: UdpSocket,
    output: Output,
}

impl Receiver {
    pub fn bind(want: Receive) -> Result<Self, String> {
        want.own.check(want.group)?;
        if let Some(from) = want.from {
            net::one(from)?;
        }
        if let Some(group) = want.group {
            net::group(group)?;
        }
        let output = Output::bind(want.stream, want.format.rate)?;
        let socket = net::listen(want.own, want.port, want.group.as_slice(), false)
            .map_err(|e| format!("cannot listen on {} port {}: {e}", want.own, want.port))?;
        Ok(Self {
            want,
            socket,
            output,
        })
    }

    /// Where the apps read it.
    #[must_use]
    pub fn stream(&self) -> SocketAddr {
        self.output.addr()
    }

    /// List the stream under `name` for as long as the result is kept.
    pub fn name(&self, dir: &Path, name: &str) -> Result<Listing, String> {
        self.output.name(dir, name)
    }

    /// The port the audio is expected at.
    pub fn port(&self) -> u16 {
        self.socket
            .local_addr()
            .map_or(self.want.port, |at| at.port())
    }

    pub fn run(&mut self, stop: &AtomicBool, say: Say<'_>) -> Result<Counts, String> {
        let want = &self.want;
        let mut order = Assembler::new(want.format.rate);
        let mut pieces = Vec::new();
        let mut buffer = vec![0; 65_536];
        let mut watch = Watch::new();
        let mut other_type = None;
        while !stop.load(Ordering::SeqCst) {
            let wait = order.due().map_or(POLL, |due| {
                due.saturating_duration_since(Instant::now()).min(POLL)
            });
            let got = net::receive(&self.socket, &mut buffer, wait)
                .map_err(|e| format!("the network stopped: {e}"))?;
            let now = Instant::now();
            let packet = got.and_then(|(n, from)| {
                let ours = net::near(from.ip()) && want.from.is_none_or(|only| only == from.ip());
                Some((Packet::read(&buffer[..n]).filter(|_| ours)?, from.ip()))
            });
            match packet {
                Some((packet, from)) if packet.payload_type == want.payload_type => {
                    let samples = channel_of(packet.payload, want.format, want.channel, true);
                    if !samples.is_empty() {
                        watch.heard(now);
                        order.push(
                            packet.ssrc,
                            packet.sequence,
                            packet.timestamp,
                            samples,
                            now,
                            &mut pieces,
                        );
                        if pieces.contains(&Piece::Start) {
                            say(format!("Hearing {from}"));
                        }
                    }
                }
                Some((packet, from)) => {
                    if other_type.replace(packet.payload_type) != Some(packet.payload_type) {
                        say(format!(
                            "{from} sends payload type {}, and {} is expected",
                            packet.payload_type, want.payload_type
                        ));
                    }
                }
                None => order.poll(now, &mut pieces),
            }
            for piece in pieces.drain(..) {
                self.output.put(piece);
            }
            watch.check(
                &order.counts(),
                want.format.rate,
                now,
                || silent_text(want),
                say,
            );
        }
        for piece in pieces.drain(..) {
            self.output.put(piece);
        }
        self.output.end("stopped");
        Ok(order.counts())
    }
}

fn silent_text(want: &Receive) -> String {
    let from = want
        .from
        .map_or(String::new(), |from| format!(" from {from}"));
    let way = match want.group {
        Some(group) => format!(
            "the sender must send to group {group}, and the switches and the wireless network between must pass groups on"
        ),
        None => format!("the sender must send to {}", want.own),
    };
    format!(
        "No audio{from} for {} s. This computer's firewall must let UDP port {} in from the private network, and {way}",
        SILENT.as_secs(),
        want.port
    )
}

fn counts_text(c: &Counts) -> String {
    let mut text = format!(
        "{} packets, {} lost, {} too late, jitter {:.1} ms, waiting {} ms for a missing one",
        c.packets,
        c.lost,
        c.late,
        c.jitter.as_secs_f64() * 1e3,
        c.wait.as_millis()
    );
    if let Some(ppm) = c.drift_ppm {
        text += &format!(", the sender's clock differs by {ppm:+.0} ppm");
    }
    if c.others > 0 {
        text += &format!(", {} left out from another sender", c.others);
    }
    text
}

/// What to send.
#[derive(Debug, Clone)]
pub struct SendTo {
    /// This computer's address on the network the audio leaves by.
    pub own: Own,
    pub to: IpAddr,
    pub port: u16,
    pub name: String,
    /// Tell the network about it. Only for a group.
    pub announce: bool,
    pub coding: Coding,
    pub stream: SocketAddr,
}

pub struct Sender {
    own: Own,
    socket: UdpSocket,
    client: StreamClient,
    session: Session,
    announce: bool,
    samples: usize,
    slower: Option<Slower>,
}

/// Sends packets to one place and says when that fails.
pub(crate) struct Mouth<'a> {
    socket: &'a UdpSocket,
    to: SocketAddr,
    failed: bool,
    pub(crate) sent: u64,
}

impl<'a> Mouth<'a> {
    pub(crate) fn new(socket: &'a UdpSocket, to: SocketAddr) -> Self {
        Self {
            socket,
            to,
            failed: false,
            sent: 0,
        }
    }

    pub(crate) fn send(&mut self, packet: &[u8], say: Say<'_>) {
        let to = self.to;
        match self.socket.send_to(packet, to) {
            Ok(_) => {
                self.sent += 1;
                if std::mem::take(&mut self.failed) {
                    say(format!("Sending to {to} again"));
                }
            }
            Err(e) => {
                if !std::mem::replace(&mut self.failed, true) {
                    say(format!("Cannot send to {to}: {e}. Trying on"));
                }
            }
        }
    }
}

pub(crate) fn open_stream(at: SocketAddr) -> Result<StreamClient, String> {
    if !at.ip().is_loopback() {
        return Err(format!("{at} is not on this computer"));
    }
    let mut request = StreamRequest::new("fathom-netaudio", Payload::Audio);
    request.queue_blocks = 256;
    StreamClient::connect(at, &request, CONNECT)
        .map_err(|e| format!("no receive stream at {at}: {e}"))
}

impl Sender {
    pub fn open(want: SendTo) -> Result<Self, String> {
        net::target(want.to)?;
        want.own.check(Some(want.to))?;
        if want.announce && !want.to.is_multicast() {
            return Err(
                "only audio for a group is announced; give the description to a single receiver"
                    .into(),
            );
        }
        let client = open_stream(want.stream)?;
        let from = client.agreement().sample_rate;
        // Equipment for G.711 expects its one rate.
        let rate = if want.coding.is_law() { LAW_RATE } else { from };
        if from < rate {
            return Err(format!(
                "the receive stream has {from} Hz, and {} needs {rate}",
                want.coding.name()
            ));
        }
        let format = Format::new(want.coding, rate, 1)?;
        // The usual 20 ms, or the longest shorter time that fits.
        let ms = [20, 10, 5, 4, 2, 1]
            .into_iter()
            .find(|ms| (format.rate * ms / 1_000) as usize * format.frame() <= MOST_OCTETS)
            .unwrap_or(1);
        let samples = (format.rate * ms / 1_000).max(1);
        let id = random() >> 1;
        Ok(Self {
            socket: net::sender(want.own)
                .map_err(|e| format!("cannot send from {}: {e}", want.own))?,
            client,
            session: Session {
                name: want.name,
                id,
                version: 1,
                origin: want.own.ip,
                to: want.to,
                port: want.port,
                payload_type: format.payload_type(),
                format,
                packet_ms: (samples * 1_000 == format.rate * ms).then_some(ms),
            },
            own: want.own,
            announce: want.announce,
            samples: samples as usize,
            slower: (from != rate).then(|| Slower::new(from, rate)),
        })
    }

    /// Name the audio with another payload type than the usual one.
    #[must_use]
    pub fn with_type(mut self, payload_type: u8) -> Self {
        self.session.payload_type = payload_type & 127;
        self
    }

    /// What a receiver needs to know.
    #[must_use]
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// Send until the stream ends or `stop`. The number of packets sent.
    pub fn run(self, stop: &AtomicBool, say: Say<'_>) -> Result<u64, String> {
        let Self {
            own,
            socket,
            client,
            session,
            announce,
            samples,
            slower,
        } = self;
        let over = AtomicBool::new(false);
        let over = &over;
        let announcer = if announce {
            Some(Announcer::new(own, &session)?)
        } else {
            None
        };
        thread::scope(|scope| {
            close_on_stop(scope, &client, stop, over)?;
            if let Some(announcer) = announcer {
                scope.spawn(move || announcer.run(stop, over));
            }
            let sent = send_blocks(
                &socket,
                own.at(session.to, session.port),
                client,
                &session,
                (samples, slower),
                stop,
                say,
            );
            over.store(true, Ordering::SeqCst);
            sent
        })
    }
}

/// Reading waits for the next block, so a stop closes it from outside.
pub(crate) fn close_on_stop<'s>(
    scope: &'s thread::Scope<'s, '_>,
    client: &StreamClient,
    stop: &'s AtomicBool,
    over: &'s AtomicBool,
) -> Result<(), String> {
    let close = client.closer().map_err(|e| e.to_string())?;
    scope.spawn(move || {
        while !stop.load(Ordering::SeqCst) && !over.load(Ordering::SeqCst) {
            thread::sleep(POLL);
        }
        close();
    });
    Ok(())
}

/// The next block, or nothing when the stream ended or `stop` is set.
pub(crate) fn next_block(
    client: &mut StreamClient,
    stop: &AtomicBool,
    say: Say<'_>,
) -> Result<Option<Block>, String> {
    loop {
        match client.next_event() {
            _ if stop.load(Ordering::SeqCst) => return Ok(None),
            Ok(Some(Event::Block(block))) => return Ok(Some(block)),
            Ok(Some(Event::Gap { samples, .. })) => {
                say(format!("{samples} samples were missed here"))
            }
            Ok(Some(Event::Ended(why))) => {
                say(format!("The receive stream ended: {why}"));
                return Ok(None);
            }
            Ok(None) => return Err("the receive stream was cut off".into()),
            Err(e) => return Err(format!("the receive stream failed: {e}")),
        }
    }
}

fn send_blocks(
    socket: &UdpSocket,
    to: SocketAddr,
    mut client: StreamClient,
    session: &Session,
    (samples, mut slower): (usize, Option<Slower>),
    stop: &AtomicBool,
    say: Say<'_>,
) -> Result<u64, String> {
    let seed = random();
    let ssrc = (seed >> 32) as u32;
    let mut sequence = seed as u16;
    let mut timestamp = random() as u32;
    let mut held: Vec<f32> = Vec::new();
    let mut follows: Option<(u64, u64)> = None;
    let mut marker = false;
    let mut mouth = Mouth::new(socket, to);
    // A block comes all at once. Its packets go out a little quicker than it
    // plays, so they neither arrive in a heap nor fall behind.
    let pause = Duration::from_secs_f64(0.8 * samples as f64 / f64::from(session.format.rate));
    while let Some(mut block) = next_block(&mut client, stop, say)? {
        if let Some(slower) = &mut slower {
            (block.start_sample, block.values) =
                slower.take(block.epoch, block.start_sample, &block.values);
        }
        let start = block.start_sample;
        if follows.is_some_and(|(epoch, _)| epoch != block.epoch) {
            // A new start: the end of the one before is of no use any more, and
            // the time between is kept when it is known.
            let next = follows.map_or(start, |(_, next)| next);
            let away = held.len() as u64 + start.saturating_sub(next);
            timestamp = timestamp.wrapping_add(away as u32);
            held.clear();
            marker = true;
        }
        let missing = follows
            .filter(|(epoch, _)| *epoch == block.epoch)
            .and_then(|(_, next)| start.checked_sub(next))
            .unwrap_or(0);
        follows = Some((block.epoch, start + block.values.len() as u64));
        let mut out = Vec::new();
        if missing > 0 {
            // The receiver sees the timestamp step and keeps the time.
            if !held.is_empty() {
                out.push((std::mem::take(&mut held), missing as u32));
            } else {
                timestamp = timestamp.wrapping_add(missing as u32);
                marker = true;
            }
        }
        held.extend(block.values);
        while held.len() >= samples {
            out.push((held.drain(..samples).collect(), 0));
        }
        for (i, (values, then)) in out.into_iter().enumerate() {
            if i > 0 {
                thread::sleep(pause);
            }
            let payload = to_octets(&values, session.format.coding, true);
            let packet = Packet {
                payload_type: session.payload_type,
                marker,
                sequence,
                timestamp,
                ssrc,
                payload: &payload,
            };
            mouth.send(&packet.write(), say);
            marker = then > 0;
            sequence = sequence.wrapping_add(1);
            timestamp = timestamp
                .wrapping_add(values.len() as u32)
                .wrapping_add(then);
        }
    }
    Ok(mouth.sent)
}

/// Repeats the announcement of one session, as rarely as RFC 2974 asks.
struct Announcer {
    ears: UdpSocket,
    mouth: UdpSocket,
    to: SocketAddr,
    bytes: Vec<u8>,
}

impl Announcer {
    fn new(own: Own, session: &Session) -> Result<Self, String> {
        let bad = |e| format!("the audio cannot be announced: {e}");
        let group = sap::group_for(session.to);
        Ok(Self {
            ears: net::listen(own, sap::PORT, &[group], true).map_err(bad)?,
            mouth: net::sender(own).map_err(bad)?,
            to: own.at(group, sap::PORT),
            bytes: Announcement::new(session.origin, session.write()).write(),
        })
    }

    fn run(self, stop: &AtomicBool, over: &AtomicBool) {
        let mut others: HashMap<(IpAddr, u16), Instant> = HashMap::new();
        let mut buffer = vec![0; 65_536];
        let mut last = Instant::now();
        let draw = || (random() >> 11) as f64 / (1u64 << 53) as f64;
        let mut due = last + sap::interval(0, self.bytes.len(), draw());
        while !stop.load(Ordering::SeqCst) && !over.load(Ordering::SeqCst) {
            if let Ok(Some((n, _))) = net::receive(&self.ears, &mut buffer, POLL) {
                if let Some(other) =
                    Announcement::read(&buffer[..n]).filter(|_| buffer[..n] != self.bytes)
                {
                    if others.len() < 10_000 {
                        others.insert((other.source, other.hash), Instant::now());
                    }
                }
            }
            if Instant::now() < due {
                continue;
            }
            others.retain(|_, at| at.elapsed() < Duration::from_secs(3_600));
            let wait = |random| sap::interval(others.len(), self.bytes.len(), random);
            // Once more with what was heard since, so many do not come at once.
            due = last + wait(draw());
            if due <= Instant::now() {
                let _ = self.mouth.send_to(&self.bytes, self.to);
                last = Instant::now();
                due = last + wait(draw());
            }
        }
    }
}

/// A session on the network, or why one cannot be received.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    New { from: IpAddr, session: Session },
    Unusable { from: IpAddr, why: String },
    Ended { from: IpAddr },
}

/// Hear the announcements on the network of `own`. Each is told once.
pub fn sessions(own: Own, stop: &AtomicBool, tell: &mut dyn FnMut(Heard)) -> Result<(), String> {
    let groups = sap::groups(own.ip.is_ipv6());
    own.check(Some(groups[0]))?;
    let socket = net::listen(own, sap::PORT, &groups, true)
        .map_err(|e| format!("cannot hear announcements: {e}"))?;
    let mut known: HashMap<(IpAddr, u16), ()> = HashMap::new();
    let mut buffer = vec![0; 65_536];
    while !stop.load(Ordering::SeqCst) {
        let Some((n, from)) = net::receive(&socket, &mut buffer, POLL)
            .map_err(|e| format!("the network stopped: {e}"))?
        else {
            continue;
        };
        let from = from.ip();
        let Some(one) = Announcement::read(&buffer[..n]).filter(|_| net::near(from)) else {
            continue;
        };
        let key = (one.source, one.hash);
        if one.ended {
            if known.remove(&key).is_some() {
                tell(Heard::Ended { from });
            }
        } else if known.len() < 10_000 && known.insert(key, ()).is_none() {
            tell(match Session::read(&one.text) {
                Ok(session) => Heard::New { from, session },
                Err(why) => Heard::Unusable { from, why },
            });
        }
    }
    Ok(())
}

/// Plain samples over TCP, without any header.
#[derive(Debug, Clone)]
pub struct Tcp {
    /// The sound server, or this computer's address when it waits for one.
    pub at: SocketAddr,
    /// Wait until the sound server connects, and do not go to it.
    pub waits: bool,
    /// The highest octet of a sample comes first.
    pub big: bool,
    pub stream: SocketAddr,
}

/// The way to a sound server.
struct Door {
    at: SocketAddr,
    listener: Option<TcpListener>,
}

impl Door {
    fn new(want: &Tcp) -> Result<Self, String> {
        net::one(want.at.ip())?;
        let listener = want
            .waits
            .then(|| {
                let listener = TcpListener::bind(want.at)?;
                listener.set_nonblocking(true)?;
                Ok(listener)
            })
            .transpose()
            .map_err(|e: std::io::Error| format!("cannot wait at {}: {e}", want.at))?;
        Ok(Self {
            at: want.at,
            listener,
        })
    }

    /// Where a sound server may connect.
    fn own(&self) -> Option<SocketAddr> {
        self.listener.as_ref()?.local_addr().ok()
    }

    /// The connection, or nothing when none came yet. Going to a server takes
    /// up to `long`. Looking for one that came takes no time.
    fn open(&self, long: Duration) -> std::io::Result<Option<TcpStream>> {
        let Some(listener) = &self.listener else {
            return TcpStream::connect_timeout(&self.at, long).map(Some);
        };
        loop {
            match listener.accept() {
                Ok((stream, from)) if net::near(from.ip()) => {
                    // Some systems hand on the listener's own way of waiting.
                    stream.set_nonblocking(false)?;
                    return Ok(Some(stream));
                }
                // Someone from outside a private network is left at the door.
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(None),
                Err(e) => return Err(e),
            }
        }
    }
}

fn name_of(stream: &TcpStream, at: SocketAddr) -> String {
    stream
        .peer_addr()
        .map_or_else(|_| at.to_string(), |peer| peer.to_string())
}

pub struct TcpReceiver {
    door: Door,
    want: Tcp,
    format: Format,
    channel: u16,
    output: Output,
}

impl TcpReceiver {
    pub fn bind(want: Tcp, format: Format, channel: u16) -> Result<Self, String> {
        let door = Door::new(&want)?;
        let output = Output::bind(want.stream, format.rate)?;
        Ok(Self {
            door,
            want,
            format,
            channel,
            output,
        })
    }

    #[must_use]
    pub fn stream(&self) -> SocketAddr {
        self.output.addr()
    }

    /// List the stream under `name` for as long as the result is kept.
    pub fn name(&self, dir: &Path, name: &str) -> Result<Listing, String> {
        self.output.name(dir, name)
    }

    /// Where a sound server may connect, when this waits for one.
    #[must_use]
    pub fn own(&self) -> Option<SocketAddr> {
        self.door.own()
    }

    /// Read until `stop`. A lost connection is made again.
    pub fn run(&mut self, stop: &AtomicBool, say: Say<'_>) {
        let mut told = String::new();
        while !stop.load(Ordering::SeqCst) {
            let why = match self.door.open(CONNECT) {
                Ok(None) => {
                    pause(POLL, stop);
                    continue;
                }
                Ok(Some(from)) => {
                    say(format!("Reading {}", name_of(&from, self.want.at)));
                    told.clear();
                    self.output.put(Piece::Start);
                    self.read(from, stop)
                }
                Err(e) => e.to_string(),
            };
            if stop.load(Ordering::SeqCst) {
                break;
            }
            if why != told {
                say(format!(
                    "No audio {} {}: {why}. {}",
                    if self.want.waits { "at" } else { "from" },
                    self.want.at,
                    if self.want.waits {
                        "Waiting again"
                    } else {
                        "Trying again"
                    }
                ));
                told = why;
            }
            pause(AGAIN, stop);
        }
        self.output.end("stopped");
    }

    /// Why it ended.
    fn read(&mut self, mut from: TcpStream, stop: &AtomicBool) -> String {
        let _ = from.set_read_timeout(Some(POLL));
        let mut buffer = vec![0; 32_768];
        let mut held: Vec<u8> = Vec::new();
        while !stop.load(Ordering::SeqCst) {
            match from.read(&mut buffer) {
                Ok(0) => return "it closed the connection".into(),
                Ok(n) => {
                    held.extend(&buffer[..n]);
                    let whole = held.len() - held.len() % self.format.frame();
                    let samples =
                        channel_of(&held[..whole], self.format, self.channel, self.want.big);
                    held.drain(..whole);
                    self.output.put(Piece::Audio(samples));
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                    ) => {}
                Err(e) => return e.to_string(),
            }
        }
        String::new()
    }
}

fn pause(long: Duration, stop: &AtomicBool) {
    let until = Instant::now() + long;
    while Instant::now() < until && !stop.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(50));
    }
}

/// Write a receive stream to a sound server, one channel of 16-bit samples.
/// `started` gets the rate the server must be set to. What is heard while the
/// server is away is left out.
pub fn tcp_send(
    want: &Tcp,
    stop: &AtomicBool,
    started: impl FnOnce(u32),
    say: Say<'_>,
) -> Result<(), String> {
    let door = Door::new(want)?;
    let mut client = open_stream(want.stream)?;
    started(client.agreement().sample_rate);
    let over = AtomicBool::new(false);
    thread::scope(|scope| {
        close_on_stop(scope, &client, stop, &over)?;
        let mut to: Option<TcpStream> = None;
        let mut tried: Option<Instant> = None;
        let mut told = String::new();
        let done = loop {
            let block = match next_block(&mut client, stop, say) {
                Ok(Some(block)) => block,
                Ok(None) => break Ok(()),
                Err(e) => break Err(e),
            };
            if to.is_none() && (want.waits || tried.is_none_or(|at| at.elapsed() >= AGAIN)) {
                tried = Some(Instant::now());
                match door.open(Duration::from_secs(1)) {
                    Ok(None) => {}
                    Ok(Some(new)) => {
                        let _ = new.set_write_timeout(Some(CONNECT));
                        say(format!("Sending to {}", name_of(&new, want.at)));
                        told.clear();
                        to = Some(new);
                    }
                    Err(e) => tell_once(&mut told, e.to_string(), want.at, say),
                }
            }
            if let Some(Err(e)) = to
                .as_mut()
                .map(|to| to.write_all(&to_octets(&block.values, Coding::L16, want.big)))
            {
                to = None;
                if want.waits {
                    say(format!("The sound server left: {e}. Waiting again"));
                } else {
                    tell_once(&mut told, e.to_string(), want.at, say);
                }
            }
        };
        over.store(true, Ordering::SeqCst);
        done
    })
}

fn tell_once(told: &mut String, why: String, at: SocketAddr, say: Say<'_>) {
    if *told != why {
        say(format!("Cannot send to {at}: {why}. Trying again"));
        *told = why;
    }
}
