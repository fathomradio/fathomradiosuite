// SPDX-License-Identifier: GPL-2.0-or-later

//! What `DATA` means on this radio: the mode for digital signals, which may
//! differ from band to band. Someone who asks for `DATA` need not know it.

use crate::radios::band;

/// The name that apps and the panel ask with.
pub const DATA: &str = "DATA";

/// The bands that can be named, in meters, each with a frequency in it.
const NAMED: [(&str, u64); 13] = [
    ("160", 1_900_000),
    ("80", 3_600_000),
    ("60", 5_350_000),
    ("40", 7_100_000),
    ("30", 10_120_000),
    ("20", 14_100_000),
    ("17", 18_100_000),
    ("15", 21_100_000),
    ("12", 24_900_000),
    ("10", 28_100_000),
    ("6", 50_100_000),
    ("4", 70_100_000),
    ("2", 144_100_000),
];

/// The mode for digital signals, and the bands with one of their own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataMode {
    usual: String,
    bands: Vec<(usize, String)>,
}

impl Default for DataMode {
    fn default() -> Self {
        Self {
            usual: "PKTUSB".into(),
            bands: Vec::new(),
        }
    }
}

impl DataMode {
    /// The mode for `asked` on `hz`. Only `DATA` is changed.
    pub(crate) fn of<'a>(&'a self, hz: u64, asked: &'a str) -> &'a str {
        if asked != DATA {
            return asked;
        }
        let own = band(hz).and_then(|here| self.bands.iter().find(|(b, _)| *b == here));
        own.map_or(&self.usual, |(_, mode)| mode)
    }
}

/// `PKTUSB`, or with bands of their own `PKTUSB,80=PKTLSB,40=PKTLSB`.
impl std::str::FromStr for DataMode {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let mode = |name: &str| {
            let name = name.trim().to_ascii_uppercase();
            let fine = ["PKTUSB", "PKTLSB", "USB", "LSB", "RTTY", "RTTYR"];
            if fine.contains(&name.as_str()) {
                Ok(name)
            } else {
                Err(format!("a data mode is one of {}", fine.join(", ")))
            }
        };
        let mut parts = text.split(',');
        let usual = mode(parts.next().unwrap_or_default())?;
        let mut bands: Vec<(usize, String)> = Vec::new();
        for part in parts {
            let (name, own) = part
                .split_once('=')
                .ok_or_else(|| format!("'{part}' is not a band and its mode, such as 80=PKTLSB"))?;
            let name = name.trim().trim_end_matches(['m', 'M']);
            let here = NAMED
                .iter()
                .find(|(named, _)| *named == name)
                .and_then(|(_, hz)| band(*hz))
                .ok_or_else(|| format!("'{name}' is not a band in meters"))?;
            if bands.iter().any(|(b, _)| *b == here) {
                return Err(format!("{name} m is there twice"));
            }
            bands.push((here, mode(own)?));
        }
        Ok(Self { usual, bands })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_is_the_mode_of_the_band() {
        let usual = DataMode::default();
        assert_eq!(usual.of(3_580_000, "DATA"), "PKTUSB");
        let own: DataMode = "usb,80m=PKTLSB, 40=LSB".parse().unwrap();
        assert_eq!(own.of(3_580_000, "DATA"), "PKTLSB");
        assert_eq!(own.of(7_040_000, "DATA"), "LSB");
        assert_eq!(own.of(14_070_000, "DATA"), "USB");
        // In no band, and any mode that is asked for by its name.
        assert_eq!(own.of(9_000_000, "DATA"), "USB");
        assert_eq!(own.of(3_580_000, "CW"), "CW");
        for bad in [
            "",
            "CW",
            "USB,80",
            "USB,81=LSB",
            "USB,80=CW",
            "USB,80=LSB,80m=USB",
        ] {
            assert!(bad.parse::<DataMode>().is_err(), "{bad}");
        }
    }

    #[test]
    fn every_named_band_is_one() {
        assert!(NAMED.iter().all(|(_, hz)| band(*hz).is_some()));
    }
}
