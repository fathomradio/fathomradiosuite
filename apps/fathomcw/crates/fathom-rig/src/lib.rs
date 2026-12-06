//! Radio control for Fathom.
//!
//! One receiver is a CAT port plus, separately, an audio device. Slice Master,
//! SmartSDR CAT, and AetherSDR all show up as one of these dialects. Nothing
//! here is tied to a single radio program.
//!
//! * `rigctld:host:port` — Hamlib NET rigctl. AetherSDR's Rigctld dialect, a
//!   local `rigctld`, and anything else that speaks that text protocol.
//! * `kenwood:host:port` — Kenwood TS-2000 `FA` / `MD` sentences. AetherSDR's
//!   TS-2000 dialect, SmartSDR CAT, and most loggers.
//! * `hamlib:MODEL@host:port` — the Hamlib library itself. Model `2036` is the
//!   Flex 6xxx definition Slice Master's TCP CAT listener and SmartSDR CAT are
//!   known to answer. Model `1` is Hamlib's dummy rig, used in tests.
//! * `hamlib:MODEL@/dev/ttyUSB0` — a serial rig, baud optional as
//!   `hamlib:3073@/dev/ttyUSB0,115200` (3073 is an IC-7300).
//! * `flrig:host:port` — flrig's XML-RPC server. The usual address is
//!   `flrig:127.0.0.1:12345`. Frequency and mode use the documented methods
//!   (`rig.get_vfo`, `rig.set_frequency`, `rig.get_mode`). The CW pitch offset
//!   is still applied by the decoder, the same way as for the other dialects.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

mod flrig;
mod hamlib_sys;
mod watch;

pub use watch::{CatSnapshot, CatWatch};

/// A CAT endpoint that is not specific to one SDR application.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RadioLink {
    Hamlib {
        model: u32,
        port: String,
        baud: u32,
    },
    Rigctld {
        host: String,
        port: u16,
    },
    Kenwood {
        host: String,
        port: u16,
    },
    /// Kenwood TS-2000 sentences on a serial port. `baud` is bits per second.
    KenwoodSerial {
        port: String,
        baud: u32,
    },
    /// flrig XML-RPC. `port` defaults to 12345 in the Radio panel.
    Flrig {
        host: String,
        port: u16,
    },
}

#[derive(Clone, Debug)]
pub struct RadioInfo {
    pub backend: String,
    pub detail: String,
}

pub struct Radio {
    kind: Kind,
    info: RadioInfo,
    link: RadioLink,
}

enum Kind {
    Hamlib(hamlib_sys::Rig),
    Stream { link: StreamLink, port: IoPort },
}

enum IoPort {
    Tcp(TcpStream),
    Serial(Box<dyn serialport::SerialPort>),
}

impl Read for IoPort {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Tcp(stream) => stream.read(buf),
            Self::Serial(port) => port.read(buf),
        }
    }
}

impl Write for IoPort {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Tcp(stream) => stream.write(buf),
            Self::Serial(port) => port.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Tcp(stream) => stream.flush(),
            Self::Serial(port) => port.flush(),
        }
    }
}

#[derive(Clone)]
enum StreamLink {
    Rigctld,
    Kenwood,
    Flrig,
}

#[derive(Clone, Copy, Debug)]
pub struct CatPreset {
    pub name: &'static str,
    pub detail: &'static str,
    pub example: &'static str,
    /// `rigctld`, `kenwood-tcp`, `kenwood-serial`, `hamlib`, or `flrig`.
    pub kind: &'static str,
}

/// Starting points for programs that already publish a CAT port per receiver.
#[must_use]
pub fn cat_presets() -> &'static [CatPreset] {
    &[
        CatPreset {
            name: "Hamlib NET rigctl",
            detail: "AetherSDR Rigctld, rigctld, and any other NET rigctl port",
            example: "rigctld:127.0.0.1:4532",
            kind: "rigctld",
        },
        CatPreset {
            name: "Flex 6xxx CAT",
            detail: "Slice Master TCP CAT and SmartSDR CAT, through Hamlib model 2036",
            example: "hamlib:2036@127.0.0.1:7809",
            kind: "hamlib",
        },
        CatPreset {
            name: "Kenwood TS-2000",
            detail: "TS-2000 sentences used by AetherSDR, SmartSDR CAT, and many loggers",
            example: "kenwood:127.0.0.1:5001",
            kind: "kenwood-tcp",
        },
        CatPreset {
            name: "Kenwood TS-2000 serial",
            detail: "The same TS-2000 sentences on a serial port. 9600 baud is the usual default.",
            example: "kenwood:/dev/ttyUSB0,9600",
            kind: "kenwood-serial",
        },
        CatPreset {
            name: "flrig",
            detail: "flrig's XML-RPC server. 127.0.0.1 port 12345 is flrig's default.",
            example: "flrig:127.0.0.1:12345",
            kind: "flrig",
        },
    ]
}

impl RadioLink {
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if let Some(rest) = text.strip_prefix("rigctld:") {
            let (host, port) = split_host_port(rest)?;
            return Ok(Self::Rigctld { host, port });
        }
        if let Some(rest) = text.strip_prefix("kenwood:") {
            if looks_like_serial(rest) {
                let (port, baud) = split_serial(rest)?;
                return Ok(Self::KenwoodSerial { port, baud });
            }
            let (host, port) = split_host_port(rest)?;
            return Ok(Self::Kenwood { host, port });
        }
        if let Some(rest) = text.strip_prefix("hamlib:") {
            let (model, dest) = rest.split_once('@').unwrap_or((rest, ""));
            let model: u32 = model
                .parse()
                .map_err(|_| format!("hamlib model id '{model}' is not a number"))?;
            if dest.is_empty() {
                return Ok(Self::Hamlib {
                    model,
                    port: String::new(),
                    baud: 0,
                });
            }
            if dest.contains(':') && !dest.starts_with('/') {
                return Ok(Self::Hamlib {
                    model,
                    port: dest.to_string(),
                    baud: 0,
                });
            }
            let (port, baud) = dest.split_once(',').unwrap_or((dest, "0"));
            let baud: u32 = baud
                .parse()
                .map_err(|_| format!("baud '{baud}' is not a number"))?;
            return Ok(Self::Hamlib {
                model,
                port: port.to_string(),
                baud,
            });
        }
        if let Some(rest) = text.strip_prefix("flrig:") {
            let (host, port) = split_host_port(rest)?;
            return Ok(Self::Flrig { host, port });
        }
        Err("CAT link must start with rigctld:, kenwood:, hamlib:, or flrig:".into())
    }
}

fn looks_like_serial(text: &str) -> bool {
    text.starts_with('/') || text.to_ascii_uppercase().starts_with("COM")
}

fn split_serial(text: &str) -> Result<(String, u32), String> {
    let (port, baud) = text.split_once(',').unwrap_or((text, "9600"));
    if port.is_empty() {
        return Err("missing serial port".into());
    }
    let baud: u32 = baud
        .parse()
        .map_err(|_| format!("baud '{baud}' is not a number"))?;
    Ok((port.to_string(), baud))
}

/// The link string this value parses back to.
#[must_use]
pub fn format_link(link: &RadioLink) -> String {
    match link {
        RadioLink::Rigctld { host, port } => format!("rigctld:{host}:{port}"),
        RadioLink::Kenwood { host, port } => format!("kenwood:{host}:{port}"),
        RadioLink::KenwoodSerial { port, baud } => format!("kenwood:{port},{baud}"),
        RadioLink::Flrig { host, port } => format!("flrig:{host}:{port}"),
        RadioLink::Hamlib { model, port, baud } => {
            if port.is_empty() {
                format!("hamlib:{model}")
            } else if *baud > 0 {
                format!("hamlib:{model}@{port},{baud}")
            } else {
                format!("hamlib:{model}@{port}")
            }
        }
    }
}

/// `FATHOM_CAT` wins when it is set. Otherwise the saved setting is used.
#[must_use]
pub fn choose_cat_link(env_value: Option<&str>, saved: Option<&str>) -> Option<String> {
    let env_value = env_value.map(str::trim).filter(|text| !text.is_empty());
    if let Some(env_value) = env_value {
        return Some(env_value.to_string());
    }
    saved
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

/// Read `cat = "..."` from a one-radio settings file.
#[must_use]
pub fn read_cat_setting(path: &std::path::Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != "cat" {
            continue;
        }
        let value = value.trim().trim_matches('"').trim();
        if value.is_empty() {
            return None;
        }
        return Some(value.to_string());
    }
    None
}

pub fn write_cat_setting(path: &std::path::Path, cat: Option<&str>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("{}: {err}", parent.display()))?;
        }
    }
    let value = cat.unwrap_or("").replace('"', "\\\"");
    std::fs::write(path, format!("cat = \"{value}\"\n"))
        .map_err(|err| format!("{}: {err}", path.display()))
}

/// Names the OS reports for serial devices. Empty when none are plugged in.
#[must_use]
pub fn serial_ports() -> Vec<String> {
    serialport::available_ports()
        .map(|ports| ports.into_iter().map(|port| port.port_name).collect())
        .unwrap_or_default()
}

/// A closed port on Windows retries SYNs for about two seconds. Stay well under that
/// so a down radio cannot stall a caller that still does its own connect.
pub const CONNECT_TIMEOUT: Duration = Duration::from_millis(300);
pub const IO_TIMEOUT: Duration = Duration::from_millis(400);

fn split_host_port(text: &str) -> Result<(String, u16), String> {
    let (host, port) = text.rsplit_once(':').ok_or("expected host:port")?;
    let port: u16 = port
        .parse()
        .map_err(|_| format!("port '{port}' is not a number"))?;
    if host.is_empty() {
        return Err("missing host".into());
    }
    Ok((host.to_string(), port))
}

impl Radio {
    pub fn open(link: RadioLink) -> Result<Self, String> {
        match link.clone() {
            RadioLink::Hamlib { model, port, baud } => {
                let rig = hamlib_sys::Rig::open(model, &port, baud)?;
                let info = RadioInfo {
                    backend: "hamlib".into(),
                    detail: rig.describe(),
                };
                Ok(Self {
                    kind: Kind::Hamlib(rig),
                    info,
                    link,
                })
            }
            RadioLink::Rigctld { host, port } => {
                Self::open_stream(link, StreamLink::Rigctld, host, port, "Hamlib NET rigctl")
            }
            RadioLink::Kenwood { host, port } => {
                Self::open_stream(link, StreamLink::Kenwood, host, port, "Kenwood TS-2000")
            }
            RadioLink::KenwoodSerial { port, baud } => Self::open_serial(link, port, baud),
            RadioLink::Flrig { host, port } => {
                let mut radio = Self::open_stream(link, StreamLink::Flrig, host, port, "flrig")?;
                if let Kind::Stream { port, .. } = &mut radio.kind {
                    if let Ok(info) = flrig::get_info(port) {
                        if !info.is_empty() {
                            radio.info.detail = format!("{} · {info}", radio.info.detail);
                        }
                    }
                }
                Ok(radio)
            }
        }
    }

    /// Drop the socket or Hamlib handle and open the same link again.
    pub fn reopen(&mut self) -> Result<(), String> {
        let link = self.link.clone();
        *self = Self::open(link)?;
        Ok(())
    }

    fn open_stream(
        link: RadioLink,
        stream_link: StreamLink,
        host: String,
        port: u16,
        backend: &str,
    ) -> Result<Self, String> {
        let addr = format!("{host}:{port}");
        let mut addrs = addr
            .to_socket_addrs()
            .map_err(|err| format!("{addr}: {err}"))?;
        let sockaddr = addrs
            .next()
            .ok_or_else(|| format!("could not resolve {addr}"))?;
        let stream = TcpStream::connect_timeout(&sockaddr, CONNECT_TIMEOUT)
            .map_err(|err| format!("connect {addr}: {err}"))?;
        stream.set_read_timeout(Some(IO_TIMEOUT)).ok();
        stream.set_write_timeout(Some(IO_TIMEOUT)).ok();
        Ok(Self {
            kind: Kind::Stream {
                link: stream_link,
                port: IoPort::Tcp(stream),
            },
            info: RadioInfo {
                backend: backend.into(),
                detail: addr,
            },
            link,
        })
    }

    fn open_serial(link: RadioLink, path: String, baud: u32) -> Result<Self, String> {
        let port = serialport::new(&path, baud)
            .timeout(Duration::from_secs(2))
            .open()
            .map_err(|err| format!("serial {path}: {err}"))?;
        Ok(Self {
            kind: Kind::Stream {
                link: StreamLink::Kenwood,
                port: IoPort::Serial(port),
            },
            info: RadioInfo {
                backend: "Kenwood TS-2000".into(),
                detail: format!("{path} at {baud} baud"),
            },
            link,
        })
    }

    fn retry_dead<T>(
        &mut self,
        once: impl Fn(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        match once(self) {
            Ok(value) => Ok(value),
            Err(err) if link_is_dead(&err) => {
                self.reopen()?;
                once(self)
            }
            Err(err) => Err(err),
        }
    }

    #[must_use]
    pub fn info(&self) -> &RadioInfo {
        &self.info
    }

    pub fn frequency_hz(&mut self) -> Result<f64, String> {
        self.retry_dead(Self::frequency_once)
    }

    fn frequency_once(&mut self) -> Result<f64, String> {
        match &mut self.kind {
            Kind::Hamlib(rig) => rig.frequency_hz(),
            Kind::Stream { link, port } => match link {
                StreamLink::Rigctld => {
                    let line = rigctld(port, "f\n", 1)?.remove(0);
                    line.parse::<f64>()
                        .map_err(|_| format!("rigctld answered '{line}' for the frequency"))
                }
                StreamLink::Kenwood => {
                    let line = command(port, "FA;")?;
                    parse_kenwood_freq(&line)
                }
                StreamLink::Flrig => flrig::get_vfo_hz(port),
            },
        }
    }

    pub fn set_frequency_hz(&mut self, hz: f64) -> Result<(), String> {
        let hz = hz.round();
        self.retry_dead(move |radio| radio.set_frequency_once(hz))
    }

    fn set_frequency_once(&mut self, hz: f64) -> Result<(), String> {
        match &mut self.kind {
            Kind::Hamlib(rig) => rig.set_frequency_hz(hz),
            Kind::Stream { link, port } => match link {
                StreamLink::Rigctld => {
                    let reply = rigctld(port, &format!("F {hz:.0}\n"), 1)?.remove(0);
                    if reply.contains("RPRT") && !reply.contains("RPRT 0") {
                        return Err(format!("rigctld refused the frequency: {reply}"));
                    }
                    Ok(())
                }
                StreamLink::Kenwood => kenwood_set_frequency(port, hz),
                StreamLink::Flrig => flrig::set_frequency_hz(port, hz),
            },
        }
    }

    pub fn mode(&mut self) -> Result<String, String> {
        self.retry_dead(Self::mode_once)
    }

    fn mode_once(&mut self) -> Result<String, String> {
        match &mut self.kind {
            Kind::Hamlib(rig) => rig.mode_name(),
            Kind::Stream { link, port } => match link {
                StreamLink::Rigctld => {
                    // The mode, then the passband on a second line. Some
                    // rigctld stand-ins send only the mode, so the passband
                    // gets a short wait and is then dropped either way.
                    let mode = rigctld_reply(port, "m\n", 1, true)?.remove(0);
                    if mode.starts_with("RPRT") {
                        return Err(format!("rigctld answered '{mode}' for the mode"));
                    }
                    Ok(mode)
                }
                StreamLink::Kenwood => {
                    let line = command(port, "MD;")?;
                    Ok(kenwood_mode_name(&line).to_string())
                }
                StreamLink::Flrig => flrig::get_mode(port),
            },
        }
    }

    pub fn set_cw(&mut self, passband_hz: i32) -> Result<(), String> {
        self.retry_dead(move |radio| radio.set_cw_once(passband_hz))
    }

    fn set_cw_once(&mut self, passband_hz: i32) -> Result<(), String> {
        match &mut self.kind {
            Kind::Hamlib(rig) => rig.set_cw(passband_hz),
            Kind::Stream { link, port } => match link {
                StreamLink::Rigctld => {
                    let reply = rigctld(port, &format!("M CW {passband_hz}\n"), 1)?.remove(0);
                    if reply.contains("RPRT") && !reply.contains("RPRT 0") {
                        return Err(reply);
                    }
                    Ok(())
                }
                StreamLink::Kenwood => {
                    let _ = command(port, "MD3;")?;
                    Ok(())
                }
                // The passband stays in the decoder's pitch offset, as it does
                // for a Kenwood `MD` sentence. flrig only receives the mode name.
                StreamLink::Flrig => flrig::set_mode(port, "CW"),
            },
        }
    }
}

/// A peer that hung up, or a socket that will not take another sentence.
#[must_use]
pub fn link_is_dead(err: &str) -> bool {
    let err = err.to_ascii_lowercase();
    [
        "connection closed",
        "broken pipe",
        "connection reset",
        "connection refused",
        "not connected",
        "timed out",
        "timeout",
        "os error 32",
        "os error 104",
        "os error 107",
    ]
    .iter()
    .any(|needle| err.contains(needle))
}

/// One rigctld exchange: `lines` reply lines, or a single `RPRT` error line.
///
/// Anything already waiting on the socket is a late answer to an earlier
/// command and is thrown away first; without that, a reply that missed its
/// timeout was read as the answer to the next question ("frequency 'CW'").
/// A command that gets no answer in time is an error the caller can retry
/// on a fresh connection, never an empty answer.
fn rigctld(stream: &mut IoPort, sentence: &str, lines: usize) -> Result<Vec<String>, String> {
    rigctld_reply(stream, sentence, lines, false)
}

/// `then_one_more`: after the answer, take one more line if it comes within
/// a moment (the passband after a mode), so it cannot answer the next command.
fn rigctld_reply(
    stream: &mut IoPort,
    sentence: &str,
    lines: usize,
    then_one_more: bool,
) -> Result<Vec<String>, String> {
    drain(stream);
    stream
        .write_all(sentence.as_bytes())
        .map_err(|err| err.to_string())?;
    stream.flush().ok();
    let mut pending = Vec::new();
    let mut out = Vec::new();
    let mut buf = [0_u8; 256];
    loop {
        while let Some(end) = pending.iter().position(|byte| *byte == b'\n') {
            let raw: Vec<u8> = pending.drain(..=end).collect();
            let line = String::from_utf8_lossy(&raw).trim().to_string();
            if line.is_empty() {
                continue;
            }
            let error = line.starts_with("RPRT");
            out.push(line);
            if out.len() >= lines || error {
                if then_one_more && !error && !pending.contains(&b'\n') {
                    skip_line(stream, Duration::from_millis(120));
                }
                return Ok(out);
            }
        }
        match stream.read(&mut buf) {
            Ok(0) => return Err("connection closed".into()),
            Ok(n) => pending.extend_from_slice(&buf[..n]),
            Err(err)
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || err.kind() == std::io::ErrorKind::TimedOut =>
            {
                return Err(format!("rigctld timed out after '{}'", sentence.trim()));
            }
            Err(err) => return Err(err.to_string()),
        }
        if pending.len() > 1024 {
            return Err("rigctld sent a reply too long to be an answer".into());
        }
    }
}

/// Waits up to `wait` for one more line and drops it.
fn skip_line(stream: &mut IoPort, wait: Duration) {
    stream.set_read_timeout(Some(wait));
    let mut buf = [0_u8; 64];
    if let Ok(n) = stream.read(&mut buf) {
        if n > 0 && !buf[..n].contains(&b'\n') {
            let _ = stream.read(&mut buf);
        }
    }
    stream.set_read_timeout(Some(IO_TIMEOUT));
}

/// Reads and drops whatever is already waiting.
fn drain(stream: &mut IoPort) {
    stream.set_read_timeout(Some(Duration::from_millis(1)));
    let mut buf = [0_u8; 256];
    for _ in 0..16 {
        match stream.read(&mut buf) {
            Ok(n) if n > 0 => {}
            _ => break,
        }
    }
    stream.set_read_timeout(Some(IO_TIMEOUT));
}

fn command(stream: &mut IoPort, sentence: &str) -> Result<String, String> {
    stream
        .write_all(sentence.as_bytes())
        .map_err(|err| err.to_string())?;
    stream.flush().ok();
    read_reply(stream)
}

/// Kenwood `FA` set often has no answer. Wait briefly, drop auto-info, then read `FA;` back.
fn kenwood_set_frequency(stream: &mut IoPort, hz: f64) -> Result<(), String> {
    let sentence = format!("FA{hz:011.0};");
    stream
        .write_all(sentence.as_bytes())
        .map_err(|err| err.to_string())?;
    stream.flush().ok();
    stream.set_read_timeout(Some(Duration::from_millis(80)));
    let _ = read_reply(stream);
    stream.set_read_timeout(Some(IO_TIMEOUT));
    let line = command(stream, "FA;")?;
    let got = parse_kenwood_freq(&line)?;
    if (got - hz).abs() > 2.0 {
        return Err(format!(
            "Kenwood read back {got:.0} Hz after setting {hz:.0}"
        ));
    }
    Ok(())
}

fn read_reply(stream: &mut IoPort) -> Result<String, String> {
    let mut pending = Vec::new();
    let mut buf = [0_u8; 256];
    loop {
        if let Some(text) = take_sentence(&mut pending) {
            if text.starts_with("AI") {
                continue;
            }
            return Ok(text);
        }
        match stream.read(&mut buf) {
            Ok(0) => return Err("connection closed".into()),
            Ok(n) => pending.extend_from_slice(&buf[..n]),
            Err(err)
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || err.kind() == std::io::ErrorKind::TimedOut =>
            {
                return Ok(String::from_utf8_lossy(&pending).trim().to_string());
            }
            Err(err) => return Err(err.to_string()),
        }
        if pending.len() > 512 {
            return Ok(String::from_utf8_lossy(&pending).trim().to_string());
        }
    }
}

/// Pull one `;` or newline sentence. `AI…` frames are auto-info and are not the answer.
fn take_sentence(pending: &mut Vec<u8>) -> Option<String> {
    let end = pending
        .iter()
        .position(|byte| *byte == b';' || *byte == b'\n')?;
    let raw: Vec<u8> = pending.drain(..=end).collect();
    let text = String::from_utf8_lossy(&raw).trim().to_string();
    if text.is_empty() {
        return take_sentence(pending);
    }
    Some(text)
}

impl IoPort {
    fn set_read_timeout(&mut self, timeout: Option<Duration>) {
        match self {
            Self::Tcp(stream) => {
                stream.set_read_timeout(timeout).ok();
            }
            Self::Serial(port) => {
                if let Some(timeout) = timeout {
                    port.set_timeout(timeout).ok();
                }
            }
        }
    }
}

fn parse_kenwood_freq(line: &str) -> Result<f64, String> {
    let digits: String = line.chars().filter(|ch| ch.is_ascii_digit()).collect();
    if digits.is_empty() {
        return Err(format!("Kenwood frequency '{line}'"));
    }
    digits
        .parse::<f64>()
        .map_err(|_| format!("Kenwood frequency '{line}'"))
}

fn kenwood_mode_name(line: &str) -> &'static str {
    match line.chars().find(|ch| ch.is_ascii_digit()) {
        Some('1') => "LSB",
        Some('2') => "USB",
        Some('3') => "CW",
        Some('4') => "FM",
        Some('5') => "AM",
        Some('7') => "CWR",
        _ => "UNKNOWN",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn parses_the_three_dialects() {
        assert!(matches!(
            RadioLink::parse("rigctld:127.0.0.1:4532").unwrap(),
            RadioLink::Rigctld { port: 4532, .. }
        ));
        assert!(matches!(
            RadioLink::parse("kenwood:127.0.0.1:5001").unwrap(),
            RadioLink::Kenwood { port: 5001, .. }
        ));
        match RadioLink::parse("hamlib:2036@127.0.0.1:7809").unwrap() {
            RadioLink::Hamlib { model, port, .. } => {
                assert_eq!(model, 2036);
                assert_eq!(port, "127.0.0.1:7809");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn rigctld_late_and_split_replies_do_not_shift_the_answers() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for (n, stream) in listener.incoming().enumerate() {
                let Ok(mut sock) = stream else { break };
                thread::spawn(move || {
                    let mut buf = [0_u8; 64];
                    let mut asked = 0;
                    loop {
                        let Ok(got) = sock.read(&mut buf) else { break };
                        if got == 0 {
                            break;
                        }
                        let line = String::from_utf8_lossy(&buf[..got]).to_string();
                        asked += 1;
                        if line.starts_with('m') {
                            // The passband line arrives in its own segment, late.
                            sock.write_all(b"CW\n").unwrap();
                            thread::sleep(Duration::from_millis(30));
                            sock.write_all(b"500\n").unwrap();
                        } else if line.starts_with('f') {
                            if n == 0 && asked == 2 {
                                // The first connection answers its second
                                // frequency question too late.
                                thread::sleep(IO_TIMEOUT + Duration::from_millis(150));
                            }
                            sock.write_all(b"7026000\n").unwrap();
                        } else {
                            sock.write_all(b"RPRT 0\n").unwrap();
                        }
                    }
                });
            }
        });
        let mut radio = Radio::open(RadioLink::Rigctld { host: "127.0.0.1".into(), port }).unwrap();
        assert_eq!(radio.mode().unwrap(), "CW");
        // The slow answer times out, the link is reopened, and the retry is
        // answered; the late line never becomes the next answer.
        assert_eq!(radio.frequency_hz().unwrap(), 7_026_000.0);
        assert_eq!(radio.mode().unwrap(), "CW");
        assert_eq!(radio.frequency_hz().unwrap(), 7_026_000.0);
        radio.set_frequency_hz(7_025_400.0).unwrap();
        assert_eq!(radio.mode().unwrap(), "CW");
    }

    #[test]
    fn dummy_rig_roundtrip_via_hamlib() {
        let mut radio = Radio::open(RadioLink::Hamlib {
            model: 1,
            port: String::new(),
            baud: 0,
        })
        .expect("hamlib dummy");
        radio.set_frequency_hz(14_025_000.0).unwrap();
        let hz = radio.frequency_hz().unwrap();
        assert!((hz - 14_025_000.0).abs() < 1.0, "{hz}");
        radio.set_cw(500).unwrap();
        assert_eq!(radio.mode().unwrap(), "CW");
        assert!(
            radio.info().detail.to_lowercase().contains("dummy")
                || radio.info().backend == "hamlib"
        );
    }

    #[test]
    fn rigctld_and_kenwood_roundtrip() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0_u8; 64];
            let n = sock.read(&mut buf).unwrap();
            let got = String::from_utf8_lossy(&buf[..n]);
            assert!(got.starts_with('f'), "{got}");
            sock.write_all(b"14025000\n").unwrap();
        });
        let mut radio = Radio::open(RadioLink::Rigctld {
            host: "127.0.0.1".into(),
            port,
        })
        .unwrap();
        assert!((radio.frequency_hz().unwrap() - 14_025_000.0).abs() < 1.0);

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0_u8; 64];
            let n = sock.read(&mut buf).unwrap();
            assert_eq!(&buf[..n], b"FA;");
            sock.write_all(b"FA00014025000;").unwrap();
        });
        let mut radio = Radio::open(RadioLink::Kenwood {
            host: "127.0.0.1".into(),
            port,
        })
        .unwrap();
        assert!((radio.frequency_hz().unwrap() - 14_025_000.0).abs() < 1.0);
        assert_eq!(kenwood_mode_name("MD3;"), "CW");
    }

    #[test]
    fn a_closed_rigctld_is_detected_and_reopened() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0_u8; 64];
            let _ = sock.read(&mut buf).unwrap();
            sock.write_all(b"14025000\n").unwrap();
            drop(sock);
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0_u8; 64];
            let n = sock.read(&mut buf).unwrap();
            assert!(
                buf[..n].starts_with(b"f"),
                "{}",
                String::from_utf8_lossy(&buf[..n])
            );
            sock.write_all(b"7000000\n").unwrap();
        });
        let mut radio = Radio::open(RadioLink::Rigctld {
            host: "127.0.0.1".into(),
            port,
        })
        .unwrap();
        let first = radio.frequency_hz().unwrap();
        assert!((first - 14_025_000.0).abs() < 1.0, "{first}");
        let second = radio.frequency_hz().unwrap();
        assert!(
            (second - 7_000_000.0).abs() < 1.0,
            "reopen should read the second rigctld, got {second}"
        );
    }

    #[test]
    fn opening_a_missing_rig_is_an_error() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let err = match Radio::open(RadioLink::Rigctld {
            host: "127.0.0.1".into(),
            port,
        }) {
            Ok(_) => panic!("a closed port must not open"),
            Err(err) => err,
        };
        assert!(link_is_dead(&err), "{err}");
    }

    #[test]
    fn kenwood_serial_and_tcp_parse_apart() {
        match RadioLink::parse("kenwood:/dev/ttyUSB0,115200").unwrap() {
            RadioLink::KenwoodSerial { port, baud } => {
                assert_eq!(port, "/dev/ttyUSB0");
                assert_eq!(baud, 115200);
            }
            other => panic!("{other:?}"),
        }
        match RadioLink::parse("kenwood:COM3,9600").unwrap() {
            RadioLink::KenwoodSerial { port, baud } => {
                assert_eq!(port, "COM3");
                assert_eq!(baud, 9600);
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            RadioLink::parse("kenwood:127.0.0.1:5001").unwrap(),
            RadioLink::Kenwood { port: 5001, .. }
        ));
        assert_eq!(
            format_link(&RadioLink::parse("hamlib:2036@127.0.0.1:7809").unwrap()),
            "hamlib:2036@127.0.0.1:7809"
        );
        assert_eq!(
            format_link(&RadioLink::parse("flrig:127.0.0.1:12345").unwrap()),
            "flrig:127.0.0.1:12345"
        );
    }

    #[test]
    fn flrig_reads_and_sets_frequency_and_mode() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            sock.set_read_timeout(Some(Duration::from_secs(2))).ok();
            let mut hz = 14_025_000.0;
            for _ in 0..5 {
                let request = read_http(&mut sock);
                let answer = if request.contains("rig.get_info") {
                    xml_string("Yaesu FT-891")
                } else if request.contains("rig.get_vfo") {
                    xml_string(&format!("{hz:.0}"))
                } else if request.contains("rig.get_mode") {
                    xml_string("CW")
                } else if request.contains("rig.set_frequency") {
                    let start = request.find("<double>").expect("double") + "<double>".len();
                    let end = request[start..].find("</double>").unwrap() + start;
                    hz = request[start..end].parse().unwrap();
                    xml_double(hz)
                } else {
                    panic!("unexpected {request}");
                };
                write_http(&mut sock, &answer);
            }
        });
        let mut radio = Radio::open(RadioLink::Flrig {
            host: "127.0.0.1".into(),
            port,
        })
        .unwrap();
        assert!(
            radio.info().detail.contains("FT-891"),
            "{}",
            radio.info().detail
        );
        assert!((radio.frequency_hz().unwrap() - 14_025_000.0).abs() < 1.0);
        radio.set_frequency_hz(7_000_000.0).unwrap();
        assert!((radio.frequency_hz().unwrap() - 7_000_000.0).abs() < 1.0);
        assert_eq!(radio.mode().unwrap(), "CW");
    }

    #[test]
    fn flrig_reconnects_after_the_socket_drops() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for hz in ["14025000", "7000000"] {
                let (mut sock, _) = listener.accept().unwrap();
                sock.set_read_timeout(Some(Duration::from_secs(2))).ok();
                let info = read_http(&mut sock);
                assert!(info.contains("rig.get_info"), "{info}");
                write_http(&mut sock, &xml_string("test"));
                let freq = read_http(&mut sock);
                assert!(freq.contains("rig.get_vfo"), "{freq}");
                write_http(&mut sock, &xml_string(hz));
                drop(sock);
            }
        });
        let mut radio = Radio::open(RadioLink::Flrig {
            host: "127.0.0.1".into(),
            port,
        })
        .unwrap();
        assert!((radio.frequency_hz().unwrap() - 14_025_000.0).abs() < 1.0);
        assert!((radio.frequency_hz().unwrap() - 7_000_000.0).abs() < 1.0);
    }

    #[test]
    fn the_env_link_overrides_the_saved_one() {
        assert_eq!(
            choose_cat_link(Some("rigctld:127.0.0.1:4532"), Some("kenwood:127.0.0.1:1")),
            Some("rigctld:127.0.0.1:4532".into())
        );
        assert_eq!(
            choose_cat_link(Some("  "), Some("kenwood:127.0.0.1:1")),
            Some("kenwood:127.0.0.1:1".into())
        );
        assert_eq!(choose_cat_link(None, Some("")), None);
    }

    #[test]
    fn a_cat_setting_roundtrips() {
        let path = std::env::temp_dir().join(format!("fathom-cat-{}.toml", std::process::id()));
        write_cat_setting(&path, Some("hamlib:2036@127.0.0.1:7809")).unwrap();
        assert_eq!(
            read_cat_setting(&path).as_deref(),
            Some("hamlib:2036@127.0.0.1:7809")
        );
        write_cat_setting(&path, None).unwrap();
        assert_eq!(read_cat_setting(&path), None);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn kenwood_set_does_not_wait_out_a_silent_fa_and_skips_auto_info() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            sock.set_read_timeout(Some(Duration::from_secs(2))).ok();
            let mut got = Vec::new();
            let mut buf = [0_u8; 64];
            let start = std::time::Instant::now();
            while start.elapsed() < Duration::from_secs(2)
                && !String::from_utf8_lossy(&got).contains("FA;")
            {
                match sock.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => got.extend_from_slice(&buf[..n]),
                    Err(_) => break,
                }
            }
            let text = String::from_utf8_lossy(&got);
            assert!(text.contains("FA00014025000"), "{text}");
            assert!(text.contains("FA;"), "{text}");
            sock.write_all(b"AI2;FA00014025000;").unwrap();
        });
        let started = std::time::Instant::now();
        let mut radio = Radio::open(RadioLink::Kenwood {
            host: "127.0.0.1".into(),
            port,
        })
        .unwrap();
        radio.set_frequency_hz(14_025_000.0).unwrap();
        assert!(
            started.elapsed() < Duration::from_millis(1500),
            "FA set blocked for {:?}",
            started.elapsed()
        );
    }

    fn xml_string(text: &str) -> String {
        format!("<methodResponse><params><param><value><string>{text}</string></value></param></params></methodResponse>")
    }

    fn xml_double(hz: f64) -> String {
        format!("<methodResponse><params><param><value><double>{hz:.0}</double></value></param></params></methodResponse>")
    }

    fn write_http(sock: &mut std::net::TcpStream, body: &str) {
        let message = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{body}",
            body.len()
        );
        sock.write_all(message.as_bytes()).unwrap();
    }

    fn read_http(sock: &mut std::net::TcpStream) -> String {
        let mut buf = Vec::new();
        let mut tmp = [0_u8; 2048];
        loop {
            if let Some(body) = http_body(&buf) {
                return body;
            }
            match sock.read(&mut tmp) {
                Ok(0) => panic!("mock flrig closed before the request finished"),
                Ok(n) => buf.extend_from_slice(&tmp[..n]),
                Err(err) => panic!("mock flrig read: {err}"),
            }
        }
    }

    fn http_body(buf: &[u8]) -> Option<String> {
        let header_end = buf.windows(4).position(|window| window == b"\r\n\r\n")?;
        let headers = std::str::from_utf8(&buf[..header_end]).ok()?;
        let length = headers.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            if name.eq_ignore_ascii_case("content-length") {
                value.trim().parse::<usize>().ok()
            } else {
                None
            }
        })?;
        let body_at = header_end + 4;
        if buf.len() < body_at + length {
            return None;
        }
        Some(String::from_utf8_lossy(&buf[body_at..body_at + length]).into_owned())
    }
}
