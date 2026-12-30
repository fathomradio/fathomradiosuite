// SPDX-License-Identifier: GPL-2.0-or-later

//! FathomRig. Native CAT on an explicitly selected serial port or local bridge.
//! The session exposes typed operations only. There is no raw command or key path.
mod civ;
mod text;
pub use civ::{Level, ReceiverSwitch};

use crate::{require_loopback, CONNECT_TIMEOUT, IO_TIMEOUT};
use serial2::SerialPort;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How long to wait before a lost port is opened again.
const REOPEN_EVERY: Duration = Duration::from_secs(2);

/// Experimental profiles. The name selects a protocol, never a detected identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Model {
    Ic7300,
    Ts590Sg,
    Ft991A,
    K3,
}

/// The operations available for an explicitly selected profile.
#[derive(Debug)]
pub struct Profile {
    pub model: Model,
    pub id: &'static str,
    pub modes: &'static [(&'static str, u8)],
    pub second_dial: bool,
    pub max_hz: u64,
}

const BASE: &[(&str, u8)] = &[
    ("LSB", 1),
    ("USB", 2),
    ("CW", 3),
    ("FM", 4),
    ("AM", 5),
    ("FSK", 6),
    ("CWR", 7),
    ("FSKR", 9),
];
const YAESU: &[(&str, u8)] = &[
    ("LSB", 1),
    ("USB", 2),
    ("CW", 3),
    ("FM", 4),
    ("AM", 5),
    ("RTTY", 6),
    ("CWR", 7),
    ("DATAL", 8),
    ("RTTYR", 9),
    ("DATAFM", 10),
    ("FMN", 11),
    ("DATAU", 12),
    ("AMN", 13),
    ("C4FM", 14),
];
const ICOM: &[(&str, u8)] = &[
    ("LSB", 0),
    ("USB", 1),
    ("AM", 2),
    ("CW", 3),
    ("RTTY", 4),
    ("FM", 5),
    ("CWR", 7),
    ("RTTYR", 8),
];
const ELECRAFT: &[(&str, u8)] = &[
    ("LSB", 1),
    ("USB", 2),
    ("CW", 3),
    ("FM", 4),
    ("AM", 5),
    ("DATA", 6),
    ("CWR", 7),
    ("DATAR", 9),
];

pub static PROFILES: &[Profile] = &[
    Profile {
        model: Model::Ic7300,
        id: "ic-7300",
        modes: ICOM,
        second_dial: false,
        max_hz: 74_800_000,
    },
    Profile {
        model: Model::Ts590Sg,
        id: "ts-590sg",
        modes: BASE,
        second_dial: true,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::Ft991A,
        id: "ft-991a",
        modes: YAESU,
        second_dial: true,
        max_hz: 470_000_000,
    },
    Profile {
        model: Model::K3,
        id: "k3",
        modes: ELECRAFT,
        second_dial: true,
        max_hz: 54_000_000,
    },
];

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

/// No discovery or serial control-line probing.
#[derive(Clone, Debug)]
pub enum Port {
    Serial { path: PathBuf, baud: u32 },
    Bridge(SocketAddr),
}

#[derive(Clone, Debug)]
pub struct Options {
    pub model: Model,
    pub port: Port,
    /// Override the IC-7300 default of 0x94.
    pub civ_address: Option<u8>,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
fn bad(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

enum Wire {
    Serial(SerialPort),
    Bridge(TcpStream),
}

/// One owner serializes all requests and reads back changes.
pub struct Session {
    options: Options,
    profile: &'static Profile,
    /// None once the port is gone.
    wire: Option<Wire>,
    address: u8,
    /// When the port may be opened again.
    reopen_at: Instant,
}

impl Options {
    /// Validate all options before touching any port.
    pub fn validate(&self) -> io::Result<()> {
        if let Some(addr) = self.civ_address {
            if self.model != Model::Ic7300 || !(1..=0xdf).contains(&addr) {
                return Err(invalid("CI-V address requires ic-7300 and hex 01..DF"));
            }
        }
        match &self.port {
            Port::Bridge(addr) if addr.port() == 0 => {
                Err(invalid("CAT bridge needs a nonzero port"))
            }
            Port::Bridge(addr) => require_loopback(*addr),
            Port::Serial { path, baud } if path.as_os_str().is_empty() || *baud == 0 => {
                Err(invalid("serial CAT needs a path and positive baud rate"))
            }
            Port::Serial { .. } => Ok(()),
        }
    }

    pub fn connect(&self) -> io::Result<Session> {
        self.validate()?;
        Ok(Session::over(self.clone(), self.open()?))
    }

    fn open(&self) -> io::Result<Wire> {
        Ok(match &self.port {
            Port::Bridge(addr) => {
                let stream = TcpStream::connect_timeout(addr, CONNECT_TIMEOUT)?;
                stream.set_write_timeout(Some(IO_TIMEOUT))?;
                stream.set_nodelay(true)?;
                Wire::Bridge(stream)
            }
            Port::Serial { path, baud } => {
                let mut device = SerialPort::open(path, *baud)?;
                device.set_write_timeout(IO_TIMEOUT)?;
                Wire::Serial(device)
            }
        })
    }
}

impl Session {
    fn over(options: Options, wire: Wire) -> Self {
        Self {
            profile: options.model.profile(),
            address: options.civ_address.unwrap_or(0x94),
            options,
            wire: Some(wire),
            reopen_at: Instant::now(),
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
        let opened = self.options.open();
        self.reopen_at = Instant::now() + REOPEN_EVERY;
        self.wire = Some(opened?);
        Ok(())
    }

    /// A slow or odd reply leaves the port open. Anything else closes it.
    fn note<T>(&mut self, result: io::Result<T>) -> io::Result<T> {
        use io::ErrorKind::{Interrupted, TimedOut, WouldBlock};
        if let Err(err) = &result {
            if !matches!(err.kind(), Interrupted | TimedOut | WouldBlock) {
                self.wire = None;
                self.reopen_at = Instant::now() + REOPEN_EVERY;
            }
        }
        result
    }

    #[must_use]
    pub fn profile(&self) -> &'static Profile {
        self.profile
    }

    fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        let sent = match &mut self.wire {
            None => return Err(io::ErrorKind::NotConnected.into()),
            Some(Wire::Bridge(s)) => s.write_all(bytes),
            Some(Wire::Serial(s)) => s.write_all(bytes),
        };
        self.note(sent)
    }

    // Limit both the frame length and total elapsed time even with unsolicited data.
    fn frame(&mut self, end: u8, deadline: Instant) -> io::Result<Vec<u8>> {
        let mut out = Vec::with_capacity(24);
        let mut byte = [0];
        while out.len() < 96 {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.as_millis() == 0 {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let read = match &mut self.wire {
                None => return Err(io::ErrorKind::NotConnected.into()),
                Some(Wire::Bridge(s)) => s
                    .set_read_timeout(Some(left))
                    .and_then(|()| s.read_exact(&mut byte)),
                Some(Wire::Serial(s)) => s
                    .set_read_timeout(left)
                    .and_then(|()| s.read_exact(&mut byte)),
            };
            self.note(read)?;
            if byte[0] == end {
                return Ok(out);
            }
            out.push(byte[0]);
        }
        Err(bad("oversized CAT reply"))
    }

    pub fn frequency_hz(&mut self) -> io::Result<u64> {
        let hz = if self.profile.model == Model::Ic7300 {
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
        let code = if self.profile.model == Model::Ic7300 {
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
        if self.profile.model == Model::Ic7300 {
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
