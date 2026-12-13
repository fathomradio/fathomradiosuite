// SPDX-License-Identifier: GPL-2.0-or-later

//! Hamlib's rigctld: a client for its NET rigctl protocol, and a
//! rigctld this program starts and stops for the operator.
//!
//! Commands are one line each, in rigctld's default (not extended)
//! form. A command that sets something answers `RPRT 0` on success and
//! `RPRT -n` with a Hamlib error code on failure; a query answers with
//! its value lines, or `RPRT -n`.

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::{CONNECT_TIMEOUT, IO_TIMEOUT};

/// Port rigctld listens on unless told otherwise.
pub const DEFAULT_PORT: u16 = 4532;

/// What keying the transmitter through rigctld asks for. Hamlib's
/// values for its `T` command.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PttSource {
    /// The radio's usual transmit command (`T 1`).
    #[default]
    Default,
    /// Transmit with audio from the radio's data or rear port (`T 3`),
    /// on radios that tell the two apart.
    Data,
}

impl PttSource {
    fn value(self) -> u8 {
        match self {
            Self::Default => 1,
            Self::Data => 3,
        }
    }
}

/// A connection to rigctld.
pub struct Client {
    addr: SocketAddr,
    stream: Option<BufReader<TcpStream>>,
}

fn rigctl_error(command: &str, code: &str) -> io::Error {
    io::Error::other(format!("rigctld refused '{command}' (Hamlib error {code})"))
}

impl Client {
    /// Connect to rigctld at `addr`.
    ///
    /// # Errors
    ///
    /// If nothing answers there.
    pub fn connect(addr: SocketAddr) -> io::Result<Self> {
        let mut client = Self { addr, stream: None };
        client.stream()?;
        Ok(client)
    }

    /// Where rigctld is.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    fn stream(&mut self) -> io::Result<&mut BufReader<TcpStream>> {
        if self.stream.is_none() {
            let stream = TcpStream::connect_timeout(&self.addr, CONNECT_TIMEOUT).map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!("cannot reach rigctld at {}: {e}", self.addr),
                )
            })?;
            stream.set_read_timeout(Some(IO_TIMEOUT))?;
            stream.set_write_timeout(Some(IO_TIMEOUT))?;
            stream.set_nodelay(true)?;
            self.stream = Some(BufReader::new(stream));
        }
        Ok(self.stream.as_mut().expect("connected"))
    }

    fn exchange(&mut self, command: &str, lines: usize) -> io::Result<Vec<String>> {
        let stream = self.stream()?;
        stream
            .get_mut()
            .write_all(format!("{command}\n").as_bytes())?;
        let mut out = Vec::new();
        while out.len() < lines {
            let mut line = String::new();
            if stream.read_line(&mut line)? == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "rigctld closed the connection",
                ));
            }
            let line = line.trim().to_string();
            if let Some(code) = line.strip_prefix("RPRT ") {
                if code.trim() == "0" && lines == 1 && out.is_empty() {
                    out.push(line);
                    return Ok(out);
                }
                return Err(rigctl_error(command, code.trim()));
            }
            out.push(line);
        }
        Ok(out)
    }

    /// Send `command` and read `lines` lines of answer, or the `RPRT`
    /// line of a set command. A connection that dropped is made again
    /// once.
    ///
    /// # Errors
    ///
    /// If rigctld cannot be reached, or answers with an error.
    pub fn command(&mut self, command: &str, lines: usize) -> io::Result<Vec<String>> {
        match self.exchange(command, lines) {
            Ok(out) => Ok(out),
            Err(e) if e.kind() == io::ErrorKind::Other => Err(e),
            Err(_) => {
                self.stream = None;
                self.exchange(command, lines)
                    .inspect_err(|_| self.stream = None)
            }
        }
    }

    /// Key or unkey the transmitter.
    ///
    /// # Errors
    ///
    /// If rigctld cannot be reached or the radio refuses.
    pub fn set_ptt(&mut self, on: bool, source: PttSource) -> io::Result<()> {
        let value = if on { source.value() } else { 0 };
        self.command(&format!("T {value}"), 1).map(|_| ())
    }

    /// Whether the radio says it is transmitting.
    ///
    /// # Errors
    ///
    /// If rigctld cannot be reached or the radio does not answer.
    pub fn ptt(&mut self) -> io::Result<bool> {
        let line = self.command("t", 1)?;
        Ok(line[0].trim() != "0")
    }

    /// The dial frequency in hertz.
    ///
    /// # Errors
    ///
    /// If rigctld cannot be reached or the radio does not answer.
    pub fn frequency(&mut self) -> io::Result<f64> {
        let line = self.command("f", 1)?;
        line[0]
            .trim()
            .parse()
            .map_err(|_| io::Error::other(format!("rigctld sent '{}' for a frequency", line[0])))
    }

    /// Tune the dial to `hz`.
    ///
    /// # Errors
    ///
    /// If rigctld cannot be reached or the radio refuses.
    pub fn set_frequency(&mut self, hz: u64) -> io::Result<()> {
        self.command(&format!("F {hz}"), 1).map(|_| ())
    }

    /// The mode and passband, such as `("USB", 2400)`.
    ///
    /// # Errors
    ///
    /// If rigctld cannot be reached or the radio does not answer.
    pub fn mode(&mut self) -> io::Result<(String, i64)> {
        let lines = self.command("m", 2)?;
        Ok((lines[0].clone(), lines[1].trim().parse().unwrap_or(0)))
    }
}

/// A rigctld for this program to start.
///
/// Empty strings and `None` leave Hamlib's default for the radio model
/// in place: only settings the operator chose are passed on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RigctldConfig {
    /// Hamlib model number (`-m`). Model 1 is Hamlib's dummy radio.
    pub model: u32,
    /// Serial port (`/dev/ttyUSB0`, `COM3`), or `host:port` of a radio
    /// on the network (`-r`).
    pub device: String,
    /// Serial speed in bits per second (`-s`); 0 keeps the default.
    pub baud: u32,
    /// CI-V address, hex (`0x94`) or decimal (`-c`).
    pub civaddr: String,
    /// How rigctld keys the transmitter (`-P`): `RIG`, `DTR`, `RTS`,
    /// `CM108`, `GPIO`, `GPION`, `PARALLEL` or `NONE`.
    pub ptt_type: String,
    /// Device for a PTT type other than `RIG` (`-p`), such as a serial
    /// port whose RTS line keys the radio.
    pub ptt_device: String,
    /// Other Hamlib settings, as `name=value` pairs separated by commas
    /// (each passed with `--set-conf`).
    pub extra: String,
    /// Port rigctld listens on, on 127.0.0.1.
    pub port: u16,
    /// The rigctld program; empty looks for it.
    pub program: String,
}

impl Default for RigctldConfig {
    fn default() -> Self {
        Self {
            model: 1,
            device: String::new(),
            baud: 0,
            civaddr: String::new(),
            ptt_type: String::new(),
            ptt_device: String::new(),
            extra: String::new(),
            port: DEFAULT_PORT,
            program: String::new(),
        }
    }
}

/// A radio on the network (`host:port`) rather than a serial device.
#[must_use]
pub fn is_network_device(device: &str) -> bool {
    let device = device.trim();
    if device.is_empty() || device.starts_with('/') || device.starts_with('\\') {
        return false;
    }
    let upper = device.to_ascii_uppercase();
    if upper.starts_with("COM") && upper[3..].chars().all(|ch| ch.is_ascii_digit()) {
        return false;
    }
    match device.rsplit_once(':') {
        Some((host, port)) => !host.is_empty() && port.parse::<u16>().is_ok(),
        None => false,
    }
}

/// A CI-V address as rigctld takes it: `0x94`, `94h` or decimal `148`.
fn civ_address(text: &str) -> Result<Option<String>, String> {
    let civ = text.trim();
    if civ.is_empty() {
        return Ok(None);
    }
    let hex = civ
        .strip_prefix("0x")
        .or_else(|| civ.strip_prefix("0X"))
        .or_else(|| civ.strip_suffix(['h', 'H']));
    let value = match hex {
        Some(digits) => u8::from_str_radix(digits, 16).ok(),
        None => civ.parse::<u8>().ok(),
    };
    match value {
        Some(value) if hex.is_some() => Ok(Some(format!("0x{value:02X}"))),
        Some(value) => Ok(Some(value.to_string())),
        None => Err(format!(
            "CI-V address '{civ}' is not a byte (for example 0x94)"
        )),
    }
}

const PTT_TYPES: [&str; 8] = [
    "RIG", "DTR", "RTS", "CM108", "GPIO", "GPION", "PARALLEL", "NONE",
];

impl RigctldConfig {
    /// The `--set-conf` pairs from the extra settings.
    ///
    /// # Errors
    ///
    /// If an item is not `name=value` with a plain setting name.
    pub fn conf_pairs(&self) -> Result<Vec<(String, String)>, String> {
        let mut pairs = Vec::new();
        for item in self.extra.split([',', '\n', ';']) {
            let item = item.trim();
            if item.is_empty() {
                continue;
            }
            let (name, value) = item
                .split_once('=')
                .ok_or_else(|| format!("extra setting '{item}' must be name=value"))?;
            let name = name.trim();
            if name.is_empty()
                || !name
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
            {
                return Err(format!("'{name}' is not a Hamlib setting name"));
            }
            pairs.push((name.to_string(), value.trim().to_string()));
        }
        Ok(pairs)
    }

    /// The arguments rigctld is started with. No shell is involved: each
    /// goes to the program as it is.
    ///
    /// # Errors
    ///
    /// If a setting is not valid.
    pub fn args(&self) -> Result<Vec<String>, String> {
        if self.model == 0 {
            return Err("choose a radio model".into());
        }
        if self.port == 0 {
            return Err("choose a port for rigctld".into());
        }
        let mut args = vec!["-m".to_string(), self.model.to_string()];
        let device = self.device.trim();
        if !device.is_empty() {
            args.extend(["-r".to_string(), device.to_string()]);
        }
        if self.baud > 0 && !is_network_device(device) {
            args.extend(["-s".to_string(), self.baud.to_string()]);
        }
        if let Some(civ) = civ_address(&self.civaddr)? {
            args.extend(["-c".to_string(), civ]);
        }
        let ptt_type = self.ptt_type.trim().to_ascii_uppercase();
        if !ptt_type.is_empty() {
            if !PTT_TYPES.contains(&ptt_type.as_str()) {
                return Err(format!(
                    "PTT type '{ptt_type}' is not one of {}",
                    PTT_TYPES.join(", ")
                ));
            }
            args.extend(["-P".to_string(), ptt_type]);
        }
        let ptt_device = self.ptt_device.trim();
        if !ptt_device.is_empty() {
            args.extend(["-p".to_string(), ptt_device.to_string()]);
        }
        args.extend([
            "-T".to_string(),
            "127.0.0.1".to_string(),
            "-t".to_string(),
            self.port.to_string(),
        ]);
        let pairs = self.conf_pairs()?;
        if !pairs.is_empty() {
            let joined = pairs
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect::<Vec<_>>()
                .join(",");
            args.push(format!("--set-conf={joined}"));
        }
        Ok(args)
    }

    /// Where the started rigctld answers.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), self.port)
    }
}

/// The program's file name on this OS.
#[must_use]
pub fn program_name() -> &'static str {
    if cfg!(windows) {
        "rigctld.exe"
    } else {
        "rigctld"
    }
}

/// Only a program called rigctld may be started, whatever path is given.
fn is_rigctld(path: &Path) -> bool {
    let text = path.to_string_lossy();
    let name = text.rsplit(['/', '\\']).next().unwrap_or("");
    let lower = name.to_ascii_lowercase();
    lower == "rigctld" || lower == "rigctld.exe"
}

/// Find rigctld: the path given, then `THALWEG_RIGCTLD`, then beside
/// this program, then `PATH`.
///
/// # Errors
///
/// If there is none, or the path given is not rigctld.
pub fn find_rigctld(chosen: &str) -> Result<PathBuf, String> {
    let chosen = chosen.trim();
    let env = std::env::var("THALWEG_RIGCTLD").unwrap_or_default();
    for given in [chosen, env.trim()] {
        if given.is_empty() {
            continue;
        }
        let path = Path::new(given);
        if !is_rigctld(path) {
            return Err(format!(
                "{} is not rigctld; only rigctld can be started",
                path.display()
            ));
        }
        if !path.is_file() {
            return Err(format!("rigctld not found at {}", path.display()));
        }
        return Ok(path.to_path_buf());
    }
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        dirs.push(dir);
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.into_iter()
        .map(|dir| dir.join(program_name()))
        .find(|candidate| candidate.is_file())
        .ok_or_else(|| {
            "rigctld not found. Install the Hamlib utilities from your OS, or give the path to rigctld."
                .to_string()
        })
}

/// Whether something answering like rigctld is at `addr`.
#[must_use]
pub fn answers(addr: SocketAddr) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    if stream.write_all(b"f\n").is_err() {
        return false;
    }
    let mut got = Vec::new();
    let mut byte = [0u8; 1];
    while got.len() < 64 {
        match stream.read(&mut byte) {
            Ok(1) if byte[0] == b'\n' => break,
            Ok(1) => got.push(byte[0]),
            _ => break,
        }
    }
    let line = String::from_utf8_lossy(&got);
    let line = line.trim();
    line.starts_with("RPRT") || line.parse::<f64>().is_ok()
}

/// Children started here, so [`stop_all`] can end them from a signal
/// handler.
static CHILDREN: Mutex<Vec<Arc<Mutex<Option<Child>>>>> = Mutex::new(Vec::new());

fn kill(child: &Mutex<Option<Child>>) {
    let mut guard = match child.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Some(mut c) = guard.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

/// Stop every rigctld this process started.
pub fn stop_all() {
    let children = match CHILDREN.lock() {
        Ok(g) => g.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    };
    for child in children {
        kill(&child);
    }
}

/// A rigctld started for the operator, stopped when dropped. If one
/// already answers on the port, it is used as it is and nothing is
/// started.
pub struct Managed {
    child: Option<Arc<Mutex<Option<Child>>>>,
    addr: SocketAddr,
    log: Arc<Mutex<VecDeque<String>>>,
}

/// Lines of rigctld's error output kept to explain a failure.
const LOG_LINES: usize = 20;

impl Managed {
    /// Start rigctld and wait up to `wait` for it to answer.
    ///
    /// # Errors
    ///
    /// If a setting is invalid, rigctld cannot be found or started, or
    /// it exits or does not answer in time.
    pub fn start(config: &RigctldConfig, wait: Duration) -> Result<Self, String> {
        let args = config.args()?;
        let addr = config.addr();
        let log = Arc::new(Mutex::new(VecDeque::new()));
        if answers(addr) {
            return Ok(Self {
                child: None,
                addr,
                log,
            });
        }
        let program = find_rigctld(&config.program)?;
        let mut child = Command::new(&program)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot start {}: {e}", program.display()))?;
        if let Some(stderr) = child.stderr.take() {
            let log = Arc::clone(&log);
            let _ = thread::Builder::new()
                .name("rigctld-log".to_string())
                .spawn(move || {
                    for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                        let mut log = log.lock().expect("log lock");
                        if log.len() == LOG_LINES {
                            log.pop_front();
                        }
                        log.push_back(line);
                    }
                });
        }
        let child = Arc::new(Mutex::new(Some(child)));
        CHILDREN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(Arc::clone(&child));
        let managed = Self {
            child: Some(child),
            addr,
            log,
        };
        let deadline = Instant::now() + wait;
        loop {
            if answers(addr) {
                return Ok(managed);
            }
            let exited = managed
                .child
                .as_ref()
                .and_then(|c| c.lock().ok()?.as_mut()?.try_wait().ok().flatten());
            if let Some(status) = exited {
                // Let the log thread catch the last lines.
                thread::sleep(Duration::from_millis(100));
                return Err(format!("rigctld exited ({status}){}", managed.log_tail()));
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "rigctld did not answer on {addr} within {} s{}",
                    wait.as_secs(),
                    managed.log_tail()
                ));
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    /// Where it answers.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Whether this process started it.
    #[must_use]
    pub fn started_here(&self) -> bool {
        self.child.is_some()
    }

    fn log_tail(&self) -> String {
        let log = self.log.lock().expect("log lock");
        if log.is_empty() {
            String::new()
        } else {
            format!(": {}", log.iter().cloned().collect::<Vec<_>>().join(" / "))
        }
    }
}

impl Drop for Managed {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            kill(&child);
            CHILDREN
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .retain(|c| !Arc::ptr_eq(c, &child));
        }
    }
}

/// A stand-in for rigctld on a loopback port, for tests. It answers the
/// commands Thalweg sends and records each one; it controls no radio.
pub mod fake {
    use std::io::{BufRead, BufReader, Write};
    use std::net::{SocketAddr, TcpListener};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;

    /// What the fake has been told.
    #[derive(Debug, Default)]
    pub struct State {
        /// Every command line, in order.
        pub commands: Vec<String>,
        /// Whether it is "transmitting".
        pub ptt: bool,
        /// Dial frequency in hertz.
        pub frequency: u64,
        /// Answer every PTT command with this Hamlib error.
        pub refuse_ptt: Option<i32>,
    }

    /// A fake rigctld, serving until dropped.
    pub struct FakeRigctld {
        addr: SocketAddr,
        state: Arc<Mutex<State>>,
        stop: Arc<AtomicBool>,
    }

    impl FakeRigctld {
        /// Start one on a free loopback port.
        ///
        /// # Panics
        ///
        /// If no loopback port can be bound.
        #[must_use]
        pub fn start() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").expect("loopback port");
            let addr = listener.local_addr().expect("address");
            let state = Arc::new(Mutex::new(State {
                frequency: 14_100_000,
                ..State::default()
            }));
            let stop = Arc::new(AtomicBool::new(false));
            let (s, st) = (Arc::clone(&state), Arc::clone(&stop));
            thread::spawn(move || {
                for stream in listener.incoming() {
                    if st.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(stream) = stream else { continue };
                    let s = Arc::clone(&s);
                    thread::spawn(move || serve(stream, &s));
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
        pub fn state(&self) -> std::sync::MutexGuard<'_, State> {
            self.state.lock().expect("fake lock")
        }
    }

    impl Drop for FakeRigctld {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            let _ = std::net::TcpStream::connect(self.addr);
        }
    }

    fn serve(stream: std::net::TcpStream, state: &Mutex<State>) {
        let Ok(mut out) = stream.try_clone() else {
            return;
        };
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            let line = line.trim().to_string();
            let reply = {
                let mut s = state.lock().expect("fake lock");
                s.commands.push(line.clone());
                let mut words = line.split_whitespace();
                match (words.next(), words.next()) {
                    (Some("T"), Some(v)) => match s.refuse_ptt {
                        Some(code) => format!("RPRT {code}\n"),
                        None => {
                            s.ptt = v != "0";
                            "RPRT 0\n".to_string()
                        }
                    },
                    (Some("t"), None) => format!("{}\n", u8::from(s.ptt)),
                    (Some("f"), None) => format!("{}\n", s.frequency),
                    (Some("F"), Some(v)) => match v.parse() {
                        Ok(hz) => {
                            s.frequency = hz;
                            "RPRT 0\n".to_string()
                        }
                        Err(_) => "RPRT -1\n".to_string(),
                    },
                    (Some("m"), None) => "PKTUSB\n3000\n".to_string(),
                    (Some("q"), None) => break,
                    _ => "RPRT -11\n".to_string(),
                }
            };
            if out.write_all(reply.as_bytes()).is_err() {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::FakeRigctld;
    use super::*;

    #[test]
    fn the_client_keys_tunes_and_asks() {
        let fake = FakeRigctld::start();
        let mut client = Client::connect(fake.addr()).unwrap();
        assert!(!client.ptt().unwrap());
        client.set_ptt(true, PttSource::Default).unwrap();
        assert!(client.ptt().unwrap());
        client.set_ptt(false, PttSource::Default).unwrap();
        client.set_ptt(true, PttSource::Data).unwrap();
        client.set_ptt(false, PttSource::Data).unwrap();
        assert_eq!(client.frequency().unwrap(), 14_100_000.0);
        client.set_frequency(7_100_000).unwrap();
        assert_eq!(client.frequency().unwrap(), 7_100_000.0);
        assert_eq!(client.mode().unwrap(), ("PKTUSB".to_string(), 3000));
        let s = fake.state();
        assert!(!s.ptt);
        assert_eq!(s.commands[1..5], ["T 1", "t", "T 0", "T 3"]);
    }

    #[test]
    fn errors_are_reported() {
        let fake = FakeRigctld::start();
        fake.state().refuse_ptt = Some(-9);
        let mut client = Client::connect(fake.addr()).unwrap();
        let e = client.set_ptt(true, PttSource::Default).unwrap_err();
        assert!(e.to_string().contains("-9"), "{e}");
        // The connection is still good.
        assert_eq!(client.frequency().unwrap(), 14_100_000.0);
    }

    #[test]
    fn nothing_listening_is_an_error() {
        let addr = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap()
        };
        assert!(Client::connect(addr).is_err());
        assert!(!answers(addr));
    }

    #[test]
    fn a_fake_answers_like_rigctld() {
        let fake = FakeRigctld::start();
        assert!(answers(fake.addr()));
    }

    #[test]
    fn args_pass_only_what_was_chosen() {
        let config = RigctldConfig {
            model: 3073,
            device: "/dev/ttyUSB0".into(),
            ..RigctldConfig::default()
        };
        assert_eq!(
            config.args().unwrap(),
            [
                "-m",
                "3073",
                "-r",
                "/dev/ttyUSB0",
                "-T",
                "127.0.0.1",
                "-t",
                "4532"
            ]
        );
        let config = RigctldConfig {
            model: 1,
            baud: 19200,
            civaddr: "94h".into(),
            ptt_type: "rts".into(),
            ptt_device: "/dev/ttyUSB1".into(),
            extra: "rts_state=OFF, dtr_state=ON".into(),
            port: 4600,
            ..RigctldConfig::default()
        };
        assert_eq!(
            config.args().unwrap(),
            [
                "-m",
                "1",
                "-s",
                "19200",
                "-c",
                "0x94",
                "-P",
                "RTS",
                "-p",
                "/dev/ttyUSB1",
                "-T",
                "127.0.0.1",
                "-t",
                "4600",
                "--set-conf=rts_state=OFF,dtr_state=ON"
            ]
        );
    }

    #[test]
    fn network_radios_skip_the_serial_speed() {
        let config = RigctldConfig {
            model: 2,
            device: "192.0.2.10:4532".into(),
            baud: 9600,
            ..RigctldConfig::default()
        };
        assert!(!config.args().unwrap().contains(&"-s".to_string()));
        assert!(is_network_device("radio.local:50001"));
        assert!(!is_network_device("COM3"));
        assert!(!is_network_device("/dev/ttyACM0"));
    }

    #[test]
    fn bad_settings_are_refused() {
        let bad = |c: RigctldConfig| assert!(c.args().is_err());
        bad(RigctldConfig {
            model: 0,
            ..RigctldConfig::default()
        });
        bad(RigctldConfig {
            civaddr: "300".into(),
            ..RigctldConfig::default()
        });
        bad(RigctldConfig {
            ptt_type: "MAGIC".into(),
            ..RigctldConfig::default()
        });
        bad(RigctldConfig {
            extra: "no equals".into(),
            ..RigctldConfig::default()
        });
        bad(RigctldConfig {
            extra: "bad name=1".into(),
            ..RigctldConfig::default()
        });
    }

    #[test]
    fn only_rigctld_may_be_started() {
        assert!(find_rigctld("/bin/sh").is_err());
        assert!(is_rigctld(Path::new("/usr/bin/rigctld")));
        assert!(is_rigctld(Path::new("C:\\Hamlib\\bin\\rigctld.exe")));
    }

    #[test]
    fn an_existing_rigctld_is_used_as_it_is() {
        let fake = FakeRigctld::start();
        let config = RigctldConfig {
            port: fake.addr().port(),
            program: "/nonexistent/rigctld".into(),
            ..RigctldConfig::default()
        };
        let managed = Managed::start(&config, Duration::from_secs(1)).unwrap();
        assert!(!managed.started_here());
        assert_eq!(managed.addr(), fake.addr());
    }

    /// Starts Hamlib's own rigctld with its dummy radio (model 1), which
    /// controls no hardware. Skipped where rigctld is not installed.
    #[test]
    fn a_real_rigctld_with_the_dummy_radio_starts_and_stops() {
        if find_rigctld("").is_err() {
            return;
        }
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let config = RigctldConfig {
            model: 1,
            ptt_type: "RIG".into(),
            port,
            ..RigctldConfig::default()
        };
        let managed = Managed::start(&config, Duration::from_secs(10)).unwrap();
        assert!(managed.started_here());
        let mut client = Client::connect(managed.addr()).unwrap();
        client.set_frequency(14_100_000).unwrap();
        assert_eq!(client.frequency().unwrap(), 14_100_000.0);
        client.set_ptt(true, PttSource::Default).unwrap();
        assert!(client.ptt().unwrap());
        client.set_ptt(false, PttSource::Default).unwrap();
        assert!(!client.ptt().unwrap());
        drop(client);
        let addr = managed.addr();
        drop(managed);
        assert!(!answers(addr));
    }
}
