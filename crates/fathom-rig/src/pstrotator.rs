// SPDX-License-Identifier: GPL-2.0-or-later

//! A client for PstRotator on this computer, which moves an antenna rotator.
//!
//! The messages are those of its user manual, chapter "UDP Control". Each is
//! one datagram, such as `<PST><AZIMUTH>85</AZIMUTH></PST>`. Only a question
//! is answered, and the answer goes to the next higher port: `AZ:085.0` and a
//! carriage return. So every command here is followed by a question, which
//! shows that the program is there.

use std::io::{self, ErrorKind};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

/// Port it listens on unless told otherwise.
pub const DEFAULT_PORT: u16 = 12_000;

/// Time for one answer.
const ANSWER: Duration = Duration::from_millis(1_500);
/// Time for an elevation from a program that never named one.
const ELEVATION: Duration = Duration::from_millis(300);

/// The program's control port. The port for the answers is opened by the
/// first command.
pub struct Client {
    addr: SocketAddr,
    socket: Option<UdpSocket>,
    /// It has named an elevation once. For azimuth only it never does.
    elevates: bool,
}

impl Client {
    /// A client for the program at `addr`. Nothing is sent yet.
    ///
    /// # Errors
    ///
    /// The address is not loopback, or has no port after it for the answers.
    pub fn new(addr: SocketAddr) -> io::Result<Self> {
        if addr.ip() != Ipv4Addr::LOCALHOST || matches!(addr.port(), 0 | u16::MAX) {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                format!("{addr} is not a port of PstRotator on this computer, such as 127.0.0.1:{DEFAULT_PORT}"),
            ));
        }
        Ok(Self {
            addr,
            socket: None,
            elevates: false,
        })
    }

    /// Azimuth and elevation in degrees. The elevation is 0 for a rotator
    /// that has none.
    ///
    /// # Errors
    ///
    /// Nothing answered, or another program has the port for the answers.
    pub fn position(&mut self) -> io::Result<(f64, f64)> {
        self.send("AZ?")?;
        let azimuth = self.answer("AZ:", ANSWER)?;
        self.send("EL?")?;
        let wait = if self.elevates { ANSWER } else { ELEVATION };
        match self.answer("EL:", wait) {
            Ok(elevation) => {
                self.elevates = true;
                Ok((azimuth, elevation))
            }
            Err(err) if err.kind() == ErrorKind::TimedOut && !self.elevates => Ok((azimuth, 0.0)),
            Err(err) => Err(err),
        }
    }

    /// Turn to a position, in whole degrees. This returns before the antenna
    /// gets there. The program leaves its own tracking first, or it would turn
    /// the antenna back.
    ///
    /// # Errors
    ///
    /// Nothing answered, or the program has no such position.
    pub fn point(&mut self, azimuth_deg: f64, elevation_deg: f64) -> io::Result<()> {
        if !(0.0..=360.0).contains(&azimuth_deg) || !(-90.0..=180.0).contains(&elevation_deg) {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "PstRotator has no such position",
            ));
        }
        let mut message = format!("<TRACK>0</TRACK><AZIMUTH>{}</AZIMUTH>", azimuth_deg.round());
        if self.elevates {
            // Adding zero turns -0 into 0.
            let elevation = elevation_deg.round() + 0.0;
            message += &format!("<ELEVATION>{elevation}</ELEVATION>");
        }
        self.send(&message)?;
        self.send("AZ?")?;
        self.answer("AZ:", ANSWER).map(drop)
    }

    /// Stop turning. The program also leaves its own tracking.
    ///
    /// # Errors
    ///
    /// Nothing answered.
    pub fn stop(&mut self) -> io::Result<()> {
        self.send("<STOP>1</STOP>")?;
        self.send("AZ?")?;
        self.answer("AZ:", ANSWER).map(drop)
    }

    fn send(&mut self, what: &str) -> io::Result<()> {
        let socket = match &self.socket {
            Some(socket) => socket,
            None => {
                let port = self.addr.port() + 1;
                let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, port)).map_err(|err| {
                    io::Error::new(
                        err.kind(),
                        format!(
                            "UDP port {port}, where PstRotator answers, cannot be opened: {err}"
                        ),
                    )
                })?;
                self.socket.insert(socket)
            }
        };
        socket
            .send_to(format!("<PST>{what}</PST>").as_bytes(), self.addr)
            .map(drop)
    }

    fn answer(&mut self, name: &str, within: Duration) -> io::Result<f64> {
        let Some(socket) = &self.socket else {
            return Err(ErrorKind::NotConnected.into());
        };
        let until = Instant::now() + within;
        let mut buf = [0; 256];
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::Error::new(
                    ErrorKind::TimedOut,
                    "PstRotator did not answer. Turn on UDP Control in its Setup menu",
                ));
            }
            socket.set_read_timeout(Some(left))?;
            // Windows reports a closed port here. The time decides.
            let Ok((len, from)) = socket.recv_from(&mut buf) else {
                std::thread::sleep(Duration::from_millis(5).min(left));
                continue;
            };
            if from.ip() != self.addr.ip() {
                continue;
            }
            let text = String::from_utf8_lossy(&buf[..len]);
            let degrees = text
                .split(['\r', '\n'])
                .filter_map(|line| line.trim().strip_prefix(name))
                // Some languages write a decimal comma.
                .filter_map(|value| value.trim().replace(',', ".").parse::<f64>().ok())
                .rfind(|degrees| (-360.0..=720.0).contains(degrees));
            if let Some(degrees) = degrees {
                return Ok(degrees);
            }
        }
    }
}

/// A stand-in for PstRotator on a loopback port. It turns nothing.
pub mod fake {
    use std::net::{SocketAddr, UdpSocket};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;

    /// What the fake has been told.
    #[derive(Debug, Default)]
    pub struct State {
        /// Every message but the questions, in order.
        pub commands: Vec<String>,
        /// Azimuth, and elevation when the rotator has one.
        pub position: (f64, Option<f64>),
        /// Answer nothing.
        pub stall: bool,
        quit: bool,
    }

    /// Serves until dropped.
    pub struct FakePstRotator {
        addr: SocketAddr,
        state: Arc<Mutex<State>>,
        join: Option<JoinHandle<()>>,
    }

    impl FakePstRotator {
        /// Start one on a loopback port with a free one after it.
        ///
        /// # Panics
        ///
        /// There is no such port.
        #[must_use]
        pub fn start() -> Self {
            let (socket, addr) = (0..100)
                .find_map(|_| {
                    let socket = UdpSocket::bind("127.0.0.1:0").ok()?;
                    let addr = socket.local_addr().ok()?;
                    UdpSocket::bind(("127.0.0.1", addr.port().checked_add(1)?)).ok()?;
                    Some((socket, addr))
                })
                .expect("two loopback ports");
            socket
                .set_read_timeout(Some(Duration::from_millis(20)))
                .expect("timeout");
            let state = Arc::new(Mutex::new(State::default()));
            let shared = Arc::clone(&state);
            let join = thread::spawn(move || {
                let mut buf = [0; 512];
                loop {
                    let got = socket.recv_from(&mut buf);
                    let mut state = shared.lock().unwrap_or_else(PoisonError::into_inner);
                    if state.quit {
                        return;
                    }
                    let Ok((len, from)) = got else { continue };
                    let text = String::from_utf8_lossy(&buf[..len]).into_owned();
                    let answer = match text.as_str() {
                        "<PST>AZ?</PST>" => Some(format!("AZ:{:05.1}\r", state.position.0)),
                        "<PST>EL?</PST>" => state.position.1.map(|el| format!("EL:{el:04.1}\r")),
                        _ => {
                            state.commands.push(text);
                            None
                        }
                    };
                    if let Some(answer) = answer.filter(|_| !state.stall) {
                        let to = (from.ip(), addr.port() + 1);
                        let _ = socket.send_to(answer.as_bytes(), to);
                    }
                }
            });
            Self {
                addr,
                state,
                join: Some(join),
            }
        }

        /// Where it listens.
        #[must_use]
        pub fn addr(&self) -> SocketAddr {
            self.addr
        }

        /// Its state.
        pub fn state(&self) -> MutexGuard<'_, State> {
            self.state.lock().unwrap_or_else(PoisonError::into_inner)
        }
    }

    impl Drop for FakePstRotator {
        fn drop(&mut self) {
            self.state().quit = true;
            if let Some(join) = self.join.take() {
                let _ = join.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::FakePstRotator;
    use super::*;

    #[test]
    fn it_reads_turns_and_stops() {
        let program = FakePstRotator::start();
        program.state().position = (123.4, Some(5.5));
        let mut client = Client::new(program.addr()).unwrap();
        assert_eq!(client.position().unwrap(), (123.4, 5.5));
        client.point(84.6, -0.2).unwrap();
        client.stop().unwrap();
        assert!(client.point(-10.0, 0.0).is_err());
        assert!(client.point(f64::NAN, 0.0).is_err());
        assert_eq!(
            program.state().commands,
            [
                "<PST><TRACK>0</TRACK><AZIMUTH>85</AZIMUTH><ELEVATION>0</ELEVATION></PST>",
                "<PST><STOP>1</STOP></PST>"
            ]
        );
        // An elevation that stays away is not taken for the horizon.
        program.state().position.1 = None;
        assert!(client.position().is_err());
    }

    #[test]
    fn a_rotator_without_elevation_is_never_told_one() {
        let program = FakePstRotator::start();
        program.state().position = (7.0, None);
        let mut client = Client::new(program.addr()).unwrap();
        assert_eq!(client.position().unwrap(), (7.0, 0.0));
        client.point(360.0, 45.0).unwrap();
        assert_eq!(
            program.state().commands,
            ["<PST><TRACK>0</TRACK><AZIMUTH>360</AZIMUTH></PST>"]
        );
    }

    #[test]
    fn silence_and_a_taken_port_are_told() {
        let program = FakePstRotator::start();
        program.state().stall = true;
        let mut client = Client::new(program.addr()).unwrap();
        // The stop is sent, but nothing shows that it arrived.
        assert_eq!(client.stop().unwrap_err().kind(), ErrorKind::TimedOut);
        let mut second = Client::new(program.addr()).unwrap();
        let taken = second.position().unwrap_err().to_string();
        assert!(taken.contains("where PstRotator answers"), "{taken}");
    }

    #[test]
    fn only_this_computer_is_taken() {
        for bad in [
            "192.168.1.5:12000",
            "127.0.0.1:0",
            "127.0.0.1:65535",
            "[::1]:12000",
        ] {
            assert!(Client::new(bad.parse().unwrap()).is_err(), "{bad}");
        }
    }
}
