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
    /// passes nothing, so the radio's Hamlib driver decides.
    pub dtr: String,
    pub rts: String,
    /// Icom CI-V address, hex (`0x94`) or decimal (`-c`).
    pub civaddr: String,
    /// Anything else, as `name=value` pairs separated by commas or new lines
    /// (each becomes `--set-conf=name=value`).
    pub extra: String,
    /// Where rigctld listens, `host:port`. Only this computer (loopback)
    /// unless `share_on_network` is on.
    pub listen: String,
    /// Let rigctld listen on a network address. rigctld has no password, so
    /// anyone who can reach that address can tune and key the radio.
    #[cfg_attr(feature = "serde", serde(alias = "share-on-network"))]
    pub share_on_network: bool,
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
            share_on_network: false,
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
        let port = crate::parse_port(port)?;
        if host.is_empty() || port == 0 {
            return Err(format!("listen address '{listen}' must be host:port"));
        }
        let host = host.trim_matches(['[', ']']).to_string();
        if !self.share_on_network && !is_loopback_host(&host) {
            return Err(format!(
                "rigctld would listen on {host}, where anyone on the network could tune and key the radio (rigctld has no password). Use 127.0.0.1, or turn on sharing the radio on the network."
            ));
        }
        Ok((host, port))
    }

    /// A warning to show while rigctld listens beyond this computer.
    #[must_use]
    pub fn network_warning(&self) -> Option<String> {
        let (host, port) = self.listen_addr().ok()?;
        (!is_loopback_host(&host)).then(|| {
            format!("The radio is shared on the network at {host}:{port} with no password: anyone who can reach it can tune and key the radio.")
        })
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
                // Blank is the driver's default: no setting is passed. Some
                // radios ignore CAT with RTS held off, and some cables key
                // the transmitter with it on, so only the operator decides.
                if value.is_empty() {
                    continue;
                }
                let value = match value.to_ascii_uppercase().as_str() {
                    "ON" | "HIGH" | "1" => "ON",
                    "OFF" | "LOW" | "0" => "OFF",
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
        // Errors only (warnings would be -vvv): enough to say why a port did
        // not open, without a trace of every command.
        args.push("-vv".into());
        Ok(args)
    }
}

/// `localhost`, `127.x.x.x` or `::1`.
fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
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
/// shipped beside Fathom, then `PATH`, then the usual install folders. A
/// program is used only if it is named rigctld and says it is Hamlib's.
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

/// Hamlib's rigctld prints `rigctld Hamlib 4.6.2 ...` (4.5 releases print
/// `rigctl Hamlib ...`).
fn is_hamlib_version_line(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("rigctld Hamlib ") || line.starts_with("rigctl Hamlib ")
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

/// First line of `rigctld --version`. An error unless it is Hamlib's rigctld.
pub fn rigctld_version(program: &Path) -> Result<String, String> {
    let out = command(program)
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|err| format!("{}: {err}", program.display()))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let first = text.lines().map(str::trim).find(|line| !line.is_empty());
    match first {
        Some(line) if is_hamlib_version_line(line) => Ok(line.to_string()),
        _ => Err(format!(
            "{} is not Hamlib's rigctld (its --version does not say so); only rigctld can be started",
            program.display()
        )),
    }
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

/// A busy rigctld can drop a new connection at once: ask up to three times
/// while the reply fails quickly. A radio that is slow to answer is asked
/// only once.
fn asked_again_if_dropped<T, E>(ask: impl Fn() -> Result<T, E>) -> Result<T, E> {
    let mut tries = 0;
    loop {
        let began = Instant::now();
        let reply = ask();
        tries += 1;
        if reply.is_ok() || tries == 3 || began.elapsed() > Duration::from_secs(1) {
            return reply;
        }
        thread::sleep(Duration::from_millis(250));
    }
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

/// `phrase` in `text` as whole words: "io error" is not found in "radio
/// error", nor "error 2" in "error 22".
fn has_phrase(text: &str, phrase: &str) -> bool {
    let is_word = |ch: char| ch.is_ascii_alphanumeric() || ch == '_';
    text.match_indices(phrase).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + phrase.len()..].chars().next();
        !before.is_some_and(is_word) && !after.is_some_and(is_word)
    })
}

fn has_any(text: &str, phrases: &[&str]) -> bool {
    phrases.iter().any(|phrase| has_phrase(text, phrase))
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
    if has_any(
        &text,
        &[
            "address already in use",
            "only one usage of each socket address",
        ],
    ) {
        return Some("rigctld's listen port is already in use by another program. Pick another port, or close the program using it.".into());
    }
    if has_any(
        &text,
        &[
            "device or resource busy",
            "resource busy",
            "access is denied",
            "error 5",
        ],
    ) {
        return Some(format!("{device} is busy or in use by another program. Close the other program, or share the radio through one rigctld."));
    }
    if has_phrase(&text, "permission denied") {
        return Some(format!(
            "No permission to open {device}. On Linux, add your user to the dialout (or uucp) group and log in again."
        ));
    }
    if has_any(&text, &["unable to open", "serial_open"])
        && has_any(&text, &["no such file", "cannot find", "error 2"])
    {
        return Some(format!(
            "{device} was not found. Check the cable and pick the port again."
        ));
    }
    if has_any(
        &text,
        &[
            "communication timed out",
            "timed out",
            "protocol error",
            "rig_open: error",
            "io error",
        ],
    ) {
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
    /// Something the operator should know while it runs: the radio shared on
    /// the network, another program on the same serial port, or a rigctld
    /// that was already running for a different model.
    pub warning: Option<String>,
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
        let (child, port) = {
            let mut inner = self.lock();
            inner.generation += 1;
            let port = inner
                .config
                .take()
                .and_then(|config| config.listen_addr().ok())
                .map(|(_, port)| port);
            inner.settled = true;
            inner.status = RigctldStatus {
                state: "off".into(),
                ..RigctldStatus::default()
            };
            (inner.child.take(), port)
        };
        if child.is_some() {
            log::info!("stopping the managed rigctld");
        }
        self.inner.1.notify_all();
        if let Some(mut child) = child {
            let _ = child.kill();
            let _ = child.wait();
            if let Some(port) = port {
                leftover::forget(port);
            }
        }
    }

    /// Wait up to `wait` for the current start's first attempt to settle,
    /// then return the status.
    pub fn wait_settled(&self, wait: Duration) -> RigctldStatus {
        let deadline = Instant::now() + wait;
        let (lock, cvar) = &*self.inner;
        let mut inner = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while !inner.settled {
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
        log::warn!("managed rigctld failed: {error}");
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
        // A rigctld Fathom started earlier and did not get to stop (the app
        // or listener was killed): stop it, so these settings take effect.
        if let Some(pid) = leftover::find(port) {
            self.push_log(
                generation,
                format!("Stopping the rigctld Fathom left running earlier (pid {pid})."),
            );
            leftover::stop(pid);
            let deadline = Instant::now() + Duration::from_secs(3);
            while probe(&host, port) != Probe::Free && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(100));
            }
        }
        leftover::forget(port);
        match probe(&host, port) {
            Probe::Rigctld => {
                // Someone else's rigctld (or another NET rigctl server): use it.
                let answer = asked_again_if_dropped(|| ask_radio(&host, port));
                let model = asked_again_if_dropped(|| ask_model(&host, port).ok_or(())).ok();
                let warning = match model {
                    Some(model) if model != config.model => Some(format!(
                        "The rigctld already on {host}:{port} is set up for Hamlib model {model}, not {}. Fathom uses it as it is; stop it, or pick another listen port, to use these settings.",
                        config.model
                    )),
                    _ => None,
                };
                return self.settle(generation, |status| {
                    status.state = "external".into();
                    status.ours = false;
                    status.warning = warning;
                    match answer {
                        Ok(_) => {
                            status.radio_ok = true;
                            status.error = None;
                        }
                        Err(reply) => {
                            status.radio_ok = false;
                            status.error = Some(format!("The rigctld already on {host}:{port} answers, but its radio does not ({reply})."));
                        }
                    }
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
        let warning = [config.network_warning(), device_in_use(&config.device)]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        {
            let mut inner = self.lock();
            if inner.generation != generation {
                return;
            }
            inner.status.program = Some(program.display().to_string());
            inner.status.version.clone_from(&version);
            inner.status.warning = (!warning.is_empty()).then(|| warning.join(" "));
        }
        // Restarts in the current outage: 1, 2, 4 ... 30 s apart.
        let mut quick_restarts: u32 = 0;
        loop {
            if !self.current(generation) {
                return;
            }
            let ran = self.run_once(generation, &program, &args, &host, port, &config);
            if !self.current(generation) {
                return;
            }
            match ran {
                RunEnd::Fatal(err) => return self.fail(generation, err),
                RunEnd::Exited { healthy_for } => {
                    if healthy_for >= Duration::from_secs(60) {
                        quick_restarts = 0;
                    }
                }
            }
            let delay = restart_delay(quick_restarts);
            quick_restarts = quick_restarts.saturating_add(1);
            log::info!("restarting rigctld in {} s", delay.as_secs_f32());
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
        config: &RigctldConfig,
    ) -> RunEnd {
        let device = config.device.as_str();
        let mut cmd = command(program);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        leftover::end_with_parent(&mut cmd);
        let child = cmd.spawn();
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
        log::info!(
            "started {} {} (pid {pid})",
            program.display(),
            args.join(" ")
        );
        leftover::tie_to_this_process(&child);
        leftover::remember(port, pid, program);
        if let Some(stderr) = child.stderr.take() {
            let manager = self.clone();
            let _ = thread::Builder::new()
                .name("fathom-rigctld-log".into())
                .spawn(move || {
                    for line in BufReader::new(stderr).lines() {
                        let Ok(line) = line else { break };
                        let line = line.trim_end().to_string();
                        if !line.is_empty() {
                            log::info!(target: "rigctld", "{line}");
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
                log::warn!("rigctld (pid {pid}) exited: {reason}");
                let healthy_for = if listening {
                    started.elapsed()
                } else {
                    Duration::ZERO
                };
                if !listening && is_setup_error(&log) {
                    leftover::forget(port);
                    if is_unknown_model(&log.join("\n").to_ascii_lowercase()) {
                        return RunEnd::Fatal(format!(
                            "This Hamlib has no radio model {}. Pick the radio from the list.",
                            config.model
                        ));
                    }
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
                log::info!(
                    "rigctld listening on {host}:{port} after {} ms",
                    started.elapsed().as_millis()
                );
            }
            if listening && !checked_radio {
                checked_radio = true;
                let answer = ask_radio(host, port);
                match &answer {
                    Ok(hz) => log::info!("radio answers through rigctld: {hz:.0} Hz"),
                    Err(reply) => log::warn!("radio does not answer through rigctld: {reply}"),
                }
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
    is_unknown_model(&text)
        || has_any(
            &text,
            &[
                "rig_init failed",
                "unrecognized option",
                "invalid option",
                "unknown option",
                "set_conf",
                "address already in use",
                "only one usage of each socket address",
            ],
        )
}

/// "Unknown rig num 99999, or initialization error." (Hamlib 4.x), or
/// "unknown model" (older releases).
fn is_unknown_model(text: &str) -> bool {
    has_any(text, &["unknown rig num", "unknown model"])
}

/// Seconds before restart number `n` (from 0) of one outage: 1, 2, 4 ... 30.
fn restart_delay(n: u32) -> Duration {
    Duration::from_secs((1_u64 << n.min(5)).min(30))
}

/// The Hamlib model a running rigctld was started for (its `dump_caps` reply).
fn ask_model(host: &str, port: u16) -> Option<u32> {
    let addr = resolve(host, port)?;
    let mut stream = TcpStream::connect_timeout(&addr, crate::CONNECT_TIMEOUT).ok()?;
    stream.set_read_timeout(Some(crate::IO_TIMEOUT)).ok();
    stream.write_all(b"\\dump_caps\n").ok()?;
    let line = read_line(&mut stream)?;
    line.strip_prefix("Caps dump for model:")?
        .trim()
        .parse()
        .ok()
}

/// Another program that has `device` open (Linux, where serial ports are
/// not locked: two programs polling one radio garble each other).
fn device_in_use(device: &str) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let device = device.trim();
        if device.is_empty() || is_network_device(device) {
            return None;
        }
        let target = std::fs::canonicalize(device).ok()?;
        let me = std::process::id();
        for entry in std::fs::read_dir("/proc").ok()?.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse::<u32>().ok())
            else {
                continue;
            };
            if pid == me {
                continue;
            }
            let Ok(fds) = std::fs::read_dir(entry.path().join("fd")) else {
                continue;
            };
            let open = fds
                .flatten()
                .any(|fd| std::fs::read_link(fd.path()).is_ok_and(|link| link == target));
            if open {
                let name = std::fs::read_to_string(entry.path().join("comm"))
                    .map(|text| text.trim().to_string())
                    .unwrap_or_default();
                return Some(format!(
                    "{device} is also open in another program ({name}, pid {pid}). Two programs talking to one radio garble each other: close the other one, or share the radio through one rigctld."
                ));
            }
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = device;
        None
    }
}

fn probe_open(host: &str, port: u16) -> bool {
    resolve(host, port)
        .is_some_and(|addr| TcpStream::connect_timeout(&addr, crate::CONNECT_TIMEOUT).is_ok())
}

/// The rigctld Fathom started, noted on disk so that a later run can tell its
/// own leftover (after a crash or kill) from someone else's rigctld, plus the
/// OS ties that end the child with Fathom in the first place.
mod leftover {
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command};

    /// Per-user folder for the note (`FATHOM_STATE_DIR` overrides it).
    fn dir() -> Option<PathBuf> {
        if let Some(dir) = std::env::var_os("FATHOM_STATE_DIR") {
            return Some(PathBuf::from(dir));
        }
        let env = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
        if cfg!(windows) {
            return env("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("Fathom"));
        }
        if cfg!(target_os = "macos") {
            return env("HOME").map(|home| PathBuf::from(home).join("Library/Caches/Fathom"));
        }
        env("XDG_RUNTIME_DIR")
            .map(|dir| PathBuf::from(dir).join("fathom"))
            .or_else(|| env("HOME").map(|home| PathBuf::from(home).join(".local/state/fathom")))
    }

    fn file(port: u16) -> Option<PathBuf> {
        dir().map(|dir| dir.join(format!("rigctld-{port}.pid")))
    }

    /// Note that rigctld `pid` (program `program`) serves `port` for this
    /// Fathom process.
    pub fn remember(port: u16, pid: u32, program: &Path) {
        let Some(path) = file(port) else { return };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let owner = std::process::id();
        let _ = std::fs::write(path, format!("{pid}\n{}\n{owner}\n", program.display()));
    }

    pub fn forget(port: u16) {
        if let Some(path) = file(port) {
            let _ = std::fs::remove_file(path);
        }
    }

    /// The pid of a rigctld that a Fathom process no longer running started
    /// for `port`, if it still runs. One started by a Fathom that is still
    /// running (this one, or the app beside a listener) belongs to it.
    pub fn find(port: u16) -> Option<u32> {
        let text = std::fs::read_to_string(file(port)?).ok()?;
        let mut lines = text.lines();
        let pid: u32 = lines.next()?.trim().parse().ok()?;
        let owner: Option<u32> = lines.nth(1).and_then(|line| line.trim().parse().ok());
        if owner.is_some_and(|owner| owner == std::process::id() || is_running(owner)) {
            return None;
        }
        (pid != 0 && pid != std::process::id() && is_rigctld_for(pid, port)).then_some(pid)
    }

    #[cfg(unix)]
    fn is_running(pid: u32) -> bool {
        let Ok(pid) = i32::try_from(pid) else {
            return false;
        };
        // SAFETY: signal 0 only asks whether the process exists.
        unsafe { libc::kill(pid, 0) == 0 }
    }

    #[cfg(windows)]
    fn is_running(pid: u32) -> bool {
        use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Threading::{
            OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
        };
        // SAFETY: plain Win32 calls on a handle this function owns and closes.
        unsafe {
            let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if handle.is_null() {
                return false;
            }
            let running = WaitForSingleObject(handle, 0) == WAIT_TIMEOUT;
            CloseHandle(handle);
            running
        }
    }

    /// Process `pid` is a rigctld listening on `port` (by its command line
    /// where the OS shows it, else by its program name).
    #[cfg(target_os = "linux")]
    fn is_rigctld_for(pid: u32, port: u16) -> bool {
        let Ok(raw) = std::fs::read(format!("/proc/{pid}/cmdline")) else {
            return false;
        };
        let args: Vec<String> = raw
            .split(|byte| *byte == 0)
            .map(|arg| String::from_utf8_lossy(arg).into_owned())
            .collect();
        matches_rigctld(&args, port)
    }

    #[cfg(all(unix, not(target_os = "linux")))]
    fn is_rigctld_for(pid: u32, port: u16) -> bool {
        let Ok(out) = Command::new("ps")
            .args(["-p", &pid.to_string(), "-o", "command="])
            .output()
        else {
            return false;
        };
        let line = String::from_utf8_lossy(&out.stdout);
        let args: Vec<String> = line.split_whitespace().map(str::to_string).collect();
        matches_rigctld(&args, port)
    }

    #[cfg(windows)]
    fn is_rigctld_for(pid: u32, _port: u16) -> bool {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        // SAFETY: plain Win32 calls on a handle this function owns and closes.
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return false;
            }
            let mut buf = [0_u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) != 0;
            CloseHandle(handle);
            ok && super::is_rigctld(Path::new(&String::from_utf16_lossy(&buf[..len as usize])))
        }
    }

    #[cfg(unix)]
    fn matches_rigctld(args: &[String], port: u16) -> bool {
        let Some(program) = args.first() else {
            return false;
        };
        let port = port.to_string();
        super::is_rigctld(Path::new(program))
            && args
                .windows(2)
                .any(|pair| pair[0] == "-t" && pair[1] == port)
    }

    /// Stop a leftover rigctld of ours.
    pub fn stop(pid: u32) {
        #[cfg(unix)]
        {
            let Ok(pid) = i32::try_from(pid) else { return };
            // SAFETY: kill(2) with a pid checked to be our own leftover rigctld.
            unsafe {
                libc::kill(pid, libc::SIGTERM);
            }
            for _ in 0..20 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                // SAFETY: signal 0 only asks whether the process still exists.
                if unsafe { libc::kill(pid, 0) } != 0 {
                    return;
                }
            }
            // SAFETY: as above.
            unsafe {
                libc::kill(pid, libc::SIGKILL);
            }
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::Threading::{
                OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
                PROCESS_TERMINATE,
            };
            // SAFETY: plain Win32 calls on a handle this block owns and closes.
            unsafe {
                let handle = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid);
                if handle.is_null() {
                    return;
                }
                TerminateProcess(handle, 1);
                WaitForSingleObject(handle, 3000);
                CloseHandle(handle);
            }
        }
    }

    /// On Linux the child gets SIGTERM if the thread that started it (the
    /// supervisor, which lives as long as the child) dies with Fathom.
    pub fn end_with_parent(cmd: &mut Command) {
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::process::CommandExt;
            // SAFETY: prctl is async-signal-safe and touches only the child.
            unsafe {
                cmd.pre_exec(|| {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                    Ok(())
                });
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = cmd;
    }

    /// On Windows the child joins a job that closes, killing it, when
    /// Fathom's process ends for any reason.
    pub fn tie_to_this_process(child: &Child) {
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use std::sync::OnceLock;
            use windows_sys::Win32::System::JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
                SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            };
            static JOB: OnceLock<usize> = OnceLock::new();
            let job = *JOB.get_or_init(|| {
                // SAFETY: creates a job object that stays open for the life of
                // the process; the OS closes it (killing its members) at exit.
                unsafe {
                    let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                    if job.is_null() {
                        return 0;
                    }
                    let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                    SetInformationJobObject(
                        job,
                        JobObjectExtendedLimitInformation,
                        std::ptr::from_ref(&info).cast(),
                        std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                    );
                    job as usize
                }
            });
            if job != 0 {
                // SAFETY: both handles are valid for this call.
                unsafe {
                    AssignProcessToJobObject(job as _, child.as_raw_handle() as _);
                }
            }
        }
        #[cfg(not(windows))]
        let _ = child;
    }

    #[cfg(all(test, unix))]
    mod tests {
        use super::*;

        #[test]
        fn only_a_rigctld_on_the_same_port_is_ours() {
            let args = |text: &str| text.split(' ').map(str::to_string).collect::<Vec<_>>();
            assert!(matches_rigctld(
                &args("/usr/bin/rigctld -m 1 -T 127.0.0.1 -t 4570 -vv"),
                4570
            ));
            assert!(!matches_rigctld(
                &args("/usr/bin/rigctld -m 1 -T 127.0.0.1 -t 4571 -vv"),
                4570
            ));
            assert!(!matches_rigctld(&args("/usr/bin/sleep -t 4570"), 4570));
            assert!(!matches_rigctld(&[], 4570));
        }
    }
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
    fn serial_lines_follow_the_driver_unless_chosen() {
        let mut config = RigctldConfig {
            model: 1042,
            device: "/dev/ttyUSB0".into(),
            ..RigctldConfig::default()
        };
        let lines = |config: &RigctldConfig| {
            config
                .conf_pairs()
                .unwrap()
                .into_iter()
                .filter(|(name, _)| name == "dtr_state" || name == "rts_state")
                .collect::<Vec<_>>()
        };
        assert!(lines(&config).is_empty());
        assert!(!config.args().unwrap().join(" ").contains("_state"));
        for (chosen, passed) in [("on", "ON"), ("OFF", "OFF"), ("Unset", "Unset")] {
            config.dtr = chosen.into();
            config.rts = chosen.into();
            assert_eq!(
                lines(&config),
                [
                    ("dtr_state".to_string(), passed.to_string()),
                    ("rts_state".to_string(), passed.to_string())
                ]
            );
        }
        let dummy = RigctldConfig {
            model: 1,
            ..RigctldConfig::default()
        };
        assert!(dummy.conf_pairs().unwrap().is_empty());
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

    #[cfg(unix)]
    #[test]
    fn a_program_named_rigctld_must_be_hamlibs() {
        // Another program renamed to rigctld is refused by its --version.
        let dir = std::env::temp_dir().join(format!("fathom-not-rigctld-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("rigctld");
        std::fs::copy("/bin/echo", &fake).unwrap();
        let err = find_rigctld(&fake.display().to_string()).unwrap_err();
        assert!(err.contains("not Hamlib's rigctld"), "{err}");
        let _ = std::fs::remove_dir_all(dir);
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
        // Whole words and whole error numbers only.
        assert_eq!(
            explain_failure(&["radio error: frequency out of range".into()], "COM3"),
            None
        );
        assert_eq!(
            explain_failure(
                &["serial_open: Unable to open COM3 - error 22".into()],
                "COM3"
            ),
            None
        );
        assert_eq!(explain_failure(&["error 50".into()], "COM3"), None);
        assert!(explain_failure(&["io error".into()], "COM3").is_some());
    }

    #[test]
    fn unknown_models_are_setup_errors() {
        let hamlib_4_6 = vec![
            "Unknown rig num 99999, or initialization error.".to_string(),
            "Please check with --list option.".to_string(),
        ];
        assert!(is_setup_error(&hamlib_4_6));
        assert!(is_setup_error(&["rigctld: unknown model 99999".into()]));
        assert!(!is_setup_error(&[
            "rig_open: error = Communication timed out".into()
        ]));
    }

    #[test]
    fn restarts_back_off_from_the_first() {
        let delays: Vec<u64> = (0..8).map(|n| restart_delay(n).as_secs()).collect();
        assert_eq!(delays, [1, 2, 4, 8, 16, 30, 30, 30]);
    }

    #[test]
    fn rigctld_listens_on_this_computer_unless_shared() {
        let config = |listen: &str, share: bool| RigctldConfig {
            listen: listen.into(),
            share_on_network: share,
            ..RigctldConfig::default()
        };
        assert!(config("127.0.0.1:4532", false).listen_addr().is_ok());
        assert!(config("localhost:4532", false).listen_addr().is_ok());
        assert!(config("[::1]:4532", false).listen_addr().is_ok());
        let open = config("0.0.0.0:4590", false).listen_addr().unwrap_err();
        assert!(open.contains("anyone on the network"), "{open}");
        assert!(config("192.168.1.5:4590", false).args().is_err());
        let shared = config("0.0.0.0:4590", true);
        assert!(shared.listen_addr().is_ok());
        assert!(shared.network_warning().unwrap().contains("no password"));
        assert_eq!(config("127.0.0.1:4532", false).network_warning(), None);
    }

    #[test]
    fn only_hamlib_version_lines_count() {
        assert!(is_hamlib_version_line(
            "rigctld Hamlib 4.6.2 2025-01-01T00:00:00Z SHA=abc"
        ));
        assert!(is_hamlib_version_line(
            "rigctl Hamlib 4.5.5 Apr 05 11:43:08Z 2023"
        ));
        assert!(!is_hamlib_version_line("sleep (GNU coreutils) 9.4"));
        assert!(!is_hamlib_version_line("rigctld 1.0"));
    }

    #[test]
    fn rigctl_replies_are_recognised() {
        assert!(looks_like_rigctl_reply("14074000"));
        assert!(looks_like_rigctl_reply("RPRT -5"));
        assert!(!looks_like_rigctl_reply("HTTP/1.1 400 Bad Request"));
        assert!(!looks_like_rigctl_reply("SSH-2.0-OpenSSH_9.6"));
    }
}
