// SPDX-License-Identifier: MIT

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
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use fathom_ipc::wsjtx::WsjtxMessage;
use fathom_ipc::ForwardReport;

/// The same datagram within this long has come back, or was sent twice.
const SAME_WITHIN: Duration = Duration::from_secs(2);
/// Datagrams remembered for that.
const REMEMBERED: usize = 1_024;
/// Most destinations.
pub const MOST: usize = 8;

/// Where to send copies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForwardTo {
    /// What the panel calls it.
    pub name: String,
    pub addr: SocketAddr,
}

impl ForwardTo {
    /// `ADDR:PORT` or `NAME=ADDR:PORT`.
    ///
    /// # Errors
    ///
    /// It is not an address on this computer or a private network.
    pub fn parse(text: &str) -> Result<Self, String> {
        let (name, addr) = text.split_once('=').unwrap_or(("", text));
        let addr: SocketAddr = addr
            .parse()
            .map_err(|_| format!("{addr} is not an address and port, such as 192.168.1.30:2237"))?;
        if !near(addr.ip()) || addr.port() == 0 {
            return Err(format!(
                "{addr} is not on this computer or a private network, so nothing is sent there"
            ));
        }
        let name = if name.trim().is_empty() {
            addr.to_string()
        } else {
            name.trim().chars().take(40).collect()
        };
        Ok(Self { name, addr })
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

struct Destination {
    to: ForwardTo,
    /// Opened for the first copy, as the network may come up later. It is not
    /// the socket that decoders send to, so an answer has no way in.
    socket: Option<UdpSocket>,
    sent: u64,
    last: Option<Instant>,
    problem: Option<String>,
}

impl Destination {
    /// False when this computer or the other one said that nothing took the
    /// copy before this one.
    fn send(&mut self, bytes: &[u8]) -> io::Result<bool> {
        let socket = match &self.socket {
            Some(socket) => socket,
            None => {
                let any: IpAddr = if self.to.addr.is_ipv6() {
                    Ipv6Addr::UNSPECIFIED.into()
                } else {
                    Ipv4Addr::UNSPECIFIED.into()
                };
                let socket = UdpSocket::bind((any, 0))?;
                socket.set_nonblocking(true)?;
                socket.connect(self.to.addr)?;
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
            if one.addr.port() == own.port() && one.addr.ip().is_loopback() {
                return refuse(format!("{} is where the station itself listens", one.addr));
            }
            if to[..n].iter().any(|other| other.addr == one.addr) {
                return refuse(format!("{} is there twice", one.addr));
            }
        }
        Ok(Self {
            destinations: to
                .iter()
                .map(|to| Destination {
                    to: to.clone(),
                    socket: None,
                    sent: 0,
                    last: None,
                    problem: None,
                })
                .collect(),
            recent: VecDeque::new(),
        })
    }

    /// Pass `bytes` on as they came, when they are a decoder's report that was
    /// not passed on just now.
    pub(crate) fn pass(&mut self, bytes: &[u8], message: &WsjtxMessage, now: Instant) {
        if self.destinations.is_empty() || !is_report(message) || self.came_back(bytes, now) {
            return;
        }
        for one in &mut self.destinations {
            match one.send(bytes) {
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
                addr: one.to.addr.to_string(),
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
        assert_eq!((to.name.as_str(), to.addr.port()), ("Shack clock", 2237));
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
            "clock.example:2237",
        ] {
            assert!(ForwardTo::parse(bad).is_err(), "{bad}");
        }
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
