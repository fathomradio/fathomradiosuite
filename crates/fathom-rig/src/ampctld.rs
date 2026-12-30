// SPDX-License-Identifier: GPL-2.0-or-later

//! A client for Hamlib's ampctld, which controls a power amplifier.
//!
//! The commands and the numbers of the power status are those of the
//! `ampctl(1)` manual page, tried with the dummy amplifier of Hamlib 4.5.
//! Nothing here switches the amplifier's mains or resets a fault.

use std::io;
use std::net::SocketAddr;

use crate::ctl::Line;

/// What the amplifier is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Off,
    /// Switched on. It does not say more.
    On,
    /// The radio's power goes past it.
    Standby,
    /// It amplifies.
    Operate,
    /// A number that the manual page does not have.
    Unknown,
}

impl Status {
    fn of(number: i64) -> Self {
        match number {
            0 => Self::Off,
            1 => Self::On,
            2 => Self::Standby,
            4 => Self::Operate,
            _ => Self::Unknown,
        }
    }
}

/// A connection to ampctld. After an error the next command connects again.
pub struct Client {
    line: Line,
}

impl Client {
    /// A client for the ampctld at `addr`. Nothing is sent yet.
    ///
    /// # Errors
    ///
    /// The address is not loopback.
    pub fn new(addr: SocketAddr) -> io::Result<Self> {
        Ok(Self {
            line: Line::new("ampctld", addr)?,
        })
    }

    fn one(&mut self, command: &str) -> io::Result<String> {
        Ok(self.line.get(command, 1)?.swap_remove(0))
    }

    /// What it is doing.
    ///
    /// # Errors
    ///
    /// Nothing answered, or the amplifier does not say.
    pub fn status(&mut self) -> io::Result<Status> {
        let text = self.one("\\get_powerstat")?;
        text.parse().map(Status::of).map_err(io::Error::other)
    }

    /// Put it in the line, or past the line.
    ///
    /// # Errors
    ///
    /// Nothing answered, or the amplifier refused.
    pub fn operate(&mut self, on: bool) -> io::Result<()> {
        let number = if on { 4 } else { 2 };
        self.line.set(&format!("\\set_powerstat {number}"))
    }

    /// Tell it where the radio is, so that it can choose its band.
    ///
    /// # Errors
    ///
    /// Nothing answered, or the amplifier refused.
    pub fn set_frequency(&mut self, hz: u64) -> io::Result<()> {
        self.line.set(&format!("F {hz}"))
    }

    /// The names of what it tells, such as `SWR` and `PWRFORWARD`.
    ///
    /// # Errors
    ///
    /// Nothing answered, or there is no such list.
    pub fn levels(&mut self) -> io::Result<Vec<String>> {
        let text = self.one("l ?")?;
        Ok(text.split_whitespace().map(String::from).collect())
    }

    /// One of them, as the amplifier wrote it.
    ///
    /// # Errors
    ///
    /// Nothing answered, or it does not tell this.
    pub fn level(&mut self, name: &str) -> io::Result<String> {
        self.one(&format!("l {name}"))
    }
}

/// A stand-in for ampctld on a loopback port. It amplifies nothing.
pub mod fake {
    use std::io::{BufRead, BufReader, Write};
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::thread;

    /// What the fake has been told.
    #[derive(Debug, Default)]
    pub struct State {
        /// Every line that sets something, in order.
        pub commands: Vec<String>,
        /// The number of its power status.
        pub status: i64,
        /// Hertz.
        pub frequency: u64,
        /// What it tells, by Hamlib's names.
        pub levels: Vec<(&'static str, String)>,
        /// Refuse a frequency.
        pub fixed: bool,
        /// Read commands and answer nothing.
        pub stall: bool,
    }

    /// Serves until dropped.
    pub struct FakeAmpctld {
        addr: SocketAddr,
        state: Arc<Mutex<State>>,
        stop: Arc<AtomicBool>,
    }

    impl FakeAmpctld {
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

    impl Drop for FakeAmpctld {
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
                if line.starts_with(['F', 'Y', 'R']) || line.starts_with("\\set") {
                    state.commands.push(line.clone());
                }
                if state.stall {
                    continue;
                }
                let words: Vec<&str> = line.split_whitespace().collect();
                match words[..] {
                    ["\\get_powerstat"] => format!("{}\n", state.status),
                    ["\\set_powerstat", to] => {
                        state.status = to.parse().unwrap_or(-1);
                        "RPRT 0\n".to_string()
                    }
                    ["F", hz] if !state.fixed => {
                        state.frequency = hz.parse().unwrap_or(0);
                        "RPRT 0\n".to_string()
                    }
                    ["l", "?"] => {
                        let names: Vec<_> = state.levels.iter().map(|l| l.0).collect();
                        format!("{} \n", names.join(" "))
                    }
                    ["l", name] => {
                        let found = state.levels.iter().find(|l| l.0 == name);
                        found.map_or("RPRT -11\n".into(), |l| format!("{}\n", l.1))
                    }
                    _ => "RPRT -11\n".to_string(),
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
    fn an_amplifier_is_read_and_set() {
        assert!(Client::new("192.0.2.1:4531".parse().unwrap()).is_err());
        let fake = fake::FakeAmpctld::start();
        fake.state().levels = vec![("SWR", "1.500000".into())];
        let mut client = Client::new(fake.addr()).unwrap();
        assert_eq!(client.status().unwrap(), Status::Off);
        client.operate(true).unwrap();
        assert_eq!(client.status().unwrap(), Status::Operate);
        client.operate(false).unwrap();
        assert_eq!(client.status().unwrap(), Status::Standby);
        client.set_frequency(14_020_000).unwrap();
        assert_eq!(client.levels().unwrap(), ["SWR"]);
        assert_eq!(client.level("SWR").unwrap(), "1.500000");
        let err = client.level("FAULT").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Other);
        fake.state().status = 8;
        assert_eq!(client.status().unwrap(), Status::Unknown);
        assert_eq!(
            fake.state().commands,
            ["\\set_powerstat 4", "\\set_powerstat 2", "F 14020000"]
        );
    }
}
