// SPDX-License-Identifier: GPL-2.0-or-later

//! Station callsigns.
//!
//! A callsign is sent as plain ASCII in a fixed field of
//! [`Callsign::LEN`] bytes, padded with zero bytes, so anyone who
//! decodes the frame reads it as text.

use core::fmt;

use crate::error::LinkError;

/// A station callsign: 3 to 10 characters of upper-case letters, digits
/// and `/`, with at least one letter and one digit.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Callsign {
    bytes: [u8; Callsign::LEN],
    len: u8,
}

impl Callsign {
    /// Bytes of the field on the air.
    pub const LEN: usize = 10;

    /// Parse a callsign. Lower-case letters are converted to upper case.
    ///
    /// # Errors
    ///
    /// [`LinkError::BadCallsign`] if the text is not a valid callsign.
    pub fn new(text: &str) -> Result<Self, LinkError> {
        let text = text.trim();
        if !(3..=Self::LEN).contains(&text.len()) {
            return Err(LinkError::BadCallsign);
        }
        let mut bytes = [0u8; Self::LEN];
        let (mut letter, mut digit) = (false, false);
        for (slot, c) in bytes.iter_mut().zip(text.bytes()) {
            let c = c.to_ascii_uppercase();
            match c {
                b'A'..=b'Z' => letter = true,
                b'0'..=b'9' => digit = true,
                b'/' => {}
                _ => return Err(LinkError::BadCallsign),
            }
            *slot = c;
        }
        if !(letter && digit) {
            return Err(LinkError::BadCallsign);
        }
        Ok(Self {
            bytes,
            len: text.len() as u8,
        })
    }

    /// The callsign as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        // Only ASCII is ever stored.
        core::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }

    /// The field as sent on the air.
    #[must_use]
    pub fn to_field(&self) -> [u8; Self::LEN] {
        self.bytes
    }

    /// Parse a field received from the air.
    #[must_use]
    pub fn from_field(field: &[u8]) -> Option<Self> {
        let field = field.get(..Self::LEN)?;
        let len = field.iter().position(|&b| b == 0).unwrap_or(Self::LEN);
        if field[len..].iter().any(|&b| b != 0) {
            return None;
        }
        let text = core::str::from_utf8(&field[..len]).ok()?;
        let call = Self::new(text).ok()?;
        (call.as_str() == text).then_some(call)
    }
}

impl fmt::Display for Callsign {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for Callsign {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Callsign({})", self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::Callsign;

    #[test]
    fn round_trip_through_the_field() {
        for text in ["N0CALL", "K1ABC", "DL1AMXT", "K1AMXT/7"] {
            let call = Callsign::new(text).unwrap();
            assert_eq!(call.as_str(), text);
            let field = call.to_field();
            assert_eq!(&field[..text.len()], text.as_bytes());
            assert_eq!(Callsign::from_field(&field), Some(call));
        }
    }

    #[test]
    fn lower_case_is_accepted() {
        assert_eq!(Callsign::new("k1abc").unwrap().as_str(), "K1ABC");
    }

    #[test]
    fn rejects_bad_text() {
        for text in [
            "",
            "AB",
            "ABCDEF",
            "123456",
            "K1 ABC",
            "N0CALL-1",
            "K1AMXTK1AMXT",
        ] {
            assert!(Callsign::new(text).is_err(), "{text}");
        }
        let mut field = Callsign::new("K1ABC").unwrap().to_field();
        field[7] = b'X';
        assert_eq!(Callsign::from_field(&field), None);
    }
}
