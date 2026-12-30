// SPDX-License-Identifier: GPL-2.0-or-later

//! Find a Fathom program on the same network, without typing its address.
//!
//! This is Multicast DNS (RFC 6762) with service discovery (RFC 6763), over
//! IPv4, for the one kind of record needed here. [`Announce`] answers
//! questions at one private address while the operator wants it. [`find`] asks
//! once and lists who answered.
//!
//! An answer has an address and a port and nothing else: no callsign, no
//! computer name. Anyone on the network could answer, so what is found is only
//! a suggestion. The operator still compares the certificate's fingerprint
//! before anything is sent.

use std::collections::BTreeSet;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use socket2::{Domain, Protocol, Socket, Type};

use crate::address;

/// Where Multicast DNS questions and answers go.
pub const GROUP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 251), 5353);

const PTR: u16 = 12;
const TXT: u16 = 16;
const SRV: u16 = 33;
const A: u16 = 1;
const ANY: u16 = 255;
const INTERNET: u16 = 1;
/// On an answer: this replaces what others remember.
const FLUSH: u16 = 0x8000;
/// How long others may remember an answer, in seconds.
const TTL: u32 = 120;
/// The same for one that asked from an ordinary port (RFC 6762, 6.7).
const TTL_ONCE: u32 = 10;
/// No packet of ours is near this, and no useful question is either.
const MAX_PACKET: usize = 1_500;
/// Questions or records looked at in one packet.
const MAX_ITEMS: usize = 64;
const MOST_FOUND: usize = 32;
/// Answers in one second, whoever asks.
const MOST_ANSWERS: u32 = 10;

/// What is announced or looked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    /// The station's gateway.
    Station,
    /// A club log that others can join.
    Log,
}

impl Service {
    fn kind(self) -> [&'static str; 3] {
        let name = match self {
            Self::Station => "_fathom-station",
            Self::Log => "_fathom-log",
        };
        [name, "_tcp", "local"]
    }
}

/// Answers questions about one program until dropped.
pub struct Announce {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Announce {
    /// Answer for the program that listens at `addr`.
    ///
    /// # Errors
    ///
    /// `addr` is not a private IPv4 address of this computer, or the network
    /// does not carry Multicast DNS.
    pub fn start(service: Service, addr: SocketAddr) -> io::Result<Self> {
        Self::start_in(service, addr, GROUP)
    }

    /// The same in another group, which tests use.
    ///
    /// # Errors
    ///
    /// See [`Announce::start`].
    pub fn start_in(service: Service, addr: SocketAddr, group: SocketAddrV4) -> io::Result<Self> {
        let own = private_v4(addr)?;
        // Any other program that answers here must keep doing so.
        let socket = socket_on(*own.ip())?;
        socket.set_reuse_address(true)?;
        #[cfg(unix)]
        socket.set_reuse_port(true)?;
        socket.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, group.port()).into())?;
        socket.join_multicast_v4(group.ip(), own.ip())?;
        let socket: UdpSocket = socket.into();
        socket.set_read_timeout(Some(Duration::from_millis(100)))?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let join = thread::Builder::new()
            .name("nearby".into())
            .spawn(move || {
                answer_all(&socket, service, own, group, &stopped);
                // Others need not remember it any longer.
                let _ = socket.send_to(&answer(service, own, None, 0), group);
            })?;
        Ok(Self {
            stop,
            join: Some(join),
        })
    }
}

impl Drop for Announce {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

/// Ask on the network of `own`, an address of this computer, and list who
/// answers within `wait`.
///
/// # Errors
///
/// `own` is not a private IPv4 address of this computer, or nothing can be
/// sent there.
pub fn find(service: Service, own: IpAddr, wait: Duration) -> io::Result<Vec<SocketAddr>> {
    find_in(service, own, wait, GROUP)
}

/// The same in another group, which tests use.
///
/// # Errors
///
/// See [`find`].
pub fn find_in(
    service: Service,
    own: IpAddr,
    wait: Duration,
    group: SocketAddrV4,
) -> io::Result<Vec<SocketAddr>> {
    let own = private_v4(SocketAddr::new(own, 0))?;
    let socket = socket_on(*own.ip())?;
    socket.bind(&own.into())?;
    let socket: UdpSocket = socket.into();
    socket.set_read_timeout(Some(Duration::from_millis(50)))?;
    let ask = question(service);
    let end = Instant::now() + wait;
    // A packet may be lost, so it is asked twice.
    let mut again = Some(Instant::now() + wait / 3);
    socket.send_to(&ask, group)?;
    let mut found = BTreeSet::new();
    let mut buf = [0; MAX_PACKET];
    while Instant::now() < end && found.len() < MOST_FOUND {
        if again.is_some_and(|at| Instant::now() >= at) {
            again = None;
            let _ = socket.send_to(&ask, group);
        }
        if let Ok((len, SocketAddr::V4(from))) = socket.recv_from(&mut buf) {
            // Each program may speak for its own computer only.
            let theirs = read_answer(&buf[..len], service).filter(|a| a.ip() == from.ip());
            if let Some(addr) = theirs.filter(|a| address::problem((*a).into()).is_none()) {
                found.insert(SocketAddr::V4(addr));
            }
        }
    }
    Ok(found.into_iter().collect())
}

fn private_v4(addr: SocketAddr) -> io::Result<SocketAddrV4> {
    let refused = |text: String| io::Error::new(io::ErrorKind::InvalidInput, text);
    if let Some(text) = address::problem(addr) {
        return Err(refused(text));
    }
    match addr {
        SocketAddr::V4(addr) => Ok(addr),
        SocketAddr::V6(_) => Err(refused("finding programs nearby needs IPv4".into())),
    }
}

/// A socket whose packets leave through the network of `own` and go no
/// further than that network.
fn socket_on(own: Ipv4Addr) -> io::Result<Socket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_multicast_if_v4(&own)?;
    socket.set_multicast_ttl_v4(255)?;
    Ok(socket)
}

fn answer_all(
    socket: &UdpSocket,
    service: Service,
    own: SocketAddrV4,
    group: SocketAddrV4,
    stop: &AtomicBool,
) {
    let mut buf = [0; MAX_PACKET];
    let (mut second, mut said) = (Instant::now(), 0);
    while !stop.load(Ordering::SeqCst) {
        let Ok((len, from)) = socket.recv_from(&mut buf) else {
            continue;
        };
        let Some(id) = asks_for(&buf[..len], service) else {
            continue;
        };
        if address::problem(SocketAddr::new(from.ip(), 1)).is_some() {
            continue;
        }
        if second.elapsed() >= Duration::from_secs(1) {
            (second, said) = (Instant::now(), 0);
        }
        said += 1;
        if said > MOST_ANSWERS {
            continue;
        }
        // One that listens for these gets it with everyone else. An ordinary
        // program is answered alone.
        let _ = if from.port() == group.port() {
            socket.send_to(&answer(service, own, None, TTL), group)
        } else {
            socket.send_to(&answer(service, own, Some(id), TTL_ONCE), from)
        };
    }
}

fn put(out: &mut Vec<u8>, value: u16) {
    out.extend(value.to_be_bytes());
}

fn put_name<'a>(out: &mut Vec<u8>, labels: impl IntoIterator<Item = &'a str>) {
    for label in labels {
        // Every label here is short and ours.
        out.push(u8::try_from(label.len()).unwrap_or(0));
        out.extend(label.as_bytes());
    }
    out.push(0);
}

fn put_question(out: &mut Vec<u8>, service: Service) {
    put_name(out, service.kind());
    put(out, PTR);
    put(out, INTERNET);
}

fn question(service: Service) -> Vec<u8> {
    let mut out = Vec::new();
    for word in [0, 0, 1, 0, 0, 0] {
        put(&mut out, word);
    }
    put_question(&mut out, service);
    out
}

/// The program's records. `asked` is the number of a question to repeat.
fn answer(service: Service, own: SocketAddrV4, asked: Option<u16>, ttl: u32) -> Vec<u8> {
    let kind = service.kind();
    let place = own.ip().to_string().replace('.', "-");
    let title = match service {
        Service::Station => "Fathom station",
        Service::Log => "Fathom log",
    };
    let name = format!("{title} {place} {}", own.port());
    let host = format!("fathom-{place}");
    let full = || std::iter::once(name.as_str()).chain(kind);
    // These names are this program's alone. Many share the first.
    let unique = if asked.is_some() {
        INTERNET
    } else {
        INTERNET | FLUSH
    };

    let mut out = Vec::new();
    for word in [
        asked.unwrap_or(0),
        0x8400,
        u16::from(asked.is_some()),
        1,
        0,
        3,
    ] {
        put(&mut out, word);
    }
    if asked.is_some() {
        put_question(&mut out, service);
    }
    let mut record = |labels: Vec<&str>, kind: u16, class: u16, data: &[u8]| {
        put_name(&mut out, labels);
        put(&mut out, kind);
        put(&mut out, class);
        out.extend(ttl.to_be_bytes());
        put(&mut out, u16::try_from(data.len()).unwrap_or(0));
        out.extend(data);
    };
    let mut points = Vec::new();
    put_name(&mut points, full());
    record(kind.to_vec(), PTR, INTERNET, &points);
    let mut place = Vec::new();
    for word in [0, 0, own.port()] {
        put(&mut place, word);
    }
    put_name(&mut place, [host.as_str(), "local"]);
    record(full().collect(), SRV, unique, &place);
    record(full().collect(), TXT, unique, &[0]);
    record(vec![&host, "local"], A, unique, &own.ip().octets());
    out
}

/// Reads a packet without trusting any length in it.
struct Reader<'a> {
    all: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let found = self.all.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(found)
    }

    fn word(&mut self) -> Option<u16> {
        let b = self.bytes(2)?;
        Some(u16::from_be_bytes([b[0], b[1]]))
    }

    /// A name in lower case, its labels joined by dots.
    fn name(&mut self) -> Option<String> {
        let mut name = String::new();
        let mut at = self.at;
        let mut after = None;
        // Each jump goes back, so the name ends.
        loop {
            let len = usize::from(*self.all.get(at)?);
            match len {
                0 => {
                    self.at = after.unwrap_or(at + 1);
                    return Some(name);
                }
                1..=63 => {
                    let label = self.all.get(at + 1..at + 1 + len)?;
                    if name.len() + len > 255 {
                        return None;
                    }
                    if !name.is_empty() {
                        name.push('.');
                    }
                    name.push_str(&String::from_utf8_lossy(label).to_lowercase());
                    at += 1 + len;
                }
                192.. => {
                    let to = (len & 63) << 8 | usize::from(*self.all.get(at + 1)?);
                    if to >= at {
                        return None;
                    }
                    after.get_or_insert(at + 2);
                    at = to;
                }
                _ => return None,
            }
        }
    }
}

/// The number of a question about `service`, when the packet has one.
fn asks_for(packet: &[u8], service: Service) -> Option<u16> {
    let mut r = Reader { all: packet, at: 0 };
    let id = r.word()?;
    // Bit 15 marks an answer.
    if r.word()? & 0x8000 != 0 {
        return None;
    }
    let count = usize::from(r.word()?);
    r.bytes(6)?;
    let wanted = service.kind().join(".");
    for _ in 0..count.min(MAX_ITEMS) {
        let name = r.name()?;
        let kind = r.word()?;
        // The top bit asks for an answer to that program alone.
        let class = r.word()? & !FLUSH;
        if name == wanted && [PTR, ANY].contains(&kind) && [INTERNET, ANY].contains(&class) {
            return Some(id);
        }
    }
    None
}

/// Where the first program of `service` in an answer listens.
fn read_answer(packet: &[u8], service: Service) -> Option<SocketAddrV4> {
    let mut r = Reader { all: packet, at: 0 };
    r.word()?;
    if r.word()? & 0x8000 == 0 {
        return None;
    }
    let questions = usize::from(r.word()?);
    let records = (0..3).try_fold(0, |sum, _| Some(sum + usize::from(r.word()?)))?;
    for _ in 0..questions.min(MAX_ITEMS) {
        r.name()?;
        r.bytes(4)?;
    }
    let ending = format!(".{}", service.kind().join("."));
    let (mut port, mut hosts) = (None, Vec::new());
    for _ in 0..records.min(MAX_ITEMS) {
        let name = r.name()?;
        let kind = r.word()?;
        r.word()?;
        let ttl = r.bytes(4)?;
        let len = usize::from(r.word()?);
        let end = r.at + len;
        match kind {
            // No time left means it has gone.
            SRV if name.ends_with(&ending) && ttl != [0; 4] && port.is_none() => {
                r.bytes(4)?;
                let number = r.word()?;
                port = Some((number, r.name()?));
            }
            A if len == 4 => {
                let b = r.bytes(4)?;
                hosts.push((name, Ipv4Addr::new(b[0], b[1], b[2], b[3])));
            }
            _ => {}
        }
        if end > packet.len() {
            return None;
        }
        r.at = end;
    }
    let (port, host) = port.filter(|(port, _)| *port > 0)?;
    let (_, ip) = hosts.into_iter().find(|(name, _)| *name == host)?;
    Some(SocketAddrV4::new(ip, port))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 20), 7320);

    #[test]
    fn a_question_and_its_answer_read_back() {
        let ask = question(Service::Station);
        assert_eq!(asks_for(&ask, Service::Station), Some(0));
        assert_eq!(asks_for(&ask, Service::Log), None);
        for asked in [None, Some(7)] {
            let said = answer(Service::Station, OWN, asked, TTL);
            assert_eq!(read_answer(&said, Service::Station), Some(OWN));
            assert_eq!(read_answer(&said, Service::Log), None);
            // An answer is not a question, and a question no answer.
            assert_eq!(asks_for(&said, Service::Station), None);
        }
        assert_eq!(read_answer(&ask, Service::Station), None);
        // One that left is not offered.
        let bye = answer(Service::Station, OWN, None, 0);
        assert_eq!(read_answer(&bye, Service::Station), None);
    }

    #[test]
    fn the_bytes_are_those_of_the_standard() {
        let ask = question(Service::Log);
        let mut want = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        want.extend(b"\x0b_fathom-log\x04_tcp\x05local\x00\x00\x0c\x00\x01");
        assert_eq!(ask, want);
        // Another program may shorten a name by pointing back to one.
        let mut short = answer(Service::Log, OWN, Some(1), 9);
        let long = b"\x0b_fathom-log\x04_tcp\x05local\x00";
        let at = (13..short.len())
            .find(|&i| short[i..].starts_with(long))
            .unwrap();
        short.splice(at..at + long.len(), [0xc0, 12]);
        assert_eq!(read_answer(&short, Service::Log), Some(OWN));
    }

    #[test]
    fn a_damaged_packet_is_no_answer_and_never_panics() {
        let whole = answer(Service::Station, OWN, Some(1), TTL);
        for cut in 0..whole.len() {
            assert_eq!(read_answer(&whole[..cut], Service::Station), None, "{cut}");
        }
        let mut seed = 1_u32;
        for _ in 0..20_000 {
            let mut bad = whole.clone();
            for _ in 0..3 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = (seed >> 8) as usize % bad.len();
                bad[at] = (seed >> 24) as u8;
            }
            let _ = read_answer(&bad, Service::Station);
            let _ = asks_for(&bad, Service::Station);
        }
        // A name that points at itself.
        let mut turn = question(Service::Station);
        turn.splice(12.., [0xc0, 12, 0, 12, 0, 1]);
        assert_eq!(asks_for(&turn, Service::Station), None);
    }

    #[test]
    fn a_program_is_found_while_it_wants_to_be() {
        // Loopback with a port of its own, so nothing leaves this computer.
        let port = UdpSocket::bind("127.0.0.1:0")
            .and_then(|s| s.local_addr())
            .unwrap()
            .port();
        let group = SocketAddrV4::new(*GROUP.ip(), port);
        let here = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let look = |service| find_in(service, here, Duration::from_millis(400), group).unwrap();
        let station: SocketAddr = "127.0.0.1:7320".parse().unwrap();
        let log: SocketAddr = "127.0.0.1:7330".parse().unwrap();
        assert_eq!(look(Service::Station), []);
        let first = Announce::start_in(Service::Station, station, group).unwrap();
        // Two programs on one computer both answer.
        let second = Announce::start_in(Service::Log, log, group).unwrap();
        assert_eq!(look(Service::Station), [station]);
        assert_eq!(look(Service::Log), [log]);
        drop(first);
        assert_eq!(look(Service::Station), []);
        drop(second);
        for bad in ["0.0.0.0:7320", "8.8.8.8:7320", "[fd00::1]:7320"] {
            assert!(Announce::start_in(Service::Log, bad.parse().unwrap(), group).is_err());
        }
    }
}
