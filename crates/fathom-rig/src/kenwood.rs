// SPDX-License-Identifier: GPL-2.0-or-later

//! Kenwood CAT over a TCP socket on loopback, or over a serial port.
//!
//! Sentences end with `;`. `FA` reads and sets the dial in hertz. `MD` reads
//! and sets the mode number. `TX` / `TX1` key and `RX` / `TX0` unkey. A
//! passive client refuses those key commands and writes nothing.
//!
//! Most radios do not answer a set, so a set is written and then read back.
//! A radio with auto-information on sends sentences nobody asked for; the
//! session sends `AI0;` when it opens, and a query skips any sentence that
//! is not the answer it wants. `?;` is the radio refusing a command.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use crate::{require_loopback, CONNECT_TIMEOUT, IO_TIMEOUT};

/// Sentences skipped while waiting for one answer.
const MAX_SKIPPED: usize = 64;
/// Bytes kept while waiting for a sentence to end.
const MAX_PENDING: usize = 4096;
/// A dial read back this close to the one set is on it, in hertz.
const DIAL_SLACK_HZ: u64 = 2;

/// A byte stream a Kenwood session can run over.
trait Port: Read + Write + Send {
    fn set_wait(&mut self, wait: Duration) -> io::Result<()>;
}

impl Port for TcpStream {
    fn set_wait(&mut self, wait: Duration) -> io::Result<()> {
        self.set_read_timeout(Some(wait))
    }
}

#[cfg(feature = "serial")]
impl Port for serial2::SerialPort {
    fn set_wait(&mut self, wait: Duration) -> io::Result<()> {
        self.set_read_timeout(wait)
    }
}

/// Opens the connection again after it was lost.
type Reopen = Box<dyn FnMut() -> io::Result<Box<dyn Port>> + Send>;

/// A Kenwood CAT session.
///
/// A connection that was lost, such as a USB cable pulled out, is opened again
/// with the next command.
pub struct Kenwood {
    port: Box<dyn Port>,
    reopen: Reopen,
    lost: bool,
    pending: Vec<u8>,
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
        Self::over(Box::new(move || {
            let stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)?;
            stream.set_write_timeout(Some(IO_TIMEOUT))?;
            stream.set_nodelay(true)?;
            Ok(Box::new(stream) as Box<dyn Port>)
        }))
    }

    /// Open a Kenwood radio on a serial port. The session starts passive.
    ///
    /// # Errors
    ///
    /// The port cannot be opened at `baud`.
    #[cfg(feature = "serial")]
    pub fn open_serial(path: &str, baud: u32) -> io::Result<Self> {
        if path.trim().is_empty() || baud == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "serial CAT needs a port and a baud rate",
            ));
        }
        let path = path.to_string();
        Self::over(Box::new(move || {
            let mut port = serial2::SerialPort::open(&path, baud)
                .map_err(|err| io::Error::new(err.kind(), format!("serial {path}: {err}")))?;
            port.set_write_timeout(IO_TIMEOUT)?;
            Ok(Box::new(port) as Box<dyn Port>)
        }))
    }

    fn over(mut reopen: Reopen) -> io::Result<Self> {
        let mut port = reopen()?;
        port.set_wait(IO_TIMEOUT)?;
        let mut radio = Self {
            port,
            reopen,
            lost: false,
            pending: Vec::new(),
            passive_rx: true,
            keyed: false,
        };
        // Auto-information off. Radios do not answer it, and one that
        // ignores it still reads correctly because answers are matched.
        radio.send("AI0")?;
        Ok(radio)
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
        let reply = self.query("FA")?;
        let digits = &reply[2..];
        digits
            .parse()
            .map_err(|_| io::Error::other(format!("Kenwood frequency '{reply}'")))
    }

    /// Set the dial to `hz`, then read it back.
    ///
    /// # Errors
    ///
    /// The radio refused, did not answer, or reads back another dial.
    pub fn set_frequency_hz(&mut self, hz: u64) -> io::Result<()> {
        self.send(&format!("FA{hz:011}"))?;
        let got = self.frequency_hz()?;
        if got.abs_diff(hz) > DIAL_SLACK_HZ {
            return Err(io::Error::other(format!(
                "Kenwood read back {got} Hz after setting {hz}"
            )));
        }
        Ok(())
    }

    /// Mode name, such as `CW`. A number that is not in the common Kenwood
    /// map reads as `UNKNOWN`.
    ///
    /// # Errors
    ///
    /// The radio did not answer.
    pub fn mode(&mut self) -> io::Result<String> {
        Ok(mode_name(&self.query("MD")?[2..]).to_string())
    }

    /// Set the mode by name, then read it back.
    ///
    /// # Errors
    ///
    /// The mode has no number, and nothing was sent. Or the radio refused,
    /// did not answer, or reads back another mode.
    pub fn set_mode(&mut self, mode: &str) -> io::Result<()> {
        let number = mode_number(mode)?;
        self.send(&format!("MD{number}"))?;
        let got = self.mode()?;
        if got != mode_name(number) {
            return Err(io::Error::other(format!(
                "Kenwood stayed in mode {got} after setting {mode}"
            )));
        }
        Ok(())
    }

    /// Set the dial, then the mode when one is given, and return the name of
    /// the mode that was set. A mode without a number is refused before the
    /// dial moves.
    ///
    /// # Errors
    ///
    /// The mode has no number, or the radio refused or did not answer.
    pub fn tune(&mut self, hz: u64, mode: Option<&str>) -> io::Result<Option<&'static str>> {
        let number = mode.map(mode_number).transpose()?;
        self.set_frequency_hz(hz)?;
        if let Some(number) = number {
            self.set_mode(number)?;
        }
        Ok(number.map(mode_name))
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
    /// The session is passive, or the command could not be written.
    pub fn set_ptt(&mut self, on: bool) -> io::Result<()> {
        if self.passive_rx {
            return Err(passive_error());
        }
        // A connection the other end closed still takes one write, which
        // would lose the unkey without an error.
        self.drain();
        self.send(if on { "TX" } else { "RX" })?;
        self.keyed = on;
        Ok(())
    }

    /// Write one sentence. Nothing is read.
    fn send(&mut self, command: &str) -> io::Result<()> {
        let body = command.trim_end_matches(';');
        if self.passive_rx && is_ptt_command(body) {
            return Err(passive_error());
        }
        if self.lost {
            let mut port = (self.reopen)()?;
            port.set_wait(IO_TIMEOUT)?;
            port.write_all(b"AI0;")?;
            self.port = port;
            self.pending.clear();
            self.lost = false;
        }
        let sent = self
            .port
            .write_all(format!("{body};").as_bytes())
            .and_then(|()| self.port.flush());
        self.lost = sent.is_err();
        sent
    }

    /// Ask with `want;` and return the first sentence that answers it,
    /// without the `;`.
    fn query(&mut self, want: &str) -> io::Result<String> {
        self.drain();
        self.send(want)?;
        for _ in 0..MAX_SKIPPED {
            let sentence = self.next_sentence()?;
            if sentence == "?" {
                return Err(io::Error::other(format!("Kenwood answered '?' to {want};")));
            }
            if let Some(rest) = sentence.strip_prefix(want) {
                if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric()) {
                    return Ok(sentence);
                }
            }
        }
        Err(io::Error::other(format!(
            "Kenwood sent no answer to {want};"
        )))
    }

    /// Drop sentences that arrived before a question, so an old answer is
    /// not taken for a new one. A trailing fragment is kept.
    fn drain(&mut self) {
        if self.port.set_wait(Duration::from_millis(1)).is_ok() {
            let mut buf = [0_u8; 256];
            for _ in 0..16 {
                match self.port.read(&mut buf) {
                    Ok(0) => {
                        self.lost = true;
                        break;
                    }
                    Ok(n) => self.pending.extend_from_slice(&buf[..n]),
                    Err(err) => {
                        self.lost |= !is_wait(&err);
                        break;
                    }
                }
            }
            let _ = self.port.set_wait(IO_TIMEOUT);
        }
        if let Some(end) = self.pending.iter().rposition(|b| is_end(*b)) {
            self.pending.drain(..=end);
        }
    }

    fn next_sentence(&mut self) -> io::Result<String> {
        loop {
            while let Some(end) = self.pending.iter().position(|b| is_end(*b)) {
                let raw: Vec<u8> = self.pending.drain(..=end).collect();
                let text = String::from_utf8_lossy(&raw[..end]);
                let text = text.trim();
                if !text.is_empty() {
                    return Ok(text.to_string());
                }
            }
            if self.pending.len() > MAX_PENDING {
                self.pending.clear();
                return Err(io::Error::other("Kenwood CAT sent no sentence end"));
            }
            let mut buf = [0_u8; 256];
            let n = self
                .port
                .read(&mut buf)
                .inspect_err(|err| self.lost |= !is_wait(err))?;
            if n == 0 {
                self.lost = true;
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "Kenwood CAT closed",
                ));
            }
            self.pending.extend_from_slice(&buf[..n]);
        }
    }
}

/// The `MD` numbers and the names the suite uses for them.
const MODES: [(&str, &str); 8] = [
    ("1", "LSB"),
    ("2", "USB"),
    ("3", "CW"),
    ("4", "FM"),
    ("5", "AM"),
    ("6", "RTTY"),
    ("7", "CWR"),
    ("9", "RTTYR"),
];

fn mode_name(number: &str) -> &'static str {
    MODES
        .iter()
        .find(|(n, _)| *n == number)
        .map_or("UNKNOWN", |(_, name)| name)
}

/// The number of a mode name. A number is taken as it is. `MD` has no data
/// modes, so those use the sideband they ride on.
fn mode_number(mode: &str) -> io::Result<&'static str> {
    let wanted = match mode.to_ascii_uppercase().as_str() {
        "PKTUSB" => "USB".to_string(),
        "PKTLSB" => "LSB".to_string(),
        other => other.to_string(),
    };
    MODES
        .iter()
        .find(|(number, name)| wanted == *name || wanted == *number)
        .map(|(number, _)| *number)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("this radio connection cannot set the mode {mode:?}"),
            )
        })
}

/// The port is there, and nothing came in time.
fn is_wait(err: &io::Error) -> bool {
    use io::ErrorKind::{Interrupted, TimedOut, WouldBlock};
    matches!(err.kind(), TimedOut | WouldBlock | Interrupted)
}

fn is_end(byte: u8) -> bool {
    byte == b';' || byte == b'\n'
}

fn is_ptt_command(command: &str) -> bool {
    let verb = command.trim_end_matches(';').to_ascii_uppercase();
    matches!(verb.as_str(), "TX" | "RX" | "TX0" | "TX1" | "TX2")
}

fn passive_error() -> io::Error {
    io::Error::other("passive receive does not send PTT")
}

/// A Kenwood stand-in for tests. It controls no radio.
///
/// Like most radios it answers queries and `?;` for unknown commands, and
/// sends nothing back for a set.
pub mod fake {
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpListener};
    use std::sync::{Arc, Mutex};
    use std::thread;

    /// What the fake has been told.
    #[derive(Debug, Default)]
    pub struct State {
        /// Command bodies, without the trailing semicolon.
        pub commands: Vec<String>,
        /// Dial frequency in hertz.
        pub frequency: u64,
        /// Mode token.
        pub mode: String,
        /// Whether it was keyed.
        pub ptt: bool,
        /// A sentence sent before every answer, like a radio that keeps
        /// auto-information on whatever it is told.
        pub chatter: Option<String>,
        /// Mode tokens the radio refuses with `?;`.
        pub refuse_modes: Vec<String>,
    }

    impl State {
        fn new() -> Self {
            Self {
                frequency: 14_025_000,
                mode: "3".into(),
                ..Self::default()
            }
        }
    }

    /// Serves on loopback until the process ends.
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
            let state = Arc::new(Mutex::new(State::new()));
            let shared = Arc::clone(&state);
            thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let shared = Arc::clone(&shared);
                    thread::spawn(move || serve(stream, &shared));
                }
            });
            Self { addr, state }
        }

        /// A fake with no listener, for [`serve`] on another stream.
        #[must_use]
        pub fn state_only() -> Arc<Mutex<State>> {
            Arc::new(Mutex::new(State::new()))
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

    /// Answer Kenwood sentences on `stream` until it closes.
    pub fn serve(mut stream: impl Read + Write, state: &Mutex<State>) {
        let mut buf = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            match stream.read(&mut byte) {
                Ok(1) => {}
                Ok(_) => return,
                Err(err) if err.kind() == std::io::ErrorKind::TimedOut => continue,
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => continue,
                Err(_) => return,
            }
            if byte[0] != b';' {
                buf.push(byte[0]);
                if buf.len() > 128 {
                    return;
                }
                continue;
            }
            let command = String::from_utf8_lossy(&buf).into_owned();
            buf.clear();
            let reply = answer(&command, &mut state.lock().expect("fake"));
            if !reply.is_empty() && stream.write_all(reply.as_bytes()).is_err() {
                return;
            }
        }
    }

    fn answer(command: &str, state: &mut State) -> String {
        state.commands.push(command.to_string());
        let chatter = state.chatter.clone().unwrap_or_default();
        if command == "FA" {
            format!("{chatter}FA{:011};", state.frequency)
        } else if let Some(hz) = command.strip_prefix("FA") {
            match hz.parse() {
                Ok(hz) => {
                    state.frequency = hz;
                    String::new()
                }
                Err(_) => "?;".into(),
            }
        } else if command == "MD" {
            format!("{chatter}MD{};", state.mode)
        } else if let Some(mode) = command.strip_prefix("MD") {
            if state.refuse_modes.iter().any(|refused| refused == mode) {
                "?;".into()
            } else {
                state.mode = mode.to_string();
                String::new()
            }
        } else if command == "TX" || command == "TX1" {
            state.ptt = true;
            String::new()
        } else if command == "RX" || command == "TX0" {
            state.ptt = false;
            String::new()
        } else if command.starts_with("AI") {
            String::new()
        } else {
            "?;".into()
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
        assert_eq!(radio.mode().unwrap(), "CW");
        assert!(radio.set_ptt(true).is_err());
        radio.set_frequency_hz(7_074_000).unwrap();
        assert!(!fake.state().ptt);
        assert!(!fake
            .state()
            .commands
            .iter()
            .any(|command| command.starts_with("TX")));
        assert_eq!(fake.state().frequency, 7_074_000);
        assert_eq!(
            fake.state().commands.first().map(String::as_str),
            Some("AI0")
        );
    }

    #[test]
    fn an_armed_session_keys_and_unkeys() {
        let fake = fake::FakeKenwood::start();
        let mut radio = Kenwood::connect(fake.addr()).unwrap();
        radio.arm_transmit();
        radio.set_ptt(true).unwrap();
        // The radio does not answer TX; the next query still reads cleanly.
        assert_eq!(radio.frequency_hz().unwrap(), 14_025_000);
        assert!(fake.state().ptt);
        radio.set_ptt(false).unwrap();
        assert_eq!(radio.mode().unwrap(), "CW");
        assert!(!fake.state().ptt);
    }

    #[test]
    fn a_lost_connection_is_opened_again_to_unkey() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let state = fake::FakeKenwood::state_only();
        let radio_state = std::sync::Arc::clone(&state);
        let (cut, cuts) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                cut.send(stream.try_clone().unwrap()).unwrap();
                fake::serve(stream, &radio_state);
            }
        });
        let mut radio = Kenwood::connect(addr).unwrap();
        radio.arm_transmit();
        radio.set_ptt(true).unwrap();
        radio.frequency_hz().unwrap();
        assert!(state.lock().unwrap().ptt);
        cuts.recv()
            .unwrap()
            .shutdown(std::net::Shutdown::Both)
            .unwrap();
        radio.set_ptt(false).unwrap();
        assert_eq!(radio.frequency_hz().unwrap(), 14_025_000);
        assert!(!state.lock().unwrap().ptt);
    }

    #[test]
    fn sentences_nobody_asked_for_are_skipped() {
        let fake = fake::FakeKenwood::start();
        let mut radio = Kenwood::connect(fake.addr()).unwrap();
        fake.state().chatter = Some("IF00014025000     000000000030000000;".into());
        assert_eq!(radio.frequency_hz().unwrap(), 14_025_000);
        radio.set_mode("CWR").unwrap();
        assert_eq!(radio.mode().unwrap(), "CWR");
    }

    #[test]
    fn a_refused_mode_is_an_error_and_a_bad_token_is_not_sent() {
        let fake = fake::FakeKenwood::start();
        fake.state().refuse_modes.push("9".into());
        let mut radio = Kenwood::connect(fake.addr()).unwrap();
        assert!(radio.set_mode("RTTYR").is_err());
        assert_eq!(radio.mode().unwrap(), "CW");
        assert!(radio.set_mode("3;TX").is_err());
        assert!(!fake.state().commands.iter().any(|c| c.contains("TX")));
    }

    #[test]
    fn modes_are_set_and_read_by_name() {
        let fake = fake::FakeKenwood::start();
        let mut radio = Kenwood::connect(fake.addr()).unwrap();
        for (number, name) in MODES {
            radio.tune(7_030_000, Some(name)).unwrap();
            assert_eq!(fake.state().mode, number);
            assert_eq!(radio.mode().unwrap(), name);
        }
        assert_eq!(radio.tune(7_074_000, Some("PKTUSB")).unwrap(), Some("USB"));
        fake.state().mode = "8".into();
        assert_eq!(radio.mode().unwrap(), "UNKNOWN");
    }

    #[test]
    fn a_mode_without_a_number_leaves_the_dial_alone() {
        let fake = fake::FakeKenwood::start();
        let mut radio = Kenwood::connect(fake.addr()).unwrap();
        assert!(radio.tune(7_074_000, Some("DSTAR")).is_err());
        assert_eq!(radio.frequency_hz().unwrap(), 14_025_000);
    }

    #[test]
    fn a_public_address_is_refused() {
        let addr = "192.0.2.8:4532".parse().unwrap();
        assert!(Kenwood::connect(addr).is_err());
    }

    #[cfg(all(unix, feature = "serial"))]
    #[test]
    fn a_serial_radio_reads_tunes_and_does_not_key() {
        // Use the terminal end for the radio client. Draining the controller
        // end can block indefinitely on macOS while the peer waits for input.
        let (peer, device) = serial2::SerialPort::pair().unwrap();
        let state = fake::FakeKenwood::state_only();
        let served = std::sync::Arc::clone(&state);
        std::thread::spawn(move || fake::serve(peer, &served));
        let mut device = Some(Box::new(device) as Box<dyn Port>);
        let open = move || device.take().ok_or(io::ErrorKind::NotFound.into());
        let mut radio = Kenwood::over(Box::new(open)).unwrap();
        assert_eq!(radio.frequency_hz().unwrap(), 14_025_000);
        radio.set_frequency_hz(3_573_000).unwrap();
        assert_eq!(radio.frequency_hz().unwrap(), 3_573_000);
        assert!(radio.set_ptt(true).is_err());
        let state = state.lock().unwrap();
        assert_eq!(state.frequency, 3_573_000);
        assert!(!state.ptt);
    }

    #[cfg(feature = "serial")]
    #[test]
    fn a_serial_port_needs_a_path_and_a_baud_rate() {
        assert!(Kenwood::open_serial("", 9600).is_err());
        assert!(Kenwood::open_serial("/dev/null", 0).is_err());
    }
}
