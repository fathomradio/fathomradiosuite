//! The socket that decoder programs send to: one address of this computer, or a
//! group that several programs on this computer hear.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};

use fathom_ipc::wsjtx;
use socket2::{Domain, Protocol, Socket, Type};

/// Bind `addr`, a loopback address or a group. A group is joined on the
/// loopback network only, so nothing from another computer arrives, and other
/// programs may listen beside the station.
pub(crate) fn bind(addr: SocketAddr) -> io::Result<UdpSocket> {
    let IpAddr::V4(group) = addr.ip() else {
        return wsjtx::bind(addr);
    };
    if !group.is_multicast() {
        return wsjtx::bind(addr);
    }
    if !stays_here(group) || addr.port() == 0 {
        let text = format!(
            "{addr} is not a group for one network. Those begin with 224.0.0 or 239, and need the port"
        );
        return Err(io::Error::new(io::ErrorKind::InvalidInput, text));
    }
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    #[cfg(all(unix, not(any(target_os = "solaris", target_os = "illumos"))))]
    socket.set_reuse_port(true)?;
    // Bound to the group, a socket hears nothing else. Windows cannot do that.
    let at = if cfg!(unix) {
        group
    } else {
        Ipv4Addr::LOCALHOST
    };
    socket.bind(&SocketAddrV4::new(at, addr.port()).into())?;
    socket.join_multicast_v4(&group, &Ipv4Addr::LOCALHOST)?;
    Ok(socket.into())
}

/// The groups that no router passes on: those of one network, and those for
/// private use.
fn stays_here(group: Ipv4Addr) -> bool {
    let [a, b, c, _] = group.octets();
    a == 239 || (a, b, c) == (224, 0, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_computer_and_groups_of_one_network_are_taken() {
        for no in [
            "192.168.1.5:2237",
            "0.0.0.0:2237",
            "224.0.1.1:2237",
            "232.1.1.1:2237",
            "239.255.0.1:0",
            "[ff02::1]:2237",
        ] {
            assert!(bind(no.parse().unwrap()).is_err(), "{no}");
        }
        assert!(bind("127.0.0.1:0".parse().unwrap()).is_ok());
    }
}
