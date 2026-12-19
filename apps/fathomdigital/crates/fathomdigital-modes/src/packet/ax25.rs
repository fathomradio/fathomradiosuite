//! AX.25 frames, from the TAPR "AX.25 Link Access Protocol for Amateur
//! Packet Radio", version 2.2 (1998).
//!
//! The address field is a destination, a source and up to eight digipeaters.
//! Each address is six callsign characters shifted left one bit, then an SSID
//! byte whose low bit marks the last address. Bit 7 of the SSID byte is the
//! command/response bit for the destination and source, and the
//! has-been-repeated bit for a digipeater. Only modulo-8 control fields are
//! read; this is the receive side of unconnected (UI) traffic.

use std::fmt;

use fathomdigital_fec::crc16_iso_hdlc;

/// The most digipeaters an address field may carry.
pub const MAX_DIGIPEATERS: usize = 8;

/// Protocol id for "no layer 3", used by APRS.
pub const PID_NO_LAYER3: u8 = 0xF0;

/// Why a frame could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ax25Error {
    /// The address field ended early or never ended.
    Address,
    /// An address held a character outside `A-Z`, `0-9` and trailing spaces.
    Callsign,
    /// More than eight digipeaters.
    TooManyDigipeaters,
    /// No control byte, or a frame that needs a PID has none.
    Truncated,
    /// The frame check sequence did not match.
    Fcs,
}

impl fmt::Display for Ax25Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Address => "address field is incomplete",
            Self::Callsign => "address holds an invalid character",
            Self::TooManyDigipeaters => "more than eight digipeaters",
            Self::Truncated => "frame ends before its control or PID byte",
            Self::Fcs => "frame check sequence does not match",
        })
    }
}

impl std::error::Error for Ax25Error {}

/// One address: a callsign or alias, its SSID, and the C or H bit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub call: String,
    pub ssid: u8,
    /// Command/response bit for destination and source; has-been-repeated
    /// bit for a digipeater.
    pub flag: bool,
}

impl Address {
    /// An address from `CALL` or `CALL-SSID`.
    pub fn parse(text: &str) -> Result<Self, Ax25Error> {
        let (call, ssid) = match text.split_once('-') {
            Some((call, ssid)) => (call, ssid.parse::<u8>().map_err(|_| Ax25Error::Callsign)?),
            None => (text, 0),
        };
        if call.is_empty()
            || call.len() > 6
            || ssid > 15
            || !call
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return Err(Ax25Error::Callsign);
        }
        Ok(Self {
            call: call.into(),
            ssid,
            flag: false,
        })
    }

    fn decode(raw: &[u8]) -> Result<(Self, bool), Ax25Error> {
        let mut call = String::with_capacity(6);
        let mut ended = false;
        for &b in &raw[..6] {
            if b & 1 != 0 {
                return Err(Ax25Error::Callsign);
            }
            let c = b >> 1;
            match c {
                b' ' => ended = true,
                b'A'..=b'Z' | b'0'..=b'9' if !ended => call.push(char::from(c)),
                _ => return Err(Ax25Error::Callsign),
            }
        }
        if call.is_empty() {
            return Err(Ax25Error::Callsign);
        }
        let ssid = raw[6];
        Ok((
            Self {
                call,
                ssid: (ssid >> 1) & 0x0F,
                flag: ssid & 0x80 != 0,
            },
            ssid & 1 != 0,
        ))
    }

    fn encode(&self, last: bool, out: &mut Vec<u8>) {
        let padded = format!("{:<6}", self.call);
        out.extend(padded.bytes().take(6).map(|b| b << 1));
        // The two reserved bits are set, as the specification asks.
        out.push(
            0x60 | ((self.ssid & 0x0F) << 1) | if self.flag { 0x80 } else { 0 } | u8::from(last),
        );
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ssid == 0 {
            f.write_str(&self.call)
        } else {
            write!(f, "{}-{}", self.call, self.ssid)
        }
    }
}

/// What the control byte says the frame is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Information frame of a connected session.
    I,
    /// Supervisory frame of a connected session.
    S,
    /// Unnumbered information: APRS and other unconnected traffic.
    Ui,
    /// Any other unnumbered frame.
    U,
}

/// One AX.25 frame, without its FCS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub dest: Address,
    pub source: Address,
    pub digipeaters: Vec<Address>,
    pub control: u8,
    pub pid: Option<u8>,
    pub info: Vec<u8>,
}

impl Frame {
    /// Read a frame as a KISS TNC delivers it, without an FCS.
    pub fn parse(bytes: &[u8]) -> Result<Self, Ax25Error> {
        let mut addresses = Vec::new();
        let mut at = 0;
        loop {
            let raw = bytes.get(at..at + 7).ok_or(Ax25Error::Address)?;
            let (address, last) = Address::decode(raw)?;
            addresses.push(address);
            at += 7;
            if last {
                break;
            }
            if addresses.len() == 2 + MAX_DIGIPEATERS {
                return Err(Ax25Error::TooManyDigipeaters);
            }
        }
        if addresses.len() < 2 {
            return Err(Ax25Error::Address);
        }
        let control = *bytes.get(at).ok_or(Ax25Error::Truncated)?;
        at += 1;
        let kind = kind_of(control);
        let pid = if matches!(kind, Kind::I | Kind::Ui) {
            let pid = *bytes.get(at).ok_or(Ax25Error::Truncated)?;
            at += 1;
            Some(pid)
        } else {
            None
        };
        let mut addresses = addresses.into_iter();
        let dest = addresses.next().expect("two addresses");
        let source = addresses.next().expect("two addresses");
        Ok(Self {
            dest,
            source,
            digipeaters: addresses.collect(),
            control,
            pid,
            info: bytes[at..].to_vec(),
        })
    }

    /// Read a frame that still ends with its two FCS bytes, least significant
    /// first, as a modem delivers it.
    pub fn parse_with_fcs(bytes: &[u8]) -> Result<Self, Ax25Error> {
        if bytes.len() < 3 {
            return Err(Ax25Error::Truncated);
        }
        let (body, fcs) = bytes.split_at(bytes.len() - 2);
        if crc16_iso_hdlc(body) != u16::from_le_bytes([fcs[0], fcs[1]]) {
            return Err(Ax25Error::Fcs);
        }
        Self::parse(body)
    }

    #[must_use]
    pub fn kind(&self) -> Kind {
        kind_of(self.control)
    }

    /// A UI frame with no layer 3: the frames APRS uses.
    #[must_use]
    pub fn is_ui_text(&self) -> bool {
        self.kind() == Kind::Ui && self.pid == Some(PID_NO_LAYER3)
    }

    /// The frame without FCS. Used to build fixtures; the receive path never
    /// sends frames.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.dest.encode(false, &mut out);
        self.source.encode(self.digipeaters.is_empty(), &mut out);
        for (i, digi) in self.digipeaters.iter().enumerate() {
            digi.encode(i + 1 == self.digipeaters.len(), &mut out);
        }
        out.push(self.control);
        out.extend(self.pid);
        out.extend(&self.info);
        out
    }

    /// A UI frame with no layer 3. Used to build fixtures.
    pub fn ui(source: &str, dest: &str, path: &[&str], info: &[u8]) -> Result<Self, Ax25Error> {
        Ok(Self {
            dest: Address::parse(dest)?,
            source: Address::parse(source)?,
            digipeaters: path
                .iter()
                .map(|p| {
                    let (text, repeated) = match p.strip_suffix('*') {
                        Some(text) => (text, true),
                        None => (*p, false),
                    };
                    Address::parse(text).map(|a| Address {
                        flag: repeated,
                        ..a
                    })
                })
                .collect::<Result<_, _>>()?,
            control: 0x03,
            pid: Some(PID_NO_LAYER3),
            info: info.to_vec(),
        })
    }
}

/// The usual monitor form, `SOURCE>DEST,DIGI*,DIGI`. The star follows the
/// last digipeater that has repeated the frame.
impl fmt::Display for Frame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}>{}", self.source, self.dest)?;
        let last = self.digipeaters.iter().rposition(|d| d.flag);
        for (i, digi) in self.digipeaters.iter().enumerate() {
            write!(f, ",{digi}")?;
            if Some(i) == last {
                f.write_str("*")?;
            }
        }
        Ok(())
    }
}

fn kind_of(control: u8) -> Kind {
    if control & 1 == 0 {
        Kind::I
    } else if control & 3 == 1 {
        Kind::S
    } else if control & !0x10 == 0x03 {
        Kind::Ui
    } else {
        Kind::U
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ui_frame_round_trips_with_its_path() {
        let frame = Frame::ui("N0CALL-9", "APZ001", &["WIDE1-1*", "WIDE2-1"], b"hello").unwrap();
        let bytes = frame.encode();
        // N shifted left is 0x9C; the source SSID byte is 0x60 | 9 << 1.
        assert_eq!(bytes[7], b'N' << 1);
        assert_eq!(bytes[13], 0x60 | (9 << 1));
        assert_eq!(bytes[27] & 1, 1, "the last address carries the end bit");
        let back = Frame::parse(&bytes).unwrap();
        assert_eq!(back, frame);
        assert!(back.is_ui_text());
        assert_eq!(back.to_string(), "N0CALL-9>APZ001,WIDE1-1*,WIDE2-1");
    }

    #[test]
    fn the_fcs_is_checked_when_present() {
        let body = Frame::ui("N0CALL", "APZ001", &[], b">test")
            .unwrap()
            .encode();
        let mut wire = body.clone();
        wire.extend(crc16_iso_hdlc(&body).to_le_bytes());
        assert!(Frame::parse_with_fcs(&wire).is_ok());
        let n = wire.len();
        wire[n - 3] ^= 1;
        assert_eq!(Frame::parse_with_fcs(&wire), Err(Ax25Error::Fcs));
    }

    #[test]
    fn broken_address_fields_are_refused() {
        let good = Frame::ui("N0CALL", "APZ001", &[], b"x").unwrap().encode();
        assert_eq!(Frame::parse(&good[..10]), Err(Ax25Error::Address));
        let mut lower = good.clone();
        lower[0] = b'a' << 1;
        assert_eq!(Frame::parse(&lower), Err(Ax25Error::Callsign));
        let mut gap = good.clone();
        gap[1] = b' ' << 1; // "A PZ001"
        assert_eq!(Frame::parse(&gap), Err(Ax25Error::Callsign));
        let mut one = good.clone();
        one[6] |= 1; // end after the destination
        assert_eq!(Frame::parse(&one), Err(Ax25Error::Address));
        let nine: Vec<&str> = vec!["WIDE1-1"; 9];
        let mut long = Frame::ui("N0CALL", "APZ001", &nine[..8], b"x").unwrap();
        long.digipeaters.push(Address::parse("WIDE2").unwrap());
        assert_eq!(
            Frame::parse(&long.encode()),
            Err(Ax25Error::TooManyDigipeaters)
        );
        assert_eq!(Frame::parse(&good[..14]), Err(Ax25Error::Truncated));
    }

    #[test]
    fn control_bytes_map_to_kinds() {
        assert_eq!(kind_of(0x03), Kind::Ui);
        assert_eq!(kind_of(0x13), Kind::Ui, "with the poll bit");
        assert_eq!(kind_of(0x00), Kind::I);
        assert_eq!(kind_of(0x01), Kind::S);
        assert_eq!(kind_of(0x2F), Kind::U, "SABM");
        let mut frame = Frame::ui("N0CALL", "N0CALL-1", &[], b"").unwrap();
        frame.control = 0x2F;
        frame.pid = None;
        let back = Frame::parse(&frame.encode()).unwrap();
        assert_eq!((back.kind(), back.pid), (Kind::U, None));
    }
}
