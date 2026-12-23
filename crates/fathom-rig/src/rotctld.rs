// SPDX-License-Identifier: MIT

//! A client for Hamlib's rotctld, which moves an antenna rotator.
//!
//! Commands are one line each. `p` answers with azimuth and elevation, one
//! per line. `P` and `S` answer `RPRT 0` or `RPRT -n`.

use std::io::{self, BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};

use crate::{require_loopback, CONNECT_TIMEOUT, IO_TIMEOUT};

/// Port rotctld listens on unless told otherwise.
pub const DEFAULT_PORT: u16 = 4533;

/// A connection to rotctld. After an error the next command connects again.
pub struct Client {
    addr: SocketAddr,
    stream: Option<BufReader<TcpStream>>,
}

impl Client {
    /// A client for the rotctld at `addr`. Nothing is sent yet.
    ///
    /// # Errors
    ///
    /// The address is not loopback.
    pub fn new(addr: SocketAddr) -> io::Result<Self> {
        require_loopback(addr)?;
        Ok(Self { addr, stream: None })
    }

    /// Azimuth and elevation in degrees.
    ///
    /// # Errors
    ///
    /// Nothing answered, or not with a position.
    pub fn position(&mut self) -> io::Result<(f64, f64)> {
        let lines = self.exchange("p", 2)?;
        let degrees = |text: &str| text.parse::<f64>().ok().filter(|d| d.is_finite());
        degrees(&lines[0])
            .zip(degrees(&lines[1]))
            .ok_or_else(|| io::Error::other("rotctld did not answer with a position"))
    }

    /// Turn to a position. This returns before the antenna gets there.
    ///
    /// # Errors
    ///
    /// Nothing answered, or the rotator refused.
    pub fn point(&mut self, azimuth_deg: f64, elevation_deg: f64) -> io::Result<()> {
        self.exchange(&format!("P {azimuth_deg:.2} {elevation_deg:.2}"), 1)?;
        Ok(())
    }

    /// Stop turning.
    ///
    /// # Errors
    ///
    /// Nothing answered, or the rotator refused.
    pub fn stop(&mut self) -> io::Result<()> {
        self.exchange("S", 1)?;
        Ok(())
    }

    fn exchange(&mut self, command: &str, lines: usize) -> io::Result<Vec<String>> {
        let answer = self.try_exchange(command, lines);
        if answer.is_err() {
            // A late answer must not be read as the next one's.
            self.stream = None;
        }
        answer
    }

    fn try_exchange(&mut self, command: &str, lines: usize) -> io::Result<Vec<String>> {
        if self.stream.is_none() {
            let stream = TcpStream::connect_timeout(&self.addr, CONNECT_TIMEOUT)?;
            stream.set_read_timeout(Some(IO_TIMEOUT))?;
            stream.set_write_timeout(Some(IO_TIMEOUT))?;
            stream.set_nodelay(true)?;
            self.stream = Some(BufReader::new(stream));
        }
        let stream = self.stream.as_mut().expect("connected");
        stream
            .get_mut()
            .write_all(format!("{command}\n").as_bytes())?;
        let mut out = Vec::new();
        while out.len() < lines {
            let mut line = String::new();
            if stream.read_line(&mut line)? == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            let line = line.trim();
            match line.strip_prefix("RPRT ").map(str::trim) {
                Some("0") if lines == 1 => {}
                Some(code) => {
                    return Err(io::Error::other(format!(
                        "rotctld refused '{command}' (Hamlib error {code})"
                    )))
                }
                None if lines == 1 => {
                    return Err(io::Error::other("rotctld gave an unexpected answer"))
                }
                None => {}
            }
            out.push(line.to_string());
        }
        Ok(out)
    }
}

/// A stand-in for rotctld on a loopback port. It turns nothing.
pub mod fake {
    use std::io::{BufRead, BufReader, Write};
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::thread;

    /// What the fake has been told.
    #[derive(Debug, Default)]
    pub struct State {
        /// Every `P` and `S` line, in order.
        pub commands: Vec<String>,
        /// Azimuth and elevation in degrees.
        pub position: (f64, f64),
        /// Read commands and answer nothing.
        pub stall: bool,
        /// Take commands and stay where it is, as a slow rotator does.
        pub stuck: bool,
    }

    /// Serves until dropped.
    pub struct FakeRotctld {
        addr: SocketAddr,
        state: Arc<Mutex<State>>,
        stop: Arc<AtomicBool>,
    }

    impl FakeRotctld {
        /// Start one on a free loopback port.
        ///
        /// # Panics
        ///
        /// No port is free.
        #[must_use]
        pub fn start() -> Self {
            let listener = TcpListener::bind(("127.0.0.1", 0)).expect("loopback port");
            let addr = listener.local_addr().expect("address");
            let state = Arc::new(Mutex::new(State::default()));
            let stop = Arc::new(AtomicBool::new(false));
            let (shared, stopped) = (Arc::clone(&state), Arc::clone(&stop));
            thread::spawn(move || {
                for stream in listener.incoming() {
                    if stopped.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(stream) = stream else { continue };
                    let shared = Arc::clone(&shared);
                    thread::spawn(move || serve(stream, &shared));
                }
            });
            Self { addr, state, stop }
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

    impl Drop for FakeRotctld {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            let _ = TcpStream::connect(self.addr);
        }
    }

    fn serve(stream: TcpStream, state: &Mutex<State>) {
        let Ok(mut out) = stream.try_clone() else {
            return;
        };
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            let reply = {
                let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
                if line != "p" {
                    state.commands.push(line.clone());
                }
                if state.stall {
                    continue;
                }
                let words: Vec<&str> = line.split_whitespace().collect();
                match words[..] {
                    ["p"] => format!("{:.6}\n{:.6}\n", state.position.0, state.position.1),
                    ["P", az, el] => match (az.parse(), el.parse()) {
                        (Ok(az), Ok(el)) => {
                            if !state.stuck {
                                state.position = (az, el);
                            }
                            "RPRT 0\n".to_string()
                        }
                        _ => "RPRT -1\n".to_string(),
                    },
                    ["S"] => "RPRT 0\n".to_string(),
                    _ => "RPRT -4\n".to_string(),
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
    fn a_position_is_read_and_set_and_errors_reconnect() {
        assert!(Client::new("192.0.2.1:4533".parse().unwrap()).is_err());
        let fake = fake::FakeRotctld::start();
        let mut client = Client::new(fake.addr()).unwrap();
        client.point(182.456, 45.0).unwrap();
        assert_eq!(fake.state().commands, ["P 182.46 45.00"]);
        assert_eq!(client.position().unwrap(), (182.46, 45.0));
        client.stop().unwrap();
        assert!(client
            .exchange("Q", 1)
            .unwrap_err()
            .to_string()
            .contains("Hamlib error -4"));
        assert_eq!(client.position().unwrap(), (182.46, 45.0));
        assert_eq!(fake.state().commands.last().unwrap(), "Q");
    }
}
