//! Spot frequency and the dial a radio must be given so that carrier is heard
//! at the sidetone.
//!
//! Two facts have to be kept apart. The decoded offset is where the carrier
//! sits in the audio (or in complex baseband). The dial is whatever number the
//! radio reports, and radios do not agree about what that number means.
//!
//! * Carrier dial. CW and CW-R on Kenwood (including the TS-2000 sentences),
//!   Icom, Yaesu, and Hamlib's Flex 6xxx model 2036. The displayed frequency
//!   is the RF of a carrier that produces the sidetone.
//! * Suppressed-carrier dial. USB and LSB, and any CW radio that still reports
//!   the BFO / local-oscillator frequency. The displayed frequency is the
//!   suppressed carrier, and the tone sits `pitch` hertz off it.
//!
//! Complex baseband (an IQ file, or rtl_tcp) has no sidetone in the
//! measurement. The spot is `center + offset`. Tuning that center so the
//! station lands on the sidetone still uses the pitch and the sideband.

/// Nearest 0.1 kHz, half away from zero. 7_000_430 Hz is 7000.4 kHz.
#[must_use]
pub fn round_spot_khz(rf_hz: f64) -> f64 {
    (rf_hz / 100.0).round() / 10.0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum Sideband {
    /// Upper sideband, and CW that is injected the same way.
    Cw,
    /// Lower sideband, and CW-R.
    CwR,
    Usb,
    Lsb,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum DialReference {
    /// The dial is the carrier you hear at the sidetone.
    Carrier,
    /// The dial is the suppressed carrier (USB/LSB style).
    #[cfg_attr(feature = "serde", serde(rename = "suppressed"))]
    SuppressedCarrier,
}

/// Where `offset_hz` is measured from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum BandSource {
    /// Receiver audio. Offset is a positive audio frequency.
    Audio,
    /// Complex baseband around `dial_hz`. Offset is signed.
    Iq,
}

/// `Auto` picks [`Sideband::default_dial`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialChoice {
    Auto,
    Fixed(DialReference),
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct Tune {
    pub pitch_hz: f64,
    pub sideband: Sideband,
    pub dial: DialReference,
    pub source: BandSource,
}

impl Sideband {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Cw => "CW",
            Self::CwR => "CW-R",
            Self::Usb => "USB",
            Self::Lsb => "LSB",
        }
    }

    /// +1 when a higher audio frequency is a higher RF frequency.
    #[must_use]
    pub fn sign(self) -> f64 {
        match self {
            Self::Cw | Self::Usb => 1.0,
            Self::CwR | Self::Lsb => -1.0,
        }
    }

    /// What that mode's dial means unless the operator overrides it.
    #[must_use]
    pub fn default_dial(self) -> DialReference {
        match self {
            Self::Cw | Self::CwR => DialReference::Carrier,
            Self::Usb | Self::Lsb => DialReference::SuppressedCarrier,
        }
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        match text.trim().to_ascii_lowercase().as_str() {
            "cw" | "cw-u" | "cwu" => Ok(Self::Cw),
            "cw-r" | "cwr" | "cw-l" => Ok(Self::CwR),
            "usb" => Ok(Self::Usb),
            "lsb" => Ok(Self::Lsb),
            other => Err(format!("sideband '{other}' is not cw, cw-r, usb, or lsb")),
        }
    }

    /// Mode text from Hamlib, rigctld, Kenwood `MD`, or flrig's `rig.get_mode`.
    /// `None` for a mode Fathom has no rule for; see [`Self::auto_for_rig`].
    #[must_use]
    pub fn from_rig(mode: &str) -> Option<Self> {
        match mode.trim().to_ascii_uppercase().as_str() {
            "CW" | "CWU" | "CW-U" => Some(Self::Cw),
            "CWR" | "CW-R" | "CWL" | "CW-L" => Some(Self::CwR),
            "USB" | "ECSSUSB" | "ISBUSB" | "SAH" => Some(Self::Usb),
            "LSB" | "ECSSLSB" | "ISBLSB" | "SAL" => Some(Self::Lsb),
            // Data modes are the same sideband with the data audio path:
            // Hamlib PKTUSB/PKTLSB (Icom USB-D/LSB-D), flrig and Kenwood
            // spell them several ways.
            "PKTUSB" | "PKT-USB" | "USB-D" | "USBD" | "USB-DATA" | "DATA-U" | "DATA-USB"
            | "DIGU" => Some(Self::Usb),
            "PKTLSB" | "PKT-LSB" | "LSB-D" | "LSBD" | "LSB-DATA" | "DATA-L" | "DATA-LSB"
            | "DIGL" => Some(Self::Lsb),
            // Hamlib's RTTY is the normal shift, heard on the lower sideband;
            // RTTYR (and PSKR on Kenwood) is the reversed, upper one.
            "RTTY" | "FSK" | "PSKR" | "PSK-R" => Some(Self::Lsb),
            "RTTYR" | "RTTY-R" | "RTTY_R" | "FSKR" | "FSK-R" | "PSK" => Some(Self::Usb),
            // AM and FM put the dial on the carrier with audio on both sides.
            // A carrier above the dial sounds as a tone that rises with RF,
            // which is the USB rule.
            // Digital voice modes ride on FM.
            "AM" | "AMN" | "AMS" | "SAM" | "DSB" | "PKTAM" | "FM" | "FMN" | "WFM" | "PKTFM"
            | "PKTFMN" | "DSTAR" | "D-STAR" | "DD" | "C4FM" | "P25" | "DPMR" | "NXDN-VN"
            | "NXDN-N" | "DCR" => Some(Self::Usb),
            _ => None,
        }
    }

    /// The sideband "Auto" uses with the radio in `mode`. No mode read yet
    /// keeps CW. A mode with no rule is treated as USB; [`rig_mode_note`]
    /// says so to the operator.
    #[must_use]
    pub fn auto_for_rig(mode: Option<&str>) -> Self {
        match mode.map(str::trim).filter(|mode| !mode.is_empty()) {
            None => Self::Cw,
            Some(mode) => Self::from_rig(mode).unwrap_or(Self::Usb),
        }
    }
}

/// A line for the operator when the radio is in a mode Fathom has no rule
/// for, so spots and click-to-tune are worked out as USB.
#[must_use]
pub fn rig_mode_note(mode: Option<&str>) -> Option<String> {
    let mode = mode.map(str::trim).filter(|mode| !mode.is_empty())?;
    if Sideband::from_rig(mode).is_some() {
        return None;
    }
    Some(format!(
        "Radio mode {mode} has no sideband rule in Fathom; spots treat it as USB."
    ))
}

impl DialReference {
    pub fn parse(text: &str) -> Result<Self, String> {
        match text.trim().to_ascii_lowercase().as_str() {
            "carrier" => Ok(Self::Carrier),
            "suppressed" | "suppressed-carrier" | "bfo" => Ok(Self::SuppressedCarrier),
            other => Err(format!(
                "dial reference '{other}' is not carrier or suppressed"
            )),
        }
    }
}

impl DialChoice {
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.trim().eq_ignore_ascii_case("auto") {
            return Ok(Self::Auto);
        }
        Ok(Self::Fixed(DialReference::parse(text)?))
    }

    #[must_use]
    pub fn resolve(self, sideband: Sideband) -> DialReference {
        match self {
            Self::Auto => sideband.default_dial(),
            Self::Fixed(dial) => dial,
        }
    }
}

impl Tune {
    /// CW, 600 Hz sidetone, carrier dial, receiver audio.
    #[must_use]
    pub fn cw_audio() -> Self {
        Self {
            pitch_hz: 600.0,
            sideband: Sideband::Cw,
            dial: DialReference::Carrier,
            source: BandSource::Audio,
        }
    }

    #[must_use]
    pub fn resolve(
        pitch_hz: f64,
        sideband: Sideband,
        dial: DialChoice,
        source: BandSource,
    ) -> Self {
        Self {
            pitch_hz: pitch_hz.max(0.0),
            sideband,
            dial: dial.resolve(sideband),
            source,
        }
    }

    pub fn from_labels(
        pitch_hz: f64,
        sideband: &str,
        dial_reference: &str,
        iq: bool,
    ) -> Result<Self, String> {
        let sideband = if sideband.trim().eq_ignore_ascii_case("auto") {
            Sideband::Cw
        } else {
            Sideband::parse(sideband)?
        };
        let source = if iq {
            BandSource::Iq
        } else {
            BandSource::Audio
        };
        Ok(Self::resolve(
            pitch_hz,
            sideband,
            DialChoice::parse(dial_reference)?,
            source,
        ))
    }

    /// The tune a CAT radio in `mode` stands for, from the page's labels.
    ///
    /// "Auto" sideband follows the radio's mode. "Auto" dial reference
    /// follows the sideband in use, so a sideband fixed to CW keeps a carrier
    /// dial even while the radio sits in LSB. Always receiver audio: a CAT
    /// radio is a dial.
    pub fn for_radio(
        pitch_hz: f64,
        sideband: &str,
        dial_reference: &str,
        mode: Option<&str>,
    ) -> Result<Self, String> {
        let sideband = if sideband.trim().eq_ignore_ascii_case("auto") {
            Sideband::auto_for_rig(mode)
        } else {
            Sideband::parse(sideband)?
        };
        Ok(Self::resolve(
            pitch_hz,
            sideband,
            DialChoice::parse(dial_reference)?,
            BandSource::Audio,
        ))
    }

    /// Exact RF of a carrier, in hertz.
    #[must_use]
    pub fn rf_hz(self, dial_hz: f64, offset_hz: f64) -> f64 {
        if self.source == BandSource::Iq {
            return dial_hz + offset_hz;
        }
        let sign = self.sideband.sign();
        match self.dial {
            DialReference::Carrier => dial_hz + sign * (offset_hz - self.pitch_hz),
            DialReference::SuppressedCarrier => dial_hz + sign * offset_hz,
        }
    }

    /// Spot frequency in kHz, rounded to 0.1.
    #[must_use]
    pub fn spot_khz(self, dial_hz: f64, offset_hz: f64) -> f64 {
        round_spot_khz(self.rf_hz(dial_hz, offset_hz))
    }

    /// Dial to command so `rf_hz` is heard at the sidetone.
    ///
    /// A carrier-dial radio is set to the RF itself. A suppressed-carrier
    /// radio, and an IQ center, is set so the carrier lands `pitch` hertz
    /// off that dial on the configured side of it.
    #[must_use]
    pub fn qsy_hz(self, rf_hz: f64) -> f64 {
        let sign = self.sideband.sign();
        if self.source == BandSource::Iq || self.dial == DialReference::SuppressedCarrier {
            rf_hz - sign * self.pitch_hz
        } else {
            rf_hz
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cw_carrier_dial_is_the_sidetone_frequency() {
        let tune = Tune::resolve(600.0, Sideband::Cw, DialChoice::Auto, BandSource::Audio);
        assert_eq!(tune.dial, DialReference::Carrier);
        let dial = 7_000_000.0;
        assert!((tune.rf_hz(dial, 600.0) - dial).abs() < 1e-6);
        assert_eq!(tune.spot_khz(dial, 1_000.0), 7_000.4);
        let rf = tune.rf_hz(dial, 1_000.0);
        assert!((tune.qsy_hz(rf) - rf).abs() < 1e-6);
    }

    #[test]
    fn cw_r_carrier_dial_flips_the_audio_offset() {
        let tune = Tune::resolve(600.0, Sideband::CwR, DialChoice::Auto, BandSource::Audio);
        let dial = 7_000_000.0;
        let rf = tune.rf_hz(dial, 800.0);
        assert!((rf - 6_999_800.0).abs() < 1e-6, "{rf}");
        assert_eq!(tune.spot_khz(dial, 800.0), 6_999.8);
        assert!((tune.qsy_hz(rf) - rf).abs() < 1e-6);
    }

    #[test]
    fn usb_suppressed_carrier_adds_the_audio_frequency() {
        let tune = Tune::resolve(600.0, Sideband::Usb, DialChoice::Auto, BandSource::Audio);
        assert_eq!(tune.dial, DialReference::SuppressedCarrier);
        let dial = 14_074_000.0;
        let rf = tune.rf_hz(dial, 1_500.0);
        assert!((rf - 14_075_500.0).abs() < 1e-6, "{rf}");
        assert_eq!(tune.spot_khz(dial, 1_500.0), 14_075.5);
        assert!((tune.qsy_hz(rf) - 14_074_900.0).abs() < 1e-6);
    }

    #[test]
    fn lsb_suppressed_carrier_subtracts_the_audio_frequency() {
        let tune = Tune::resolve(600.0, Sideband::Lsb, DialChoice::Auto, BandSource::Audio);
        let dial = 7_000_000.0;
        let rf = tune.rf_hz(dial, 1_500.0);
        assert!((rf - 6_998_500.0).abs() < 1e-6, "{rf}");
        assert_eq!(tune.spot_khz(dial, 1_500.0), 6_998.5);
        assert!((tune.qsy_hz(rf) - 6_999_100.0).abs() < 1e-6);
    }

    #[test]
    fn explicit_suppressed_dial_on_cw_reports_the_bfo() {
        let tune = Tune::resolve(
            600.0,
            Sideband::Cw,
            DialChoice::Fixed(DialReference::SuppressedCarrier),
            BandSource::Audio,
        );
        let rf = tune.rf_hz(7_000_000.0, 600.0);
        assert!((rf - 7_000_600.0).abs() < 1e-6, "{rf}");
        assert_eq!(tune.spot_khz(7_000_000.0, 600.0), 7_000.6);
        assert!((tune.qsy_hz(rf) - 7_000_000.0).abs() < 1e-6);
    }

    #[test]
    fn iq_spot_is_center_plus_offset_and_qsy_lands_on_the_pitch() {
        let cw = Tune::resolve(600.0, Sideband::Cw, DialChoice::Auto, BandSource::Iq);
        let center = 14_070_000.0;
        let rf = cw.rf_hz(center, -1_200.0);
        assert!((rf - 14_068_800.0).abs() < 1e-6, "{rf}");
        assert_eq!(cw.spot_khz(center, -1_200.0), 14_068.8);
        assert!((cw.qsy_hz(rf) - 14_068_200.0).abs() < 1e-6);

        let cwr = Tune::resolve(600.0, Sideband::CwR, DialChoice::Auto, BandSource::Iq);
        assert!((cwr.qsy_hz(rf) - 14_069_400.0).abs() < 1e-6);
    }

    #[test]
    fn half_hertz_rounds_away_from_zero_to_a_tenth() {
        assert_eq!(round_spot_khz(14_068_850.0), 14_068.9);
        assert_eq!(round_spot_khz(7_000_050.0), 7_000.1);
    }

    #[test]
    fn rig_mode_names_pick_a_sideband() {
        assert_eq!(Sideband::from_rig("CW"), Some(Sideband::Cw));
        assert_eq!(Sideband::from_rig("CWR"), Some(Sideband::CwR));
        assert_eq!(Sideband::from_rig("USB"), Some(Sideband::Usb));
        assert_eq!(Sideband::from_rig("LSB"), Some(Sideband::Lsb));
        assert_eq!(Sideband::from_rig("FM"), Some(Sideband::Usb));
        assert_eq!(Sideband::from_rig("AM"), Some(Sideband::Usb));
        assert_eq!(Sideband::from_rig("RTTY"), Some(Sideband::Lsb));
        assert_eq!(Sideband::from_rig("RTTYR"), Some(Sideband::Usb));
        assert_eq!(Sideband::from_rig("SAL"), Some(Sideband::Lsb));
        // Icom USB-D/LSB-D through Hamlib, and other data-mode spellings.
        for usb in ["PKTUSB", "pktusb", "USB-D", "DATA-U", "DIGU"] {
            assert_eq!(Sideband::from_rig(usb), Some(Sideband::Usb), "{usb}");
        }
        for lsb in ["PKTLSB", "LSB-D", "DATA-L", "DIGL"] {
            assert_eq!(Sideband::from_rig(lsb), Some(Sideband::Lsb), "{lsb}");
        }
        assert_eq!(Sideband::from_rig("PKTFM"), Some(Sideband::Usb));
        for voice in ["D-STAR", "C4FM", "P25", "DPMR", "NXDN-VN", "NXDN-N", "DCR"] {
            assert_eq!(Sideband::from_rig(voice), Some(Sideband::Usb), "{voice}");
            assert_eq!(rig_mode_note(Some(voice)), None, "{voice}");
        }
        assert_eq!(Sideband::from_rig("IQ"), None);
    }

    #[test]
    fn unknown_modes_are_usb_with_a_note() {
        assert_eq!(Sideband::auto_for_rig(None), Sideband::Cw);
        assert_eq!(Sideband::auto_for_rig(Some("")), Sideband::Cw);
        assert_eq!(Sideband::auto_for_rig(Some("CWR")), Sideband::CwR);
        assert_eq!(Sideband::auto_for_rig(Some("IQ")), Sideband::Usb);
        assert_eq!(Sideband::auto_for_rig(Some("UNKNOWN")), Sideband::Usb);
        assert!(rig_mode_note(Some("IQ")).unwrap().contains("USB"));
        assert_eq!(rig_mode_note(Some("PKTLSB")), None);
        assert_eq!(rig_mode_note(Some("FM")), None);
        assert_eq!(rig_mode_note(None), None);
        // An unknown mode's spot uses the USB rule: dial + audio.
        let tune = Tune::resolve(
            600.0,
            Sideband::auto_for_rig(Some("XYZ")),
            DialChoice::Auto,
            BandSource::Audio,
        );
        assert!((tune.rf_hz(14_000_000.0, 700.0) - 14_000_700.0).abs() < 1e-6);
    }
    #[test]
    fn a_radio_tune_resolves_auto_from_the_sideband_in_use() {
        // Sideband fixed to CW, dial on auto, radio in LSB: still a carrier dial.
        let fixed = Tune::for_radio(600.0, "cw", "auto", Some("LSB")).unwrap();
        assert_eq!(fixed.sideband, Sideband::Cw);
        assert_eq!(fixed.dial, DialReference::Carrier);
        assert_eq!(fixed.qsy_hz(7_020_000.0), 7_020_000.0);
        // Both on auto follow the radio: LSB puts the carrier above the dial.
        let auto = Tune::for_radio(600.0, "auto", "auto", Some("LSB")).unwrap();
        assert_eq!(auto.sideband, Sideband::Lsb);
        assert_eq!(auto.dial, DialReference::SuppressedCarrier);
        assert_eq!(auto.qsy_hz(7_020_000.0), 7_020_600.0);
        // No mode read yet is CW.
        let unread = Tune::for_radio(700.0, "auto", "auto", None).unwrap();
        assert_eq!(unread.qsy_hz(14_050_000.0), 14_050_000.0);
        assert_eq!(unread.source, BandSource::Audio);
        assert!(Tune::for_radio(600.0, "am", "auto", None).is_err());
    }
}
