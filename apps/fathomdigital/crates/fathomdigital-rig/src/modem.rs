use serde::{Deserialize, Serialize};

use crate::RigError;

/// HTTP origin of a FathomModem process.
///
/// The default is loopback. A non-loopback origin is rejected here; a LAN
/// modem is a later, explicit operator opt-in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModemEndpoint {
    pub origin: String,
}

impl ModemEndpoint {
    /// `http://127.0.0.1:8765`.
    #[must_use]
    pub fn loopback() -> Self {
        Self {
            origin: "http://127.0.0.1:8765".to_string(),
        }
    }

    /// Accept `http://127.0.0.1:<port>` or `http://localhost:<port>`.
    pub fn parse(origin: &str) -> Result<Self, RigError> {
        let Some(rest) = origin.strip_prefix("http://") else {
            return Err(RigError::Address(origin.to_string()));
        };
        let (host, port) = rest
            .split_once(':')
            .ok_or_else(|| RigError::Address(origin.to_string()))?;
        if host != "127.0.0.1" && host != "localhost" {
            return Err(RigError::NotLoopback(origin.to_string()));
        }
        if port.is_empty() || !port.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(RigError::Address(origin.to_string()));
        }
        Ok(Self {
            origin: origin.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modem_origin_stays_on_loopback() {
        assert_eq!(
            ModemEndpoint::parse("http://127.0.0.1:8765").unwrap(),
            ModemEndpoint::loopback()
        );
        assert!(ModemEndpoint::parse("http://localhost:8765").is_ok());
        assert!(matches!(
            ModemEndpoint::parse("http://192.168.1.20:8765"),
            Err(RigError::NotLoopback(_))
        ));
        assert!(ModemEndpoint::parse("https://127.0.0.1:8765").is_err());
    }
}
