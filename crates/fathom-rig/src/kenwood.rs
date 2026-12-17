// SPDX-License-Identifier: MIT

//! Kenwood CAT over a TCP socket on loopback.
//!
//! Commands end with `;`. `FA` reads and sets the dial in hertz. `MD` reads
//! and sets the mode number. `TX` / `TX1` key and `RX` / `TX0` unkey. A
//! passive client answers those key commands with an error and writes nothing.

use std::io::{self, BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};

use crate::{require_loopback, CONNECT_TIMEOUT, IO_TIMEOUT};

/// A Kenwood CAT session.
pub struct Kenwood {
    stream: BufReader<TcpStream>,
    passive_rx: bool,
    keyed: bool,
}

impl Kenwood {
    /// Connect to a Kenwood CAT socket. The session starts passive.
    ///
    /// # Errors
    ///
    /// The address is not loopback, or nothing accepts the connection.
    pub fn connect(addr: SocketAddr) -> io::Result<Self> {
        require_loopback(addr)?;
        let stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)?;
        stream.set_read_timeout(Some(IO_TIMEOUT))?;
        stream.set_write_timeout(Some(IO_TIMEOUT))?;
        stream.set_nodelay(true)?;
        Ok(Self {
            stream: BufReader::new(stream),
            passive_rx: true,
            keyed: false,
        })
    }

    /// Passive receive refuses `TX`, `RX`, and `TXn`.
    pub fn set_passive_rx(&mut self, passive: bool) {
        self.passive_rx = passive;
    }

    /// Whether PTT commands are refused.
    #[must_use]
    pub fn is_passive_rx(&self) -> bool {
        self.passive_rx
    }

    /// Arm transmit. PTT commands are sent after this.
    pub fn arm_transmit(&mut self) {
        self.passive_rx = false;
    }

    /// Dial frequency in hertz.
    ///
    /// # Errors
    ///
    /// The radio did not answer with `FA` and digits.
    pub fn frequency_hz(&mut self) -> io::Result<u64> {
        let reply = self.transact("FA")?;
        let digits = reply.trim_start_matches("FA").trim_end_matches(';');
        digits
            .parse()
            .map_err(|_| io::Error::other(format!("Kenwood frequency '{reply}'")))
    }

    /// Set the dial to `hz`.
    ///
    /// # Errors
    ///
    /// The radio did not accept the command.
    pub fn set_frequency_hz(&mut self, hz: u64) -> io::Result<()> {
        let _ = self.transact(&format!("FA{hz:011}"))?;
        Ok(())
    }

    /// Mode token, such as `3` for CW on the common Kenwood map.
    ///
    /// # Errors
    ///
    /// The radio did not answer.
    pub fn mode(&mut self) -> io::Result<String> {
        let reply = self.transact("MD")?;
        Ok(reply
            .trim_start_matches("MD")
            .trim_end_matches(';')
            .to_string())
    }

    /// Set the mode token.
    ///
    /// # Errors
    ///
    /// The radio did not accept the command.
    pub fn set_mode(&mut self, mode: &str) -> io::Result<()> {
        let _ = self.transact(&format!("MD{mode}"))?;
        Ok(())
    }

    /// Whether this session has been told to transmit.
    ///
    /// Kenwood CAT has no separate PTT query on this path. The value is the
    /// last successful [`set_ptt`](Self::set_ptt). Refused while passive,
    /// before any byte is written.
    ///
    /// # Errors
    ///
    /// The session is passive.
    pub fn ptt(&self) -> io::Result<bool> {
        if self.passive_rx {
            Err(passive_error())
        } else {
            Ok(self.keyed)
        }
    }

    /// Key or unkey. Refused while passive, before any byte is written.
    ///
    /// # Errors
    ///
    /// The session is passive, or the radio did not accept the command.
    pub fn set_ptt(&mut self, on: bool) -> io::Result<()> {
        if self.passive_rx {
            return Err(passive_error());
        }
        let command = if on { "TX" } else { "RX" };
        let _ = self.transact(command)?;
        self.keyed = on;
        Ok(())
    }

    fn transact(&mut self, command: &str) -> io::Result<String> {
        if self.passive_rx && is_ptt_command(command) {
            return Err(passive_error());
        }
        let line = if command.ends_with(';') {
            command.to_string()
        } else {
            format!("{command};")
        };
        self.stream.get_mut().write_all(line.as_bytes())?;
        self.stream.get_mut().flush()?;
        read_frame(&mut self.stream)
    }
}

fn is_ptt_command(command: &str) -> bool {
    let verb = command.trim_end_matches(';').to_ascii_uppercase();
    matches!(verb.as_str(), "TX" | "RX" | "TX0" | "TX1" | "TX2")
}

fn passive_error() -> io::Error {
    io::Error::other("passive receive does not send PTT")
}

fn read_frame(stream: &mut impl BufRead) -> io::Result<String> {
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        if stream.read(&mut byte)? == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "Kenwood CAT closed",
            ));
        }
        buf.push(byte[0]);
        if byte[0] == b';' || buf.len() > 128 {
            break;
        }
    }
    String::from_utf8(buf).map_err(|_| io::Error::other("Kenwood CAT reply is not text"))
}

/// A loopback Kenwood stand-in for tests. It controls no radio.
pub mod fake {
    use std::io::{BufReader, Read, Write};
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::sync::{Arc, Mutex};
    use std::thread;

    /// What the fake has been told.
    #[derive(Debug)]
    pub struct State {
        /// Command bodies, without the trailing semicolon.
        pub commands: Vec<String>,
        /// Dial frequency in hertz.
        pub frequency: u64,
        /// Mode token.
        pub mode: String,
        /// Whether it was keyed.
        pub ptt: bool,
    }

    /// Serves until dropped.
    pub struct FakeKenwood {
        addr: SocketAddr,
        state: Arc<Mutex<State>>,
    }

    impl FakeKenwood {
        /// Bind `127.0.0.1` on a free port.
        #[must_use]
        pub fn start() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").expect("loopback");
            let addr = listener.local_addr().expect("addr");
            let state = Arc::new(Mutex::new(State {
                commands: Vec::new(),
                frequency: 14_025_000,
                mode: "3".into(),
                ptt: false,
            }));
            let shared = Arc::clone(&state);
            thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let shared = Arc::clone(&shared);
                    thread::spawn(move || serve(stream, &shared));
                }
            });
            Self { addr, state }
        }

        /// Where it listens.
        #[must_use]
        pub fn addr(&self) -> SocketAddr {
            self.addr
        }

        /// Current state.
        pub fn state(&self) -> std::sync::MutexGuard<'_, State> {
            self.state.lock().expect("fake")
        }
    }

    fn serve(stream: TcpStream, state: &Mutex<State>) {
        let Ok(mut out) = stream.try_clone() else {
            return;
        };
        let mut reader = BufReader::new(stream);
        loop {
            let mut buf = Vec::new();
            let mut byte = [0u8; 1];
            loop {
                if reader.read(&mut byte).ok() != Some(1) {
                    return;
                }
                if byte[0] == b';' {
                    break;
                }
                buf.push(byte[0]);
                if buf.len() > 128 {
                    return;
                }
            }
            let command = String::from_utf8_lossy(&buf).into_owned();
            let reply = {
                let mut state = state.lock().expect("fake");
                state.commands.push(command.clone());
                if command == "FA" {
                    format!("FA{:011};", state.frequency)
                } else if let Some(hz) = command.strip_prefix("FA") {
                    state.frequency = hz.parse().unwrap_or(state.frequency);
                    format!("FA{hz};")
                } else if command == "MD" {
                    format!("MD{};", state.mode)
                } else if let Some(mode) = command.strip_prefix("MD") {
                    state.mode = mode.to_string();
                    format!("MD{mode};")
                } else if command == "TX" || command == "TX1" {
                    state.ptt = true;
                    format!("{command};")
                } else if command == "RX" || command == "TX0" {
                    state.ptt = false;
                    format!("{command};")
                } else {
                    "?;".to_string()
                }
            };
            if out.write_all(reply.as_bytes()).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passive_receive_reads_the_dial_and_does_not_key() {
        let fake = fake::FakeKenwood::start();
        let mut radio = Kenwood::connect(fake.addr()).unwrap();
        assert!(radio.is_passive_rx());
        assert_eq!(radio.frequency_hz().unwrap(), 14_025_000);
        assert_eq!(radio.mode().unwrap(), "3");
        assert!(radio.set_ptt(true).is_err());
        radio.set_frequency_hz(7_074_000).unwrap();
        assert!(!fake.state().ptt);
        assert!(!fake
            .state()
            .commands
            .iter()
            .any(|command| command.starts_with("TX")));
        assert_eq!(fake.state().frequency, 7_074_000);
    }

    #[test]
    fn an_armed_session_keys_and_unkeys() {
        let fake = fake::FakeKenwood::start();
        let mut radio = Kenwood::connect(fake.addr()).unwrap();
        radio.arm_transmit();
        radio.set_ptt(true).unwrap();
        assert!(fake.state().ptt);
        radio.set_ptt(false).unwrap();
        assert!(!fake.state().ptt);
    }

    #[test]
    fn a_public_address_is_refused() {
        let addr = "192.0.2.8:4532".parse().unwrap();
        assert!(Kenwood::connect(addr).is_err());
    }
}
