// SPDX-License-Identifier: GPL-2.0-or-later

use super::{bad, ModeCommand, Protocol, Session};
use crate::IO_TIMEOUT;
use std::{io, time::Instant};

impl Session {
    fn mode_command(&self) -> ModeCommand {
        match self.profile.protocol {
            Protocol::Text { mode, .. } => mode,
            Protocol::Civ { .. } => unreachable!("text command on a CI-V radio"),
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
        let fits = match self.digits {
            Some(digits) => bytes.len() == digits,
            None => matches!(bytes.len(), 8 | 9),
        };
        if !fits || !bytes.iter().all(u8::is_ascii_digit) {
            return Err(bad("invalid CAT frequency digits"));
        }
        self.digits = Some(bytes.len());
        Ok(number(&bytes))
    }

    pub(super) fn text_mode(&mut self) -> io::Result<u8> {
        let reply = match self.mode_command() {
            ModeCommand::Md => self.query("MD")?,
            ModeCommand::Md0 => self.query("MD0")?,
            ModeCommand::Om0 => self.query("OM0")?,
            ModeCommand::Sf0 => {
                let reply = self.query("SF0")?;
                match reply.split_at_checked(11) {
                    Some((hz, mode)) if hz.iter().all(u8::is_ascii_digit) => mode.to_vec(),
                    _ => return Err(bad("invalid CAT frequency and mode")),
                }
            }
        };
        // Codes go on after 9 with A, and on some radios past F.
        match reply.as_slice() {
            [code @ (b'0'..=b'9')] => Ok(code - b'0'),
            [code @ (b'A'..=b'Z')] => Ok(code - b'A' + 10),
            _ => Err(bad("invalid CAT mode")),
        }
    }

    pub(super) fn text_set(&mut self, prefix: &str, hz: u64, mode: Option<u8>) -> io::Result<()> {
        // The radio's own reply shows how long a frequency is. A command of
        // the wrong length would be refused or read as another frequency.
        let width = match self.digits {
            Some(digits) => digits,
            None => {
                self.text_frequency(prefix)?;
                self.digits.unwrap_or(9)
            }
        };
        let code = mode.map(|n| char::from(if n < 10 { b'0' + n } else { b'A' + n - 10 }));
        let set = match (self.mode_command(), code) {
            (_, None) => format!("{prefix}{hz:0width$};"),
            (ModeCommand::Sf0, Some(code)) => format!("SF0{hz:011}{code};"),
            (ModeCommand::Md, Some(code)) => format!("{prefix}{hz:0width$};MD{code};"),
            (ModeCommand::Md0, Some(code)) => format!("{prefix}{hz:0width$};MD0{code};"),
            (ModeCommand::Om0, Some(code)) => format!("{prefix}{hz:0width$};OM0{code};"),
        };
        self.send(set.as_bytes())
    }
}

fn number(digits: &[u8]) -> u64 {
    digits.iter().fold(0, |v, b| v * 10 + u64::from(*b - b'0'))
}
