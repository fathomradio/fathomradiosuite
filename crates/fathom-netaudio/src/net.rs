// SPDX-License-Identifier: MIT

//! Which addresses may be used, and the sockets for them.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::Duration;

use socket2::{Domain, Protocol, SockRef, Socket, Type};

/// This computer or a private network, and never the internet.
#[must_use]
pub fn near(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        // Shared address space, which private network tools use.
        || (a == 100 && (64..128).contains(&b))
}

/// A multicast group that stays within a site: RFC 2365.
#[must_use]
pub fn near_group(ip: Ipv4Addr) -> bool {
    ip.octets()[0] == 239
}

/// An address of one computer that may be the other end or this one.
pub fn one(ip: Ipv4Addr) -> Result<Ipv4Addr, String> {
    if ip.is_unspecified() {
        return Err(format!("{ip} means every network; name one address"));
    }
    if near(ip) {
        Ok(ip)
    } else {
        Err(format!("{ip} is not on this computer or a private network"))
    }
}

/// Where audio may be sent: one computer or a group.
pub fn target(ip: Ipv4Addr) -> Result<Ipv4Addr, String> {
    if ip.is_multicast() {
        return if near_group(ip) {
            Ok(ip)
        } else {
            Err(format!(
                "{ip} is not a group for private use; those begin with 239"
            ))
        };
    }
    one(ip)
}

/// Hear what comes to `own`, or to `group` on the network of `own`. A `shared`
/// port can be used by other programs at the same time.
pub fn listen(
    own: Ipv4Addr,
    port: u16,
    groups: &[Ipv4Addr],
    shared: bool,
) -> io::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    if shared {
        socket.set_reuse_address(true)?;
        #[cfg(all(unix, not(any(target_os = "solaris", target_os = "illumos"))))]
        socket.set_reuse_port(true)?;
    }
    // Bound to the group, a socket hears nothing else. Windows cannot do that,
    // and two groups need the wide address too; what else arrives is dropped by
    // the sender's address.
    let at = match groups {
        [] => own,
        [group] if cfg!(unix) => *group,
        _ => Ipv4Addr::UNSPECIFIED,
    };
    socket.bind(&SocketAddr::from((at, port)).into())?;
    for group in groups {
        socket.join_multicast_v4(group, &own)?;
    }
    Ok(socket.into())
}

/// Send from `own`. A group is reached on the network of `own` and no router
/// passes it on.
pub fn sender(own: Ipv4Addr) -> io::Result<UdpSocket> {
    let socket = UdpSocket::bind((own, 0))?;
    let r = SockRef::from(&socket);
    r.set_multicast_if_v4(&own)?;
    r.set_multicast_ttl_v4(1)?;
    socket.set_write_timeout(Some(Duration::from_millis(200)))?;
    Ok(socket)
}

/// The next packet and who sent it, or nothing within `wait`.
pub fn receive(
    socket: &UdpSocket,
    buffer: &mut [u8],
    wait: Duration,
) -> io::Result<Option<(usize, SocketAddrV4)>> {
    // Zero would wait forever.
    socket.set_read_timeout(Some(wait.max(Duration::from_millis(1))))?;
    match socket.recv_from(buffer) {
        Ok((n, SocketAddr::V4(from))) => Ok(Some((n, from))),
        Ok(_) => Ok(None),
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

/// `text` as an address and port of the kind that is read.
pub fn place(text: &str) -> Result<SocketAddrV4, String> {
    text.parse::<SocketAddr>()
        .ok()
        .and_then(|addr| match addr.ip() {
            IpAddr::V4(ip) if addr.port() != 0 => Some(SocketAddrV4::new(ip, addr.port())),
            _ => None,
        })
        .ok_or_else(|| format!("`{text}` is not an address and port such as 192.168.1.30:5004"))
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
        ] {
            assert!(one(bad.parse().unwrap()).is_err(), "{bad}");
        }
        assert!(target("239.255.1.2".parse().unwrap()).is_ok());
        for bad in ["224.0.0.1", "233.252.0.1", "8.8.8.8"] {
            assert!(target(bad.parse().unwrap()).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_place_needs_a_port() {
        assert!(place("192.168.1.30:5004").is_ok());
        for bad in [
            "192.168.1.30",
            "192.168.1.30:0",
            "[::1]:5004",
            "receiver:5004",
        ] {
            assert!(place(bad).is_err(), "{bad}");
        }
    }
}
