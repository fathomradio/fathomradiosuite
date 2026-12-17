use std::net::{Ipv4Addr, SocketAddr};

use serde::{Deserialize, Serialize};

use crate::modem::ModemEndpoint;
use crate::RigError;

/// How an external TNC is spoken to. The waveform stays inside that TNC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TncKind {
    Kiss,
    Agwpe,
    Vara,
    Pactor,
    Clover,
    Gtor,
}

/// TCP bridge to a TNC the operator is already running.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TncEndpoint {
    pub kind: TncKind,
    pub addr: SocketAddr,
}

impl TncEndpoint {
    /// Parse `host:port`. Non-loopback hosts need `allow_lan`.
    pub fn parse(kind: TncKind, text: &str, allow_lan: bool) -> Result<Self, RigError> {
        let addr: SocketAddr = text
            .parse()
            .map_err(|_| RigError::Address(text.to_string()))?;
        if !allow_lan && !is_loopback(addr) {
            return Err(RigError::NotLoopback(text.to_string()));
        }
        Ok(Self { kind, addr })
    }
}

fn is_loopback(addr: SocketAddr) -> bool {
    match addr {
        SocketAddr::V4(v4) => v4.ip().is_loopback(),
        SocketAddr::V6(v6) => v6.ip().is_loopback(),
    }
}

/// FathomModem's KISS port on loopback (`127.0.0.1:8302`).
///
/// Port 8300 on that modem is the command port. Nothing binds this socket
/// in this crate.
#[must_use]
pub fn default_kiss() -> TncEndpoint {
    TncEndpoint {
        kind: TncKind::Kiss,
        addr: SocketAddr::from((Ipv4Addr::LOCALHOST, ModemEndpoint::KISS_PORT)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tnc_bridge_refuses_a_lan_address_until_asked() {
        let kiss = TncEndpoint::parse(TncKind::Kiss, "127.0.0.1:8302", false).unwrap();
        assert_eq!(kiss, default_kiss());
        assert_eq!(kiss.addr, ModemEndpoint::loopback().kiss);
        assert_eq!(kiss.addr.port(), 8302);
        assert!(TncEndpoint::parse(TncKind::Vara, "10.0.0.8:8300", false).is_err());
        assert!(TncEndpoint::parse(TncKind::Vara, "10.0.0.8:8300", true).is_ok());
        assert!(TncEndpoint::parse(TncKind::Pactor, "not-an-address", false).is_err());
    }
}
