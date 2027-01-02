// SPDX-License-Identifier: GPL-2.0-or-later

//! One line of text for a radio link, for settings files and the command line.
//!
//! * `rigctld:127.0.0.1:4532`: a NET rigctl server.
//! * `kenwood:127.0.0.1:5001`: Kenwood CAT on a TCP port.
//! * `kenwood:/dev/ttyUSB0,9600` or `kenwood:COM3,38400`: Kenwood CAT on a
//!   serial port. The baud rate defaults to 9600.
//! * `xmlrpc:127.0.0.1:12345`: an XML-RPC CAT server. `flrig:` is the same.
//! * `hamlib:1`, `hamlib:3073@/dev/ttyUSB0,115200` or
//!   `hamlib:2036@127.0.0.1:7809`: the dynamically loaded Hamlib, with a
//!   model number, then an optional device and baud rate.
//! * `none` or an empty line: no radio.
//!
//! Every network host must be loopback: a literal loopback address or
//! `localhost`. A link to any other host is refused, so CAT stays on this
//! machine. A remote radio is reached through a local `rigctld` or tunnel.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use crate::rigctld::is_network_device;
use crate::{Backend, HamlibOptions};

/// Kenwood serial speed when the link names none.
pub const DEFAULT_KENWOOD_BAUD: u32 = 9600;

/// Parse a link string into a [`Backend`].
///
/// # Errors
///
/// The text has no known prefix, a number does not parse, or a host is not
/// loopback. The message is safe to show the operator.
pub fn parse_link(text: &str) -> Result<Backend, String> {
    let text = text.trim();
    if text.is_empty() || text.eq_ignore_ascii_case("none") {
        return Ok(Backend::None);
    }
    let (scheme, rest) = text
        .split_once(':')
        .ok_or("a radio link starts with rigctld:, kenwood:, xmlrpc: or hamlib:")?;
    let rest = rest.trim();
    match scheme.to_ascii_lowercase().as_str() {
        "rigctld" => Ok(Backend::Rigctld {
            addr: loopback_addr(rest)?,
        }),
        "kenwood" if is_network_device(rest) || rest.starts_with('[') => Ok(Backend::Kenwood {
            addr: loopback_addr(rest)?,
        }),
        "kenwood" => {
            let (path, baud) = split_baud(rest, DEFAULT_KENWOOD_BAUD)?;
            if path.is_empty() {
                return Err("kenwood: needs a serial port or host:port".into());
            }
            Ok(Backend::KenwoodSerial { path, baud })
        }
        "xmlrpc" | "flrig" => Ok(Backend::XmlRpc {
            addr: loopback_addr(rest)?,
        }),
        "hamlib" => parse_hamlib(rest).map(Backend::Hamlib),
        _ => Err(format!(
            "unknown radio link '{scheme}:'; use rigctld:, kenwood:, xmlrpc: or hamlib:"
        )),
    }
}

/// The link string for `backend`, which [`parse_link`] reads back.
///
/// `None` for a managed rigctld, which is configured with its own options.
#[must_use]
pub fn format_link(backend: &Backend) -> Option<String> {
    Some(match backend {
        Backend::None => "none".into(),
        Backend::Rigctld { addr } => format!("rigctld:{addr}"),
        Backend::ManagedRigctld(_) => return None,
        Backend::Kenwood { addr } => format!("kenwood:{addr}"),
        Backend::KenwoodSerial { path, baud } => format!("kenwood:{path},{baud}"),
        Backend::XmlRpc { addr } => format!("xmlrpc:{addr}"),
        Backend::Hamlib(HamlibOptions { model, port, baud }) => match (port.is_empty(), *baud) {
            (true, _) => format!("hamlib:{model}"),
            (false, 0) => format!("hamlib:{model}@{port}"),
            (false, baud) => format!("hamlib:{model}@{port},{baud}"),
        },
    })
}

/// Parse `host:port` and require a loopback host. `localhost` reads as
/// `127.0.0.1`; an IPv6 address goes in brackets, as in `[::1]:4532`.
///
/// # Errors
///
/// The text is not `host:port`, the port is not 1 to 65535, or the host is
/// not loopback.
pub fn loopback_addr(text: &str) -> Result<SocketAddr, String> {
    let text = text.trim();
    let (host, port) = text
        .rsplit_once(':')
        .ok_or_else(|| format!("'{text}' is not host:port"))?;
    let port: u16 = match port.parse() {
        Ok(port) if port > 0 => port,
        _ => return Err(format!("port '{port}' is not 1-65535")),
    };
    let bare = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host);
    let ip = if bare.eq_ignore_ascii_case("localhost") {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    } else {
        bare.parse::<IpAddr>()
            .map_err(|_| format!("'{host}' is not loopback; CAT stays on 127.0.0.1"))?
    };
    if !ip.is_loopback() {
        return Err(format!("{host} is not loopback; CAT stays on 127.0.0.1"));
    }
    Ok(SocketAddr::new(ip, port))
}

fn parse_hamlib(rest: &str) -> Result<HamlibOptions, String> {
    let (model, device) = rest.split_once('@').unwrap_or((rest, ""));
    let model: u32 = model
        .trim()
        .parse()
        .map_err(|_| format!("Hamlib model '{model}' is not a number"))?;
    let device = device.trim();
    if device.is_empty() {
        return Ok(HamlibOptions {
            model,
            port: String::new(),
            baud: 0,
        });
    }
    if is_network_device(device) || device.starts_with('[') {
        let addr = loopback_addr(device)?;
        return Ok(HamlibOptions {
            model,
            port: addr.to_string(),
            baud: 0,
        });
    }
    let (port, baud) = split_baud(device, 0)?;
    Ok(HamlibOptions { model, port, baud })
}

fn split_baud(text: &str, default: u32) -> Result<(String, u32), String> {
    match text.rsplit_once(',') {
        Some((path, baud)) => {
            let baud: u32 = baud
                .trim()
                .parse()
                .ok()
                .filter(|baud| *baud > 0)
                .ok_or_else(|| format!("baud '{baud}' is not a number above zero"))?;
            Ok((path.trim().to_string(), baud))
        }
        None => Ok((text.to_string(), default)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(text: &str) -> String {
        let backend = parse_link(text).unwrap();
        let back = format_link(&backend).unwrap();
        assert_eq!(
            format_link(&parse_link(&back).unwrap()).unwrap(),
            back,
            "{text}"
        );
        back
    }

    #[test]
    fn each_transport_round_trips() {
        assert_eq!(
            round_trip("rigctld:127.0.0.1:4532"),
            "rigctld:127.0.0.1:4532"
        );
        assert_eq!(
            round_trip("rigctld:localhost:4532"),
            "rigctld:127.0.0.1:4532"
        );
        assert_eq!(round_trip("rigctld:[::1]:4532"), "rigctld:[::1]:4532");
        assert_eq!(
            round_trip("kenwood:127.0.0.1:5001"),
            "kenwood:127.0.0.1:5001"
        );
        assert_eq!(
            round_trip("kenwood:/dev/ttyUSB0"),
            "kenwood:/dev/ttyUSB0,9600"
        );
        assert_eq!(round_trip("kenwood:COM3,38400"), "kenwood:COM3,38400");
        assert_eq!(
            round_trip("flrig:127.0.0.1:12345"),
            "xmlrpc:127.0.0.1:12345"
        );
        assert_eq!(round_trip("hamlib:1"), "hamlib:1");
        assert_eq!(
            round_trip("hamlib:3073@/dev/ttyUSB0,115200"),
            "hamlib:3073@/dev/ttyUSB0,115200"
        );
        assert_eq!(
            round_trip("hamlib:2036@localhost:7809"),
            "hamlib:2036@127.0.0.1:7809"
        );
        assert_eq!(round_trip(" none "), "none");
        assert!(matches!(parse_link("").unwrap(), Backend::None));
    }

    #[test]
    fn a_kenwood_serial_link_keeps_its_port_and_baud() {
        match parse_link("kenwood:/dev/ttyUSB1,4800").unwrap() {
            Backend::KenwoodSerial { path, baud } => {
                assert_eq!(path, "/dev/ttyUSB1");
                assert_eq!(baud, 4800);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_host_that_is_not_loopback_is_refused() {
        for text in [
            "rigctld:192.0.2.1:4532",
            "kenwood:192.0.2.1:5001",
            "xmlrpc:[2001:db8::1]:12345",
            "hamlib:2036@192.0.2.1:7809",
            "rigctld:radio.example:4532",
        ] {
            let err = parse_link(text).unwrap_err();
            assert!(err.contains("loopback"), "{text}: {err}");
        }
    }

    #[test]
    fn bad_links_say_what_is_wrong() {
        assert!(parse_link("rigctld:127.0.0.1").is_err());
        assert!(parse_link("rigctld:127.0.0.1:0").is_err());
        assert!(parse_link("kenwood:/dev/ttyUSB0,fast").is_err());
        assert!(parse_link("kenwood:/dev/ttyUSB0,0").is_err());
        assert!(parse_link("hamlib:ic7300").is_err());
        assert!(parse_link("serial:/dev/ttyUSB0").is_err());
        assert!(parse_link("127.0.0.1:4532").is_err());
    }
}
