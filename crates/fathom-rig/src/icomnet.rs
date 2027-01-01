// SPDX-License-Identifier: GPL-2.0-or-later AND MIT
//
// The packets, their order and their timing are taken from kappanhang
// (66f2369), https://github.com/nonoo/kappanhang, under the MIT License, and
// written in Rust here: controlstream.go, serialstream.go, streamcommon.go,
// pkt0.go, pkt7.go, seqbuf.go and passcode.go. Its notice:
//
//   Copyright (c) 2020 Norbert Varga, Akos Marton
//
//   Permission is hereby granted, free of charge, to any person obtaining a copy
//   of this software and associated documentation files (the "Software"), to deal
//   in the Software without restriction, including without limitation the rights
//   to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//   copies of the Software, and to permit persons to whom the Software is
//   furnished to do so, subject to the following conditions:
//
//   The above copyright notice and this permission notice shall be included in all
//   copies or substantial portions of the Software.
//
//   THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//   IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//   FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//   AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//   LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//   OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//   SOFTWARE.

//! The CI-V port of an Icom radio, over its own network connection.
//!
//! Two UDP sockets carry it: one logs in and keeps the login, the other has
//! the CI-V bytes. The third one of the radio, for sound, is never opened, so
//! nothing here can carry sound to a transmitter.
//!
//! The radio hides the name and the password with a fixed table and does not
//! encrypt them. So only an address of a private network is taken.

use std::collections::VecDeque;
use std::fmt;
use std::io::{self, ErrorKind};
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// The radio's usual control port. The CI-V port is the next one.
pub const CONTROL_PORT: u16 = 50001;

/// Time for one answer while the connection is made.
const ANSWER: Duration = Duration::from_secs(1);
/// How often a first packet without an answer is sent again.
const TRIES: u32 = 3;
/// Time for the login and the request for the CI-V port.
const LOGIN: Duration = Duration::from_secs(5);
/// A radio that says nothing for so long is gone. It sends a ping ten times a
/// second.
const SILENCE: Duration = Duration::from_secs(5);
const PING_EVERY: Duration = Duration::from_secs(3);
const LOGIN_AGAIN_EVERY: Duration = Duration::from_secs(60);
/// Between idle packets, shortly after something was sent and later.
const IDLE_SOON: Duration = Duration::from_millis(100);
const IDLE_LATER: Duration = Duration::from_secs(1);
/// How long a packet that did not come is waited for.
const GAP: Duration = Duration::from_millis(100);
/// How long the radio can ask for a packet again.
const KEPT: Duration = Duration::from_secs(3);
/// How long the radio gets to take the goodbye.
const GOODBYE: Duration = Duration::from_millis(500);
/// How long the thread sleeps when nothing comes.
const TICK: Duration = Duration::from_millis(5);

/// Where the radio is, and who may use it.
#[derive(Clone, Eq, PartialEq)]
pub struct Login {
    /// The radio's address and its control port.
    pub addr: SocketAddr,
    pub user: String,
    pub password: String,
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Login({})", self.addr)
    }
}

impl Login {
    /// Look at the settings without sending anything.
    pub(crate) fn validate(&self) -> io::Result<()> {
        let invalid = |message| Err(io::Error::new(ErrorKind::InvalidInput, message));
        let private = match self.addr.ip() {
            IpAddr::V4(ip) => ip.is_private() || ip.is_link_local() || ip.is_loopback(),
            // The session numbers are made of an IPv4 address.
            IpAddr::V6(_) => false,
        };
        if !private {
            return invalid("the radio needs an IPv4 address of a private network, such as 192.168.1.20: its login is not encrypted");
        }
        if self.addr.port() == 0 || self.addr.port() == u16::MAX {
            return invalid("the radio needs its control port, usually 50001");
        }
        for (name, text) in [("user name", &self.user), ("password", &self.password)] {
            let fits = (1..=16).contains(&text.len())
                && text
                    .bytes()
                    .all(|b| CODES.get(usize::from(b).wrapping_sub(32)).is_some());
            if !fits {
                return Err(io::Error::new(
                    ErrorKind::InvalidInput,
                    format!("the radio's {name} has 1 to 16 letters, digits or signs"),
                ));
            }
        }
        Ok(())
    }
}

/// What each sign from space to `~` is sent as.
const CODES: [u8; 95] = [
    0x47, 0x5d, 0x4c, 0x42, 0x66, 0x20, 0x23, 0x46, 0x4e, 0x57, 0x45, 0x3d, 0x67, 0x76, 0x60, 0x41,
    0x62, 0x39, 0x59, 0x2d, 0x68, 0x7e, 0x7c, 0x65, 0x7d, 0x49, 0x29, 0x72, 0x73, 0x78, 0x21, 0x6e,
    0x5a, 0x5e, 0x4a, 0x3e, 0x71, 0x2c, 0x2a, 0x54, 0x3c, 0x3a, 0x63, 0x4f, 0x43, 0x75, 0x27, 0x79,
    0x5b, 0x35, 0x70, 0x48, 0x6b, 0x56, 0x6f, 0x34, 0x32, 0x6c, 0x30, 0x61, 0x6d, 0x7b, 0x2f, 0x4b,
    0x64, 0x38, 0x2b, 0x2e, 0x50, 0x40, 0x3f, 0x55, 0x33, 0x37, 0x25, 0x77, 0x24, 0x26, 0x74, 0x6a,
    0x28, 0x53, 0x4d, 0x69, 0x22, 0x5c, 0x44, 0x31, 0x36, 0x58, 0x3b, 0x7a, 0x51, 0x5f, 0x52,
];

fn hidden(text: &str) -> [u8; 16] {
    let mut out = [0; 16];
    for (i, (to, sign)) in out.iter_mut().zip(text.bytes()).enumerate() {
        let mut at = usize::from(sign) + i;
        if at > 126 {
            at = 32 + at % 127;
        }
        *to = CODES[at - 32];
    }
    out
}

/// A number that need not be secret, only different each time.
fn any() -> u16 {
    use std::hash::{BuildHasher, Hasher};
    let number = std::hash::RandomState::new().build_hasher().finish();
    (number & 0xffff) as u16
}

fn gone(message: &'static str) -> io::Error {
    io::Error::new(ErrorKind::ConnectionAborted, message)
}

/// Whether a packet has this length and kind.
fn is(packet: &[u8], length: usize, kind: u8) -> bool {
    packet.len() == length && packet[..6] == [length as u8, 0, 0, 0, kind, 0]
}

fn sequence(packet: &[u8]) -> u16 {
    u16::from_le_bytes([packet[6], packet[7]])
}

/// One of the radio's sockets, with what every socket needs: the two session
/// numbers, pings, idle packets, and sending again what was lost.
struct Stream {
    socket: UdpSocket,
    ours: u32,
    radios: u32,
    next: u16,
    sent: VecDeque<(Instant, u16, Vec<u8>)>,
    last_sent: Instant,
    idle_at: Instant,
    ping_at: Instant,
    ping: u16,
    inner_ping: u16,
    heard: Instant,
    /// Pings are answered once the login is done.
    answers: bool,
}

impl Stream {
    /// Say hello, and learn the radio's session number.
    fn open(radio: SocketAddr, first_ping: u16) -> io::Result<Self> {
        let any_port = SocketAddr::new(IpAddr::from([0, 0, 0, 0]), 0);
        // The radio's own program uses the same number at both ends. Another
        // one is taken when that is in use here.
        let same = SocketAddr::new(any_port.ip(), radio.port());
        let socket = UdpSocket::bind(same).or_else(|_| UdpSocket::bind(any_port))?;
        socket.connect(radio)?;
        socket.set_read_timeout(Some(TICK))?;
        let here = socket.local_addr()?;
        let IpAddr::V4(ip) = here.ip() else {
            return Err(ErrorKind::Unsupported.into());
        };
        let now = Instant::now();
        let mut stream = Self {
            socket,
            ours: u32::from(ip) << 16 | u32::from(here.port()),
            radios: 0,
            next: 1,
            sent: VecDeque::new(),
            last_sent: now,
            idle_at: now + IDLE_LATER,
            ping_at: now + PING_EVERY,
            ping: first_ping,
            inner_ping: 0x8304,
            heard: now,
            answers: false,
        };
        let hello = stream.ask(3, 0, 4)?;
        stream.radios = u32::from_be_bytes([hello[8], hello[9], hello[10], hello[11]]);
        stream.ask(6, 1, 6)?;
        Ok(stream)
    }

    /// Send a short packet until the radio answers with one of `wanted`.
    fn ask(&mut self, kind: u8, number: u16, wanted: u8) -> io::Result<Vec<u8>> {
        for _ in 0..TRIES {
            let packet = self.short(kind, number);
            self.twice(&packet)?;
            let until = Instant::now() + ANSWER;
            while Instant::now() < until {
                match self.receive() {
                    Ok(Some(got)) if is(&got, 16, wanted) => return Ok(got),
                    // Nobody listens there yet.
                    Err(err) if err.kind() == ErrorKind::ConnectionRefused => {
                        thread::sleep(TICK);
                    }
                    other => drop(other?),
                }
            }
        }
        Err(io::Error::new(
            ErrorKind::TimedOut,
            "the radio does not answer: check its address and that its network control is on",
        ))
    }

    fn short(&self, kind: u8, number: u16) -> Vec<u8> {
        self.packet(kind, number, &[])
    }

    /// A packet with its length, kind, number and the two session numbers.
    fn packet(&self, kind: u8, number: u16, body: &[u8]) -> Vec<u8> {
        let length = (16 + body.len()) as u32;
        let mut out = Vec::with_capacity(16 + body.len());
        out.extend(length.to_le_bytes());
        out.extend([kind, 0]);
        out.extend(number.to_le_bytes());
        out.extend(self.ours.to_be_bytes());
        out.extend(self.radios.to_be_bytes());
        out.extend(body);
        out
    }

    fn twice(&self, packet: &[u8]) -> io::Result<()> {
        self.socket.send(packet)?;
        self.socket.send(packet).map(drop)
    }

    /// Send a packet that the radio can ask for again.
    fn send(&mut self, body: &[u8]) -> io::Result<()> {
        let now = Instant::now();
        let packet = self.packet(0, self.next, body);
        self.socket.send(&packet)?;
        while self
            .sent
            .front()
            .is_some_and(|(at, ..)| now.duration_since(*at) > KEPT)
        {
            self.sent.pop_front();
        }
        self.sent.push_back((now, self.next, packet));
        self.next = self.next.wrapping_add(1);
        if !body.is_empty() {
            self.last_sent = now;
            self.idle_at = now + IDLE_SOON;
        }
        Ok(())
    }

    fn again(&self, number: u16) -> io::Result<()> {
        match self.sent.iter().rev().find(|(_, n, _)| *n == number) {
            Some((.., packet)) => self.twice(packet),
            None => self.twice(&self.short(0, number)),
        }
    }

    /// One packet, when there is one that is not of the upkeep.
    fn receive(&mut self) -> io::Result<Option<Vec<u8>>> {
        let mut buffer = [0; 2048];
        let packet = match self.socket.recv(&mut buffer) {
            Ok(length) => &buffer[..length],
            Err(err)
                if matches!(
                    err.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) =>
            {
                return Ok(None)
            }
            // What was sent before met a closed port. The radio may be back.
            Err(err) if err.kind() == ErrorKind::ConnectionReset => return Ok(None),
            Err(err) => return Err(err),
        };
        if packet.len() < 16 {
            return Ok(None);
        }
        self.heard = Instant::now();
        // The first byte of a ping from the radio is its length or zero.
        if packet.len() == 21 && packet[1..6] == [0, 0, 0, 7, 0] {
            if packet[16] == 0 && self.answers {
                let body = [1, packet[17], packet[18], packet[19], packet[20]];
                let answer = self.packet(7, sequence(packet), &body);
                self.socket.send(&answer)?;
            }
            return Ok(None);
        }
        if packet[1..6] == [0, 0, 0, 1, 0] {
            match packet[0] {
                0x10 => self.again(sequence(packet))?,
                0x18 => {
                    for range in packet[16..].as_chunks::<4>().0 {
                        let first = u16::from_le_bytes([range[0], range[1]]);
                        let last = u16::from_le_bytes([range[2], range[3]]);
                        // It cannot ask for more than was kept.
                        let count = last.wrapping_sub(first).min(self.sent.len() as u16);
                        for n in 0..=count {
                            self.again(first.wrapping_add(n))?;
                        }
                    }
                }
                _ => {}
            }
            return Ok(None);
        }
        Ok(Some(packet.to_vec()))
    }

    /// Pings and idle packets, when it is time.
    fn upkeep(&mut self) -> io::Result<()> {
        let now = Instant::now();
        if now >= self.idle_at {
            self.send(&[])?;
            let soon = now.duration_since(self.last_sent) < IDLE_LATER;
            self.idle_at = now + if soon { IDLE_SOON } else { IDLE_LATER };
        }
        if now >= self.ping_at {
            let [low, high] = self.inner_ping.to_le_bytes();
            let ping = self.packet(7, self.ping, &[0, any() as u8, low, high, 6]);
            self.socket.send(&ping)?;
            self.ping = self.ping.wrapping_add(1);
            self.inner_ping = self.inner_ping.wrapping_add(1);
            self.ping_at = now + PING_EVERY;
        }
        if now.duration_since(self.heard) > SILENCE {
            return Err(gone("the radio went silent"));
        }
        Ok(())
    }

    fn goodbye(&self) {
        let _ = self.twice(&self.short(5, 0));
    }
}

/// Puts the radio's packets in order, and says which one is missing.
#[derive(Default)]
struct Order {
    /// The number that comes next. None until the first packet.
    next: Option<u16>,
    /// What came too early, in order.
    early: Vec<(u16, Vec<u8>)>,
    /// Since when a packet is missing.
    since: Option<Instant>,
    asked: bool,
}

impl Order {
    /// How many numbers `number` is ahead. None when it is behind.
    fn ahead(next: u16, number: u16) -> Option<u16> {
        Some(number.wrapping_sub(next)).filter(|n| *n < 0x8000)
    }

    fn put(&mut self, number: u16, data: Vec<u8>) {
        let next = *self.next.get_or_insert(number);
        let Some(ahead) = Self::ahead(next, number) else {
            return;
        };
        let at = self
            .early
            .partition_point(|(n, _)| n.wrapping_sub(next) < ahead);
        if self.early.get(at).is_none_or(|(n, _)| *n != number) {
            self.early.insert(at, (number, data));
        }
    }

    /// The next packet in order. One that stays away is left out.
    fn take(&mut self, now: Instant) -> Option<Vec<u8>> {
        let next = self.next?;
        let first = self.early.first()?.0;
        if first != next {
            let since = *self.since.get_or_insert(now);
            if now.duration_since(since) < GAP {
                return None;
            }
        }
        (self.since, self.asked) = (None, false);
        self.next = Some(first.wrapping_add(1));
        Some(self.early.remove(0).1)
    }

    /// The packets to ask for once: the first number and the last.
    fn missing(&mut self) -> Option<(u16, u16)> {
        let (next, first) = (self.next?, self.early.first()?.0);
        // A longer gap is more than a few lost packets.
        if self.asked || self.since.is_none() || first.wrapping_sub(next) > 10 {
            return None;
        }
        self.asked = true;
        Some((next, first.wrapping_sub(1)))
    }
}

/// The whole connection.
struct Link {
    control: Stream,
    civ: Stream,
    /// What the radio calls this login.
    token: [u8; 6],
    inner: u16,
    civ_inner: u16,
    order: Order,
    login_at: Instant,
}

/// The body of a control packet: its length, what it asks for, a number and
/// the login, and room up to `length`.
fn request(length: usize, what: [u8; 2], inner: &mut u16, token: &[u8]) -> Vec<u8> {
    let [low, high] = inner.to_le_bytes();
    *inner = inner.wrapping_add(1);
    let mut body = vec![0, 0, 0, length as u8, what[0], what[1], 0, low, high, 0];
    body.extend(token);
    body.resize(length, 0);
    body
}

/// Login packets count their length without the first 16 bytes.
const TOKEN: usize = 48;
const KEEP: u8 = 5;
const LEAVE: u8 = 1;

impl Link {
    fn open(login: &Login) -> io::Result<Self> {
        let mut control = Stream::open(login.addr, 2)?;
        let mut inner = 0;
        let result = Self::log_in(login, &mut control, &mut inner);
        let (token, civ) = match result {
            Ok(done) => done,
            Err((token, err)) => {
                // Otherwise the radio keeps the place of a login for a while.
                if let Some(token) = token {
                    let _ = control.send(&request(TOKEN, [1, LEAVE], &mut inner, &token));
                }
                control.goodbye();
                return Err(err);
            }
        };
        let mut link = Self {
            control,
            civ,
            token,
            inner,
            civ_inner: 0,
            order: Order::default(),
            login_at: Instant::now() + LOGIN_AGAIN_EVERY,
        };
        link.civ.answers = true;
        link.switch(true)?;
        Ok(link)
    }

    #[allow(clippy::type_complexity)]
    fn log_in(
        login: &Login,
        control: &mut Stream,
        inner: &mut u16,
    ) -> Result<([u8; 6], Stream), (Option<[u8; 6]>, io::Error)> {
        let early = |err| (None, err);
        let user = hidden(&login.user);
        let mut body = request(112, [1, 0], inner, &any().to_be_bytes());
        body[48..64].copy_from_slice(&user);
        body[64..80].copy_from_slice(&hidden(&login.password));
        // What this computer calls itself.
        body[80..87].copy_from_slice(b"icom-pc");
        control.send(&body).map_err(early)?;
        let reply = wait(control, ANSWER * 2, |p| is(p, 96, 0)).map_err(early)?;
        if reply[48..52] == [0xff, 0xff, 0xff, 0xfe] {
            return Err(early(io::Error::new(
                ErrorKind::PermissionDenied,
                "the radio does not take this user name and password",
            )));
        }
        let mut token = [0; 6];
        token.copy_from_slice(&reply[26..32]);
        control.answers = true;
        Self::ask_for_civ(login, control, inner, &user, &mut token)
            .map(|civ| (token, civ))
            .map_err(|err| (Some(token), err))
    }

    fn ask_for_civ(
        login: &Login,
        control: &mut Stream,
        inner: &mut u16,
        user: &[u8; 16],
        token: &mut [u8; 6],
    ) -> io::Result<Stream> {
        control.send(&request(TOKEN, [1, 2], inner, token))?;
        control.send(&request(TOKEN, [1, KEEP], inner, token))?;
        let until = Instant::now() + LOGIN;
        let (mut kept, mut radio, mut asked) = (false, None, false);
        while Instant::now() < until {
            control.upkeep()?;
            let Some(packet) = control.receive()? else {
                continue;
            };
            if is(&packet, 168, 0) {
                // The radio's own number and name.
                radio = Some((packet[66..82].to_vec(), packet[82..98].to_vec()));
            } else if is(&packet, 64, 0) && packet[21] == KEEP {
                kept = true;
            } else if is(&packet, 144, 0) && packet[96] == 1 {
                // The session numbers can have changed.
                let number = |at: usize| {
                    u32::from_be_bytes([packet[at], packet[at + 1], packet[at + 2], packet[at + 3]])
                };
                (control.radios, control.ours) = (number(8), number(12));
                token.copy_from_slice(&packet[26..32]);
                let mut addr = login.addr;
                addr.set_port(addr.port() + 1);
                return Stream::open(addr, 1);
            } else {
                refused(&packet)?;
            }
            let Some((number, name)) = radio.as_ref().filter(|_| kept && !asked) else {
                continue;
            };
            asked = true;
            let port = |next: u16| u32::from(login.addr.port().saturating_add(next)).to_be_bytes();
            let mut body = request(128, [1, 3], inner, token);
            body[16..32].copy_from_slice(number);
            body[48..64].copy_from_slice(name);
            body[80..96].copy_from_slice(user);
            // Both ways for sound, its two formats and rates. The radio's own
            // program asks for them too. The port for sound stays closed.
            body[96..100].copy_from_slice(&[1, 1, 4, 4]);
            body[100..104].copy_from_slice(&48_000_u32.to_be_bytes());
            body[104..108].copy_from_slice(&48_000_u32.to_be_bytes());
            body[108..112].copy_from_slice(&port(1));
            body[112..116].copy_from_slice(&port(2));
            body[116..120].copy_from_slice(&300_u32.to_be_bytes());
            body[120] = 1;
            control.send(&body)?;
        }
        Err(io::Error::new(
            ErrorKind::TimedOut,
            "the radio did not open its CI-V port: another program may use it",
        ))
    }

    /// Open or close the CI-V port.
    fn switch(&mut self, open: bool) -> io::Result<()> {
        let [high, low] = self.civ_inner.to_be_bytes();
        self.civ_inner = self.civ_inner.wrapping_add(1);
        let what = if open { 5 } else { 0 };
        self.civ.send(&[0xc0, 1, 0, high, low, what])
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let [high, low] = self.civ_inner.to_be_bytes();
        self.civ_inner = self.civ_inner.wrapping_add(1);
        let [a, b] = (bytes.len() as u16).to_le_bytes();
        let mut body = vec![0xc1, a, b, high, low];
        body.extend(bytes);
        self.civ.send(&body)
    }

    /// Everything that is due, and the CI-V bytes that came.
    fn turn(&mut self, out: &Sender<Vec<u8>>) -> io::Result<()> {
        // Waits a tick when nothing comes. There is an end to what is read at
        // once, so that pings go out under any load.
        for _ in 0..64 {
            let Some(packet) = self.civ.receive()? else {
                break;
            };
            // Idle packets count too, or they would look like lost ones.
            let length = usize::from(u16::from_le_bytes([packet[0], packet[1]]));
            if length == packet.len() && packet[4..6] == [0, 0] {
                self.order.put(sequence(&packet), packet);
            }
        }
        while let Some(packet) = self.order.take(Instant::now()) {
            let bytes = packet.get(21..).unwrap_or_default();
            let data = packet.get(16) == Some(&0xc1)
                && usize::from(u16::from_le_bytes([packet[17], packet[18]])) == bytes.len();
            if data && !bytes.is_empty() && out.send(bytes.to_vec()).is_err() {
                return Err(gone("nobody reads"));
            }
        }
        if let Some((first, last)) = self.order.missing() {
            let packet = if first == last {
                self.civ.short(1, first)
            } else {
                let [a, b] = first.to_le_bytes();
                let [c, d] = last.to_le_bytes();
                self.civ.packet(1, 0, &[a, b, c, d])
            };
            self.civ.twice(&packet)?;
        }
        while let Some(packet) = self.control.receive()? {
            refused(&packet)?;
        }
        if Instant::now() >= self.login_at {
            self.login_at += LOGIN_AGAIN_EVERY;
            self.keep(KEEP)?;
        }
        self.control.upkeep()?;
        self.civ.upkeep()
    }

    fn keep(&mut self, what: u8) -> io::Result<()> {
        let body = request(TOKEN, [1, what], &mut self.inner, &self.token);
        self.control.send(&body)
    }

    /// Give the radio back. It keeps the place of a program that only stops.
    fn close(mut self) {
        let _ = self.switch(false);
        let _ = self.keep(LEAVE);
        // It may ask for one of the two again.
        let until = Instant::now() + GOODBYE;
        while Instant::now() < until {
            let _ = self.control.receive();
            let _ = self.civ.receive();
        }
        self.civ.goodbye();
        self.control.goodbye();
    }
}

/// Whether the radio ends the login.
fn refused(packet: &[u8]) -> io::Result<()> {
    if is(packet, 80, 0) {
        if packet[48..51] == [0xff, 0xff, 0xff] {
            return Err(gone(
                "the radio refused the connection: another program may use it, or it has to be switched off and on",
            ));
        }
        if packet[48..51] == [0, 0, 0] && packet[64] == 1 {
            return Err(gone("the radio ended the connection"));
        }
    }
    Ok(())
}

fn wait(
    stream: &mut Stream,
    time: Duration,
    wanted: impl Fn(&[u8]) -> bool,
) -> io::Result<Vec<u8>> {
    let until = Instant::now() + time;
    while Instant::now() < until {
        if let Some(packet) = stream.receive()?.filter(|p| wanted(p)) {
            return Ok(packet);
        }
    }
    Err(io::Error::new(
        ErrorKind::TimedOut,
        "the radio does not answer the login",
    ))
}

/// The radio's CI-V port. Dropping it gives the radio back.
pub(crate) struct Network {
    /// None once it is dropped.
    out: Option<Sender<Vec<u8>>>,
    bytes: Receiver<Vec<u8>>,
    read: VecDeque<u8>,
    thread: Option<JoinHandle<()>>,
}

impl Network {
    pub(crate) fn open(login: &Login) -> io::Result<Self> {
        login.validate()?;
        let mut link = Link::open(login)?;
        let (out, orders) = mpsc::channel::<Vec<u8>>();
        let (found, bytes) = mpsc::channel();
        link.control
            .socket
            .set_read_timeout(Some(Duration::from_millis(1)))?;
        let thread = thread::Builder::new()
            .name("icom-network".into())
            .spawn(move || {
                let end = loop {
                    let order = loop {
                        match orders.try_recv() {
                            Ok(order) => {
                                if let Err(err) = link.write(&order) {
                                    break Err(err);
                                }
                            }
                            Err(TryRecvError::Empty) => break Ok(true),
                            Err(TryRecvError::Disconnected) => break Ok(false),
                        }
                    };
                    match order {
                        Ok(true) => {}
                        Ok(false) => break Ok(()),
                        Err(err) => break Err(err),
                    }
                    if let Err(err) = link.turn(&found) {
                        break Err::<(), _>(err);
                    }
                };
                // The reader sees the end of the channel at once.
                drop(found);
                let _ = end;
                link.close();
            })?;
        Ok(Self {
            out: Some(out),
            bytes,
            read: VecDeque::new(),
            thread: Some(thread),
        })
    }

    pub(crate) fn send(&self, bytes: &[u8]) -> io::Result<()> {
        let out = self.out.as_ref().ok_or(ErrorKind::NotConnected)?;
        // One frame to a packet, as the radio's own program does.
        for frame in bytes.split_inclusive(|b| *b == 0xfd) {
            out.send(frame.to_vec())
                .map_err(|_| gone("the connection to the radio ended"))?;
        }
        Ok(())
    }

    pub(crate) fn byte(&mut self, deadline: Instant) -> io::Result<u8> {
        loop {
            if let Some(byte) = self.read.pop_front() {
                return Ok(byte);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            match self.bytes.recv_timeout(left) {
                Ok(bytes) => self.read.extend(bytes),
                Err(RecvTimeoutError::Timeout) => return Err(ErrorKind::TimedOut.into()),
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(gone("the connection to the radio ended"))
                }
            }
        }
    }

    pub(crate) fn drain(&mut self) {
        self.read.clear();
        while self.bytes.try_recv().is_ok() {}
    }
}

impl Drop for Network {
    fn drop(&mut self) {
        self.out = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
