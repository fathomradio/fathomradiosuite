//! Radio control for Fathom.
//!
//! One receiver is a CAT port plus, separately, an audio device. Most SDR
//! control programs and radios publish a CAT port in one of these dialects.
//! Nothing here is tied to a single radio program.
//!
//! * `rigctld:host:port` — Hamlib NET rigctl: a local `rigctld`, and anything
//!   else that speaks that text protocol.
//! * `kenwood:host:port` — Kenwood TS-2000 `FA` / `MD` sentences, which many
//!   SDR programs and loggers emulate.
//! * `hamlib:MODEL@host:port` — the Hamlib library itself. Model `2036` is the
//!   Flex 6xxx definition, for TCP CAT ports that emulate that radio. Model
//!   `1` is Hamlib's dummy rig, used in tests.
//! * `hamlib:MODEL@/dev/ttyUSB0` — a serial rig, baud optional as
//!   `hamlib:3073@/dev/ttyUSB0,115200` (3073 is an IC-7300).
//! * `flrig:host:port` — flrig's XML-RPC server. The usual address is
//!   `flrig:127.0.0.1:12345`. Frequency and mode use the documented methods
//!   (`rig.get_vfo`, `rig.set_frequency`, `rig.get_mode`). The CW pitch offset
//!   is still applied by the decoder, the same way as for the other dialects.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

mod hamlib_sys;
pub mod qsy;
pub mod rigctld;
mod watch;

// flrig speaks the suite's XML-RPC CAT dialect.
use fathom_rig::xmlrpc as flrig;

pub use qsy::{qsy_radio, QsyDone, QsyRadio, BAND_MEMORY_SETTLE};
pub use rigctld::{RigModel, RigctldConfig, RigctldManager, RigctldStatus};
pub use watch::{CatSnapshot, CatWatch};

/// The radio models the linked Hamlib library supports.
#[must_use]
pub fn hamlib_models() -> Vec<RigModel> {
    hamlib_sys::library_models()
}

/// The radio list for the model picker, and where it came from: the
/// rigctld program that would be started (so the list matches what it can
/// run), or the linked library when no rigctld is found.
#[must_use]
pub fn radio_models(rigctld_path: &str) -> (Vec<RigModel>, String) {
    // Why a program the operator named was not used, so the fallback is not silent.
    let skipped = match rigctld::find_rigctld(rigctld_path) {
        Ok(program) => match rigctld::list_models(&program) {
            Ok(models) => return (models, program.display().to_string()),
            Err(err) => Some(err),
        },
        Err(err) if !rigctld_path.trim().is_empty() => Some(err),
        Err(_) => None,
    };
    let source = match skipped {
        Some(reason) => format!("Hamlib library ({reason})"),
        None => "Hamlib library".into(),
    };
    (hamlib_models(), source)
}

/// Rows of `models` matching every word of `query` (maker, model or number),
/// ignoring case and punctuation, so "ic7300" finds "IC-7300".
#[must_use]
pub fn search_models<'a>(models: &'a [RigModel], query: &str) -> Vec<&'a RigModel> {
    fn flat(text: &str) -> String {
        text.chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|ch| ch.to_ascii_lowercase())
            .collect()
    }
    let words: Vec<String> = query
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect();
    models
        .iter()
        .filter(|row| {
            let hay = format!("{} {} {}", row.maker, row.model, row.id).to_ascii_lowercase();
            let bare = flat(&hay);
            let id = row.id.to_string();
            words.iter().all(|word| {
                id == *word || hay.contains(word.as_str()) || {
                    let word = flat(word);
                    !word.is_empty() && bare.contains(&word)
                }
            })
        })
        .collect()
}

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
    /// `carry` holds bytes of a Kenwood sentence that had not finished
    /// arriving when the last answer was found, so the next read does not
    /// start in the middle of one.
    Stream {
        link: StreamLink,
        port: IoPort,
        carry: Vec<u8>,
    },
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
            name: "rigctld (Hamlib network)",
            detail: "rigctld, and any other NET rigctl port",
            example: "rigctld:127.0.0.1:4532",
            kind: "rigctld",
        },
        CatPreset {
            name: "Flex 6xxx CAT",
            detail: "TCP CAT ports that emulate a Flex 6xxx, through Hamlib model 2036",
            example: "hamlib:2036@127.0.0.1:7809",
            kind: "hamlib",
        },
        CatPreset {
            name: "Kenwood TS-2000",
            detail: "TS-2000 sentences, emulated by many SDR programs and loggers",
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
/// A busy radio, a USB hub, or rigctld in front of a slow serial port can
/// take most of a second to answer. 400 ms dropped the link on every slow
/// reply; a dead link is still found by the next poll.
pub const IO_TIMEOUT: Duration = Duration::from_millis(1500);

/// How long to wait before the next CAT attempt, `outage` into an outage.
/// A radio that was switched off, or a USB hub or rigctld that dropped out,
/// usually comes back within seconds, so for the first minute it tries every
/// second (a refused connect costs at most [`CONNECT_TIMEOUT`]); then it backs
/// off, doubling each half minute, to 30 s.
///
/// This goes by time, not by count: one outage second can fail twice (a read
/// and then a connect), and counting attempts would reach the long waits
/// after only a few seconds.
#[must_use]
pub fn retry_delay(outage: Duration) -> Duration {
    const QUICK: Duration = Duration::from_secs(60);
    if outage < QUICK {
        return Duration::from_secs(1);
    }
    let steps = ((outage - QUICK).as_secs() / 30).min(5) as u32;
    Duration::from_secs((2_u64 << steps).min(30))
}

/// When the current CAT outage began, for [`retry_delay`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Outage(Option<std::time::Instant>);

impl Outage {
    /// Back on the air: the next failure starts a new outage.
    pub fn clear(&mut self) {
        self.0 = None;
    }

    /// One more failed attempt; returns how long to wait before the next.
    pub fn fail(&mut self) -> Duration {
        let start = *self.0.get_or_insert_with(std::time::Instant::now);
        retry_delay(start.elapsed())
    }

    /// The wait if it failed now, without counting an attempt.
    #[must_use]
    pub fn delay(&self) -> Duration {
        retry_delay(self.0.map_or(Duration::ZERO, |start| start.elapsed()))
    }
}

/// A TCP port from text: 1 to 65535. A number out of range says so rather
/// than "not a number".
pub fn parse_port(text: &str) -> Result<u16, String> {
    let text = text.trim();
    if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        return match text.parse::<u32>() {
            Ok(port @ 1..=65535) => Ok(port as u16),
            _ => Err(format!("Port must be 1-65535, not {text}")),
        };
    }
    Err(format!("port '{text}' is not a number"))
}

fn split_host_port(text: &str) -> Result<(String, u16), String> {
    let (host, port) = text.rsplit_once(':').ok_or("expected host:port")?;
    let port = parse_port(port)?;
    if host.is_empty() {
        return Err("missing host".into());
    }
    Ok((host.to_string(), port))
}

/// One spelling per mode across Hamlib, rigctld, Kenwood and flrig. Names
/// Hamlib already uses are kept; anything else is passed through upper-cased.
#[must_use]
pub fn mode_name(raw: &str) -> String {
    let mode = raw.trim().to_ascii_uppercase();
    let same = match mode.as_str() {
        "" => "UNKNOWN",
        "CWU" | "CW-U" => "CW",
        "CW-R" | "CW_R" | "CWL" | "CW-L" => "CWR",
        "RTTY-R" | "RTTY_R" => "RTTYR",
        "PKT-USB" | "USB-D" | "USBD" | "USB-DATA" | "DATA-U" | "DATA-USB" | "DIGU" => "PKTUSB",
        "PKT-LSB" | "LSB-D" | "LSBD" | "LSB-DATA" | "DATA-L" | "DATA-LSB" | "DIGL" => "PKTLSB",
        other => return other.to_string(),
    };
    same.to_string()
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
            RadioLink::Rigctld { host, port } => Self::open_stream(
                link,
                StreamLink::Rigctld,
                host,
                port,
                "rigctld (Hamlib network)",
            ),
            RadioLink::Kenwood { host, port } => {
                let mut radio =
                    Self::open_stream(link, StreamLink::Kenwood, host, port, "Kenwood TS-2000")?;
                radio.kenwood_auto_info_off();
                Ok(radio)
            }
            RadioLink::KenwoodSerial { port, baud } => {
                let mut radio = Self::open_serial(link, port, baud)?;
                radio.kenwood_auto_info_off();
                Ok(radio)
            }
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
        if let RadioLink::Flrig { host, port } = link.clone() {
            // Not `open`: its `rig.get_info` would spend the new socket of a
            // server that closes after every reply (HTTP/1.0 style), and the
            // call being retried would find it closed again.
            let info = self.info.clone();
            *self = Self::open_stream(link, StreamLink::Flrig, host, port, "flrig")?;
            self.info = info;
            return Ok(());
        }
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
                carry: Vec::new(),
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
                carry: Vec::new(),
            },
            info: RadioInfo {
                backend: "Kenwood TS-2000".into(),
                detail: format!("{path} at {baud} baud"),
            },
            link,
        })
    }

    /// A Kenwood radio with auto-information on (`AI1`/`AI2`, often turned on
    /// by another program sharing the port) sends `IF`, `FA`, and `MD`
    /// sentences on its own. Ask it to stop; replies are matched by their
    /// prefix anyway, so a radio that ignores this still reads correctly.
    fn kenwood_auto_info_off(&mut self) {
        if let Kind::Stream { port, .. } = &mut self.kind {
            let _ = port.write_all(b"AI0;");
            let _ = port.flush();
        }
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

    /// The dial in Hz. A reading outside [`plausible_dial_hz`] is an error,
    /// never a dial: spots computed from it would be junk to every logger.
    pub fn frequency_hz(&mut self) -> Result<f64, String> {
        let hz = self.retry_dead(Self::frequency_once)?;
        if !plausible_dial_hz(hz) {
            return Err(format!(
                "radio reported an impossible dial ({hz} Hz); not using it"
            ));
        }
        Ok(hz)
    }

    fn frequency_once(&mut self) -> Result<f64, String> {
        match &mut self.kind {
            Kind::Hamlib(rig) => rig.frequency_hz(),
            Kind::Stream { link, port, carry } => match link {
                StreamLink::Rigctld => {
                    let line = rigctld(port, "f\n", 1)?.remove(0);
                    line.parse::<f64>()
                        .map_err(|_| format!("rigctld answered '{line}' for the frequency"))
                }
                StreamLink::Kenwood => {
                    let line = kenwood_query(port, carry, "FA;", "FA")?;
                    parse_kenwood_freq(&line)
                }
                StreamLink::Flrig => flrig::get_vfo_hz(port),
            },
        }
    }

    pub fn set_frequency_hz(&mut self, hz: f64) -> Result<(), String> {
        let hz = hz.round();
        if !plausible_dial_hz(hz) {
            return Err(format!("{hz} Hz is not a dial a radio can be on"));
        }
        self.retry_dead(move |radio| radio.set_frequency_once(hz))
    }

    fn set_frequency_once(&mut self, hz: f64) -> Result<(), String> {
        match &mut self.kind {
            Kind::Hamlib(rig) => rig.set_frequency_hz(hz),
            Kind::Stream { link, port, carry } => match link {
                StreamLink::Rigctld => {
                    let reply = rigctld(port, &format!("F {hz:.0}\n"), 1)?.remove(0);
                    if reply.contains("RPRT") && !reply.contains("RPRT 0") {
                        return Err(format!("rigctld refused the frequency: {reply}"));
                    }
                    Ok(())
                }
                StreamLink::Kenwood => kenwood_set_frequency(port, carry, hz),
                StreamLink::Flrig => flrig::set_frequency_hz(port, hz),
            },
        }
    }

    /// The radio's mode, spelled one way whatever the backend: `CWR` for
    /// flrig's `CW-R`, `PKTUSB` for `USB-D` or `DATA-U`, `UNKNOWN` for an
    /// empty name (Hamlib's Flex backend for a mode it has no name for).
    pub fn mode(&mut self) -> Result<String, String> {
        self.retry_dead(Self::mode_once).map(|raw| mode_name(&raw))
    }

    fn mode_once(&mut self) -> Result<String, String> {
        match &mut self.kind {
            Kind::Hamlib(rig) => rig.mode_name(),
            Kind::Stream { link, port, carry } => match link {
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
                    let line = kenwood_query(port, carry, "MD;", "MD")?;
                    Ok(kenwood_mode_name(&line).to_string())
                }
                StreamLink::Flrig => flrig::get_mode(port),
            },
        }
    }

    /// The radio's CW pitch (sidetone) in hertz. `Ok(None)` when the link
    /// has no way to ask: Kenwood sentences and flrig differ per radio.
    /// A reading outside 200 to 1200 Hz is treated as no answer.
    pub fn cw_pitch_hz(&mut self) -> Result<Option<f64>, String> {
        let pitch = match &mut self.kind {
            Kind::Hamlib(rig) => rig.cw_pitch_hz().ok(),
            Kind::Stream { link, port, .. } => match link {
                StreamLink::Rigctld => {
                    let line = rigctld(port, "l CWPITCH\n", 1)?.remove(0);
                    parse_cw_pitch(&line)
                }
                StreamLink::Kenwood | StreamLink::Flrig => None,
            },
        };
        Ok(pitch.filter(|hz| (200.0..=1200.0).contains(hz)))
    }

    pub fn set_cw(&mut self, passband_hz: i32) -> Result<(), String> {
        self.retry_dead(move |radio| radio.set_cw_once(passband_hz))
    }

    fn set_cw_once(&mut self, passband_hz: i32) -> Result<(), String> {
        match &mut self.kind {
            Kind::Hamlib(rig) => rig.set_cw(passband_hz),
            Kind::Stream { link, port, carry } => match link {
                StreamLink::Rigctld => {
                    let reply = rigctld(port, &format!("M CW {passband_hz}\n"), 1)?.remove(0);
                    if reply.contains("RPRT") && !reply.contains("RPRT 0") {
                        return Err(reply);
                    }
                    Ok(())
                }
                StreamLink::Kenwood => {
                    // A set has no answer; read the mode back so a reply
                    // cannot be left over for the next question.
                    write_sentence(port, "MD3;")?;
                    let line = kenwood_query(port, carry, "MD;", "MD")?;
                    match kenwood_mode_name(&line) {
                        "CW" => Ok(()),
                        other => Err(format!("Kenwood stayed in {other} after MD3")),
                    }
                }
                // The passband stays in the decoder's pitch offset, as it does
                // for a Kenwood `MD` sentence. flrig only receives the mode name.
                StreamLink::Flrig => flrig::set_mode(port, "CW"),
            },
        }
    }
}

/// rigctld's answer to `l CWPITCH`: a number, or `RPRT -n` when the
/// radio's backend has no such level.
fn parse_cw_pitch(line: &str) -> Option<f64> {
    let line = line.trim();
    if line.starts_with("RPRT") {
        return None;
    }
    line.parse::<f64>().ok().filter(|hz| hz.is_finite())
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
        "(os error 10053)", // WSAECONNABORTED
        "(os error 10054)", // WSAECONNRESET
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

fn write_sentence(stream: &mut IoPort, sentence: &str) -> Result<(), String> {
    stream
        .write_all(sentence.as_bytes())
        .map_err(|err| err.to_string())?;
    stream.flush().ok();
    Ok(())
}

/// Sends `sentence` and returns the first answer that starts with `want`
/// (`FA`, `MD`). Everything else on the line is skipped: `IF` and `AI`
/// auto-information, `FB`, echoes. A partial sentence stays in `carry` for
/// the next call. No answer in time is an error, never a guess.
fn kenwood_query(
    stream: &mut IoPort,
    carry: &mut Vec<u8>,
    sentence: &str,
    want: &str,
) -> Result<String, String> {
    // Sentences that already finished arriving answer something earlier.
    // Keep only a trailing fragment, which is the start of a newer one.
    kenwood_drain(stream, carry);
    write_sentence(stream, sentence)?;
    let mut buf = [0_u8; 256];
    let mut skipped = 0;
    loop {
        while let Some(text) = take_sentence(carry) {
            if text == "?" {
                return Err(format!("Kenwood answered '?' to {sentence}"));
            }
            if let Some(rest) = text.strip_prefix(want) {
                if !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
                    return Ok(text);
                }
            }
            skipped += 1;
            if skipped > 64 {
                return Err(format!("Kenwood sent no {want} answer to {sentence}"));
            }
        }
        match stream.read(&mut buf) {
            Ok(0) => return Err("connection closed".into()),
            Ok(n) => carry.extend_from_slice(&buf[..n]),
            Err(err)
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || err.kind() == std::io::ErrorKind::TimedOut =>
            {
                return Err(format!("Kenwood timed out after '{sentence}'"));
            }
            Err(err) => return Err(err.to_string()),
        }
        if carry.len() > 4096 {
            carry.clear();
            return Err(format!("Kenwood sent no {want} answer to {sentence}"));
        }
    }
}

/// Reads what is already waiting into `carry`, then drops every finished
/// sentence and keeps only the unfinished tail.
fn kenwood_drain(stream: &mut IoPort, carry: &mut Vec<u8>) {
    stream.set_read_timeout(Some(Duration::from_millis(1)));
    let mut buf = [0_u8; 256];
    for _ in 0..16 {
        match stream.read(&mut buf) {
            Ok(n) if n > 0 => carry.extend_from_slice(&buf[..n]),
            _ => break,
        }
    }
    stream.set_read_timeout(Some(IO_TIMEOUT));
    if let Some(end) = carry
        .iter()
        .rposition(|byte| *byte == b';' || *byte == b'\n')
    {
        carry.drain(..=end);
    }
}

/// Kenwood `FA` set often has no answer. Read the dial back with `FA;`.
fn kenwood_set_frequency(stream: &mut IoPort, carry: &mut Vec<u8>, hz: f64) -> Result<(), String> {
    write_sentence(stream, &format!("FA{hz:011.0};"))?;
    let line = kenwood_query(stream, carry, "FA;", "FA")?;
    let got = parse_kenwood_freq(&line)?;
    if (got - hz).abs() > 2.0 {
        return Err(format!(
            "Kenwood read back {got:.0} Hz after setting {hz:.0}"
        ));
    }
    Ok(())
}

/// Pull one `;` or newline sentence.
fn take_sentence(pending: &mut Vec<u8>) -> Option<String> {
    loop {
        let end = pending
            .iter()
            .position(|byte| *byte == b';' || *byte == b'\n')?;
        let raw: Vec<u8> = pending.drain(..=end).collect();
        let text = String::from_utf8_lossy(&raw)
            .trim_matches(|ch: char| ch == ';' || ch.is_whitespace())
            .to_string();
        if !text.is_empty() {
            return Some(text);
        }
    }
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

/// Lowest and highest dial Fathom will believe: below the 2200 m band
/// and above 23 cm a reading is a garbled reply, not a radio.
pub const DIAL_MIN_HZ: f64 = 30_000.0;
pub const DIAL_MAX_HZ: f64 = 1_500_000_000.0;

/// True for a dial a receiver can actually be on.
#[must_use]
pub fn plausible_dial_hz(hz: f64) -> bool {
    hz.is_finite() && (DIAL_MIN_HZ..=DIAL_MAX_HZ).contains(&hz)
}

/// `FA00007026000` (11 digits after the prefix, as the TS-2000 sends) or
/// an `IF` sentence, whose dial is the 11 digits after `IF`.
fn parse_kenwood_freq(line: &str) -> Result<f64, String> {
    let bad = || format!("Kenwood frequency '{line}'");
    let digits = line
        .strip_prefix("FA")
        .or_else(|| line.strip_prefix("FB"))
        .map(str::to_string)
        .or_else(|| {
            line.strip_prefix("IF")
                .and_then(|rest| rest.get(..11))
                .map(str::to_string)
        })
        .ok_or_else(bad)?;
    if digits.is_empty() || digits.len() > 12 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad());
    }
    digits.parse::<f64>().map_err(|_| bad())
}

/// `MD3` → CW. Mode digits as the TS-2000/TS-590/TS-890 documents them.
/// An `IF` sentence carries the mode at column 29.
fn kenwood_mode_name(line: &str) -> &'static str {
    let digit = if let Some(rest) = line.strip_prefix("MD") {
        rest.chars().next()
    } else if line.starts_with("IF") {
        line.chars().nth(29)
    } else {
        None
    };
    match digit {
        Some('1') => "LSB",
        Some('2') => "USB",
        Some('3') => "CW",
        Some('4') => "FM",
        Some('5') => "AM",
        Some('6') => "RTTY",
        Some('7') => "CWR",
        Some('9') => "RTTYR",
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
    fn port_out_of_range_says_the_range() {
        assert_eq!(parse_port("4532"), Ok(4532));
        assert_eq!(
            RadioLink::parse("rigctld:127.0.0.1:99999").unwrap_err(),
            "Port must be 1-65535, not 99999"
        );
        assert_eq!(parse_port("0").unwrap_err(), "Port must be 1-65535, not 0");
        assert_eq!(parse_port("abc").unwrap_err(), "port 'abc' is not a number");
    }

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
                    while let Ok(got) = sock.read(&mut buf) {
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
        let mut radio = Radio::open(RadioLink::Rigctld {
            host: "127.0.0.1".into(),
            port,
        })
        .unwrap();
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
    fn rigctld_cw_pitch_is_read_and_a_refusal_is_none() {
        assert_eq!(parse_cw_pitch("700"), Some(700.0));
        assert_eq!(parse_cw_pitch("RPRT -11"), None);
        assert_eq!(parse_cw_pitch("junk"), None);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0_u8; 64];
            for answer in [&b"700\n"[..], b"5000\n", b"RPRT -11\n"] {
                let n = sock.read(&mut buf).unwrap();
                let got = String::from_utf8_lossy(&buf[..n]);
                assert_eq!(got, "l CWPITCH\n");
                sock.write_all(answer).unwrap();
            }
        });
        let mut radio = Radio::open(RadioLink::Rigctld {
            host: "127.0.0.1".into(),
            port,
        })
        .unwrap();
        assert_eq!(radio.cw_pitch_hz().unwrap(), Some(700.0));
        // Out of range is no answer.
        assert_eq!(radio.cw_pitch_hz().unwrap(), None);
        assert_eq!(radio.cw_pitch_hz().unwrap(), None);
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
            let mut got = Vec::new();
            while !String::from_utf8_lossy(&got).contains("FA;") {
                let n = sock.read(&mut buf).unwrap();
                got.extend_from_slice(&buf[..n]);
            }
            assert_eq!(String::from_utf8_lossy(&got), "AI0;FA;");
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
    fn winsock_disconnects_are_retryable_in_any_locale() {
        assert!(link_is_dead("socket (os error 10053)"));
        assert!(link_is_dead("socket (os error 10054)"));
        assert!(!link_is_dead("socket (os error 100530)"));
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
                // The first connection opens with rig.get_info; a reconnect
                // goes straight back to the call that failed.
                let mut freq = read_http(&mut sock);
                if freq.contains("rig.get_info") {
                    write_http(&mut sock, &xml_string("test"));
                    freq = read_http(&mut sock);
                }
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

    /// A TS-2000 with auto-information stuck on (another program keeps
    /// turning it back on): every answer is surrounded by unsolicited `IF`
    /// sentences, written in pieces that split sentences across reads.
    #[test]
    fn kenwood_auto_info_never_becomes_the_dial_or_mode() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            sock.set_nodelay(true).ok();
            let if_line = b"IF00007026000     -00500000003000000 ;";
            let mut pending = Vec::new();
            let mut buf = [0_u8; 256];
            let mut dial = 7_026_000_u64;
            loop {
                let n = match sock.read(&mut buf) {
                    Ok(0) | Err(_) => return,
                    Ok(n) => n,
                };
                pending.extend_from_slice(&buf[..n]);
                while let Some(end) = pending.iter().position(|b| *b == b';') {
                    let cmd: Vec<u8> = pending.drain(..=end).collect();
                    let cmd = String::from_utf8_lossy(&cmd).to_string();
                    let answer = if cmd == "FA;" {
                        format!("FA{dial:011};")
                    } else if cmd == "MD;" {
                        "MD3;".to_string()
                    } else if let Some(hz) = cmd.strip_prefix("FA") {
                        dial = hz.trim_end_matches(';').parse().unwrap();
                        String::new()
                    } else {
                        String::new()
                    };
                    let mut out = Vec::new();
                    out.extend_from_slice(if_line);
                    out.extend_from_slice(b"AI2;");
                    out.extend_from_slice(answer.as_bytes());
                    out.extend_from_slice(&if_line[..17]);
                    for piece in out.chunks(7) {
                        if sock.write_all(piece).is_err() {
                            return;
                        }
                        thread::sleep(Duration::from_millis(1));
                    }
                    // The rest of the split IF arrives a moment later.
                    thread::sleep(Duration::from_millis(5));
                    if sock.write_all(&if_line[17..]).is_err() {
                        return;
                    }
                }
            }
        });
        let mut radio = Radio::open(RadioLink::Kenwood {
            host: "127.0.0.1".into(),
            port,
        })
        .unwrap();
        for _ in 0..10 {
            assert_eq!(radio.frequency_hz().unwrap(), 7_026_000.0);
            assert_eq!(radio.mode().unwrap(), "CW");
        }
        radio.set_frequency_hz(14_025_000.0).unwrap();
        assert_eq!(radio.frequency_hz().unwrap(), 14_025_000.0);
        radio.set_cw(500).unwrap();
    }

    #[test]
    fn kenwood_sentences_parse_by_their_own_fields() {
        assert_eq!(parse_kenwood_freq("FA00007026000").unwrap(), 7_026_000.0);
        assert_eq!(
            parse_kenwood_freq("IF00007026000     -00500000003000000 ").unwrap(),
            7_026_000.0
        );
        // Concatenating every digit of an IF line gave 7e28 Hz.
        assert!(parse_kenwood_freq("FA0000702600000500000003").is_err());
        assert!(parse_kenwood_freq("AI2").is_err());
        assert_eq!(kenwood_mode_name("MD6"), "RTTY");
        assert_eq!(kenwood_mode_name("MD9"), "RTTYR");
        assert_eq!(kenwood_mode_name("MD7"), "CWR");
        assert_eq!(
            kenwood_mode_name("IF00007026000     -00500000003000000 "),
            "CW"
        );
        // The first digit of an IF line is part of the dial, not the mode.
        assert_eq!(kenwood_mode_name("IF00014025000"), "UNKNOWN");
    }
    #[test]
    fn every_backend_spells_a_mode_the_same_way() {
        for (raw, want) in [
            ("CW-R", "CWR"),
            ("CWR", "CWR"),
            ("cw-l", "CWR"),
            ("CW", "CW"),
            ("CW-U", "CW"),
            ("", "UNKNOWN"),
            ("  ", "UNKNOWN"),
            ("USB-D", "PKTUSB"),
            ("DATA-L", "PKTLSB"),
            ("PKTUSB", "PKTUSB"),
            ("RTTY-R", "RTTYR"),
            ("FM", "FM"),
            ("usb", "USB"),
        ] {
            assert_eq!(mode_name(raw), want, "{raw:?}");
        }
    }

    #[test]
    fn impossible_dials_are_not_dials() {
        assert!(plausible_dial_hz(7_026_000.0));
        assert!(plausible_dial_hz(137_000.0));
        assert!(plausible_dial_hz(1_296_100_000.0));
        assert!(!plausible_dial_hz(3.0));
        assert!(!plausible_dial_hz(7.026e28));
        assert!(!plausible_dial_hz(f64::NAN));
        assert!(!plausible_dial_hz(0.0));
    }

    /// A reply 0.7 s late (busy radio, USB hub) is an answer, not a
    /// dead link. The mock takes one connection only, so a reconnect fails.
    #[test]
    fn a_slow_rigctld_reply_keeps_the_link() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            drop(listener);
            let mut buf = [0_u8; 64];
            for _ in 0..3 {
                let n = sock.read(&mut buf).unwrap();
                assert!(buf[..n].starts_with(b"f"));
                thread::sleep(Duration::from_millis(700));
                sock.write_all(b"7026000\n").unwrap();
            }
        });
        let mut radio = Radio::open(RadioLink::Rigctld {
            host: "127.0.0.1".into(),
            port,
        })
        .unwrap();
        for _ in 0..3 {
            assert_eq!(radio.frequency_hz().unwrap(), 7_026_000.0);
        }
    }

    /// An XML-RPC server that answers HTTP/1.0 style, with no
    /// Content-Length, and closes after every reply.
    #[test]
    fn flrig_that_closes_after_each_reply_still_works() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for sock in listener.incoming() {
                let Ok(mut sock) = sock else { return };
                let mut buf = [0_u8; 4096];
                let mut got = Vec::new();
                while !String::from_utf8_lossy(&got).contains("</methodCall>") {
                    match sock.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => got.extend_from_slice(&buf[..n]),
                    }
                }
                let text = String::from_utf8_lossy(&got);
                let body = if text.contains("rig.get_vfo") {
                    xml_string("7026000")
                } else if text.contains("rig.get_mode") {
                    xml_string("CW")
                } else {
                    xml_string("TS-2000")
                };
                let _ = sock.write_all(
                    format!("HTTP/1.0 200 OK\r\nContent-Type: text/xml\r\n\r\n{body}").as_bytes(),
                );
            }
        });
        let mut radio = Radio::open(RadioLink::Flrig {
            host: "127.0.0.1".into(),
            port,
        })
        .unwrap();
        for _ in 0..3 {
            assert_eq!(radio.frequency_hz().unwrap(), 7_026_000.0);
            assert_eq!(radio.mode().unwrap(), "CW");
        }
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
