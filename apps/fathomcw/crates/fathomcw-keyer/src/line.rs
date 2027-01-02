//! The radio's key closed by a line of a serial port.
//!
//! The DTR or RTS line drives a transistor or an opto-coupler across the
//! radio's key jack. A raised line closes the key. The radio is in CW and
//! makes the signal itself; the station still switches it to transmit.

use std::io;
use std::path::Path;
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::keyer::{KeyLine, ToneOut};

/// Longer than any dash. The slowest one takes 0.72 s.
const LONGEST_DOWN: Duration = Duration::from_millis(1_500);
/// How often a closed key is looked at.
const LOOK: Duration = Duration::from_millis(50);

/// Which line of the port closes the key. The other one stays down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyOn {
    #[default]
    Dtr,
    Rts,
}

impl std::str::FromStr for KeyOn {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        match text.to_ascii_lowercase().as_str() {
            "dtr" => Ok(Self::Dtr),
            "rts" => Ok(Self::Rts),
            _ => Err("the key line is dtr or rts".into()),
        }
    }
}

/// Something that closes the key: a serial port, or a test.
trait Wire: Send + 'static {
    fn close_key(&mut self, down: bool) -> io::Result<()>;
}

struct Port {
    port: serial2::SerialPort,
    on: KeyOn,
}

impl Wire for Port {
    fn close_key(&mut self, down: bool) -> io::Result<()> {
        match self.on {
            KeyOn::Dtr => self.port.set_dtr(down),
            KeyOn::Rts => self.port.set_rts(down),
        }
    }
}

struct Held<W> {
    wire: W,
    /// When the key closed.
    since: Option<Instant>,
    fault: Option<String>,
}

impl<W: Wire> Held<W> {
    fn set(&mut self, down: bool) -> io::Result<()> {
        if down {
            if let Some(fault) = &self.fault {
                return Err(io::Error::other(fault.clone()));
            }
            // Counted from before the line rises, and also when raising it
            // failed: nobody knows then what the line did.
            self.since = Some(self.since.unwrap_or_else(Instant::now));
        }
        let done = self.wire.close_key(down);
        match &done {
            Ok(()) if !down => self.since = None,
            Ok(()) => {}
            Err(err) => self.fault = Some(format!("the key line failed: {err}")),
        }
        done
    }

    /// Open a key that nobody opened in time.
    fn check(&mut self) {
        if self.since.is_some_and(|at| at.elapsed() > LONGEST_DOWN) {
            let _ = self.set(false);
            self.fault = Some("the key was held for too long".into());
        }
    }
}

/// A key line that opens by itself when it is dropped or held for too long.
struct Line<W: Wire> {
    held: Arc<Mutex<Held<W>>>,
}

impl<W: Wire> Line<W> {
    fn new(wire: W) -> io::Result<Self> {
        let mut held = Held {
            wire,
            since: None,
            fault: None,
        };
        held.set(false)?;
        let held = Arc::new(Mutex::new(held));
        let watched: Weak<_> = Arc::downgrade(&held);
        // Its own thread, for when the keyer's hangs with the key closed.
        thread::Builder::new()
            .name("key-watch".into())
            .spawn(move || {
                while let Some(held) = watched.upgrade() {
                    held.lock().check();
                    drop(held);
                    thread::sleep(LOOK);
                }
            })?;
        Ok(Self { held })
    }
}

impl<W: Wire> Drop for Line<W> {
    fn drop(&mut self) {
        let _ = self.held.lock().set(false);
    }
}

impl<W: Wire> KeyLine for Line<W> {
    fn set(&mut self, down: bool) -> io::Result<()> {
        self.held.lock().set(down)
    }
}

impl<W: Wire> ToneOut for Line<W> {
    fn rate(&self) -> u32 {
        8_000
    }

    fn queued(&mut self) -> io::Result<usize> {
        match &self.held.lock().fault {
            Some(fault) => Err(io::Error::other(fault.clone())),
            None => Ok(0),
        }
    }

    fn write(&mut self, _samples: &[f32]) -> io::Result<()> {
        Err(io::Error::other("a key line plays no tone"))
    }

    fn key(&mut self) -> Option<&mut dyn KeyLine> {
        Some(self)
    }
}

/// Serial ports the key could be on, by the names [`open_line`] takes.
///
/// # Errors
///
/// When the system cannot list them.
pub fn key_ports() -> Result<Vec<String>, String> {
    let ports = serial2::SerialPort::available_ports().map_err(|err| err.to_string())?;
    let mut ports: Vec<String> = ports
        .into_iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    ports.sort();
    Ok(ports)
}

/// Open a serial port with nothing else on it and hold both its lines down.
///
/// Most systems raise both lines for a moment as they open the port.
///
/// # Errors
///
/// When the port cannot be opened, or has no control lines.
pub fn open_line(port: &str, on: KeyOn) -> Result<Box<dyn ToneOut>, String> {
    let opened = || -> io::Result<Line<Port>> {
        let port =
            serial2::SerialPort::open(Path::new(port), |mut settings: serial2::Settings| {
                settings.set_raw();
                settings.set_baud_rate(9_600)?;
                // The system takes both lines down when the port closes, also
                // when this process is killed.
                #[cfg(unix)]
                {
                    settings.as_termios_mut().c_cflag |= libc::HUPCL;
                }
                Ok(settings)
            })?;
        port.set_dtr(false)?;
        port.set_rts(false)?;
        Line::new(Port { port, on })
    };
    opened()
        .map(|line| Box::new(line) as Box<dyn ToneOut>)
        .map_err(|err| format!("{port}: {err}"))
}

/// Open the key line on `port` when there is one, or else the sound card.
///
/// # Errors
///
/// When it cannot be opened.
pub fn open_output(
    port: Option<&str>,
    on: KeyOn,
    card: Option<&str>,
) -> Result<Box<dyn ToneOut>, String> {
    match port.map(str::trim).filter(|port| !port.is_empty()) {
        Some(port) => open_line(port, on),
        None => crate::open_card(card),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
    struct Fake {
        down: Arc<Mutex<Vec<bool>>>,
        broken: Arc<Mutex<bool>>,
    }

    impl Wire for Fake {
        fn close_key(&mut self, down: bool) -> io::Result<()> {
            if *self.broken.lock() {
                return Err(io::Error::other("the adapter is gone"));
            }
            self.down.lock().push(down);
            Ok(())
        }
    }

    #[test]
    fn a_key_held_for_too_long_opens_by_itself_and_stays_open() {
        let fake = Fake::default();
        let mut line = Line::new(fake.clone()).unwrap();
        assert_eq!(*fake.down.lock(), [false], "it starts open");
        line.set(true).unwrap();
        thread::sleep(LONGEST_DOWN + LOOK * 6);
        assert_eq!(*fake.down.lock(), [false, true, false]);
        assert!(line.queued().unwrap_err().to_string().contains("too long"));
        assert!(line.set(true).is_err());
        assert_eq!(fake.down.lock().last(), Some(&false));
    }

    #[test]
    fn dropping_the_line_opens_the_key() {
        let fake = Fake::default();
        let mut line = Line::new(fake.clone()).unwrap();
        line.set(true).unwrap();
        drop(line);
        assert_eq!(fake.down.lock().last(), Some(&false));
    }

    #[test]
    fn a_line_that_fails_is_never_closed_again() {
        let fake = Fake::default();
        let mut line = Line::new(fake.clone()).unwrap();
        *fake.broken.lock() = true;
        assert!(line.set(true).is_err());
        *fake.broken.lock() = false;
        assert!(line.queued().unwrap_err().to_string().contains("gone"));
        assert!(line.set(true).is_err());
        // Opening it is always tried.
        line.set(false).unwrap();
        assert_eq!(*fake.down.lock(), [false, false]);
    }

    #[test]
    fn a_port_that_is_not_there_is_named() {
        let why = open_line("/dev/no-such-port", KeyOn::Dtr).err().unwrap();
        assert!(why.starts_with("/dev/no-such-port: "), "{why}");
        assert_eq!("RTS".parse(), Ok(KeyOn::Rts));
        assert!("cts".parse::<KeyOn>().is_err());
    }
}
