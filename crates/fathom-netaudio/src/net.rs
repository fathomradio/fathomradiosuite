// SPDX-License-Identifier: GPL-2.0-or-later

//! Which addresses may be used, and the sockets for them.

use std::fmt;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6, UdpSocket};
use std::str::FromStr;
use std::time::Duration;

use socket2::{Domain, Protocol, SockRef, Socket, Type};

/// This computer or a private network, and never the internet.
#[must_use]
pub fn near(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                // Shared address space, which private network tools use.
                || (a == 100 && (64..128).contains(&b))
        }
        // fc00::/7 is RFC 4193, fe80::/10 is RFC 4291.
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

/// A multicast group that stays within a site: RFC 2365 for IPv4. For IPv6 the
/// scope is the fourth digit (RFC 4291, 7346), and 5 is a site.
#[must_use]
pub fn near_group(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.octets()[0] == 239,
        IpAddr::V6(ip) => ip.is_multicast() && (1..=5).contains(&scope(ip)),
    }
}

/// The scope of an IPv6 group.
#[must_use]
pub fn scope(group: Ipv6Addr) -> u8 {
    group.octets()[1] & 0x0F
}

/// An address of one computer that may be the other end or this one.
pub fn one(ip: IpAddr) -> Result<IpAddr, String> {
    if ip.is_unspecified() {
        return Err(format!("{ip} means every network; name one address"));
    }
    if near(ip) {
        Ok(ip)
    } else {
        Err(format!("{ip} is not on this computer or a private network"))
    }
}

/// A group that audio may be sent to or heard from.
pub fn group(ip: IpAddr) -> Result<IpAddr, String> {
    if near_group(ip) {
        Ok(ip)
    } else {
        Err(format!(
            "{ip} is not a group for private use; those begin with 239, or with ff01 to ff05, ff11 to ff15"
        ))
    }
}

/// Where audio may be sent: one computer or a group.
pub fn target(ip: IpAddr) -> Result<IpAddr, String> {
    if ip.is_multicast() {
        group(ip)
    } else {
        one(ip)
    }
}

/// This computer's address on the network to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Own {
    pub ip: IpAddr,
    /// The number of the network interface. Only IPv6 needs it, and only for
    /// groups and link-local addresses. 0 was not given.
    pub network: u32,
}

impl From<Ipv4Addr> for Own {
    fn from(ip: Ipv4Addr) -> Self {
        Self {
            ip: ip.into(),
            network: 0,
        }
    }
}

impl fmt::Display for Own {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.network {
            0 => write!(f, "{}", self.ip),
            n => write!(f, "{}%{n}", self.ip),
        }
    }
}

impl FromStr for Own {
    type Err = String;

    /// `192.168.1.30`, `fd00::30`, `fe80::30%2`, or `fe80::30%eth0` on Linux.
    fn from_str(text: &str) -> Result<Self, String> {
        let bad = || format!("`{text}` is not an address of this computer");
        let (ip, network) = match text.split_once('%') {
            Some((ip, network)) => (ip, Some(network)),
            None => (text, None),
        };
        let ip: IpAddr = ip.parse().map_err(|_| bad())?;
        let network = match network {
            None => 0,
            Some(_) if ip.is_ipv4() => return Err(bad()),
            Some(name) => number_of(name).ok_or_else(|| format!("there is no network `{name}`"))?,
        };
        Ok(Self { ip, network })
    }
}

/// The number of a network interface that is given by number or name.
fn number_of(name: &str) -> Option<u32> {
    if let Ok(n) = name.parse() {
        return Some(n).filter(|n| *n != 0);
    }
    let plain = |c: char| c.is_ascii_alphanumeric() || "_-:.@".contains(c);
    if !cfg!(target_os = "linux") || name.starts_with('.') || !name.chars().all(plain) {
        return None;
    }
    let file = format!("/sys/class/net/{name}/ifindex");
    std::fs::read_to_string(file).ok()?.trim().parse().ok()
}

impl Own {
    /// Whether this address can hear and send there.
    pub fn check(&self, other: Option<IpAddr>) -> Result<(), String> {
        one(self.ip)?;
        let local = |ip: IpAddr| matches!(ip, IpAddr::V6(ip) if ip.is_unicast_link_local());
        let far = other.unwrap_or(self.ip);
        if far.is_ipv4() != self.ip.is_ipv4() {
            return Err(format!(
                "{} cannot reach {far}: one is IPv4 and the other IPv6",
                self.ip
            ));
        }
        let needs = local(self.ip) || local(far) || (far.is_ipv6() && far.is_multicast());
        if needs && self.network == 0 {
            return Err(format!(
                "say which network {} is on, by its number such as {}%2",
                self.ip, self.ip
            ));
        }
        Ok(())
    }

    /// `ip` and `port`, on this network.
    #[must_use]
    pub fn at(&self, ip: IpAddr, port: u16) -> SocketAddr {
        match ip {
            IpAddr::V6(v6) if v6.is_unicast_link_local() || v6.is_multicast() => {
                SocketAddrV6::new(v6, port, 0, self.network).into()
            }
            _ => SocketAddr::new(ip, port),
        }
    }
}

/// Hear what comes to `own`, or to `group` on the network of `own`. A `shared`
/// port can be used by other programs at the same time.
pub fn listen(own: Own, port: u16, groups: &[IpAddr], shared: bool) -> io::Result<UdpSocket> {
    let kind = if own.ip.is_ipv4() {
        Domain::IPV4
    } else {
        Domain::IPV6
    };
    let socket = Socket::new(kind, Type::DGRAM, Some(Protocol::UDP))?;
    if own.ip.is_ipv6() {
        socket.set_only_v6(true)?;
    }
    if shared {
        socket.set_reuse_address(true)?;
        #[cfg(all(unix, not(any(target_os = "solaris", target_os = "illumos"))))]
        socket.set_reuse_port(true)?;
    }
    // Bound to the group, a socket hears nothing else. Windows cannot do that,
    // and two groups need the wide address too; what else arrives is dropped by
    // the sender's address.
    let at = match groups {
        [] => own.ip,
        [group] if cfg!(unix) => *group,
        _ if own.ip.is_ipv4() => Ipv4Addr::UNSPECIFIED.into(),
        _ => Ipv6Addr::UNSPECIFIED.into(),
    };
    socket.bind(&own.at(at, port).into())?;
    for group in groups {
        match (group, own.ip) {
            (IpAddr::V4(group), IpAddr::V4(own)) => socket.join_multicast_v4(group, &own)?,
            (IpAddr::V6(group), IpAddr::V6(_)) => socket.join_multicast_v6(group, own.network)?,
            _ => return Err(io::ErrorKind::InvalidInput.into()),
        }
    }
    Ok(socket.into())
}

/// Send from `own`. A group is reached on the network of `own` and no router
/// passes it on.
pub fn sender(own: Own) -> io::Result<UdpSocket> {
    let socket = UdpSocket::bind(own.at(own.ip, 0))?;
    let r = SockRef::from(&socket);
    match own.ip {
        IpAddr::V4(ip) => {
            r.set_multicast_if_v4(&ip)?;
            r.set_multicast_ttl_v4(1)?;
        }
        IpAddr::V6(_) => {
            // Unicast needs no multicast interface. macOS rejects index zero.
            if own.network != 0 {
                r.set_multicast_if_v6(own.network)?;
            }
            r.set_multicast_hops_v6(1)?;
        }
    }
    socket.set_write_timeout(Some(Duration::from_millis(200)))?;
    Ok(socket)
}

/// The next packet and who sent it, or nothing within `wait`.
pub fn receive(
    socket: &UdpSocket,
    buffer: &mut [u8],
    wait: Duration,
) -> io::Result<Option<(usize, SocketAddr)>> {
    // Zero would wait forever.
    socket.set_read_timeout(Some(wait.max(Duration::from_millis(1))))?;
    match socket.recv_from(buffer) {
        Ok(got) => Ok(Some(got)),
        // Windows reports an answer to something sent earlier this way.
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::WouldBlock
                    | io::ErrorKind::TimedOut
                    | io::ErrorKind::ConnectionReset
                    | io::ErrorKind::Interrupted
            ) =>
        {
            Ok(None)
        }
        Err(err) => Err(err),
    }
}

/// `text` as an address and port: `192.168.1.30:5004` or `[fd00::30]:5004`.
pub fn place(text: &str) -> Result<(Own, u16), String> {
    let bad = || {
        format!("`{text}` is not an address and port such as 192.168.1.30:5004 or [fd00::30]:5004")
    };
    let (ip, port) = text.rsplit_once(':').ok_or_else(bad)?;
    let port = port.parse().ok().filter(|p| *p != 0).ok_or_else(bad)?;
    let own: Own = match ip.strip_prefix('[').and_then(|ip| ip.strip_suffix(']')) {
        Some(ip) => ip.parse()?,
        None => ip
            .parse()
            .ok()
            .filter(|own: &Own| own.ip.is_ipv4())
            .ok_or_else(bad)?,
    };
    Ok((own, port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_near_addresses_are_taken() {
        for good in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.30",
            "169.254.3.4",
            "100.64.0.9",
            "::1",
            "fd12:3456::7",
            "fe80::7",
        ] {
            assert!(one(good.parse().unwrap()).is_ok(), "{good}");
        }
        for bad in [
            "0.0.0.0",
            "8.8.8.8",
            "172.32.0.1",
            "100.128.0.1",
            "239.1.1.1",
            "255.255.255.255",
            "::",
            "2001:db8::1",
            "::ffff:192.168.1.30",
            "ff15::7",
        ] {
            assert!(one(bad.parse().unwrap()).is_err(), "{bad}");
        }
        for good in ["239.255.1.2", "ff12::7", "ff15::7", "ff05::7"] {
            assert!(target(good.parse().unwrap()).is_ok(), "{good}");
        }
        for bad in ["224.0.0.1", "233.252.0.1", "8.8.8.8", "ff18::7", "ff0e::7"] {
            assert!(target(bad.parse().unwrap()).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_place_needs_a_port() {
        assert!(place("192.168.1.30:5004").is_ok());
        let (own, port) = place("[fe80::7%3]:5004").unwrap();
        assert_eq!(
            (own.network, port, own.to_string().as_str()),
            (3, 5004, "fe80::7%3")
        );
        for bad in [
            "192.168.1.30",
            "192.168.1.30:0",
            "::1:5004",
            "[::1]",
            "[fe80::7%0]:5004",
            "[fe80::7%../x]:5004",
            "receiver:5004",
        ] {
            assert!(place(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_network_is_named_where_ipv6_needs_it() {
        let own = |text: &str| text.parse::<Own>().unwrap();
        let ip = |text: &str| text.parse::<IpAddr>().unwrap();
        assert!(own("192.168.1.30").check(Some(ip("239.255.1.2"))).is_ok());
        assert!(own("fd00::30").check(Some(ip("fd00::40"))).is_ok());
        assert!(own("fd00::30").check(Some(ip("ff15::7"))).is_err());
        assert!(own("fd00::30%2").check(Some(ip("ff15::7"))).is_ok());
        assert!(own("fe80::30").check(None).is_err());
        assert!(own("fd00::30").check(Some(ip("192.168.1.40"))).is_err());
        assert!("192.168.1.30%2".parse::<Own>().is_err());
        #[cfg(target_os = "linux")]
        assert_ne!(own("fe80::30%lo").network, 0);
        let at = own("fe80::30%2").at(ip("fe80::40"), 5004);
        assert!(matches!(at, SocketAddr::V6(at) if at.scope_id() == 2));
    }
}
