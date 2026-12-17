use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// An operating mode. Unknown ADIF tokens are kept, not dropped.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Cw,
    Ssb,
    Usb,
    Lsb,
    Fm,
    Am,
    Rtty,
    Ft8,
    Ft4,
    Msk144,
    Psk,
    Olivia,
    Ardop,
    Vara,
    Packet,
    Other(String),
}

impl Mode {
    pub fn parse(raw: &str) -> Self {
        let token = raw.trim().to_ascii_uppercase();
        match token.as_str() {
            "CW" | "CWR" => Self::Cw,
            "SSB" => Self::Ssb,
            "USB" => Self::Usb,
            "LSB" => Self::Lsb,
            "FM" => Self::Fm,
            "AM" => Self::Am,
            "RTTY" | "RTTYR" => Self::Rtty,
            "FT8" => Self::Ft8,
            "FT4" => Self::Ft4,
            "MSK144" => Self::Msk144,
            "PSK" | "PSK31" => Self::Psk,
            "OLIVIA" => Self::Olivia,
            "ARDOP" => Self::Ardop,
            "VARA" => Self::Vara,
            "PKT" => Self::Packet,
            _ => Self::Other(token),
        }
    }

    pub fn as_adif(&self) -> &str {
        match self {
            Self::Cw => "CW",
            Self::Ssb => "SSB",
            Self::Usb => "USB",
            Self::Lsb => "LSB",
            Self::Fm => "FM",
            Self::Am => "AM",
            Self::Rtty => "RTTY",
            Self::Ft8 => "FT8",
            Self::Ft4 => "FT4",
            Self::Msk144 => "MSK144",
            Self::Psk => "PSK",
            Self::Olivia => "OLIVIA",
            Self::Ardop => "ARDOP",
            Self::Vara => "VARA",
            Self::Packet => "PKT",
            Self::Other(token) => token,
        }
    }

    /// Cabrillo QSO-line mode: `CW`, `PH`, `FM`, `RY`, or `DG`.
    pub fn cabrillo(&self) -> &'static str {
        match self {
            Self::Cw => "CW",
            Self::Ssb | Self::Usb | Self::Lsb | Self::Am => "PH",
            Self::Fm => "FM",
            Self::Rtty => "RY",
            Self::Ft8
            | Self::Ft4
            | Self::Msk144
            | Self::Psk
            | Self::Olivia
            | Self::Ardop
            | Self::Vara
            | Self::Packet
            | Self::Other(_) => "DG",
        }
    }
}

impl Serialize for Mode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_adif())
    }
}

impl<'de> Deserialize<'de> for Mode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Ok(Self::parse(&raw))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_an_unknown_mode_token() {
        assert_eq!(Mode::parse("cwr"), Mode::Cw);
        assert_eq!(Mode::parse("hell").as_adif(), "HELL");
        assert_eq!(Mode::parse("FT8").cabrillo(), "DG");
        assert_eq!(Mode::Cw.cabrillo(), "CW");
    }
}
