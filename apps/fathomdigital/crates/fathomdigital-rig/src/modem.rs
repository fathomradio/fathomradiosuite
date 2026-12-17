use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use serde::{Deserialize, Serialize};

use crate::RigError;

/// Raw TCP ports of one FathomModem station.
///
/// FathomModem does not serve HTTP. From a base port it listens on four
/// consecutive sockets: command, data, KISS, and the native JSON API (one
/// JSON object per line). The default base is 8300, so the API is
/// `127.0.0.1:8303`. A non-loopback address is rejected here; a LAN
/// modem is a later, explicit operator opt-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModemEndpoint {
    pub command: SocketAddr,
    pub data: SocketAddr,
    pub kiss: SocketAddr,
    pub api: SocketAddr,
}

impl ModemEndpoint {
    /// First of the four default ports. Command is this port.
    pub const BASE_PORT: u16 = 8300;
    /// `127.0.0.1:8300`.
    pub const COMMAND_PORT: u16 = Self::BASE_PORT;
    /// `127.0.0.1:8301`.
    pub const DATA_PORT: u16 = Self::BASE_PORT + 1;
    /// `127.0.0.1:8302`. The same port as [`crate::default_kiss`].
    pub const KISS_PORT: u16 = Self::BASE_PORT + 2;
    /// `127.0.0.1:8303`, the native JSON API.
    pub const API_PORT: u16 = Self::BASE_PORT + 3;

    /// Command `127.0.0.1:8300`, data `:8301`, KISS `:8302`, API `:8303`.
    #[must_use]
    pub fn loopback() -> Self {
        Self::from_base(IpAddr::V4(Ipv4Addr::LOCALHOST), Self::BASE_PORT)
            .expect("127.0.0.1:8300 through 8303 are loopback ports")
    }

    /// Four consecutive ports from `base` on a loopback address.
    pub fn from_base(ip: IpAddr, base: u16) -> Result<Self, RigError> {
        if !ip.is_loopback() {
            return Err(RigError::NotLoopback(ip.to_string()));
        }
        let at = |offset: u16| -> Result<SocketAddr, RigError> {
            let port = base
                .checked_add(offset)
                .ok_or_else(|| RigError::Address(format!("{ip}:{base}")))?;
            Ok(SocketAddr::new(ip, port))
        };
        Ok(Self {
            command: at(0)?,
            data: at(1)?,
            kiss: at(2)?,
            api: at(3)?,
        })
    }

    /// Parse `host:port` as the native JSON API.
    ///
    /// `localhost` is `127.0.0.1`. Command, data, and KISS are the three
    /// ports below the API, which is how FathomModem numbers them from its
    /// base port. An `http://` or `https://` origin is rejected.
    pub fn parse(text: &str) -> Result<Self, RigError> {
        if text.contains("://") {
            return Err(RigError::Address(text.to_string()));
        }
        let api = if let Some(port) = text.strip_prefix("localhost:") {
            let port: u16 = port
                .parse()
                .map_err(|_| RigError::Address(text.to_string()))?;
            SocketAddr::from((Ipv4Addr::LOCALHOST, port))
        } else {
            text.parse::<SocketAddr>()
                .map_err(|_| RigError::Address(text.to_string()))?
        };
        if !api.ip().is_loopback() {
            return Err(RigError::NotLoopback(text.to_string()));
        }
        let base = api
            .port()
            .checked_sub(3)
            .ok_or_else(|| RigError::Address(text.to_string()))?;
        Self::from_base(api.ip(), base)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modem_target_is_the_loopback_json_api() {
        let modem = ModemEndpoint::loopback();
        assert_eq!(modem.command, "127.0.0.1:8300".parse().unwrap());
        assert_eq!(modem.data, "127.0.0.1:8301".parse().unwrap());
        assert_eq!(modem.kiss, "127.0.0.1:8302".parse().unwrap());
        assert_eq!(modem.api, "127.0.0.1:8303".parse().unwrap());
        assert_eq!(ModemEndpoint::parse("127.0.0.1:8303").unwrap(), modem);
        assert_eq!(ModemEndpoint::parse("localhost:8303").unwrap(), modem);
        let v6 = ModemEndpoint::parse("[::1]:8303").unwrap();
        assert!(v6.api.ip().is_loopback());
        assert_eq!(v6.api.port(), ModemEndpoint::API_PORT);
        assert_eq!(v6.command.port(), ModemEndpoint::COMMAND_PORT);
        assert!(matches!(
            ModemEndpoint::parse("192.168.1.20:8303"),
            Err(RigError::NotLoopback(_))
        ));
        assert!(matches!(
            ModemEndpoint::from_base(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 8)), 8300),
            Err(RigError::NotLoopback(_))
        ));
        assert!(ModemEndpoint::parse("http://127.0.0.1:8303").is_err());
        assert!(ModemEndpoint::parse("https://127.0.0.1:8303").is_err());
        assert!(ModemEndpoint::parse("127.0.0.1:2").is_err());
    }
}
