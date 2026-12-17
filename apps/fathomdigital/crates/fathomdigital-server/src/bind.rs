use std::fmt;
use std::net::{Ipv4Addr, SocketAddr};

use thiserror::Error;

/// IPv4 address the UI API will bind, once the runtime exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BindAddr {
    pub ip: Ipv4Addr,
    pub port: u16,
}

impl BindAddr {
    /// Default loopback port.
    pub const DEFAULT_PORT: u16 = 7422;

    /// Loopback on `port`.
    #[must_use]
    pub const fn loopback(port: u16) -> Self {
        Self {
            ip: Ipv4Addr::LOCALHOST,
            port,
        }
    }

    /// Parse `a.b.c.d:port`. Non-loopback addresses need `allow_lan`.
    pub fn parse(text: &str, allow_lan: bool) -> Result<Self, BindError> {
        let (host, port) = text
            .rsplit_once(':')
            .ok_or_else(|| BindError::Address(text.to_string()))?;
        let ip: Ipv4Addr = host
            .parse()
            .map_err(|_| BindError::Address(text.to_string()))?;
        let port: u16 = port
            .parse()
            .map_err(|_| BindError::Address(text.to_string()))?;
        if !allow_lan && !ip.is_loopback() {
            return Err(BindError::NotLoopback(text.to_string()));
        }
        Ok(Self { ip, port })
    }

    /// Socket address.
    #[must_use]
    pub fn socket(self) -> SocketAddr {
        SocketAddr::from((self.ip, self.port))
    }
}

impl fmt::Display for BindAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.ip, self.port)
    }
}

/// A bind string was rejected.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum BindError {
    #[error("could not parse bind address {0}")]
    Address(String),
    #[error("refusing non-loopback bind {0}")]
    NotLoopback(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_bind_is_loopback_and_lan_is_opt_in() {
        let bind = BindAddr::parse("127.0.0.1:7422", false).unwrap();
        assert_eq!(bind, BindAddr::loopback(BindAddr::DEFAULT_PORT));
        assert!(bind.socket().ip().is_loopback());
        assert!(BindAddr::parse("0.0.0.0:7422", false).is_err());
        assert!(BindAddr::parse("192.168.1.9:7422", false).is_err());
        assert!(BindAddr::parse("192.168.1.9:7422", true).is_ok());
    }
}
