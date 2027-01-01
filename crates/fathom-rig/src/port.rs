// SPDX-License-Identifier: GPL-2.0-or-later

//! One serial port, or something else that carries its bytes.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serial2::SerialPort;

use crate::icomnet::{Login, Network};
use crate::{require_loopback, CONNECT_TIMEOUT, IO_TIMEOUT};

/// Where a device is. Nothing is searched for.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Port {
    Serial {
        path: PathBuf,
        baud: u32,
    },
    Bridge(SocketAddr),
    /// The CI-V port of an Icom radio on the network.
    Network(Login),
}

impl Port {
    /// Look at the setting without touching the port.
    pub(crate) fn validate(&self) -> io::Result<()> {
        let invalid = |message| Err(io::Error::new(io::ErrorKind::InvalidInput, message));
        match self {
            Port::Bridge(addr) if addr.port() == 0 => invalid("a bridge needs a nonzero port"),
            Port::Bridge(addr) => require_loopback(*addr),
            Port::Serial { path, baud } if path.as_os_str().is_empty() || *baud == 0 => {
                invalid("a serial port needs a path and a positive baud rate")
            }
            Port::Serial { .. } => Ok(()),
            Port::Network(login) => login.validate(),
        }
    }

    pub(crate) fn open(&self) -> io::Result<Wire> {
        Ok(match self {
            Port::Bridge(addr) => {
                let stream = TcpStream::connect_timeout(addr, CONNECT_TIMEOUT)?;
                stream.set_write_timeout(Some(IO_TIMEOUT))?;
                stream.set_nodelay(true)?;
                Wire::Bridge(stream)
            }
            Port::Network(login) => Wire::Network(Network::open(login)?),
            Port::Serial { path, baud } => {
                let mut device = SerialPort::open(path, *baud)?;
                device.set_write_timeout(IO_TIMEOUT)?;
                Wire::Serial(device)
            }
        })
    }
}

/// An open port.
pub(crate) enum Wire {
    Serial(SerialPort),
    Bridge(TcpStream),
    Network(Network),
}

impl Wire {
    pub(crate) fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        match self {
            Wire::Bridge(s) => s.write_all(bytes),
            Wire::Serial(s) => s.write_all(bytes),
            Wire::Network(n) => n.send(bytes),
        }
    }

    /// The next byte, if it comes before `deadline`.
    pub(crate) fn byte(&mut self, deadline: Instant) -> io::Result<u8> {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.as_millis() == 0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let mut byte = [0];
        match self {
            Wire::Network(n) => return n.byte(deadline),
            Wire::Bridge(s) => s
                .set_read_timeout(Some(left))
                .and_then(|()| s.read_exact(&mut byte)),
            Wire::Serial(s) => s
                .set_read_timeout(left)
                .and_then(|()| s.read_exact(&mut byte)),
        }?;
        Ok(byte[0])
    }

    /// Drop what came without being asked for.
    pub(crate) fn drain(&mut self) -> io::Result<()> {
        match self {
            Wire::Serial(s) => s.discard_input_buffer(),
            Wire::Network(n) => {
                n.drain();
                Ok(())
            }
            Wire::Bridge(s) => {
                s.set_nonblocking(true)?;
                let mut junk = [0; 256];
                // Bounded, so that a device that never stops cannot hold it.
                let mut result = Ok(());
                for _ in 0..64 {
                    match s.read(&mut junk) {
                        Ok(0) => {
                            result = Err(io::ErrorKind::UnexpectedEof.into());
                            break;
                        }
                        Ok(_) => {}
                        Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                        Err(err) => {
                            result = Err(err);
                            break;
                        }
                    }
                }
                s.set_nonblocking(false)?;
                result
            }
        }
    }
}

/// A slow or odd reply leaves a port open. Anything else closes it.
pub(crate) fn lost(err: &io::Error) -> bool {
    use io::ErrorKind::{Interrupted, InvalidData, TimedOut, WouldBlock};
    !matches!(
        err.kind(),
        Interrupted | TimedOut | WouldBlock | InvalidData
    )
}

/// How long to wait before a lost port is opened again.
pub(crate) const REOPEN_EVERY: Duration = Duration::from_secs(2);
