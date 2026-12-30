// SPDX-License-Identifier: GPL-2.0-or-later

use super::{bad, Model, Session};
use crate::IO_TIMEOUT;
use std::{io, time::Instant};

impl Session {
    fn width(&self) -> usize {
        if self.profile.model == Model::Ft991A {
            9
        } else {
            11
        }
    }
    fn mode_prefix(&self) -> &'static str {
        if self.profile.model == Model::Ft991A {
            "MD0"
        } else {
            "MD"
        }
    }

    fn query(&mut self, prefix: &str) -> io::Result<Vec<u8>> {
        self.send(format!("{prefix};").as_bytes())?;
        let deadline = Instant::now() + IO_TIMEOUT;
        for _ in 0..8 {
            let frame = self.frame(b';', deadline)?;
            if matches!(frame.as_slice(), b"?" | b"E" | b"O") {
                return Err(bad("radio rejected CAT command"));
            }
            if let Some(value) = frame.strip_prefix(prefix.as_bytes()) {
                if !value.is_empty() {
                    return Ok(value.to_vec());
                }
            }
        }
        Err(bad("expected CAT reply missing"))
    }

    pub(super) fn text_frequency(&mut self, prefix: &str) -> io::Result<u64> {
        let bytes = self.query(prefix)?;
        if bytes.len() != self.width() || !bytes.iter().all(u8::is_ascii_digit) {
            return Err(bad("invalid CAT frequency digits"));
        }
        Ok(bytes.iter().fold(0, |v, b| v * 10 + u64::from(*b - b'0')))
    }
    pub(super) fn text_mode(&mut self) -> io::Result<u8> {
        match self.query(self.mode_prefix())?.as_slice() {
            [code] if code.is_ascii_hexdigit() => Ok(char::from(*code).to_digit(16).unwrap() as u8),
            _ => Err(bad("invalid CAT mode")),
        }
    }
    pub(super) fn text_set(&mut self, prefix: &str, hz: u64, mode: Option<u8>) -> io::Result<()> {
        self.send(format!("{prefix}{hz:0width$};", width = self.width()).as_bytes())?;
        if let Some(code) = mode {
            self.send(format!("{}{code:X};", self.mode_prefix()).as_bytes())?;
        }
        Ok(())
    }
}
