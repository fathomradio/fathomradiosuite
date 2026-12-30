// SPDX-License-Identifier: GPL-2.0-or-later

//! Copies of what decoder programs say, for a clock, a dashboard or another
//! station.
//!
//! Only what a decoder reports goes on. A request to a decoder does not: a
//! Reply can make the program that gets it transmit. Contacts do not either,
//! because the logger is the one that passes contacts on, and only when its
//! operator turned that on. Nothing that a destination answers is read.

use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use fathom_ipc::wsjtx::WsjtxMessage;
use fathom_ipc::ForwardReport;

/// The same datagram within this long has come back, or was sent twice.
const SAME_WITHIN: Duration = Duration::from_secs(2);
/// Datagrams remembered for that.
const REMEMBERED: usize = 1_024;
/// Look a host up again after this long, as its address may have changed.
const LOOK_AGAIN: Duration = Duration::from_secs(60);
/// Most destinations.
pub const MOST: usize = 8;

/// Where to send copies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForwardTo {
    /// What the panel calls it.
    pub name: String,
    pub place: Place,
}

/// An address, or the name of a computer that has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Addr(SocketAddr),
    Host { host: String, port: u16 },
}

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Addr(addr) => addr.fmt(f),
            Self::Host { host, port } => write!(f, "{host}:{port}"),
        }
    }
}

impl Place {
    fn parse(text: &str) -> Option<Self> {
        if let Ok(addr) = text.parse() {
            return Some(Self::Addr(addr));
        }
        let (host, port) = text.rsplit_once(':')?;
        let port = port.parse().ok().filter(|port| *port != 0)?;
        // A name, and never a mistyped address.
        let ok = host.len() <= 253
            && host.contains(|c: char| c.is_ascii_alphabetic())
            && host.split('.').all(|part| {
                (1..=63).contains(&part.len())
                    && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            });
        ok.then(|| Self::Host {
            host: host.into(),
            port,
        })
    }
}

impl ForwardTo {
    /// `ADDR:PORT` or `NAME=ADDR:PORT`. The address can be the name of a computer.
    ///
    /// # Errors
    ///
    /// It is not an address on this computer or a private network.
    pub fn parse(text: &str) -> Result<Self, String> {
        let (name, addr) = text.split_once('=').unwrap_or(("", text));
        let place = Place::parse(addr).ok_or_else(|| {
            format!("{addr} is not an address and port, such as 192.168.1.30:2237 or clock:2237")
        })?;
        if let Place::Addr(addr) = place {
            if !near(addr.ip()) || addr.port() == 0 {
                return Err(far(addr));
            }
        }
        let name = if name.trim().is_empty() {
            place.to_string()
        } else {
            name.trim().chars().take(40).collect()
        };
        Ok(Self { name, place })
    }
}

/// This computer or a private network. Never the internet, and never a group
/// or everybody.
fn near(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local(),
    }
}

fn far(addr: impl std::fmt::Display) -> String {
    format!("{addr} is not on this computer or a private network, so nothing is sent there")
}

/// Where a host is, when copies may go there.
fn choose(
    host: &str,
    found: io::Result<Vec<SocketAddr>>,
    own: SocketAddr,
) -> Result<SocketAddr, String> {
    let found = found.map_err(|_| format!("{host} was not found on the network"))?;
    let addr = found
        .iter()
        .filter(|addr| near(addr.ip()))
        // Few displays listen on the newer kind as well.
        .min_by_key(|addr| addr.is_ipv6())
        .ok_or_else(|| far(host))?;
    if is_own(*addr, own) {
        return Err(format!("{addr} is where the station itself listens"));
    }
    Ok(*addr)
}

fn is_own(addr: SocketAddr, own: SocketAddr) -> bool {
    addr.port() == own.port() && addr.ip().is_loopback()
}

/// The last answer about a host.
#[derive(Default)]
struct Lookup {
    /// An answer that is on its way. Asking can take seconds, so it is not
    /// done where the station works.
    coming: Option<Receiver<io::Result<Vec<SocketAddr>>>>,
    asked: Option<Instant>,
}

struct Destination {
    to: ForwardTo,
    /// Where that is, once known.
    addr: Option<SocketAddr>,
    lookup: Lookup,
    /// Opened for the first copy, as the network may come up later. It is not
    /// the socket that decoders send to, so an answer has no way in.
    socket: Option<UdpSocket>,
    sent: u64,
    last: Option<Instant>,
    problem: Option<String>,
}

impl Destination {
    /// Learn where a host is, now and then. Nothing here waits.
    fn look(&mut self, own: SocketAddr, now: Instant) {
        let Place::Host { host, port } = &self.to.place else {
            return;
        };
        if let Some(coming) = &self.lookup.coming {
            let found = match coming.try_recv() {
                Ok(found) => found,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err(ErrorKind::Other.into()),
            };
            self.lookup.coming = None;
            match choose(host, found, own) {
                Ok(addr) if self.addr == Some(addr) => {}
                Ok(addr) => {
                    self.addr = Some(addr);
                    self.socket = None;
                    self.problem = None;
                }
                Err(problem) => {
                    self.addr = None;
                    self.socket = None;
                    self.problem = Some(problem);
                }
            }
        }
        let due = |at: Instant| now.saturating_duration_since(at) >= LOOK_AGAIN;
        if self.lookup.asked.is_none_or(due) {
            self.lookup.asked = Some(now);
            let (tell, coming) = channel();
            let ask = (host.clone(), *port);
            let started = std::thread::Builder::new()
                .name("fathom-lookup".into())
                .spawn(move || {
                    let _ = tell.send(ask.to_socket_addrs().map(Iterator::collect));
                });
            self.lookup.coming = started.is_ok().then_some(coming);
        }
    }

    /// False when this computer or the other one said that nothing took the
    /// copy before this one.
    fn send(&mut self, addr: SocketAddr, bytes: &[u8]) -> io::Result<bool> {
        let socket = match &self.socket {
            Some(socket) => socket,
            None => {
                let any: IpAddr = if addr.is_ipv6() {
                    Ipv6Addr::UNSPECIFIED.into()
                } else {
                    Ipv4Addr::UNSPECIFIED.into()
                };
                let socket = UdpSocket::bind((any, 0))?;
                socket.set_nonblocking(true)?;
                socket.connect(addr)?;
                self.socket.insert(socket)
            }
        };
        match socket.send(bytes) {
            // This one was not sent for it, so send it now.
            Err(e) if e.kind() == ErrorKind::ConnectionRefused => socket.send(bytes).map(|_| false),
            other => other.map(|_| true),
        }
    }
}

pub(crate) struct Forwarder {
    destinations: Vec<Destination>,
    recent: VecDeque<(u64, Instant)>,
    own: SocketAddr,
}

impl Forwarder {
    /// `own` is where the station listens for decoders.
    pub(crate) fn new(to: &[ForwardTo], own: Option<SocketAddr>) -> io::Result<Self> {
        let refuse = |text: String| Err(io::Error::new(ErrorKind::InvalidInput, text));
        let Some(own) = own.or_else(|| to.is_empty().then(|| SocketAddr::from(([0; 4], 0)))) else {
            return refuse("there is nothing to pass on without --wsjtx-udp".into());
        };
        if to.len() > MOST {
            return refuse(format!("at most {MOST} destinations"));
        }
        for (n, one) in to.iter().enumerate() {
            if matches!(one.place, Place::Addr(addr) if is_own(addr, own)) {
                return refuse(format!("{} is where the station itself listens", one.place));
            }
            if to[..n].iter().any(|other| other.place == one.place) {
                return refuse(format!("{} is there twice", one.place));
            }
        }
        Ok(Self {
            destinations: to
                .iter()
                .map(|to| Destination {
                    to: to.clone(),
                    addr: match to.place {
                        Place::Addr(addr) => Some(addr),
                        Place::Host { .. } => None,
                    },
                    lookup: Lookup::default(),
                    socket: None,
                    sent: 0,
                    last: None,
                    problem: None,
                })
                .collect(),
            recent: VecDeque::new(),
            own,
        })
    }

    /// Look after the destinations that are given by name.
    pub(crate) fn poll(&mut self, now: Instant) {
        for one in &mut self.destinations {
            one.look(self.own, now);
        }
    }

    /// Pass `bytes` on as they came, when they are a decoder's report that was
    /// not passed on just now.
    pub(crate) fn pass(&mut self, bytes: &[u8], message: &WsjtxMessage, now: Instant) {
        if self.destinations.is_empty() || !is_report(message) || self.came_back(bytes, now) {
            return;
        }
        for one in &mut self.destinations {
            let Some(addr) = one.addr else {
                continue;
            };
            match one.send(addr, bytes) {
                Ok(heard) => {
                    one.sent += 1;
                    one.last = Some(now);
                    one.problem = (!heard).then(|| "nothing listens there".into());
                }
                Err(e) => {
                    one.problem = Some(e.to_string());
                    one.socket = None;
                }
            }
        }
    }

    /// Two stations that send to each other would otherwise never stop.
    fn came_back(&mut self, bytes: &[u8], now: Instant) -> bool {
        while self.recent.len() >= REMEMBERED
            || self
                .recent
                .front()
                .is_some_and(|(_, at)| now.saturating_duration_since(*at) >= SAME_WITHIN)
        {
            self.recent.pop_front();
        }
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        let mark = hasher.finish();
        let known = self.recent.iter().any(|(seen, _)| *seen == mark);
        if !known {
            self.recent.push_back((mark, now));
        }
        known
    }

    pub(crate) fn report(&self, now: Instant) -> Vec<ForwardReport> {
        self.destinations
            .iter()
            .map(|one| ForwardReport {
                name: one.to.name.clone(),
                addr: one.to.place.to_string(),
                sent: one.sent,
                last_ms: one.last.map(|at| {
                    u64::try_from(now.saturating_duration_since(at).as_millis()).unwrap_or(u64::MAX)
                }),
                problem: one.problem.clone(),
            })
            .collect()
    }
}

/// What a decoder says about itself and what it heard.
fn is_report(message: &WsjtxMessage) -> bool {
    matches!(
        message,
        WsjtxMessage::Heartbeat(_)
            | WsjtxMessage::Status(_)
            | WsjtxMessage::Decode(_)
            | WsjtxMessage::WsprDecode(_)
            | WsjtxMessage::Clear(_)
            | WsjtxMessage::Close { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_destination_is_near_and_has_a_name() {
        let to = ForwardTo::parse("Shack clock=192.168.1.30:2237").unwrap();
        assert_eq!(to.name, "Shack clock");
        assert_eq!(to.place.to_string(), "192.168.1.30:2237");
        let to = ForwardTo::parse("clock.local:2237").unwrap();
        assert_eq!(to.name, "clock.local:2237");
        assert_eq!(
            ForwardTo::parse("127.0.0.1:2240").unwrap().name,
            "127.0.0.1:2240"
        );
        assert!(ForwardTo::parse("[fd00::5]:2240").is_ok());
        for bad in [
            "8.8.8.8:2237",
            "224.0.0.1:2237",
            "255.255.255.255:2237",
            "0.0.0.0:2237",
            "[2001:db8::1]:2237",
            "192.168.1.30:0",
            "192.168.1.30",
            "clock.local",
            "clock.local:0",
            "192.168.1.300:2237",
            "http://clock:2237",
            ":2237",
        ] {
            assert!(ForwardTo::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_name_is_looked_up_and_only_a_near_address_counts() {
        let own = "127.0.0.1:2237".parse().unwrap();
        let addrs = |all: &[&str]| Ok(all.iter().map(|a| a.parse().unwrap()).collect());
        assert_eq!(
            choose(
                "clock",
                addrs(&["8.8.8.8:2240", "[fd00::5]:2240", "10.0.0.5:2240"]),
                own
            ),
            Ok("10.0.0.5:2240".parse().unwrap())
        );
        assert!(choose("clock", addrs(&["8.8.8.8:2240"]), own).is_err());
        assert!(choose("clock", addrs(&["127.0.0.1:2237"]), own).is_err());
        assert!(choose("clock", addrs(&[]), own).is_err());
        assert!(choose("clock", Err(ErrorKind::Other.into()), own).is_err());

        let clock = UdpSocket::bind("127.0.0.1:0").unwrap();
        clock
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let port = clock.local_addr().unwrap().port();
        let to = [ForwardTo::parse(&format!("Clock=localhost:{port}")).unwrap()];
        let mut forwarder = Forwarder::new(&to, Some(own)).unwrap();
        let now = Instant::now();
        while forwarder.destinations[0].addr.is_none() {
            assert!(now.elapsed() < Duration::from_secs(10));
            forwarder.poll(now);
            std::thread::sleep(Duration::from_millis(5));
        }
        let message = WsjtxMessage::Close { id: "one".into() };
        let bytes = fathom_ipc::wsjtx::encode(&message);
        forwarder.pass(&bytes, &message, now);
        let mut buf = [0; 100];
        assert_eq!(clock.recv(&mut buf).unwrap(), bytes.len());
        // Asked once a minute, and not each time.
        forwarder.poll(now + Duration::from_secs(1));
        assert!(forwarder.destinations[0].lookup.coming.is_none());
        forwarder.poll(now + LOOK_AGAIN);
        assert!(forwarder.destinations[0].lookup.coming.is_some());
    }

    #[test]
    fn it_does_not_send_to_itself_or_twice() {
        let to = |text: &str| ForwardTo::parse(text).unwrap();
        let own = "127.0.0.1:2237".parse().ok();
        assert!(Forwarder::new(&[to("127.0.0.1:2237")], own).is_err());
        assert!(Forwarder::new(&[to("127.0.0.1:2238"); 1], None).is_err());
        assert!(Forwarder::new(&[to("a=127.0.0.1:2238"), to("b=127.0.0.1:2238")], own).is_err());
        assert!(Forwarder::new(&[to("192.168.1.30:2237")], own).is_ok());
        assert!(Forwarder::new(&[], None).is_ok());
    }

    #[test]
    fn the_same_datagram_goes_on_once_in_a_while() {
        let to = [ForwardTo::parse("127.0.0.1:9").unwrap()];
        let mut forwarder = Forwarder::new(&to, "127.0.0.1:2237".parse().ok()).unwrap();
        let t = Instant::now();
        assert!(!forwarder.came_back(b"one", t));
        assert!(forwarder.came_back(b"one", t + Duration::from_secs(1)));
        assert!(!forwarder.came_back(b"two", t));
        assert!(!forwarder.came_back(b"one", t + SAME_WITHIN));
        for n in 0..5_000u32 {
            forwarder.came_back(&n.to_le_bytes(), t + SAME_WITHIN);
        }
        assert!(forwarder.recent.len() <= REMEMBERED);
    }

    #[test]
    fn a_destination_that_is_gone_is_named_and_comes_back() {
        let clock = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = clock.local_addr().unwrap();
        drop(clock);
        let to = [ForwardTo::parse(&addr.to_string()).unwrap()];
        let mut forwarder = Forwarder::new(&to, "127.0.0.1:2237".parse().ok()).unwrap();
        let now = Instant::now();
        let mut pass = |id: &str| {
            let message = WsjtxMessage::Close { id: id.into() };
            forwarder.pass(&fathom_ipc::wsjtx::encode(&message), &message, now);
            // The answer that nobody is there takes a moment.
            std::thread::sleep(Duration::from_millis(20));
            forwarder.report(now).remove(0)
        };
        assert_eq!(pass("one").problem, None);
        assert_eq!(
            pass("two").problem.as_deref(),
            Some("nothing listens there")
        );
        let clock = UdpSocket::bind(addr).unwrap();
        clock.set_nonblocking(true).unwrap();
        // The first after it came back still tells about the one before.
        pass("three");
        let report = pass("four");
        assert_eq!((report.problem, report.sent), (None, 4));
        let mut buf = [0; 100];
        let got = std::iter::from_fn(|| clock.recv(&mut buf).ok()).count();
        assert_eq!(got, 2);
    }
}
