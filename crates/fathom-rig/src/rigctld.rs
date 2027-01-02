// SPDX-License-Identifier: GPL-2.0-or-later

//! Hamlib's rigctld: a client for its NET rigctl protocol, and a rigctld
//! this process can start.
//!
//! Commands are one line each. A set command answers `RPRT 0` or `RPRT -n`.
//! A query answers with its value. The client starts passive: `t` and `T`
//! are refused and are not written. [`Client::arm_transmit`] allows them.
//! Managed rigctld binds `127.0.0.1` only.

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use md5::{Digest, Md5};

use crate::{require_loopback, CONNECT_TIMEOUT, IO_TIMEOUT};

/// Port rigctld listens on unless told otherwise.
pub const DEFAULT_PORT: u16 = 4532;

/// What keying through rigctld asks for. Hamlib's values for `T`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PttSource {
    /// The radio's usual transmit command (`T 1`).
    #[default]
    Default,
    /// Transmit with audio from the data port (`T 3`).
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

/// The passwords of rigctlds that ask for one, by address.
static PASSWORDS: Mutex<Vec<(SocketAddr, String)>> = Mutex::new(Vec::new());

/// Hamlib's error for a rigctld that wants its password first.
const LOCKED: &str = "-19";

/// Give every connection to the rigctld at `addr` this password, also those
/// that are open. An empty one is forgotten. It is sent only after that
/// rigctld refused a command for want of it, and is in no error message.
///
/// It is the password that rigctld was started with (`-A`), or the 32
/// characters that a version of Hamlib asks for in its place.
pub fn use_password(addr: SocketAddr, password: &str) {
    let mut all = PASSWORDS.lock().unwrap_or_else(PoisonError::into_inner);
    all.retain(|(at, _)| *at != addr);
    if !password.is_empty() {
        all.push((addr, password.to_string()));
    }
}

/// What to send for the password of `addr`, the likeliest first. Hamlib
/// 4.5.5 takes the MD5 of the password as hexadecimal digits. Its manual asks
/// for a secret of 32 characters.
fn keys(addr: SocketAddr) -> Vec<String> {
    let all = PASSWORDS.lock().unwrap_or_else(PoisonError::into_inner);
    let Some((_, password)) = all.iter().find(|(at, _)| *at == addr) else {
        return Vec::new();
    };
    let digest = Md5::digest(password.as_bytes());
    let mut keys = vec![digest.iter().map(|b| format!("{b:02x}")).collect()];
    if password.len() == 32 && password.bytes().all(|b| b.is_ascii_hexdigit()) {
        keys.insert(0, password.clone());
    }
    keys
}

/// A connection to rigctld. New connections are passive receivers.
pub struct Client {
    addr: SocketAddr,
    stream: Option<BufReader<TcpStream>>,
    after_levels: bool,
    passive_rx: bool,
}

fn rigctl_error(command: &str, code: &str) -> io::Error {
    io::Error::other(format!("rigctld refused '{command}' (Hamlib error {code})"))
}

fn passive_error() -> io::Error {
    io::Error::other("passive receive does not send PTT or the rigctl t command")
}

impl Client {
    /// Connect to rigctld at `addr`. The address must be loopback.
    /// The session reads the radio and does not send `t` or `T`.
    ///
    /// # Errors
    ///
    /// The address is not loopback, or nothing answers.
    pub fn connect(addr: SocketAddr) -> io::Result<Self> {
        require_loopback(addr)?;
        let mut client = Self {
            addr,
            stream: None,
            after_levels: false,
            passive_rx: true,
        };
        client.stream()?;
        Ok(client)
    }

    /// Where rigctld is.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Whether `t` and `T` are refused.
    #[must_use]
    pub fn is_passive_rx(&self) -> bool {
        self.passive_rx
    }

    /// Allow or refuse PTT. `true` is passive receive.
    pub fn set_passive_rx(&mut self, passive: bool) {
        self.passive_rx = passive;
    }

    /// Allow PTT. The next `t` or `T` is sent.
    pub fn arm_transmit(&mut self) {
        self.passive_rx = false;
    }

    fn stream(&mut self) -> io::Result<&mut BufReader<TcpStream>> {
        if self.stream.is_none() {
            let stream =
                TcpStream::connect_timeout(&self.addr, CONNECT_TIMEOUT).map_err(|err| {
                    io::Error::new(
                        err.kind(),
                        format!("cannot reach rigctld at {}: {err}", self.addr),
                    )
                })?;
            stream.set_read_timeout(Some(IO_TIMEOUT))?;
            stream.set_write_timeout(Some(IO_TIMEOUT))?;
            stream.set_nodelay(true)?;
            self.stream = Some(BufReader::new(stream));
        }
        Ok(self.stream.as_mut().expect("connected"))
    }

    /// Send the password that the operator gave for this rigctld.
    fn unlock(&mut self) -> io::Result<()> {
        let keys = keys(self.addr);
        if keys.is_empty() {
            return Err(io::Error::other(
                "rigctld wants a password, and none was given",
            ));
        }
        for key in keys {
            let stream = self.stream()?;
            stream
                .get_mut()
                .write_all(format!("\\password {key}\n").as_bytes())?;
            let mut line = String::new();
            if stream.read_line(&mut line)? == 0 {
                self.stream = None;
            } else if line.trim() == "RPRT 0" {
                return Ok(());
            }
        }
        Err(io::Error::other("rigctld did not take the password"))
    }

    /// One command and its answer. A rigctld that refused it for want of its
    /// password did nothing, so the command is sent again after that.
    fn exchange(&mut self, command: &str, lines: usize) -> io::Result<Vec<String>> {
        match self.ask(command, lines)? {
            Some(out) => Ok(out),
            None => {
                self.unlock()?;
                let refused = || rigctl_error(command, LOCKED);
                self.ask(command, lines)?.ok_or_else(refused)
            }
        }
    }

    /// `None` when rigctld wants its password first.
    fn ask(&mut self, command: &str, lines: usize) -> io::Result<Option<Vec<String>>> {
        let mut after_levels = std::mem::take(&mut self.after_levels);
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
            // Hamlib 4.7.2 can terminate the readable level list with a second
            // newline. Consume at most one separator, only after that reply.
            if std::mem::take(&mut after_levels) && line.is_empty() {
                continue;
            }
            if let Some(code) = line.strip_prefix("RPRT ") {
                // It ends a set, and the list of what can be set.
                if code.trim() == "0" && out.len() + 1 == lines {
                    out.push(line);
                    return Ok(Some(out));
                }
                if code.trim() == LOCKED {
                    return Ok(None);
                }
                return Err(rigctl_error(command, code.trim()));
            }
            out.push(line);
        }
        self.after_levels = command == "l ?";
        Ok(Some(out))
    }

    /// Send `command` and read `lines` lines, or the `RPRT` line of a set.
    ///
    /// `t` and `T` are rejected before any byte is written while the session
    /// is passive.
    ///
    /// # Errors
    ///
    /// The session is passive and the command is PTT, or rigctld failed.
    pub fn command(&mut self, command: &str, lines: usize) -> io::Result<Vec<String>> {
        if self.passive_rx {
            let verb = command.split_whitespace().next().unwrap_or("");
            if verb == "t" || verb == "T" {
                return Err(passive_error());
            }
        }
        match self.exchange(command, lines) {
            Ok(out) => Ok(out),
            Err(err) if err.kind() == io::ErrorKind::Other => Err(err),
            Err(_) => {
                self.stream = None;
                self.exchange(command, lines)
                    .inspect_err(|_| self.stream = None)
            }
        }
    }

    /// Key or unkey.
    ///
    /// # Errors
    ///
    /// The session is passive, or the radio refuses.
    pub fn set_ptt(&mut self, on: bool, source: PttSource) -> io::Result<()> {
        let value = if on { source.value() } else { 0 };
        self.command(&format!("T {value}"), 1).map(|_| ())
    }

    /// Whether the radio says it is transmitting.
    ///
    /// # Errors
    ///
    /// The session is passive, or the radio does not answer. Passive receive
    /// does not send `t`.
    pub fn ptt(&mut self) -> io::Result<bool> {
        let line = self.command("t", 1)?;
        Ok(line[0].trim() != "0")
    }

    /// The dial frequency in hertz.
    ///
    /// # Errors
    ///
    /// rigctld did not answer with a number.
    pub fn frequency(&mut self) -> io::Result<f64> {
        let line = self.command("f", 1)?;
        line[0]
            .trim()
            .parse()
            .map_err(|_| io::Error::other(format!("rigctld frequency '{}'", line[0])))
    }

    /// Tune the dial to `hz`.
    ///
    /// # Errors
    ///
    /// The radio refused.
    pub fn set_frequency(&mut self, hz: u64) -> io::Result<()> {
        self.command(&format!("F {hz}"), 1).map(|_| ())
    }

    /// Mode and passband, such as `("USB", 2400)`.
    ///
    /// # Errors
    ///
    /// The radio did not answer.
    pub fn mode(&mut self) -> io::Result<(String, i64)> {
        let lines = self.command("m", 2)?;
        Ok((lines[0].clone(), lines[1].trim().parse().unwrap_or(0)))
    }

    /// The radio's CW pitch in hertz. A value that no radio has is an error.
    ///
    /// # Errors
    ///
    /// The radio does not say, or rigctld failed. The kind is
    /// [`io::ErrorKind::Other`] when rigctld answered.
    pub fn cw_pitch(&mut self) -> io::Result<u16> {
        let line = self.command("l CWPITCH", 1)?;
        let hz: Option<f64> = line[0].trim().parse().ok();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        hz.filter(|hz| (200.0..=1200.0).contains(hz))
            .map(|hz| hz.round() as u16)
            .ok_or_else(|| io::Error::other(format!("rigctld CW pitch '{}'", line[0])))
    }
}

/// A rigctld for this process to start. Empty strings leave Hamlib's default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RigctldConfig {
    /// Hamlib model number (`-m`). Model 1 is the dummy radio.
    pub model: u32,
    /// Serial port or `host:port` (`-r`).
    pub device: String,
    /// Serial speed (`-s`). Zero keeps the default.
    pub baud: u32,
    /// CI-V address (`-c`).
    pub civaddr: String,
    /// PTT type (`-P`): `RIG`, `DTR`, `RTS`, `CM108`, `GPIO`, `GPION`, `PARALLEL`, `NONE`.
    pub ptt_type: String,
    /// Device for a PTT type other than `RIG` (`-p`).
    pub ptt_device: String,
    /// Extra `name=value` settings, comma separated.
    pub extra: String,
    /// Port on `127.0.0.1`.
    pub port: u16,
    /// The rigctld program. Empty looks for it.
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
        None => Err(format!("CI-V address '{civ}' is not a byte")),
    }
}

const PTT_TYPES: &[&str] = &[
    "RIG", "DTR", "RTS", "CM108", "GPIO", "GPION", "PARALLEL", "NONE",
];

impl RigctldConfig {
    /// `--set-conf` pairs from the extra settings.
    ///
    /// # Errors
    ///
    /// An item is not `name=value` with a plain setting name.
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

    /// Arguments for rigctld. The listen address is always `127.0.0.1`.
    ///
    /// # Errors
    ///
    /// A setting is not valid.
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

    /// Where the started rigctld answers. Always loopback.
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

pub(crate) fn is_rigctld(path: &Path) -> bool {
    let text = path.to_string_lossy();
    let name = text.rsplit(['/', '\\']).next().unwrap_or("");
    let lower = name.to_ascii_lowercase();
    lower == "rigctld" || lower == "rigctld.exe"
}

/// Find rigctld: the path given, then `FATHOM_RIGCTLD`, then beside this
/// program (and its `hamlib/` and macOS `../Resources` folders), then
/// `PATH`, then the usual Hamlib install folders. A program is only taken
/// when its `--version` says it is Hamlib's rigctld.
///
/// # Errors
///
/// There is none, or the path given is not rigctld. The message says how
/// to install Hamlib on this OS.
pub fn find_rigctld(chosen: &str) -> Result<PathBuf, String> {
    let chosen = chosen.trim();
    let env = std::env::var("FATHOM_RIGCTLD").unwrap_or_default();
    for given in [chosen, env.trim()] {
        if !given.is_empty() {
            return checked_program(Path::new(given));
        }
    }
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        dirs.push(dir.join("hamlib"));
        dirs.push(dir.join("../Resources"));
        dirs.insert(0, dir);
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.extend(install_dirs());
    dirs.into_iter()
        .map(|dir| dir.join(program_name()))
        .find(|candidate| candidate.is_file() && rigctld_version(candidate).is_ok())
        .ok_or_else(|| not_found_message().to_string())
}

fn checked_program(path: &Path) -> Result<PathBuf, String> {
    if !is_rigctld(path) {
        return Err(format!(
            "{} is not rigctld; only rigctld can be started",
            path.display()
        ));
    }
    if !path.is_file() {
        return Err(format!("rigctld not found at {}", path.display()));
    }
    rigctld_version(path)?;
    Ok(path.to_path_buf())
}

/// Where Hamlib installers put rigctld. On Windows these are the
/// `Program Files` folders named `hamlib*`, newest release first.
fn install_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
            let Some(root) = std::env::var_os(var) else {
                continue;
            };
            let Ok(entries) = std::fs::read_dir(PathBuf::from(root)) else {
                continue;
            };
            let mut found: Vec<PathBuf> = entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.to_ascii_lowercase().starts_with("hamlib"))
                })
                .map(|path| path.join("bin"))
                .collect();
            found.sort();
            found.reverse();
            dirs.extend(found);
        }
    } else {
        for dir in [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/opt/local/bin",
            "/usr/bin",
        ] {
            dirs.push(PathBuf::from(dir));
        }
    }
    dirs
}

fn not_found_message() -> &'static str {
    if cfg!(windows) {
        "rigctld not found. Install Hamlib for Windows, or set the path to rigctld.exe."
    } else if cfg!(target_os = "macos") {
        "rigctld not found. Install Hamlib (for example: brew install hamlib), or set the path to rigctld."
    } else {
        "rigctld not found. Install your distribution's Hamlib utilities (libhamlib-utils or hamlib), or set the path to rigctld."
    }
}

/// The first line of `program --version`, when it is Hamlib's rigctld.
///
/// # Errors
///
/// The program did not run, or its version line is not Hamlib's.
pub fn rigctld_version(program: &Path) -> Result<String, String> {
    let out = command(program)
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|err| format!("{}: {err}", program.display()))?;
    let text = String::from_utf8_lossy(&out.stdout);
    match text.lines().map(str::trim).find(|line| !line.is_empty()) {
        Some(line) if is_hamlib_version_line(line) => Ok(line.to_string()),
        _ => Err(format!(
            "{} is not Hamlib's rigctld (its --version does not say so); only rigctld can be started",
            program.display()
        )),
    }
}

/// A command for a Hamlib helper program. On Windows it runs without a
/// console window.
pub(crate) fn command(program: &Path) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Hamlib 4 prints `rigctl Hamlib 4.5.5 ...` from rigctld; others print
/// `rigctld Hamlib ...`.
fn is_hamlib_version_line(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("rigctld Hamlib ") || line.starts_with("rigctl Hamlib ")
}

/// Whether something answering like rigctld is at `addr`.
#[must_use]
pub fn answers(addr: SocketAddr) -> bool {
    if require_loopback(addr).is_err() {
        return false;
    }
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

/// A started rigctld, shared with [`stop_all`].
pub(crate) type ChildSlot = Arc<Mutex<Option<Child>>>;

static CHILDREN: Mutex<Vec<ChildSlot>> = Mutex::new(Vec::new());

/// Counts [`stop_all`] calls, so a supervisor knows not to restart.
static STOP_EPOCH: AtomicU64 = AtomicU64::new(0);

pub(crate) fn stop_epoch() -> u64 {
    STOP_EPOCH.load(Ordering::SeqCst)
}

/// Keep `child` where [`stop_all`] will find it.
pub(crate) fn register(child: Child) -> ChildSlot {
    let slot = Arc::new(Mutex::new(Some(child)));
    CHILDREN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(Arc::clone(&slot));
    slot
}

/// Stop `slot`'s child and forget it.
pub(crate) fn unregister(slot: &ChildSlot) {
    kill(slot);
    CHILDREN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(|other| !Arc::ptr_eq(other, slot));
}

pub(crate) fn kill(child: &Mutex<Option<Child>>) {
    let mut guard = match child.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Some(mut child) = guard.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Stop every rigctld this process started.
pub fn stop_all() {
    STOP_EPOCH.fetch_add(1, Ordering::SeqCst);
    let children = match CHILDREN.lock() {
        Ok(guard) => guard.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    };
    for child in children {
        kill(&child);
    }
}

/// A rigctld started for the operator, stopped when dropped.
pub struct Managed {
    child: Option<Arc<Mutex<Option<Child>>>>,
    addr: SocketAddr,
    log: Arc<Mutex<VecDeque<String>>>,
}

const LOG_LINES: usize = 20;

impl Managed {
    /// Start rigctld and wait up to `wait` for it to answer.
    /// It listens on `127.0.0.1` only. If something already answers on the
    /// port, it is used and nothing is started.
    ///
    /// # Errors
    ///
    /// A setting is invalid, rigctld cannot be started, or it does not answer.
    pub fn start(config: &RigctldConfig, wait: Duration) -> Result<Self, String> {
        let args = config.args()?;
        let addr = config.addr();
        let log = Arc::new(Mutex::new(VecDeque::new()));
        let notes = crate::leftover::Notes::user();
        // A rigctld this program left running after it was killed would
        // otherwise be adopted below with its old settings.
        notes.clean(config.port);
        if answers(addr) {
            return Ok(Self {
                child: None,
                addr,
                log,
            });
        }
        let program = find_rigctld(&config.program)?;
        let mut command = command(&program);
        command
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut child = crate::leftover::spawn(command)
            .map_err(|err| format!("cannot start {}: {err}", program.display()))?;
        notes.remember(config.port, child.id(), &program);
        if let Some(stderr) = child.stderr.take() {
            let log = Arc::clone(&log);
            let _ = thread::Builder::new()
                .name("rigctld-log".into())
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
        let child = register(child);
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
                .and_then(|child| child.lock().ok()?.as_mut()?.try_wait().ok().flatten());
            if let Some(status) = exited {
                thread::sleep(Duration::from_millis(50));
                return Err(format!("rigctld exited ({status}){}", managed.log_tail()));
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "rigctld did not answer on {addr}{}",
                    managed.log_tail()
                ));
            }
            thread::sleep(Duration::from_millis(50));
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
            unregister(&child);
            crate::leftover::Notes::user().forget(self.addr.port());
        }
    }
}

/// A stand-in for rigctld on a loopback port. It controls no radio.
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
        /// Whether it is transmitting.
        pub ptt: bool,
        /// Dial frequency in hertz.
        pub frequency: u64,
        /// Answer every PTT command with this Hamlib error.
        pub refuse_ptt: Option<i32>,
        /// Mode name. Empty reads as `USB`.
        pub mode: String,
        /// Passband in hertz. Zero reads as 2400.
        pub passband: u32,
        /// Split is on. The transmit side answers as `VFOB`.
        pub split: bool,
        /// Transmit frequency, for `i` and `I`.
        pub tx_frequency: u64,
        /// Transmit mode. Empty reads as `FM`.
        pub tx_mode: String,
        /// `V` has selected `VFOB`, so `f` and `F` are about the transmit side.
        pub on_b: bool,
        /// Mode of the other VFO, for `m` and `M` while `on_b`. Empty reads
        /// as `FM`.
        pub mode_b: String,
        /// The signal meter in decibels over S9. None has no meter.
        pub strength: Option<i32>,
        /// Other meters, by Hamlib's name for each, such as `SWR`.
        pub meters: Vec<(&'static str, f64)>,
        /// The power in hundredths of the most. None cannot set it.
        pub power: Option<u8>,
        /// The CW pitch in hertz. None does not say.
        pub cw_pitch: Option<u32>,
        /// The clarifier in hertz. None has none.
        pub rit: Option<i32>,
        /// The antenna socket in use, 1 first. Zero does not say which, and
        /// None cannot switch.
        pub antenna: Option<u8>,
        /// The antenna tuner is in the line. None has no switch for it.
        pub tuner: Option<bool>,
        /// Refuse this command, such as `V VFOA`.
        pub refuse: Option<String>,
        /// CTCSS tone of each VFO in tenths of a hertz, and whether it is on.
        pub tones: [(u32, bool); 2],
        /// The radio is keyed by hand.
        pub hand_keyed: bool,
        /// Read and record commands but send no reply, like a radio whose
        /// serial line has stopped answering.
        pub stall: bool,
        /// A band memory mode for the next `F` to load, once. It shows at
        /// the first `m` after that `F`, even when an `M` came between,
        /// like a network link that reports the new band's mode late.
        pub band_memory: Option<String>,
        late_mode: Option<String>,
        /// The digits that `\\password` must bring before anything else is
        /// answered.
        pub password: Option<String>,
    }

    /// Serves until dropped.
    pub struct FakeRigctld {
        addr: SocketAddr,
        state: Arc<Mutex<State>>,
        stop: Arc<AtomicBool>,
        open: Arc<Mutex<Vec<std::net::TcpStream>>>,
    }

    impl FakeRigctld {
        /// Start one on a free loopback port.
        #[must_use]
        pub fn start() -> Self {
            Self::start_on(0).expect("loopback port")
        }

        /// Start one on `127.0.0.1:port`. Port 0 picks a free one.
        ///
        /// # Errors
        ///
        /// The port cannot be bound.
        pub fn start_on(port: u16) -> std::io::Result<Self> {
            let listener = TcpListener::bind(("127.0.0.1", port))?;
            let addr = listener.local_addr().expect("address");
            let state = Arc::new(Mutex::new(State {
                frequency: 14_100_000,
                ..State::default()
            }));
            let stop = Arc::new(AtomicBool::new(false));
            let open = Arc::new(Mutex::new(Vec::new()));
            let (shared, stopped, streams) =
                (Arc::clone(&state), Arc::clone(&stop), Arc::clone(&open));
            thread::spawn(move || {
                for stream in listener.incoming() {
                    if stopped.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(stream) = stream else { continue };
                    if let Ok(copy) = stream.try_clone() {
                        streams.lock().expect("fake lock").push(copy);
                    }
                    let shared = Arc::clone(&shared);
                    thread::spawn(move || serve(stream, &shared));
                }
            });
            Ok(Self {
                addr,
                state,
                stop,
                open,
            })
        }

        /// Close every connection, as a rigctld that restarted would. New
        /// connections are still accepted.
        pub fn disconnect_all(&self) {
            for stream in self.open.lock().expect("fake lock").drain(..) {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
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
        let mut open = false;
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            let line = line.trim().to_string();
            let reply = {
                let mut state = state.lock().expect("fake lock");
                state.commands.push(line.clone());
                if state.stall {
                    continue;
                }
                let mut words = line.split_whitespace();
                let refused = state.refuse.as_deref() == Some(line.as_str());
                match (words.next(), words.next()) {
                    (Some("\\password"), key) => {
                        let right = key.is_some() && key == state.password.as_deref();
                        open = right || state.password.is_none();
                        format!("RPRT {}\n", if open { 0 } else { -1 })
                    }
                    _ if state.password.is_some() && !open => "RPRT -19\n".to_string(),
                    _ if refused => "RPRT -9\n".to_string(),
                    (Some("G"), Some("XCHG")) => {
                        let state = &mut *state;
                        std::mem::swap(&mut state.frequency, &mut state.tx_frequency);
                        std::mem::swap(&mut state.mode, &mut state.mode_b);
                        "RPRT 0\n".to_string()
                    }
                    (Some("m"), None) if state.on_b => format!(
                        "{}\n2400\n",
                        if state.mode_b.is_empty() {
                            "FM"
                        } else {
                            &state.mode_b
                        }
                    ),
                    (Some("M"), Some(mode)) if state.on_b => {
                        state.mode_b = mode.to_string();
                        "RPRT 0\n".to_string()
                    }
                    (Some("F"), Some(value)) if state.on_b => {
                        state.tx_frequency = value.parse().unwrap_or(0);
                        "RPRT 0\n".to_string()
                    }
                    (Some("l"), Some("?")) => {
                        let meters = state.meters.iter().map(|m| m.0);
                        let signal = state.strength.map(|_| "STRENGTH");
                        let power = state.power.map(|_| "RFPOWER");
                        let all: Vec<_> = signal.into_iter().chain(power).chain(meters).collect();
                        format!("{} \n", all.join(" "))
                    }
                    (Some("L"), Some("?")) if state.power.is_some() => {
                        "RFPOWER \nRPRT 0\n".to_string()
                    }
                    (Some("M"), Some("?")) => "CW USB LSB FM \nRPRT 0\n".to_string(),
                    (Some("l"), Some("STRENGTH")) if state.strength.is_some() => {
                        format!("{}\n", state.strength.unwrap_or(0))
                    }
                    (Some("l"), Some(level)) if state.meters.iter().any(|m| m.0 == level) => {
                        let found = state.meters.iter().find(|m| m.0 == level);
                        format!("{:.6}\n", found.map_or(0.0, |m| m.1))
                    }
                    (Some("l"), Some("CWPITCH")) if state.cw_pitch.is_some() => {
                        format!("{}\n", state.cw_pitch.unwrap_or(0))
                    }
                    (Some("l"), Some("RFPOWER")) if state.power.is_some() => {
                        format!("{:.6}\n", f64::from(state.power.unwrap_or(0)) / 100.0)
                    }
                    (Some("L"), Some("RFPOWER")) if state.power.is_some() => {
                        let to = words.next().and_then(|w| w.parse::<f64>().ok());
                        state.power = to.map(|to| (to * 100.0).round() as u8);
                        "RPRT 0\n".into()
                    }
                    (Some("j"), None) if state.rit.is_some() => {
                        format!("{}\n", state.rit.unwrap_or(0))
                    }
                    (Some("J"), Some(hz)) if state.rit.is_some() => {
                        state.rit = hz.parse().ok();
                        "RPRT 0\n".to_string()
                    }
                    (Some("y"), Some("0")) if state.antenna == Some(0) => {
                        "ANT_NONE\n0\nANT_UNKNOWN \nANT_UNKNOWN \n".to_string()
                    }
                    (Some("y"), Some("0")) if state.antenna.is_some() => format!(
                        "ANT{} \n0\nANT_UNKNOWN \nANT_UNKNOWN \n",
                        state.antenna.unwrap_or(0)
                    ),
                    (Some("Y"), Some(socket)) if state.antenna.is_some() => {
                        state.antenna = socket.parse().ok();
                        "RPRT 0\n".to_string()
                    }
                    (Some("T"), Some(value)) => match state.refuse_ptt {
                        Some(code) => format!("RPRT {code}\n"),
                        None => {
                            state.ptt = value != "0";
                            "RPRT 0\n".to_string()
                        }
                    },
                    (Some("t"), None) => format!("{}\n", u8::from(state.ptt || state.hand_keyed)),
                    (Some("f"), None) if state.on_b => format!("{}\n", state.tx_frequency),
                    (Some("f"), None) => format!("{}\n", state.frequency),
                    // Like rigctld, `S` without a VFO waits for one.
                    (Some("S"), Some(on)) => match words.next() {
                        Some(_) => {
                            state.split = on == "1";
                            "RPRT 0\n".to_string()
                        }
                        None => continue,
                    },
                    (Some("s"), None) => format!(
                        "{}\n{}\n",
                        u8::from(state.split),
                        if state.split { "VFOB" } else { "VFOA" }
                    ),
                    (Some("I"), Some(hz)) => {
                        state.tx_frequency = hz.parse().unwrap_or(0);
                        "RPRT 0\n".to_string()
                    }
                    (Some("i"), None) => format!("{}\n", state.tx_frequency),
                    (Some("X"), Some(mode)) => {
                        state.tx_mode = mode.to_string();
                        "RPRT 0\n".to_string()
                    }
                    (Some("x"), None) if state.tx_mode.is_empty() => "FM\n15000\n".to_string(),
                    (Some("x"), None) => format!("{}\n2400\n", state.tx_mode),
                    (Some("v"), None) => {
                        format!("{}\n", if state.on_b { "VFOB" } else { "VFOA" })
                    }
                    (Some("V"), Some(vfo)) => {
                        state.on_b = matches!(vfo, "VFOB" | "Sub");
                        "RPRT 0\n".to_string()
                    }
                    (Some("c"), None) => {
                        format!("{}\n", state.tones[usize::from(state.on_b)].0)
                    }
                    (Some("C"), Some(tone)) => {
                        let side = usize::from(state.on_b);
                        state.tones[side].0 = tone.parse().unwrap_or(0);
                        "RPRT 0\n".to_string()
                    }
                    (Some("U"), Some("?")) if state.tuner.is_some() => {
                        "TONE TUNER \nRPRT 0\n".to_string()
                    }
                    (Some("u"), Some("TUNER")) if state.tuner.is_some() => {
                        format!("{}\n", u8::from(state.tuner == Some(true)))
                    }
                    (Some("U"), Some("TUNER")) if state.tuner.is_some() => {
                        state.tuner = Some(words.next() == Some("1"));
                        "RPRT 0\n".to_string()
                    }
                    (Some("u"), Some("TONE")) => {
                        format!("{}\n", u8::from(state.tones[usize::from(state.on_b)].1))
                    }
                    (Some("U"), Some("TONE")) => {
                        let side = usize::from(state.on_b);
                        state.tones[side].1 = words.next() == Some("1");
                        "RPRT 0\n".to_string()
                    }
                    (Some("F"), Some(value)) => match value.parse() {
                        Ok(hz) => {
                            state.frequency = hz;
                            state.late_mode = state.band_memory.take();
                            "RPRT 0\n".to_string()
                        }
                        Err(_) => "RPRT -1\n".to_string(),
                    },
                    (Some("m"), None) => {
                        if let Some(mode) = state.late_mode.take() {
                            state.mode = mode;
                        }
                        let mode = if state.mode.is_empty() {
                            "USB"
                        } else {
                            state.mode.as_str()
                        };
                        let passband = if state.passband == 0 {
                            2400
                        } else {
                            state.passband
                        };
                        format!("{mode}\n{passband}\n")
                    }
                    (Some("M"), Some(mode)) => {
                        state.mode = mode.to_string();
                        if let Some(Ok(passband)) = words.next().map(str::parse::<i64>) {
                            if passband > 0 {
                                state.passband = u32::try_from(passband).unwrap_or(2400);
                            }
                        }
                        "RPRT 0\n".to_string()
                    }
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
    fn passive_receive_tunes_and_does_not_send_ptt() {
        let fake = FakeRigctld::start();
        let mut client = Client::connect(fake.addr()).unwrap();
        assert!(client.is_passive_rx());
        assert_eq!(client.frequency().unwrap(), 14_100_000.0);
        client.set_frequency(7_074_000).unwrap();
        assert_eq!(client.mode().unwrap().0, "USB");
        let err = client.set_ptt(true, PttSource::Default).unwrap_err();
        assert!(err.to_string().contains("passive"), "{err}");
        let err = client.ptt().unwrap_err();
        assert!(err.to_string().contains("passive"), "{err}");
        let commands = fake.state().commands.clone();
        assert!(commands.iter().any(|command| command == "f"));
        assert!(commands
            .iter()
            .all(|command| command != "t" && !command.starts_with('T')));
    }

    #[test]
    fn a_password_is_sent_only_when_asked_for_and_nothing_is_keyed_without_it() {
        // MD5 of `test secret`, as Hamlib 4.5.5 takes it.
        const KEY: &str = "2fa959d2db491f91659a3473ffaaded9";
        let fake = FakeRigctld::start();
        fake.state().password = Some(KEY.into());
        let mut client = Client::connect(fake.addr()).unwrap();
        let err = client.frequency().unwrap_err().to_string();
        assert!(err.contains("wants a password"), "{err}");

        use_password(fake.addr(), "not this");
        let err = client.frequency().unwrap_err().to_string();
        assert!(err.contains("did not take"), "{err}");
        client.arm_transmit();
        assert!(client.set_ptt(true, PttSource::Default).is_err());
        assert!(!fake.state().ptt);

        use_password(fake.addr(), "test secret");
        fake.state().commands.clear();
        assert_eq!(client.frequency().unwrap(), 14_100_000.0);
        client.set_frequency(7_074_000).unwrap();
        client.set_ptt(true, PttSource::Default).unwrap();
        client.set_ptt(false, PttSource::Default).unwrap();
        let sent = format!("\\password {KEY}");
        assert_eq!(
            fake.state().commands,
            ["f", &sent, "f", "F 7074000", "T 1", "T 0"]
        );

        // A new connection to a rigctld that started again asks again.
        fake.disconnect_all();
        assert_eq!(client.frequency().unwrap(), 7_074_000.0);
        // The characters that Hamlib shows can be given as they are.
        use_password(fake.addr(), KEY);
        assert_eq!(
            Client::connect(fake.addr()).unwrap().mode().unwrap().1,
            2400
        );
        use_password(fake.addr(), "");
        assert!(Client::connect(fake.addr()).unwrap().frequency().is_err());
    }

    #[test]
    fn an_armed_client_keys() {
        let fake = FakeRigctld::start();
        let mut client = Client::connect(fake.addr()).unwrap();
        client.arm_transmit();
        assert!(!client.ptt().unwrap());
        client.set_ptt(true, PttSource::Default).unwrap();
        assert!(client.ptt().unwrap());
        client.set_ptt(false, PttSource::Data).unwrap();
        assert!(!fake.state().ptt);
    }

    #[test]
    fn a_public_address_is_refused_before_connect() {
        let addr = "192.0.2.1:4532".parse().unwrap();
        assert!(Client::connect(addr).is_err());
        assert!(!answers(addr));
    }

    #[test]
    fn args_bind_loopback_and_pass_only_what_was_chosen() {
        let config = RigctldConfig {
            model: 3073,
            device: "/dev/ttyUSB0".into(),
            ..RigctldConfig::default()
        };
        let args = config.args().unwrap();
        assert!(args.windows(2).any(|pair| pair == ["-T", "127.0.0.1"]));
        assert_eq!(config.addr().ip(), Ipv4Addr::LOCALHOST);
        let config = RigctldConfig {
            model: 2,
            device: "192.0.2.10:4532".into(),
            baud: 9600,
            ..RigctldConfig::default()
        };
        assert!(!config.args().unwrap().contains(&"-s".to_string()));
        assert!(is_network_device("radio.local:50001"));
        assert!(!is_network_device("COM3"));
    }

    #[test]
    fn bad_settings_and_other_programs_are_refused() {
        assert!(RigctldConfig {
            model: 0,
            ..RigctldConfig::default()
        }
        .args()
        .is_err());
        assert!(RigctldConfig {
            ptt_type: "MAGIC".into(),
            ..RigctldConfig::default()
        }
        .args()
        .is_err());
        assert!(find_rigctld("/bin/sh").is_err());
        assert!(is_rigctld(Path::new("/usr/bin/rigctld")));
    }

    #[test]
    fn only_hamlib_version_lines_count() {
        assert!(is_hamlib_version_line(
            "rigctl Hamlib 4.5.5 Apr 05 11:43:08Z 2023 SHA=6eecd3"
        ));
        assert!(is_hamlib_version_line("rigctld Hamlib 4.6"));
        assert!(!is_hamlib_version_line("GNU bash, version 5.2"));
        assert!(!is_hamlib_version_line(""));
    }

    /// A program named rigctld that is not Hamlib's is refused.
    #[cfg(unix)]
    #[test]
    fn a_program_named_rigctld_must_say_it_is_hamlib() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("fathom-rigctld-name-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rigctld");
        std::fs::write(&path, "#!/bin/sh\necho 'not a radio'\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let err = find_rigctld(path.to_str().unwrap()).unwrap_err();
        assert!(err.contains("not Hamlib's rigctld"), "{err}");
        std::fs::write(&path, "#!/bin/sh\necho 'rigctl Hamlib 4.5.5'\n").unwrap();
        assert_eq!(find_rigctld(path.to_str().unwrap()).unwrap(), path);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_existing_listener_is_used_as_it_is() {
        let fake = FakeRigctld::start();
        let config = RigctldConfig {
            port: fake.addr().port(),
            program: "/bin/sh".into(),
            ..RigctldConfig::default()
        };
        let managed = Managed::start(&config, Duration::from_secs(1)).unwrap();
        assert!(!managed.started_here());
        assert_eq!(managed.addr(), fake.addr());
    }

    #[test]
    fn a_fake_answers_like_rigctld() {
        let fake = FakeRigctld::start();
        assert!(answers(fake.addr()));
    }

    #[test]
    fn nothing_listening_is_an_error() {
        let addr = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap()
        };
        assert!(Client::connect(addr).is_err());
        assert!(!answers(addr));
    }

    #[test]
    fn an_armed_client_keys_tunes_and_asks() {
        let fake = FakeRigctld::start();
        let mut client = Client::connect(fake.addr()).unwrap();
        client.arm_transmit();
        assert!(!client.ptt().unwrap());
        client.set_ptt(true, PttSource::Default).unwrap();
        assert!(client.ptt().unwrap());
        client.set_ptt(false, PttSource::Default).unwrap();
        client.set_ptt(true, PttSource::Data).unwrap();
        client.set_ptt(false, PttSource::Data).unwrap();
        assert_eq!(client.frequency().unwrap(), 14_100_000.0);
        client.set_frequency(7_100_000).unwrap();
        assert_eq!(client.frequency().unwrap(), 7_100_000.0);
        assert_eq!(client.mode().unwrap(), ("USB".to_string(), 2400));
        let state = fake.state();
        assert!(!state.ptt);
        assert_eq!(state.commands[1..5], ["T 1", "t", "T 0", "T 3"]);
    }

    #[test]
    fn level_list_separator_does_not_shift_the_next_readings() {
        for ending in ["\n", "\n\n"] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let mut client = Client::connect(listener.local_addr().unwrap()).unwrap();
            let peer = thread::spawn(move || {
                let mut socket = BufReader::new(listener.accept().unwrap().0);
                for (command, reply) in [
                    ("l ?", format!("STRENGTH{ending}")),
                    ("L ?", "RFPOWER\nRPRT 0\n".into()),
                    ("f", "435640000\n".into()),
                    ("m", "FM\n15000\n".into()),
                ] {
                    let mut line = String::new();
                    socket.read_line(&mut line).unwrap();
                    assert_eq!(line.trim(), command);
                    socket.get_mut().write_all(reply.as_bytes()).unwrap();
                }
            });
            assert_eq!(client.command("l ?", 1).unwrap(), ["STRENGTH"]);
            assert_eq!(client.command("L ?", 2).unwrap(), ["RFPOWER", "RPRT 0"]);
            assert_eq!(client.frequency().unwrap(), 435_640_000.0);
            assert_eq!(client.mode().unwrap(), ("FM".into(), 15_000));
            peer.join().unwrap();
        }
    }

    #[test]
    fn a_refused_command_is_reported_and_the_session_survives() {
        let fake = FakeRigctld::start();
        fake.state().refuse_ptt = Some(-9);
        let mut client = Client::connect(fake.addr()).unwrap();
        client.arm_transmit();
        let err = client.set_ptt(true, PttSource::Default).unwrap_err();
        assert!(err.to_string().contains("-9"), "{err}");
        assert_eq!(client.frequency().unwrap(), 14_100_000.0);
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

    /// Starts the real rigctld with Hamlib's dummy radio, which controls
    /// no hardware. Skipped where rigctld is not installed.
    #[test]
    fn a_real_rigctld_with_the_dummy_radio_starts_and_stops() {
        if find_rigctld("").is_err() {
            return;
        }
        let port = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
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
        // rigctld now and then drops a session that opens just as another
        // closes, here the one that checked it had started. The next command
        // connects again.
        client
            .set_frequency(14_100_000)
            .or_else(|_| client.set_frequency(14_100_000))
            .unwrap();
        assert_eq!(client.frequency().unwrap(), 14_100_000.0);
        client.arm_transmit();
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
