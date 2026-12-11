//! A `rigctld` that Fathom starts, watches and stops for the operator.
//!
//! Optional and off unless the operator turns it on. Before starting
//! anything, the listen address is probed: if a rigctld (or anything that
//! speaks NET rigctl) already answers there, it is used as is and nothing is
//! started. A rigctld this module started is the only one it ever stops.
//!
//! The radio list comes from the installed Hamlib at run time (`rigctld -l`,
//! or the linked library), so every model that Hamlib version supports can be
//! picked and nothing is hard-coded here.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Where rigctld listens unless the operator picks another address.
pub const DEFAULT_LISTEN: &str = "127.0.0.1:4532";

/// How many stderr lines the CAT panel keeps.
const LOG_LINES: usize = 40;

/// One radio model from the installed Hamlib.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RigModel {
    pub id: u32,
    pub maker: String,
    pub model: String,
    pub version: String,
    /// Hamlib's backend status: Stable, Beta, Alpha, Untested, Buggy, New.
    pub status: String,
}

const STATUS_WORDS: [&str; 6] = ["Stable", "Beta", "Alpha", "Untested", "Buggy", "New"];

/// Parse the model table that `rigctl -l` / `rigctld -l` print.
///
/// The column set changed between Hamlib releases (a Macro column was added
/// in 4.x, older releases have narrower columns), and long names can push a
/// row out of line with the header. So each row is read from both ends: the
/// number first, then status and version from the right (with the macro
/// name, when present, after the status), and what is left between them is
/// the maker and model, split at the header's Model column when the row
/// lines up with it and at the first run of two spaces otherwise. Lines that
/// are not model rows (backend start-up chatter, blank lines) are skipped.
#[must_use]
pub fn parse_model_list(text: &str) -> Vec<RigModel> {
    let mut model_col: Option<usize> = None;
    let mut rows = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        if line.contains("Mfg") && line.contains("Model") {
            model_col = line.find("Model");
            continue;
        }
        if let Some(row) = parse_model_row(line, model_col) {
            rows.push(row);
        }
    }
    rows.sort_by_key(|row| row.id);
    rows.dedup_by_key(|row| row.id);
    rows
}

fn parse_model_row(line: &str, model_col: Option<usize>) -> Option<RigModel> {
    let trimmed = line.trim_start();
    let lead = line.len() - trimmed.len();
    let id_end = trimmed.find(char::is_whitespace)?;
    let id: u32 = trimmed[..id_end].parse().ok()?;
    let tokens: Vec<(usize, &str)> = token_spans(line);
    if tokens.len() < 4 {
        return None;
    }
    // The status word is the last token, or the one before a macro name.
    let status_at = tokens.iter().rposition(|(_, word)| {
        STATUS_WORDS
            .iter()
            .any(|known| known.eq_ignore_ascii_case(word))
    })?;
    if status_at + 2 < tokens.len() || status_at < 3 {
        return None;
    }
    let (version_start, version) = tokens[status_at - 1];
    if !version.chars().any(|ch| ch.is_ascii_digit()) {
        return None;
    }
    let middle_start = lead + id_end;
    let middle = &line[middle_start..version_start];
    let (maker, model) = split_maker_model(
        middle,
        model_col.map(|col| col.saturating_sub(middle_start)),
    )?;
    Some(RigModel {
        id,
        maker,
        model,
        version: version.to_string(),
        status: canonical_status(tokens[status_at].1),
    })
}

fn token_spans(line: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    for (at, ch) in line.char_indices() {
        if ch.is_whitespace() {
            if let Some(begin) = start.take() {
                out.push((begin, &line[begin..at]));
            }
        } else if start.is_none() {
            start = Some(at);
        }
    }
    if let Some(begin) = start {
        out.push((begin, &line[begin..]));
    }
    out
}

fn split_maker_model(middle: &str, model_col: Option<usize>) -> Option<(String, String)> {
    if let Some(col) = model_col {
        let lines_up = col > 0
            && col < middle.len()
            && middle.is_char_boundary(col)
            && middle.as_bytes()[col - 1] == b' '
            && middle.as_bytes()[col] != b' ';
        if lines_up {
            let maker = middle[..col].trim();
            let model = middle[col..].trim();
            if !maker.is_empty() && !model.is_empty() {
                return Some((maker.to_string(), model.to_string()));
            }
        }
    }
    let text = middle.trim();
    if text.is_empty() {
        return None;
    }
    if let Some(gap) = text.find("  ") {
        return Some((
            text[..gap].trim().to_string(),
            text[gap..].trim().to_string(),
        ));
    }
    match text.split_once(' ') {
        Some((maker, model)) => Some((maker.to_string(), model.trim().to_string())),
        None => Some((text.to_string(), text.to_string())),
    }
}

fn canonical_status(word: &str) -> String {
    STATUS_WORDS
        .iter()
        .find(|known| known.eq_ignore_ascii_case(word))
        .map_or_else(|| word.to_string(), |known| (*known).to_string())
}

/// What a rigctld is told about the radio and where to listen.
///
/// Empty strings and `None` leave Hamlib's per-model default in place.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct RigctldConfig {
    /// Hamlib model number (`-m`).
    pub model: u32,
    /// Serial port (`/dev/ttyUSB0`, `COM3`) or `host:port` of a radio on the LAN (`-r`).
    pub device: String,
    /// Serial speed in bits per second (`-s`). 0 keeps the model's default.
    pub baud: u32,
    #[cfg_attr(feature = "serde", serde(alias = "data-bits"))]
    pub data_bits: Option<u8>,
    #[cfg_attr(feature = "serde", serde(alias = "stop-bits"))]
    pub stop_bits: Option<u8>,
    /// `None`, `XONXOFF` or `Hardware`.
    pub handshake: String,
    /// `ON`, `OFF`, or `Unset` to leave the line as the port opens it. Empty
    /// means `OFF` on a serial port: many CAT cables key the transmitter on
    /// DTR or RTS, and an open port raises both.
    pub dtr: String,
    pub rts: String,
    /// Icom CI-V address, hex (`0x94`) or decimal (`-c`).
    pub civaddr: String,
    /// Anything else, as `name=value` pairs separated by commas or new lines
    /// (each becomes `--set-conf=name=value`).
    pub extra: String,
    /// Where rigctld listens, `host:port`.
    pub listen: String,
    /// The rigctld program. Empty means look for it.
    pub path: String,
}

impl Default for RigctldConfig {
    fn default() -> Self {
        Self {
            model: 1,
            device: String::new(),
            baud: 0,
            data_bits: None,
            stop_bits: None,
            handshake: String::new(),
            dtr: String::new(),
            rts: String::new(),
            civaddr: String::new(),
            extra: String::new(),
            listen: DEFAULT_LISTEN.into(),
            path: String::new(),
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

impl RigctldConfig {
    /// The CAT link Fathom uses to talk to this rigctld.
    #[must_use]
    pub fn cat_link(&self) -> String {
        format!("rigctld:{}", self.listen_or_default())
    }

    fn listen_or_default(&self) -> String {
        let listen = self.listen.trim();
        if listen.is_empty() {
            DEFAULT_LISTEN.to_string()
        } else {
            listen.to_string()
        }
    }

    /// `(host, port)` rigctld listens on.
    pub fn listen_addr(&self) -> Result<(String, u16), String> {
        let listen = self.listen_or_default();
        let (host, port) = listen
            .rsplit_once(':')
            .ok_or_else(|| format!("listen address '{listen}' must be host:port"))?;
        let port: u16 = port
            .parse()
            .map_err(|_| format!("listen port '{port}' is not a number"))?;
        if host.is_empty() || port == 0 {
            return Err(format!("listen address '{listen}' must be host:port"));
        }
        Ok((host.trim_matches(['[', ']']).to_string(), port))
    }

    /// The `--set-conf` pairs from the named fields and the extra options.
    pub fn conf_pairs(&self) -> Result<Vec<(String, String)>, String> {
        let mut pairs = Vec::new();
        let serial = !is_network_device(&self.device);
        if serial {
            if let Some(bits) = self.data_bits {
                if !(5..=8).contains(&bits) {
                    return Err(format!("data bits must be 5 to 8, not {bits}"));
                }
                pairs.push(("data_bits".into(), bits.to_string()));
            }
            if let Some(bits) = self.stop_bits {
                if !(1..=2).contains(&bits) {
                    return Err(format!("stop bits must be 1 or 2, not {bits}"));
                }
                pairs.push(("stop_bits".into(), bits.to_string()));
            }
            let handshake = self.handshake.trim();
            if !handshake.is_empty() {
                let value = match handshake.to_ascii_lowercase().as_str() {
                    "none" => "None",
                    "xonxoff" | "xon/xoff" | "software" => "XONXOFF",
                    "hardware" | "rts/cts" | "rtscts" => "Hardware",
                    other => {
                        return Err(format!(
                            "handshake '{other}' is not None, XONXOFF or Hardware"
                        ))
                    }
                };
                pairs.push(("serial_handshake".into(), value.into()));
            }
            for (name, value) in [("dtr_state", &self.dtr), ("rts_state", &self.rts)] {
                let value = value.trim();
                let value = match value.to_ascii_uppercase().as_str() {
                    "ON" | "HIGH" | "1" => "ON",
                    // Unset leaves the line as the port opens it, which is
                    // raised; a cable that keys PTT on it then transmits.
                    "OFF" | "LOW" | "0" | "" => "OFF",
                    "UNSET" => "Unset",
                    other => return Err(format!("{name} '{other}' is not ON, OFF or Unset")),
                };
                pairs.push((name.into(), value.into()));
            }
        }
        for item in split_extra(&self.extra) {
            let (name, value) = item
                .split_once('=')
                .ok_or_else(|| format!("extra option '{item}' must be name=value"))?;
            let name = name.trim();
            if name.is_empty()
                || !name
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
            {
                return Err(format!(
                    "extra option name '{name}' is not a Hamlib setting name"
                ));
            }
            pairs.push((name.to_string(), value.trim().to_string()));
        }
        Ok(pairs)
    }

    /// The arguments rigctld is started with. No shell is involved: each is
    /// passed to the program as is.
    pub fn args(&self) -> Result<Vec<String>, String> {
        if self.model == 0 {
            return Err("choose a radio model".into());
        }
        let (host, port) = self.listen_addr()?;
        let mut args = vec!["-m".to_string(), self.model.to_string()];
        let device = self.device.trim();
        if !device.is_empty() {
            args.push("-r".into());
            args.push(device.to_string());
        }
        if self.baud > 0 && !is_network_device(device) {
            args.push("-s".into());
            args.push(self.baud.to_string());
        }
        if let Some(civ) = civ_address(&self.civaddr)? {
            args.push("-c".into());
            args.push(civ);
        }
        args.push("-T".into());
        args.push(host);
        args.push("-t".into());
        args.push(port.to_string());
        let pairs = self.conf_pairs()?;
        if !pairs.is_empty() {
            let joined = pairs
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect::<Vec<_>>()
                .join(",");
            args.push(format!("--set-conf={joined}"));
        }
        // Warnings and errors only: enough to say why a port did not open,
        // without a trace of every command.
        args.push("-vv".into());
        Ok(args)
    }
}

/// A CI-V address as rigctld takes it: `0x94`, `94h` (written `0x94`), or decimal `148`.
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

fn split_extra(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for piece in text.split(['\n', ',', ';']) {
        let mut piece = piece.trim();
        for prefix in ["--set-conf=", "-C "] {
            if let Some(rest) = piece.strip_prefix(prefix) {
                piece = rest.trim();
            }
        }
        if !piece.is_empty() {
            out.push(piece.to_string());
        }
    }
    out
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

/// Find rigctld: the operator's path, then `FATHOM_RIGCTLD`, then a copy
/// shipped beside Fathom, then `PATH`, then the usual install folders.
pub fn find_rigctld(chosen: &str) -> Result<PathBuf, String> {
    let chosen = chosen.trim();
    if !chosen.is_empty() {
        return checked_program(Path::new(chosen));
    }
    if let Ok(env) = std::env::var("FATHOM_RIGCTLD") {
        if !env.trim().is_empty() {
            return checked_program(Path::new(env.trim()));
        }
    }
    let name = program_name();
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            dirs.push(dir.to_path_buf());
            dirs.push(dir.join("hamlib"));
            dirs.push(dir.join("../Resources"));
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.extend(install_dirs());
    dirs.into_iter()
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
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
    Ok(path.to_path_buf())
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

fn install_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
            let Some(root) = std::env::var_os(var) else {
                continue;
            };
            let root = PathBuf::from(root);
            if let Ok(entries) = std::fs::read_dir(&root) {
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
                // Newest release folder first.
                found.sort();
                found.reverse();
                dirs.extend(found);
            }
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

fn command(program: &Path) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window flashing up for a background helper.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// First line of `rigctld --version`.
pub fn rigctld_version(program: &Path) -> Result<String, String> {
    let out = command(program)
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|err| format!("{}: {err}", program.display()))?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "rigctld printed no version".into())
}

/// The installed Hamlib's radio list, from `rigctld -l`.
pub fn list_models(program: &Path) -> Result<Vec<RigModel>, String> {
    let out = command(program)
        .arg("-l")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|err| format!("{}: {err}", program.display()))?;
    let models = parse_model_list(&String::from_utf8_lossy(&out.stdout));
    if models.is_empty() {
        return Err(format!("{} -l listed no radios", program.display()));
    }
    Ok(models)
}

/// What is on a NET rigctl address right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Probe {
    /// Nothing is listening.
    Free,
    /// A NET rigctl server answered a frequency query.
    Rigctld,
    /// Something accepted the connection but did not answer like rigctld.
    Other,
}

/// Connect to `host:port` and ask for the frequency.
#[must_use]
pub fn probe(host: &str, port: u16) -> Probe {
    let Some(addr) = resolve(host, port) else {
        return Probe::Free;
    };
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, crate::CONNECT_TIMEOUT) else {
        return Probe::Free;
    };
    stream.set_read_timeout(Some(crate::IO_TIMEOUT)).ok();
    stream.set_write_timeout(Some(crate::IO_TIMEOUT)).ok();
    if stream.write_all(b"f\n").is_err() {
        return Probe::Other;
    }
    match read_line(&mut stream) {
        Some(line) if looks_like_rigctl_reply(&line) => Probe::Rigctld,
        _ => Probe::Other,
    }
}

/// A frequency, or an `RPRT` error code: both are NET rigctl.
fn looks_like_rigctl_reply(line: &str) -> bool {
    let line = line.trim();
    line.starts_with("RPRT") || line.parse::<f64>().is_ok()
}

fn resolve(host: &str, port: u16) -> Option<SocketAddr> {
    (host, port).to_socket_addrs().ok()?.next()
}

fn read_line(stream: &mut TcpStream) -> Option<String> {
    let mut got = Vec::new();
    let mut byte = [0_u8; 1];
    while got.len() < 256 {
        match stream.read(&mut byte) {
            Ok(1) if byte[0] == b'\n' => break,
            Ok(1) => got.push(byte[0]),
            _ => {
                if got.is_empty() {
                    return None;
                }
                break;
            }
        }
    }
    Some(String::from_utf8_lossy(&got).trim().to_string())
}

/// Ask a running rigctld for the frequency. Ok is the dial in Hz; an error is
/// the radio not answering through it.
pub fn ask_radio(host: &str, port: u16) -> Result<f64, String> {
    let addr = resolve(host, port).ok_or_else(|| format!("could not resolve {host}"))?;
    let mut stream = TcpStream::connect_timeout(&addr, crate::CONNECT_TIMEOUT)
        .map_err(|err| format!("connect {host}:{port}: {err}"))?;
    // A radio behind rigctld can take Hamlib's retries to answer.
    stream.set_read_timeout(Some(Duration::from_secs(6))).ok();
    stream.write_all(b"f\n").map_err(|err| err.to_string())?;
    let line = read_line(&mut stream).ok_or("no answer")?;
    line.parse::<f64>().map_err(|_| line)
}

/// Turn rigctld's own messages into the reason the operator needs.
#[must_use]
pub fn explain_failure(log: &[String], device: &str) -> Option<String> {
    let text = log.join("\n").to_ascii_lowercase();
    let device = if device.trim().is_empty() {
        "the radio's port"
    } else {
        device.trim()
    };
    if text.contains("address already in use")
        || text.contains("only one usage of each socket address")
    {
        return Some("rigctld's listen port is already in use by another program. Pick another port, or close the program using it.".into());
    }
    if text.contains("device or resource busy")
        || text.contains("resource busy")
        || text.contains("access is denied")
        || text.contains("error 5")
    {
        return Some(format!("{device} is busy or in use by another program. Close the other program, or share the radio through one rigctld."));
    }
    if text.contains("permission denied") {
        return Some(format!(
            "No permission to open {device}. On Linux, add your user to the dialout (or uucp) group and log in again."
        ));
    }
    if (text.contains("unable to open") || text.contains("serial_open"))
        && (text.contains("no such file")
            || text.contains("cannot find")
            || text.contains("error 2"))
    {
        return Some(format!(
            "{device} was not found. Check the cable and pick the port again."
        ));
    }
    if text.contains("communication timed out")
        || text.contains("timed out")
        || text.contains("protocol error")
        || text.contains("rig_open: error")
        || text.contains("io error")
    {
        return Some(format!(
            "The radio is not responding on {device}. Check that it is on, the model, the baud rate and (Icom) the CI-V address."
        ));
    }
    None
}

/// What the CAT panel shows about a managed rigctld.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct RigctldStatus {
    /// `off`, `starting`, `running`, `external`, `restarting`, `failed`.
    pub state: String,
    /// True when this rigctld was started by Fathom (and will be stopped by it).
    pub ours: bool,
    pub listen: Option<String>,
    pub program: Option<String>,
    pub version: Option<String>,
    pub pid: Option<u32>,
    pub restarts: u32,
    pub error: Option<String>,
    /// Last lines rigctld wrote to stderr.
    pub log: Vec<String>,
    /// The radio answered through rigctld at the last check.
    pub radio_ok: bool,
}

struct Inner {
    config: Option<RigctldConfig>,
    child: Option<Child>,
    status: RigctldStatus,
    log: VecDeque<String>,
    /// Bumped on every start and stop; a supervisor whose number is stale exits.
    generation: u64,
    /// The first attempt of the current start has finished (ready or failed).
    settled: bool,
}

/// Starts, watches and stops one rigctld.
#[derive(Clone)]
pub struct RigctldManager {
    inner: Arc<(Mutex<Inner>, Condvar)>,
}

impl Default for RigctldManager {
    fn default() -> Self {
        Self::new()
    }
}

impl RigctldManager {
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Arc::new((
                Mutex::new(Inner {
                    config: None,
                    child: None,
                    status: RigctldStatus {
                        state: "off".into(),
                        ..RigctldStatus::default()
                    },
                    log: VecDeque::new(),
                    generation: 0,
                    settled: true,
                }),
                Condvar::new(),
            )),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[must_use]
    pub fn status(&self) -> RigctldStatus {
        let inner = self.lock();
        let mut status = inner.status.clone();
        status.log = inner.log.iter().cloned().collect();
        status
    }

    #[must_use]
    pub fn config(&self) -> Option<RigctldConfig> {
        self.lock().config.clone()
    }

    /// Start (or restart) with `config` and wait up to `wait` for the first
    /// attempt to settle. If something already answers on the listen address,
    /// nothing is started and it is used as is.
    pub fn start(&self, config: RigctldConfig, wait: Duration) -> RigctldStatus {
        self.stop();
        let generation;
        {
            let mut inner = self.lock();
            inner.generation += 1;
            generation = inner.generation;
            inner.config = Some(config.clone());
            inner.log.clear();
            inner.settled = false;
            inner.status = RigctldStatus {
                state: "starting".into(),
                listen: Some(config.listen_or_default()),
                ..RigctldStatus::default()
            };
        }
        let manager = self.clone();
        let spawned = thread::Builder::new()
            .name("fathom-rigctld".into())
            .spawn(move || manager.supervise(generation, config));
        if let Err(err) = spawned {
            self.fail(
                generation,
                format!("could not start the rigctld supervisor: {err}"),
            );
        }
        let deadline = Instant::now() + wait;
        let (lock, cvar) = &*self.inner;
        let mut inner = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while !inner.settled && inner.generation == generation {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            inner = cvar
                .wait_timeout(inner, left)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
        drop(inner);
        self.status()
    }

    /// Stop the rigctld this manager started. A rigctld someone else started
    /// is never touched.
    pub fn stop(&self) {
        let child = {
            let mut inner = self.lock();
            inner.generation += 1;
            inner.config = None;
            inner.settled = true;
            inner.status = RigctldStatus {
                state: "off".into(),
                ..RigctldStatus::default()
            };
            inner.child.take()
        };
        self.inner.1.notify_all();
        if let Some(mut child) = child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn current(&self, generation: u64) -> bool {
        self.lock().generation == generation
    }

    fn settle(&self, generation: u64, update: impl FnOnce(&mut RigctldStatus)) {
        {
            let mut inner = self.lock();
            if inner.generation != generation {
                return;
            }
            update(&mut inner.status);
            inner.settled = true;
        }
        self.inner.1.notify_all();
    }

    fn fail(&self, generation: u64, error: String) {
        self.settle(generation, |status| {
            status.state = "failed".into();
            status.error = Some(error);
            status.pid = None;
        });
    }

    fn push_log(&self, generation: u64, line: String) {
        let mut inner = self.lock();
        if inner.generation != generation {
            return;
        }
        if inner.log.len() == LOG_LINES {
            inner.log.pop_front();
        }
        inner.log.push_back(line);
    }

    fn log_snapshot(&self) -> Vec<String> {
        self.lock().log.iter().cloned().collect()
    }

    fn supervise(&self, generation: u64, config: RigctldConfig) {
        let (host, port) = match config.listen_addr() {
            Ok(addr) => addr,
            Err(err) => return self.fail(generation, err),
        };
        let args = match config.args() {
            Ok(args) => args,
            Err(err) => return self.fail(generation, err),
        };
        match probe(&host, port) {
            Probe::Rigctld => {
                // Someone else's rigctld (or another NET rigctl server): use it.
                return self.settle(generation, |status| {
                    status.state = "external".into();
                    status.ours = false;
                    status.radio_ok = true;
                    status.error = None;
                });
            }
            Probe::Other => {
                return self.fail(
                    generation,
                    format!("{host}:{port} is in use by another program that is not rigctld. Pick another port."),
                );
            }
            Probe::Free => {}
        }
        let program = match find_rigctld(&config.path) {
            Ok(program) => program,
            Err(err) => return self.fail(generation, err),
        };
        let version = rigctld_version(&program).ok();
        {
            let mut inner = self.lock();
            if inner.generation != generation {
                return;
            }
            inner.status.program = Some(program.display().to_string());
            inner.status.version.clone_from(&version);
        }
        let mut outage_start: Option<Instant> = None;
        loop {
            if !self.current(generation) {
                return;
            }
            let ran = self.run_once(generation, &program, &args, &host, port, &config.device);
            if !self.current(generation) {
                return;
            }
            match ran {
                RunEnd::Fatal(err) => return self.fail(generation, err),
                RunEnd::Exited { healthy_for } => {
                    if healthy_for >= Duration::from_secs(60) {
                        outage_start = None;
                    }
                }
            }
            let start = *outage_start.get_or_insert_with(Instant::now);
            let delay = crate::retry_delay(start.elapsed());
            {
                let mut inner = self.lock();
                if inner.generation != generation {
                    return;
                }
                inner.status.state = "restarting".into();
                inner.status.restarts += 1;
                inner.status.pid = None;
            }
            self.inner.1.notify_all();
            let until = Instant::now() + delay;
            while Instant::now() < until {
                if !self.current(generation) {
                    return;
                }
                thread::sleep(Duration::from_millis(100));
            }
        }
    }

    fn run_once(
        &self,
        generation: u64,
        program: &Path,
        args: &[String],
        host: &str,
        port: u16,
        device: &str,
    ) -> RunEnd {
        let child = command(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn();
        let mut child = match child {
            Ok(child) => child,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return RunEnd::Fatal(not_found_message().into());
            }
            Err(err) => {
                return RunEnd::Fatal(format!("could not start {}: {err}", program.display()))
            }
        };
        let pid = child.id();
        if let Some(stderr) = child.stderr.take() {
            let manager = self.clone();
            let _ = thread::Builder::new()
                .name("fathom-rigctld-log".into())
                .spawn(move || {
                    for line in BufReader::new(stderr).lines() {
                        let Ok(line) = line else { break };
                        let line = line.trim_end().to_string();
                        if !line.is_empty() {
                            manager.push_log(generation, line);
                        }
                    }
                });
        }
        {
            let mut inner = self.lock();
            if inner.generation != generation {
                let _ = child.kill();
                let _ = child.wait();
                return RunEnd::Exited {
                    healthy_for: Duration::ZERO,
                };
            }
            inner.status.ours = true;
            inner.status.pid = Some(pid);
            inner.child = Some(child);
        }
        let started = Instant::now();
        // Wait for the port to open. A radio that does not answer can hold
        // rigctld in Hamlib's open retries for several seconds first.
        let mut listening = false;
        let mut checked_radio = false;
        loop {
            if !self.current(generation) {
                return RunEnd::Exited {
                    healthy_for: Duration::ZERO,
                };
            }
            if let Some(code) = self.try_wait(generation) {
                // Let the stderr reader catch up with the last lines.
                thread::sleep(Duration::from_millis(150));
                let log = self.log_snapshot();
                let reason = explain_failure(&log, device).unwrap_or_else(|| {
                    format!(
                        "rigctld stopped ({code}). {}",
                        log.last().cloned().unwrap_or_default()
                    )
                    .trim()
                    .to_string()
                });
                let healthy_for = if listening {
                    started.elapsed()
                } else {
                    Duration::ZERO
                };
                if !listening && is_setup_error(&log) {
                    return RunEnd::Fatal(reason);
                }
                let mut inner = self.lock();
                if inner.generation == generation {
                    inner.status.error = Some(reason);
                    inner.status.radio_ok = false;
                    inner.settled = true;
                }
                drop(inner);
                self.inner.1.notify_all();
                return RunEnd::Exited { healthy_for };
            }
            if !listening && probe_open(host, port) {
                listening = true;
            }
            if listening && !checked_radio {
                checked_radio = true;
                let answer = ask_radio(host, port);
                let log = self.log_snapshot();
                self.settle(generation, |status| {
                    status.state = "running".into();
                    match answer {
                        Ok(_) => {
                            status.radio_ok = true;
                            status.error = None;
                        }
                        Err(reply) => {
                            status.radio_ok = false;
                            status.error = Some(explain_failure(&log, device).unwrap_or_else(|| {
                                format!("rigctld is running, but the radio is not responding ({reply}). Check that it is on, the model, the port and the baud rate.")
                            }));
                        }
                    }
                });
            }
            if !listening && started.elapsed() > Duration::from_secs(4) {
                // Still trying to open the radio: say why while it keeps trying.
                let log = self.log_snapshot();
                if let Some(reason) = explain_failure(&log, device) {
                    self.settle(generation, |status| {
                        status.error = Some(reason);
                    });
                }
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    fn try_wait(&self, generation: u64) -> Option<String> {
        let mut inner = self.lock();
        if inner.generation != generation {
            return None;
        }
        let child = inner.child.as_mut()?;
        match child.try_wait() {
            Ok(Some(status)) => {
                inner.child = None;
                Some(status.to_string())
            }
            Ok(None) => None,
            Err(err) => {
                inner.child = None;
                Some(err.to_string())
            }
        }
    }
}

enum RunEnd {
    /// Retrying will not help (bad settings, no program).
    Fatal(String),
    Exited {
        healthy_for: Duration,
    },
}

/// rigctld rejected its own command line: restarting the same way will not help.
fn is_setup_error(log: &[String]) -> bool {
    let text = log.join("\n").to_ascii_lowercase();
    text.contains("unknown model")
        || text.contains("rig_init failed")
        || text.contains("unrecognized option")
        || text.contains("invalid option")
        || text.contains("unknown option")
        || text.contains("set_conf")
        || text.contains("address already in use")
        || text.contains("only one usage of each socket address")
}

fn probe_open(host: &str, port: u16) -> bool {
    resolve(host, port)
        .is_some_and(|addr| TcpStream::connect_timeout(&addr, crate::CONNECT_TIMEOUT).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_devices_are_host_and_port() {
        assert!(is_network_device("192.168.1.20:50001"));
        assert!(is_network_device("radio.lan:4992"));
        assert!(!is_network_device("/dev/ttyUSB0"));
        assert!(!is_network_device("COM3"));
        assert!(!is_network_device("com12"));
        assert!(!is_network_device(r"\\.\COM12"));
        assert!(!is_network_device(""));
    }

    #[test]
    fn args_for_a_serial_icom() {
        let config = RigctldConfig {
            model: 3073,
            device: "/dev/ttyUSB0".into(),
            baud: 115_200,
            data_bits: Some(8),
            stop_bits: Some(1),
            handshake: "none".into(),
            dtr: "on".into(),
            rts: "off".into(),
            civaddr: "0x94".into(),
            extra: "auto_power_on=1\n--set-conf=post_write_delay=5".into(),
            ..RigctldConfig::default()
        };
        assert_eq!(
            config.args().unwrap(),
            [
                "-m", "3073", "-r", "/dev/ttyUSB0", "-s", "115200", "-c", "0x94", "-T", "127.0.0.1", "-t",
                "4532",
                "--set-conf=data_bits=8,stop_bits=1,serial_handshake=None,dtr_state=ON,rts_state=OFF,auto_power_on=1,post_write_delay=5",
                "-vv",
            ]
        );
        assert_eq!(config.cat_link(), "rigctld:127.0.0.1:4532");
    }

    #[test]
    fn serial_lines_default_to_off_so_a_cable_on_dtr_or_rts_does_not_key_up() {
        let mut config = RigctldConfig {
            model: 3088,
            device: "/dev/ttyUSB0".into(),
            ..RigctldConfig::default()
        };
        let pairs = config.conf_pairs().unwrap();
        assert!(pairs.contains(&("dtr_state".into(), "OFF".into())));
        assert!(pairs.contains(&("rts_state".into(), "OFF".into())));
        config.dtr = "on".into();
        config.rts = "Unset".into();
        let pairs = config.conf_pairs().unwrap();
        assert!(pairs.contains(&("dtr_state".into(), "ON".into())));
        assert!(pairs.contains(&("rts_state".into(), "Unset".into())));
    }

    #[test]
    fn args_for_a_network_rig_skip_serial_settings() {
        let config = RigctldConfig {
            model: 2036,
            device: "192.168.1.20:4992".into(),
            baud: 9600,
            data_bits: Some(8),
            handshake: "Hardware".into(),
            listen: "127.0.0.1:4600".into(),
            ..RigctldConfig::default()
        };
        assert_eq!(
            config.args().unwrap(),
            [
                "-m",
                "2036",
                "-r",
                "192.168.1.20:4992",
                "-T",
                "127.0.0.1",
                "-t",
                "4600",
                "-vv"
            ]
        );
    }

    #[test]
    fn bad_settings_are_refused_before_starting() {
        let base = RigctldConfig {
            model: 3073,
            device: "COM3".into(),
            ..RigctldConfig::default()
        };
        assert!(RigctldConfig {
            model: 0,
            ..base.clone()
        }
        .args()
        .is_err());
        assert!(RigctldConfig {
            civaddr: "0x1FF".into(),
            ..base.clone()
        }
        .args()
        .is_err());
        assert!(RigctldConfig {
            data_bits: Some(9),
            ..base.clone()
        }
        .args()
        .is_err());
        assert!(RigctldConfig {
            handshake: "maybe".into(),
            ..base.clone()
        }
        .args()
        .is_err());
        assert!(RigctldConfig {
            extra: "no_equals".into(),
            ..base.clone()
        }
        .args()
        .is_err());
        assert!(RigctldConfig {
            extra: "bad name=1".into(),
            ..base.clone()
        }
        .args()
        .is_err());
        assert!(RigctldConfig {
            listen: "4532".into(),
            ..base.clone()
        }
        .args()
        .is_err());
        assert!(RigctldConfig {
            civaddr: "148".into(),
            ..base
        }
        .args()
        .is_ok());
    }

    #[test]
    fn only_rigctld_may_be_started() {
        assert!(is_rigctld(Path::new("/usr/bin/rigctld")));
        assert!(is_rigctld(Path::new(r"C:\Hamlib\bin\rigctld.exe")));
        assert!(is_rigctld(Path::new("RIGCTLD.EXE")));
        assert!(!is_rigctld(Path::new("/bin/sh")));
        assert!(!is_rigctld(Path::new(r"C:\Windows\System32\cmd.exe")));
        assert!(!is_rigctld(Path::new("/usr/bin/rigctl")));
        let err = find_rigctld("/bin/sh").unwrap_err();
        assert!(err.contains("only rigctld"), "{err}");
    }

    #[test]
    fn failures_get_plain_reasons() {
        let busy =
            vec!["serial_open: Unable to open /dev/ttyUSB0 - Device or resource busy".to_string()];
        assert!(explain_failure(&busy, "/dev/ttyUSB0")
            .unwrap()
            .contains("busy or in use by another program"));
        let win = vec!["win32_serial_open: Unable to open COM3 - Access is denied.".to_string()];
        assert!(explain_failure(&win, "COM3")
            .unwrap()
            .contains("COM3 is busy"));
        let missing =
            vec!["serial_open: Unable to open /dev/ttyS99 - No such file or directory".to_string()];
        assert!(explain_failure(&missing, "/dev/ttyS99")
            .unwrap()
            .contains("not found"));
        let quiet = vec!["rig_open: error = Communication timed out".to_string()];
        assert!(explain_failure(&quiet, "COM3")
            .unwrap()
            .contains("not responding"));
        let bind = vec!["bind: Address already in use".to_string()];
        assert!(explain_failure(&bind, "COM3")
            .unwrap()
            .contains("listen port"));
        assert_eq!(explain_failure(&["all fine".into()], "COM3"), None);
    }

    #[test]
    fn rigctl_replies_are_recognised() {
        assert!(looks_like_rigctl_reply("14074000"));
        assert!(looks_like_rigctl_reply("RPRT -5"));
        assert!(!looks_like_rigctl_reply("HTTP/1.1 400 Bad Request"));
        assert!(!looks_like_rigctl_reply("SSH-2.0-OpenSSH_9.6"));
    }
}
