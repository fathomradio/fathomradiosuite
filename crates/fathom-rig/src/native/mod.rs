// SPDX-License-Identifier: GPL-2.0-or-later

//! FathomRig. Native CAT on an explicitly selected serial port or local bridge.
//! The session exposes typed operations only. There is no raw command or key path.
mod civ;
mod profiles;
mod scope;
mod text;
pub use civ::{Level, ReceiverSwitch};

pub use crate::port::Port;
use crate::port::{lost, Wire, REOPEN_EVERY};
use std::io;
use std::time::Instant;

pub use scope::{Sweep, SCOPE_BAUD, SCOPE_WIDTHS};

pub use profiles::{ModeCommand, Model, Profile, Protocol, PROFILES};

impl Model {
    #[must_use]
    pub fn profile(self) -> &'static Profile {
        PROFILES
            .iter()
            .find(|p| p.model == self)
            .expect("every model has a profile")
    }
}
impl std::str::FromStr for Model {
    type Err = String;
    fn from_str(id: &str) -> Result<Self, String> {
        PROFILES
            .iter()
            .find(|p| p.id.eq_ignore_ascii_case(id))
            .map(|p| p.model)
            .ok_or_else(|| format!("unknown FathomRig profile {id}, see --list-native"))
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    pub model: Model,
    pub port: Port,
    /// Override the CI-V address that the profile starts from.
    pub civ_address: Option<u8>,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
fn bad(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// One owner serializes all requests and reads back changes.
pub struct Session {
    options: Options,
    profile: &'static Profile,
    /// None once the port is gone.
    wire: Option<Wire>,
    address: u8,
    /// Digits in a text frequency. None until the radio has shown it.
    digits: Option<usize>,
    /// When the port may be opened again.
    reopen_at: Instant,
    /// The band scope while it is read.
    scope: Option<scope::Scope>,
}

impl Options {
    /// Validate all options before touching any port.
    pub fn validate(&self) -> io::Result<()> {
        let civ = matches!(self.model.profile().protocol, Protocol::Civ { .. });
        if matches!(self.port, Port::Network(_)) && !civ {
            return Err(invalid("only Icom radios are reached over the network"));
        }
        if let Some(addr) = self.civ_address {
            if !civ || !(1..=0xdf).contains(&addr) {
                return Err(invalid(
                    "CI-V address requires a CI-V profile and hex 01..DF",
                ));
            }
        }
        self.port.validate()
    }

    pub fn connect(&self) -> io::Result<Session> {
        self.validate()?;
        Ok(Session::over(self.clone(), self.port.open()?))
    }
}

impl Session {
    fn over(options: Options, wire: Wire) -> Self {
        let profile = options.model.profile();
        let (address, digits) = match profile.protocol {
            Protocol::Civ { address } => (options.civ_address.unwrap_or(address), None),
            Protocol::Text { digits, .. } => (0, digits),
        };
        Self {
            profile,
            address,
            digits,
            options,
            wire: Some(wire),
            reopen_at: Instant::now(),
            scope: None,
        }
    }

    /// Open the port again when it is gone. Only the chosen port is tried, and
    /// nothing is sent. A request that failed is never sent again, so read the
    /// dial next.
    ///
    /// # Errors
    ///
    /// The port is still gone, or was tried less than two seconds ago.
    pub fn reconnect(&mut self) -> io::Result<()> {
        if self.wire.is_some() {
            return Ok(());
        }
        if Instant::now() < self.reopen_at {
            return Err(io::ErrorKind::NotConnected.into());
        }
        let opened = self.options.port.open();
        self.reopen_at = Instant::now() + REOPEN_EVERY;
        self.wire = Some(opened?);
        Ok(())
    }

    /// A slow or odd reply leaves the port open. Anything else closes it.
    fn note<T>(&mut self, result: io::Result<T>) -> io::Result<T> {
        if result.as_ref().is_err_and(lost) {
            self.wire = None;
            self.scope = None;
            self.reopen_at = Instant::now() + REOPEN_EVERY;
        }
        result
    }

    #[must_use]
    pub fn profile(&self) -> &'static Profile {
        self.profile
    }

    fn civ_radio(&self) -> bool {
        matches!(self.profile.protocol, Protocol::Civ { .. })
    }

    fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        let sent = match &mut self.wire {
            None => return Err(io::ErrorKind::NotConnected.into()),
            Some(wire) => wire.send(bytes),
        };
        self.note(sent)
    }

    // Limit both the frame length and total elapsed time even with unsolicited data.
    fn frame(&mut self, end: u8, deadline: Instant) -> io::Result<Vec<u8>> {
        let mut out = Vec::with_capacity(24);
        self.rest_of_frame(&mut out, end, deadline)?;
        Ok(out)
    }

    fn rest_of_frame(&mut self, out: &mut Vec<u8>, end: u8, deadline: Instant) -> io::Result<()> {
        let longest = if self.civ_radio() { scope::LONGEST } else { 96 };
        while out.len() < longest {
            match self.byte(deadline)? {
                byte if byte == end => return Ok(()),
                byte => out.push(byte),
            }
        }
        Err(bad("oversized CAT reply"))
    }

    fn byte(&mut self, deadline: Instant) -> io::Result<u8> {
        let read = match &mut self.wire {
            None => return Err(io::ErrorKind::NotConnected.into()),
            Some(wire) => wire.byte(deadline),
        };
        self.note(read)
    }

    pub fn frequency_hz(&mut self) -> io::Result<u64> {
        let hz = if self.civ_radio() {
            self.civ_frequency()?
        } else {
            self.text_frequency("FA")?
        };
        self.check_hz(hz)
            .map_err(|_| bad("invalid frequency reply"))?;
        Ok(hz)
    }

    fn check_hz(&self, hz: u64) -> io::Result<()> {
        if hz == 0 || hz > self.profile.max_hz {
            return Err(invalid("frequency outside profile bounds"));
        }
        Ok(())
    }

    pub fn mode(&mut self) -> io::Result<&'static str> {
        let code = if self.civ_radio() {
            self.civ_mode()?
        } else {
            self.text_mode()?
        };
        self.profile
            .modes
            .iter()
            .find(|(_, value)| *value == code)
            .map(|(name, _)| *name)
            .ok_or_else(|| bad("unknown mode reply"))
    }

    /// Validate both fields before the first write. Only return confirmed settings.
    pub fn tune(&mut self, hz: u64, mode: Option<&str>) -> io::Result<(u64, &'static str)> {
        self.check_hz(hz)?;
        let requested = mode
            .map(|name| {
                self.profile
                    .modes
                    .iter()
                    .copied()
                    .find(|(m, _)| m.eq_ignore_ascii_case(name))
                    .ok_or_else(|| invalid("unsupported mode for this profile"))
            })
            .transpose()?;
        let code = requested.map(|(_, v)| v);
        if self.civ_radio() {
            self.civ_set(hz, code)?;
        } else {
            self.text_set("FA", hz, code)?;
        }
        let read = self.frequency_hz()?;
        let actual = self.mode()?;
        if hz != read || requested.is_some_and(|(name, _)| name != actual) {
            return Err(bad("radio readback differs from requested dial or mode"));
        }
        Ok((read, actual))
    }

    /// Read or set VFO B without changing the currently selected VFO.
    pub fn second_dial(&mut self, set: Option<u64>) -> io::Result<u64> {
        if !self.profile.second_dial {
            return Err(io::ErrorKind::Unsupported.into());
        }
        if let Some(hz) = set {
            self.check_hz(hz)?;
            self.text_set("FB", hz, None)?;
        }
        let read = self.text_frequency("FB")?;
        self.check_hz(read)
            .map_err(|_| bad("invalid second dial reply"))?;
        if set.is_some_and(|hz| hz != read) {
            return Err(bad("VFO B readback mismatch"));
        }
        Ok(read)
    }
}

#[cfg(test)]
mod tests;
