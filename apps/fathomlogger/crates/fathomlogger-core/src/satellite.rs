//! Contacts through a satellite, by the ADIF fields the awards and other
//! logs read: `PROP_MODE` `SAT`, `SAT_NAME`, `FREQ_RX` and `BAND_RX`. `FREQ`
//! and `BAND` stay the operator's own transmission, the uplink.

use crate::band::Band;
use crate::freq::{mhz_string, parse_mhz_to_hz};
use crate::qso::Qso;

const MAX_NAME: usize = 30;

/// A satellite's name as it is logged, such as `AO-7`.
pub(crate) fn satellite_name(raw: &str) -> Result<String, String> {
    let name = raw.trim().to_ascii_uppercase();
    if name.is_empty() {
        return Err("name the satellite".into());
    }
    let plain = name.bytes().all(|b| b == b' ' || b.is_ascii_graphic());
    if !plain || name.len() > MAX_NAME {
        return Err(format!("{name} is not a satellite name"));
    }
    Ok(name)
}

impl Qso {
    /// Whether the record says the contact went through a satellite.
    pub fn via_satellite(&self) -> bool {
        self.adif_value("PROP_MODE")
            .is_some_and(|mode| mode.eq_ignore_ascii_case("SAT"))
    }

    pub fn satellite(&self) -> Option<&str> {
        self.adif_value("SAT_NAME")
    }

    /// Whether both went the same way: the same satellite, or none.
    pub(crate) fn same_path(&self, other: &Self) -> bool {
        let name = |q: &Self| q.satellite().map(str::to_ascii_uppercase);
        self.via_satellite() == other.via_satellite() && name(self) == name(other)
    }

    pub(crate) fn set_satellite(&mut self, name: &str) {
        self.set_adif_value("PROP_MODE", Some("SAT"));
        self.set_adif_value("SAT_NAME", Some(name));
    }

    /// Record the frequency received on, and its band when it is in one.
    pub(crate) fn set_downlink(&mut self, hz: Option<u64>) {
        self.set_adif_value("FREQ_RX", hz.map(mhz_string).as_deref());
        let band = hz.and_then(Band::from_hz).map(|b| b.as_adif().to_string());
        self.set_adif_value("BAND_RX", band.as_deref());
    }
}

/// A receiving frequency in MHz, or nothing.
pub(crate) fn downlink_hz(raw: &str) -> Result<Option<u64>, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    parse_mhz_to_hz(raw)
        .ok()
        .filter(|hz| *hz > 0)
        .map(Some)
        .ok_or_else(|| format!("{raw} is not a frequency in MHz"))
}
