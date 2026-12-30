// SPDX-License-Identifier: GPL-2.0-or-later

//! Which addresses a listener for paired devices may use.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};

/// Why `addr` cannot be used, or nothing when it can.
///
/// Private ranges and this computer itself are allowed. A wildcard would
/// follow the computer to any network, and a public address would be on the
/// internet.
#[must_use]
pub fn problem(addr: SocketAddr) -> Option<String> {
    let ip = addr.ip().to_canonical();
    if ip.is_unspecified() {
        return Some(format!(
            "{addr} means every network; name one address of this computer"
        ));
    }
    let private = match ip {
        IpAddr::V4(ip) => private_v4(ip),
        IpAddr::V6(ip) => private_v6(ip),
    };
    (!private).then(|| format!("{addr} is not a private address"))
}

fn private_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        // Shared address space, which private network tools use.
        || (a == 100 && (64..128).contains(&b))
}

/// A link-local IPv6 address is left out: a browser cannot open one.
fn private_v6(ip: Ipv6Addr) -> bool {
    ip.is_loopback() || ip.octets()[0] & 0xfe == 0xfc
}

/// Whether this computer has `ip` now. The system only binds its own.
#[must_use]
pub fn present(ip: IpAddr) -> bool {
    UdpSocket::bind((ip, 0)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_private_addresses_are_allowed() {
        for ok in [
            "10.1.2.3:7320",
            "172.16.0.1:7320",
            "172.31.255.1:7320",
            "192.168.1.20:7320",
            "100.64.0.1:7320",
            "100.127.0.1:7320",
            "169.254.7.7:7320",
            "127.0.0.1:7320",
            "[fd00::1]:7320",
            "[::1]:7320",
        ] {
            assert_eq!(problem(ok.parse().unwrap()), None, "{ok}");
        }
        for bad in [
            "0.0.0.0:7320",
            "[::]:7320",
            "[::ffff:0.0.0.0]:7320",
            "[::ffff:203.0.113.5]:7320",
            "203.0.113.5:7320",
            "172.32.0.1:7320",
            "100.128.0.1:7320",
            "192.169.0.1:7320",
            "224.0.0.1:7320",
            "[2001:db8::1]:7320",
            "[fe80::1]:7320",
        ] {
            assert!(problem(bad.parse().unwrap()).is_some(), "{bad}");
        }
    }

    #[test]
    fn an_address_of_another_computer_is_not_present() {
        assert!(present("127.0.0.1".parse().unwrap()));
        assert!(!present("203.0.113.77".parse().unwrap()));
    }
}
