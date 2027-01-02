//! Optional TOML config for `fathom serve`. CLI flags override the file.

use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;

use crate::paired::{self, SendSetup};
use crate::recent::{DEFAULT_MINUTES, MAX_MINUTES};
use serde::Deserialize;

/// One file, usually `/etc/fathom.toml`. Every field is optional.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct FileConfig {
    /// Serve the web page, `/ws` and the HTTP API. Off unless set to true.
    pub browser: Option<bool>,
    pub http: Option<String>,
    pub telnet: Option<String>,
    pub web: Option<String>,
    pub wav: Option<String>,
    #[serde(alias = "dial-khz")]
    pub dial_khz: Option<f64>,
    pub call: Option<String>,
    pub cat: Option<String>,
    pub audio: Option<bool>,
    #[serde(alias = "audio-device")]
    pub audio_device: Option<String>,
    #[serde(alias = "raw-s16")]
    pub raw_s16: Option<bool>,
    #[serde(alias = "sample-rate")]
    pub sample_rate: Option<u32>,
    #[serde(alias = "rtl-tcp")]
    pub rtl_tcp: Option<String>,
    /// Bands to copy from I/Q streams on this computer.
    #[serde(alias = "iq-stream")]
    pub iq_stream: Option<Vec<String>>,
    /// Show spots on the TCI radio they were heard with.
    #[serde(alias = "radio-spots")]
    pub radio_spots: Option<bool>,
    /// Where to send the waterfall's lines, as UDP datagrams.
    #[serde(alias = "spectrum-udp")]
    pub spectrum_udp: Option<String>,
    #[serde(alias = "center-hz")]
    pub center_hz: Option<u64>,
    #[serde(alias = "rtl-rate")]
    pub rtl_rate: Option<u32>,
    /// How much around the center to copy, in kHz.
    #[serde(alias = "rtl-width")]
    pub rtl_width: Option<u32>,
    /// Tuner gain in dB. Absent means automatic.
    #[serde(alias = "rtl-gain")]
    pub rtl_gain: Option<f32>,
    #[serde(alias = "rtl-agc")]
    pub rtl_agc: Option<bool>,
    /// 0 off, 1 I, 2 Q. Default is Q, which is the HF direct-sampling branch.
    #[serde(alias = "rtl-direct")]
    pub rtl_direct: Option<u8>,
    #[serde(alias = "rtl-ppm")]
    pub rtl_ppm: Option<i32>,
    pub sensitivity: Option<f32>,
    /// Impulse noise blanker: off, low, medium, high.
    #[serde(alias = "noise-blanker")]
    pub noise_blanker: Option<String>,
    /// Correct gain and phase mismatch between I and Q.
    #[serde(alias = "iq-balance")]
    pub iq_balance: Option<bool>,
    #[serde(alias = "squelch-db")]
    pub squelch_db: Option<f32>,
    /// Decoder threads. 0 or absent: one per core less one.
    #[serde(alias = "decode-workers")]
    pub decode_workers: Option<usize>,
    #[serde(alias = "audio-rate")]
    pub audio_rate: Option<u32>,
    #[serde(alias = "log-level")]
    pub log_level: Option<String>,
    #[serde(alias = "log-file")]
    pub log_file: Option<String>,
    #[serde(alias = "pitch-hz")]
    pub pitch_hz: Option<f64>,
    pub sideband: Option<String>,
    #[serde(alias = "dial-reference")]
    pub dial_reference: Option<String>,
    pub copies: Option<u32>,
    #[serde(alias = "master-copies")]
    pub master_copies: Option<u32>,
    #[serde(alias = "confirm-secs")]
    pub confirm_secs: Option<u64>,
    #[serde(alias = "confirm-khz")]
    pub confirm_khz: Option<f64>,
    #[serde(alias = "master-scp")]
    pub master_scp: Option<String>,
    #[serde(alias = "telnet-password")]
    pub telnet_password: Option<String>,
    pub grid: Option<String>,
    pub qth: Option<String>,
    #[serde(alias = "api-token")]
    pub api_token: Option<String>,
    /// Upload confirmed spots to PSK Reporter. Off unless set to true.
    /// Minutes of input kept in memory for Copy again. 0 keeps none.
    #[serde(alias = "keep-minutes")]
    pub keep_minutes: Option<u32>,
    #[serde(alias = "psk-reporter")]
    pub psk_reporter: Option<bool>,
    pub antenna: Option<String>,
    /// Start and supervise a rigctld with the `[rigctld]` settings. Off unless set to true.
    #[serde(alias = "start-rigctld")]
    pub start_rigctld: Option<bool>,
    /// Private address of the page for paired devices. Off unless set.
    pub pair: Option<String>,
    /// Where the devices and the TLS key are kept.
    #[serde(alias = "pair-dir")]
    pub pair_dir: Option<String>,
    /// How CW sent from a paired page reaches the radio.
    pub send: Option<SendSetup>,
    /// Radio model, port and serial settings for the managed rigctld.
    pub rigctld: Option<fathomcw_rig::RigctldConfig>,
}

/// Flags the operator actually passed. `None` means "use the file, or the default".
#[derive(Clone, Debug, Default)]
pub struct ServeOverrides {
    pub browser: Option<bool>,
    pub pair: Option<SocketAddr>,
    pub pair_dir: Option<PathBuf>,
    pub http: Option<SocketAddr>,
    pub telnet: Option<SocketAddr>,
    pub web: Option<PathBuf>,
    pub wav: Option<PathBuf>,
    pub dial_khz: Option<f64>,
    pub call: Option<String>,
    pub cat: Option<String>,
    pub audio: Option<bool>,
    pub audio_device: Option<String>,
    pub raw_s16: Option<bool>,
    pub sample_rate: Option<u32>,
    pub rtl_tcp: Option<String>,
    pub iq_stream: Vec<String>,
    pub radio_spots: Option<bool>,
    pub spectrum_udp: Option<String>,
    pub center_hz: Option<u64>,
    pub rtl_width: Option<u32>,
    pub rtl_rate: Option<u32>,
    pub rtl_gain: Option<f32>,
    pub rtl_agc: Option<bool>,
    pub rtl_direct: Option<u8>,
    pub rtl_ppm: Option<i32>,
    pub sensitivity: Option<f32>,
    pub noise_blanker: Option<String>,
    pub iq_balance: Option<bool>,
    pub squelch_db: Option<f32>,
    pub decode_workers: Option<usize>,
    pub audio_rate: Option<u32>,
    pub log_level: Option<String>,
    pub log_file: Option<PathBuf>,
    pub pitch_hz: Option<f64>,
    pub sideband: Option<String>,
    pub dial_reference: Option<String>,
    pub copies: Option<u32>,
    pub master_copies: Option<u32>,
    pub confirm_secs: Option<u64>,
    pub confirm_khz: Option<f64>,
    pub master_scp: Option<PathBuf>,
    pub telnet_password: Option<String>,
    pub grid: Option<String>,
    pub qth: Option<String>,
    pub api_token: Option<String>,
    pub keep_minutes: Option<u32>,
    pub psk_reporter: Option<bool>,
    pub antenna: Option<String>,
    pub start_rigctld: Option<bool>,
    pub rigctld_model: Option<u32>,
    pub rigctld_device: Option<String>,
    pub rigctld_baud: Option<u32>,
    pub rigctld_path: Option<String>,
}

/// Channels and spots quieter than this (read SNR, dB) are hidden unless
/// the operator sets another value. Noise reads about 0 dB and readable CW
/// 4 dB and up. 0 turns it off.
pub const DEFAULT_SQUELCH_DB: f32 = 3.0;

/// The listener settings after the file and the CLI have been merged.
#[derive(Clone, Debug)]
pub struct ServeSettings {
    /// Off by default: the HTTP port (page, `/ws`, API) opens only when the operator asks.
    pub browser: bool,
    /// The page for paired devices, and sending from it.
    pub paired: Option<paired::Options>,
    pub http: SocketAddr,
    pub telnet: SocketAddr,
    pub web: PathBuf,
    pub wav: Option<PathBuf>,
    pub dial_khz: f64,
    pub call: String,
    pub cat: Option<String>,
    pub audio: bool,
    pub audio_device: Option<String>,
    pub raw_s16: bool,
    pub sample_rate: u32,
    pub rtl_tcp: Option<String>,
    /// Bands to copy from I/Q streams on this computer. Empty by default.
    pub iq_stream: Vec<crate::iq_stream::BandSpec>,
    pub radio_spots: bool,
    pub spectrum_udp: Option<std::net::SocketAddr>,
    pub center_hz: u64,
    pub rtl_rate: u32,
    /// In kHz.
    pub rtl_width: u32,
    pub rtl_gain: Option<f32>,
    pub rtl_agc: bool,
    pub rtl_direct: u8,
    pub rtl_ppm: i32,
    pub sensitivity: f32,
    pub noise_blanker: fathom_core::BlankerLevel,
    pub iq_balance: bool,
    pub squelch_db: Option<f32>,
    /// Decoder threads; 0 picks one per core less one.
    pub decode_workers: usize,
    pub audio_rate: Option<u32>,
    pub log_level: String,
    pub log_file: Option<PathBuf>,
    pub pitch_hz: f64,
    pub sideband: String,
    pub dial_reference: String,
    pub copies: u32,
    pub master_copies: u32,
    pub confirm_secs: u64,
    pub confirm_khz: f64,
    pub master_scp: Option<PathBuf>,
    pub telnet_password: String,
    pub grid: String,
    pub qth: String,
    pub api_token: Option<String>,
    pub config_path: Option<PathBuf>,
    /// Minutes of input kept for Copy again; 0 without the web page.
    pub keep_minutes: u32,
    /// Off by default: PSK Reporter is the operator's choice.
    pub psk_reporter: bool,
    pub antenna: String,
    /// A rigctld to start and supervise. `None` unless the operator turned it on.
    pub rigctld: Option<fathomcw_rig::RigctldConfig>,
}

impl ServeSettings {
    /// Defaults used when neither the CLI nor a config file sets a field.
    #[must_use]
    pub fn defaults() -> Self {
        Self {
            browser: false,
            paired: None,
            http: "127.0.0.1:8787".parse().unwrap(),
            telnet: "127.0.0.1:7300".parse().unwrap(),
            web: PathBuf::from("web/dist"),
            wav: None,
            dial_khz: 7000.0,
            call: "N0CALL".into(),
            cat: None,
            audio: false,
            audio_device: None,
            raw_s16: false,
            sample_rate: 8000,
            rtl_tcp: None,
            iq_stream: Vec::new(),
            radio_spots: false,
            spectrum_udp: None,
            center_hz: 14_025_000,
            rtl_rate: 240_000,
            rtl_width: 24,
            rtl_gain: None,
            rtl_agc: true,
            rtl_direct: 2,
            rtl_ppm: 0,
            sensitivity: 1.0,
            noise_blanker: fathom_core::BlankerLevel::Off,
            iq_balance: false,
            squelch_db: Some(DEFAULT_SQUELCH_DB),
            decode_workers: 0,
            audio_rate: None,
            log_level: "info".into(),
            log_file: None,
            pitch_hz: 600.0,
            sideband: "auto".into(),
            dial_reference: "auto".into(),
            copies: 2,
            master_copies: 1,
            confirm_secs: 600,
            confirm_khz: 0.2,
            master_scp: None,
            telnet_password: String::new(),
            grid: String::new(),
            qth: String::new(),
            api_token: None,
            config_path: None,
            keep_minutes: 0,
            psk_reporter: false,
            antenna: String::new(),
            rigctld: None,
        }
    }
}

/// Load an explicit path, or `/etc/fathom.toml` when that file is present.
pub fn load_config(explicit: Option<PathBuf>) -> Result<(FileConfig, Option<PathBuf>), String> {
    let path = match explicit {
        Some(path) => path,
        None => {
            let etc = PathBuf::from("/etc/fathom.toml");
            if etc.is_file() {
                etc
            } else {
                return Ok((FileConfig::default(), None));
            }
        }
    };
    let text =
        fs::read_to_string(&path).map_err(|err| format!("config {}: {err}", path.display()))?;
    let (file, unknown) =
        parse(&text).map_err(|err| format!("config {}: {err}", path.display()))?;
    for name in unknown {
        eprintln!("config {}: there is no setting `{name}`", path.display());
    }
    Ok((file, Some(path)))
}

/// The settings in `text`, and the names in it that are not settings.
fn parse(text: &str) -> Result<(FileConfig, Vec<String>), toml::de::Error> {
    let mut unknown = Vec::new();
    let file = serde_ignored::deserialize(toml::Deserializer::parse(text)?, |name| {
        unknown.push(name.to_string().replace(".?", ""));
    })?;
    Ok((file, unknown))
}

pub fn resolve(
    cli: &ServeOverrides,
    file: &FileConfig,
    config_path: Option<PathBuf>,
) -> Result<ServeSettings, String> {
    let base = ServeSettings::defaults();
    let rigctld = managed_rigctld(cli, file)?;
    let cat = cli
        .cat
        .clone()
        .or_else(|| nonempty(file.cat.clone()))
        .or_else(|| rigctld.as_ref().map(fathomcw_rig::RigctldConfig::cat_link));
    let browser = cli.browser.or(file.browser).unwrap_or(base.browser);
    let keep_minutes = cli
        .keep_minutes
        .or(file.keep_minutes)
        .unwrap_or(DEFAULT_MINUTES);
    if keep_minutes > MAX_MINUTES {
        return Err(format!(
            "keep_minutes {keep_minutes} is more than {MAX_MINUTES}"
        ));
    }
    let paired = paired_page(cli, file)?;
    let rtl_rate = cli.rtl_rate.or(file.rtl_rate).unwrap_or(base.rtl_rate);
    let rtl_width = cli.rtl_width.or(file.rtl_width).unwrap_or(base.rtl_width);
    if !(24..=192).contains(&rtl_width) {
        return Err(format!("rtl_width {rtl_width} is not between 24 and 192"));
    }
    if (cli.rtl_width.is_some() || file.rtl_width.is_some()) && rtl_rate < rtl_width * 1_000 {
        return Err(format!(
            "rtl_width {rtl_width} needs an rtl_rate of at least {}",
            rtl_width * 1_000
        ));
    }
    let iq_stream = crate::iq_stream::BandSpec::parse_all(if cli.iq_stream.is_empty() {
        file.iq_stream.as_deref().unwrap_or_default()
    } else {
        &cli.iq_stream
    })?;
    for band in &iq_stream {
        let width_khz = band.slice_khz.map_or(0.0, |(_, width)| width);
        if matches!(band.source, crate::iq_stream::Source::Dongle(_))
            && f64::from(rtl_rate) < width_khz * 1_000.0
        {
            return Err(format!(
                "{} at {width_khz} kHz wide needs an rtl_rate of at least {}",
                band.source,
                width_khz * 1_000.0
            ));
        }
    }
    Ok(ServeSettings {
        browser,
        http: pick_addr(cli.http, file.http.as_deref(), base.http)?,
        telnet: pick_addr(cli.telnet, file.telnet.as_deref(), base.telnet)?,
        web: cli
            .web
            .clone()
            .or_else(|| file.web.as_deref().map(PathBuf::from))
            .unwrap_or(base.web),
        wav: cli
            .wav
            .clone()
            .or_else(|| nonempty(file.wav.clone()).map(PathBuf::from)),
        dial_khz: cli.dial_khz.or(file.dial_khz).unwrap_or(base.dial_khz),
        call: cli
            .call
            .clone()
            .or_else(|| nonempty(file.call.clone()))
            .unwrap_or(base.call),
        cat,
        audio: cli.audio.or(file.audio).unwrap_or(base.audio),
        audio_device: cli
            .audio_device
            .clone()
            .or_else(|| nonempty(file.audio_device.clone())),
        raw_s16: cli.raw_s16.or(file.raw_s16).unwrap_or(base.raw_s16),
        sample_rate: cli
            .sample_rate
            .or(file.sample_rate)
            .unwrap_or(base.sample_rate),
        rtl_tcp: cli
            .rtl_tcp
            .clone()
            .or_else(|| nonempty(file.rtl_tcp.clone())),
        iq_stream,
        radio_spots: cli
            .radio_spots
            .or(file.radio_spots)
            .unwrap_or(base.radio_spots),
        spectrum_udp: cli
            .spectrum_udp
            .clone()
            .or_else(|| nonempty(file.spectrum_udp.clone()))
            .map(|to| {
                crate::spectrum_out::parse_target(&to).map_err(|why| format!("spectrum-udp: {why}"))
            })
            .transpose()?,
        center_hz: cli.center_hz.or(file.center_hz).unwrap_or(base.center_hz),
        rtl_rate,
        rtl_width,
        rtl_gain: cli.rtl_gain.or(file.rtl_gain),
        rtl_agc: cli.rtl_agc.or(file.rtl_agc).unwrap_or(base.rtl_agc),
        rtl_direct: cli
            .rtl_direct
            .or(file.rtl_direct)
            .unwrap_or(base.rtl_direct),
        rtl_ppm: cli.rtl_ppm.or(file.rtl_ppm).unwrap_or(base.rtl_ppm),
        sensitivity: cli
            .sensitivity
            .or(file.sensitivity)
            .unwrap_or(base.sensitivity),
        noise_blanker: match cli
            .noise_blanker
            .as_deref()
            .or(file.noise_blanker.as_deref())
        {
            None => base.noise_blanker,
            Some(text) => fathom_core::BlankerLevel::parse(text)
                .ok_or_else(|| format!("noise_blanker {text:?}: use off, low, medium, or high"))?,
        },
        iq_balance: cli
            .iq_balance
            .or(file.iq_balance)
            .unwrap_or(base.iq_balance),
        squelch_db: cli.squelch_db.or(file.squelch_db).or(base.squelch_db),
        decode_workers: cli
            .decode_workers
            .or(file.decode_workers)
            .unwrap_or(base.decode_workers),
        audio_rate: cli.audio_rate.or(file.audio_rate),
        log_level: cli
            .log_level
            .clone()
            .or_else(|| nonempty(file.log_level.clone()))
            .unwrap_or(base.log_level),
        log_file: cli
            .log_file
            .clone()
            .or_else(|| nonempty(file.log_file.clone()).map(PathBuf::from)),
        pitch_hz: cli.pitch_hz.or(file.pitch_hz).unwrap_or(base.pitch_hz),
        sideband: cli
            .sideband
            .clone()
            .or_else(|| nonempty(file.sideband.clone()))
            .unwrap_or(base.sideband),
        dial_reference: cli
            .dial_reference
            .clone()
            .or_else(|| nonempty(file.dial_reference.clone()))
            .unwrap_or(base.dial_reference),
        copies: cli.copies.or(file.copies).unwrap_or(base.copies),
        master_copies: cli
            .master_copies
            .or(file.master_copies)
            .unwrap_or(base.master_copies),
        confirm_secs: cli
            .confirm_secs
            .or(file.confirm_secs)
            .unwrap_or(base.confirm_secs),
        confirm_khz: cli
            .confirm_khz
            .or(file.confirm_khz)
            .unwrap_or(base.confirm_khz),
        master_scp: cli
            .master_scp
            .clone()
            .or_else(|| nonempty(file.master_scp.clone()).map(PathBuf::from)),
        telnet_password: cli
            .telnet_password
            .clone()
            .or_else(|| file.telnet_password.clone())
            .unwrap_or_default(),
        grid: cli
            .grid
            .clone()
            .or_else(|| file.grid.clone())
            .unwrap_or_default(),
        qth: cli
            .qth
            .clone()
            .or_else(|| file.qth.clone())
            .unwrap_or_default(),
        api_token: cli
            .api_token
            .clone()
            .or_else(|| nonempty(file.api_token.clone())),
        config_path,
        // Only a page can use it.
        keep_minutes: if browser || paired.is_some() {
            keep_minutes
        } else {
            0
        },
        paired,
        psk_reporter: cli.psk_reporter.or(file.psk_reporter).unwrap_or(false),
        antenna: cli
            .antenna
            .clone()
            .or_else(|| file.antenna.clone())
            .unwrap_or_default(),
        rigctld,
    })
}

/// The page for paired devices, when `pair` names an address.
fn paired_page(cli: &ServeOverrides, file: &FileConfig) -> Result<Option<paired::Options>, String> {
    let listen = match (cli.pair, nonempty(file.pair.clone())) {
        (Some(addr), _) => addr,
        (None, Some(text)) => text
            .parse()
            .map_err(|_| format!("pair '{text}' is not address:port"))?,
        (None, None) => return Ok(None),
    };
    let options = paired::Options {
        listen,
        dir: cli
            .pair_dir
            .clone()
            .or_else(|| nonempty(file.pair_dir.clone()).map(PathBuf::from))
            .or_else(paired::default_dir)
            .ok_or("this user has no data folder; name one with pair_dir")?,
        send: file.send.clone().unwrap_or_default(),
    };
    // Refuse bad settings at start-up, before anything is open.
    match options.problem() {
        Some(why) => Err(why),
        None => Ok(Some(options)),
    }
}

/// The `[rigctld]` table with any `--rigctld-*` flags on top, when
/// `start_rigctld` / `--start-rigctld` is on.
fn managed_rigctld(
    cli: &ServeOverrides,
    file: &FileConfig,
) -> Result<Option<fathomcw_rig::RigctldConfig>, String> {
    if !cli.start_rigctld.or(file.start_rigctld).unwrap_or(false) {
        return Ok(None);
    }
    let mut config = file.rigctld.clone().unwrap_or_default();
    if let Some(model) = cli.rigctld_model {
        config.model = model;
    }
    if let Some(device) = &cli.rigctld_device {
        config.device.clone_from(device);
    }
    if let Some(baud) = cli.rigctld_baud {
        config.baud = baud;
    }
    if let Some(path) = &cli.rigctld_path {
        config.path.clone_from(path);
    }
    // Refuse bad settings at start-up rather than in a restart loop.
    config.args().map_err(|err| format!("rigctld: {err}"))?;
    Ok(Some(config))
}

fn pick_addr(
    cli: Option<SocketAddr>,
    file: Option<&str>,
    default: SocketAddr,
) -> Result<SocketAddr, String> {
    if let Some(addr) = cli {
        return Ok(addr);
    }
    match file.map(str::trim).filter(|text| !text.is_empty()) {
        Some(text) => text
            .parse()
            .map_err(|_| format!("address '{text}' is not host:port")),
        None => Ok(default),
    }
}

fn nonempty(value: Option<String>) -> Option<String> {
    value.and_then(|text| {
        let text = text.trim();
        if text.is_empty() {
            None
        } else {
            Some(text.to_string())
        }
    })
}

/// A non-loopback bind is reachable from the LAN, so mutating routes need a token.
#[must_use]
pub fn bind_requires_token(addr: SocketAddr) -> bool {
    !addr.ip().is_loopback()
}

/// Write the `cat` key and leave every other line alone, including comments.
pub fn write_cat(path: &std::path::Path, cat: Option<&str>) -> Result<(), String> {
    let existing = if path.is_file() {
        fs::read_to_string(path).map_err(|err| format!("{}: {err}", path.display()))?
    } else {
        String::new()
    };
    let rendered = match cat.map(str::trim).filter(|text| !text.is_empty()) {
        Some(value) => format!("cat = \"{}\"", value.replace('"', "\\\"")),
        None => "cat = \"\"".into(),
    };
    let mut lines: Vec<String> = existing.lines().map(str::to_string).collect();
    // Only top-level keys count: `cat` inside a table such as [rigctld] is another setting.
    let first_table = lines
        .iter()
        .position(|line| line.trim_start().starts_with('['))
        .unwrap_or(lines.len());
    if let Some(slot) = lines[..first_table]
        .iter_mut()
        .find(|line| is_cat_assignment(line))
    {
        *slot = rendered;
    } else if first_table < lines.len() {
        // A new top-level key has to go before the first table.
        lines.insert(first_table, String::new());
        lines.insert(first_table, rendered);
    } else {
        if !lines.is_empty() && !lines.last().is_some_and(String::is_empty) {
            lines.push(String::new());
        }
        lines.push(rendered);
    }
    let mut text = lines.join("\n");
    if !text.ends_with('\n') {
        text.push('\n');
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
        }
    }
    fs::write(path, text).map_err(|err| format!("{}: {err}", path.display()))
}

fn is_cat_assignment(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.starts_with('#') {
        return false;
    }
    let key = trimmed
        .split_once('=')
        .map(|(key, _)| key)
        .unwrap_or(trimmed);
    key.trim() == "cat"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_overrides_the_file_and_the_file_overrides_defaults() {
        let file: FileConfig = toml::from_str(
            r#"
            http = "0.0.0.0:8787"
            call = "W1AMXY"
            dial_khz = 14025.0
            audio = true
            api_token = "secret"
            cat = "rigctld:127.0.0.1:4532"
            "#,
        )
        .unwrap();
        let cli = ServeOverrides {
            dial_khz: Some(7000.0),
            audio: Some(false),
            ..ServeOverrides::default()
        };
        let settings = resolve(&cli, &file, Some(PathBuf::from("/etc/fathom.toml"))).unwrap();
        assert_eq!(settings.http, "0.0.0.0:8787".parse().unwrap());
        assert_eq!(settings.call, "W1AMXY");
        assert_eq!(settings.dial_khz, 7000.0);
        assert!(!settings.audio);
        assert_eq!(settings.api_token.as_deref(), Some("secret"));
        assert_eq!(settings.cat.as_deref(), Some("rigctld:127.0.0.1:4532"));
        assert_eq!(settings.pitch_hz, 600.0);
        assert!(bind_requires_token(settings.http));
        assert!(!bind_requires_token(ServeSettings::defaults().http));
    }

    #[test]
    fn the_squelch_is_on_unless_set() {
        let none = FileConfig::default();
        let cli = ServeOverrides::default();
        let settings = resolve(&cli, &none, None).unwrap();
        assert_eq!(settings.squelch_db, Some(DEFAULT_SQUELCH_DB));
        let file: FileConfig = toml::from_str("squelch_db = 0.0").unwrap();
        assert_eq!(resolve(&cli, &file, None).unwrap().squelch_db, Some(0.0));
        let cli = ServeOverrides {
            squelch_db: Some(6.0),
            ..ServeOverrides::default()
        };
        assert_eq!(resolve(&cli, &file, None).unwrap().squelch_db, Some(6.0));
    }

    #[test]
    fn decoder_threads_default_to_auto_and_follow_the_file_and_flag() {
        let cli = ServeOverrides::default();
        let settings = resolve(&cli, &FileConfig::default(), None).unwrap();
        assert_eq!(settings.decode_workers, 0);
        let file: FileConfig = toml::from_str("decode-workers = 2").unwrap();
        assert_eq!(resolve(&cli, &file, None).unwrap().decode_workers, 2);
        let cli = ServeOverrides {
            decode_workers: Some(1),
            ..ServeOverrides::default()
        };
        assert_eq!(resolve(&cli, &file, None).unwrap().decode_workers, 1);
    }

    #[test]
    fn input_is_kept_only_for_the_page_and_at_most_ten_minutes() {
        let keep = |text: &str| {
            let file: FileConfig = toml::from_str(text).unwrap();
            resolve(&ServeOverrides::default(), &file, None).map(|s| s.keep_minutes)
        };
        assert_eq!(keep(""), Ok(0));
        assert_eq!(keep("browser = true"), Ok(2));
        assert_eq!(keep("browser = true\nkeep_minutes = 0"), Ok(0));
        assert_eq!(keep("browser = true\nkeep-minutes = 10"), Ok(10));
        assert!(keep("keep_minutes = 11").is_err());
    }

    #[test]
    fn the_spectrum_and_the_width_of_a_dongle_are_checked() {
        let read = |text: &str| {
            let file: FileConfig = toml::from_str(text).map_err(|e| e.to_string())?;
            resolve(&ServeOverrides::default(), &file, None).map(|s| (s.spectrum_udp, s.rtl_width))
        };
        assert_eq!(read(""), Ok((None, 24)));
        let near = "192.168.1.20:7340".parse().unwrap();
        assert_eq!(
            read("spectrum_udp = \"192.168.1.20:7340\"\nrtl_width = 192"),
            Ok((Some(near), 192))
        );
        for bad in [
            "spectrum_udp = \"203.0.113.5:7340\"",
            "rtl_width = 12",
            "rtl_width = 200",
            "rtl_width = 96\nrtl_rate = 48000",
            "iq_stream = [\"rtl_tcp://127.0.0.1:1234@7030/96\"]\nrtl_rate = 48000",
        ] {
            assert!(read(bad).is_err(), "{bad}");
        }
        assert!(read("rtl_rate = 24000").is_ok());
    }

    #[test]
    fn the_paired_page_is_off_until_a_private_address_is_named() {
        let read = |text: &str| {
            let file: FileConfig = toml::from_str(text).map_err(|e| e.to_string())?;
            resolve(&ServeOverrides::default(), &file, None).map(|s| s.paired)
        };
        assert_eq!(read(""), Ok(None));
        assert_eq!(read("browser = true\n[send]\nlevel = 0.3"), Ok(None));
        let on = read(
            "pair = \"192.168.1.20:8788\"\npair_dir = \"/x\"\n[send]\naudio_out = \"Card\"\nlevel = 0.3",
        )
        .unwrap()
        .unwrap();
        assert_eq!(on.listen, "192.168.1.20:8788".parse().unwrap());
        assert_eq!(on.dir, PathBuf::from("/x"));
        assert_eq!(on.send.audio_out.as_deref(), Some("Card"));
        assert_eq!((on.send.level, on.send.max_tx_s), (0.3, 60));
        let line = read(
            "pair = \"192.168.1.20:8788\"\n[send]\nkey_port = \"/dev/ttyUSB1\"\nkey_line = \"rts\"",
        )
        .unwrap()
        .unwrap();
        assert_eq!(line.send.key_port.as_deref(), Some("/dev/ttyUSB1"));
        assert_eq!(line.send.key_line, fathomcw_keyer::KeyOn::Rts);
        for bad in [
            "pair = \"192.168.1.20:8788\"\n[send]\nkey_line = \"cts\"",
            "pair = \"0.0.0.0:8788\"",
            "pair = \"203.0.113.5:8788\"",
            "pair = \"192.168.1.20:0\"",
            "pair = \"radio\"",
            "pair = \"192.168.1.20:8788\"\n[send]\nlevel = 2.0",
            "pair = \"192.168.1.20:8788\"\n[send]\nmax_tx_s = 0",
            "pair = \"192.168.1.20:8788\"\n[send]\nstation = \"192.168.1.9:7311\"",
            "[send]\nlevle = 0.3",
        ] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn browser_access_is_off_until_the_file_or_a_flag_turns_it_on() {
        let none = FileConfig::default();
        let off = resolve(&ServeOverrides::default(), &none, None).unwrap();
        assert!(!off.browser);

        let file: FileConfig = toml::from_str("browser = true").unwrap();
        let on = resolve(&ServeOverrides::default(), &file, None).unwrap();
        assert!(on.browser);

        let flag_off = ServeOverrides {
            browser: Some(false),
            ..ServeOverrides::default()
        };
        assert!(!resolve(&flag_off, &file, None).unwrap().browser);

        let flag_on = ServeOverrides {
            browser: Some(true),
            ..ServeOverrides::default()
        };
        assert!(resolve(&flag_on, &none, None).unwrap().browser);
    }

    #[test]
    fn managed_rigctld_is_off_unless_asked_and_feeds_the_cat_link() {
        let file: FileConfig = toml::from_str(
            r#"
            [rigctld]
            model = 3073
            device = "/dev/ttyUSB0"
            baud = 115200
            civaddr = "0x94"
            data-bits = 8
            stop_bits = 1
            handshake = "None"
            extra = "auto_power_on=1"
            listen = "127.0.0.1:4540"
            "#,
        )
        .unwrap();
        let off = resolve(&ServeOverrides::default(), &file, None).unwrap();
        assert!(off.rigctld.is_none());
        assert!(off.cat.is_none());

        let flag = ServeOverrides {
            start_rigctld: Some(true),
            rigctld_baud: Some(19200),
            ..ServeOverrides::default()
        };
        let on = resolve(&flag, &file, None).unwrap();
        let rig = on.rigctld.unwrap();
        assert_eq!(rig.model, 3073);
        assert_eq!(rig.baud, 19200);
        assert_eq!(rig.data_bits, Some(8));
        assert_eq!(rig.civaddr, "0x94");
        assert_eq!(on.cat.as_deref(), Some("rigctld:127.0.0.1:4540"));

        // An explicit CAT link is kept.
        let with_cat = ServeOverrides {
            cat: Some("rigctld:127.0.0.1:4540".into()),
            start_rigctld: Some(true),
            ..ServeOverrides::default()
        };
        assert_eq!(
            resolve(&with_cat, &file, None).unwrap().cat.as_deref(),
            Some("rigctld:127.0.0.1:4540")
        );

        // File switch, CLI model only.
        let file: FileConfig = toml::from_str("start-rigctld = true").unwrap();
        let cli = ServeOverrides {
            rigctld_model: Some(1),
            ..ServeOverrides::default()
        };
        let dummy = resolve(&cli, &file, None).unwrap();
        assert_eq!(dummy.rigctld.unwrap().model, 1);
        assert_eq!(dummy.cat.as_deref(), Some("rigctld:127.0.0.1:4532"));

        // Bad settings stop start-up with a reason.
        let file: FileConfig =
            toml::from_str("start_rigctld = true\n[rigctld]\nmodel = 3073\ncivaddr = \"zz\"")
                .unwrap();
        let err = resolve(&ServeOverrides::default(), &file, None).unwrap_err();
        assert!(err.contains("CI-V"), "{err}");
    }

    #[test]
    fn saving_cat_keeps_it_out_of_the_rigctld_table() {
        let dir = std::env::temp_dir().join(format!("fathom-cat-table-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("fathom.toml");
        fs::write(
            &path,
            "audio = true\nstart_rigctld = true\n\n[rigctld]\nmodel = 1\n",
        )
        .unwrap();
        write_cat(&path, Some("rigctld:127.0.0.1:4532")).unwrap();
        let file: FileConfig = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(file.cat.as_deref(), Some("rigctld:127.0.0.1:4532"));
        assert_eq!(file.rigctld.unwrap().model, 1);
        write_cat(&path, Some("flrig:127.0.0.1:12345")).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("cat = ").count(), 1, "{text}");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn misspelt_settings_are_named() {
        let (file, unknown) =
            parse("dail_khz = 7030\ncall = \"W1AMXY\"\n[rigctld]\nmodel = 1\nboud = 9600").unwrap();
        assert_eq!(file.call.as_deref(), Some("W1AMXY"));
        assert_eq!(unknown, ["dail_khz", "rigctld.boud"]);
        assert!(parse("dial-khz = 7030").unwrap().1.is_empty());
    }

    #[test]
    fn kebab_case_keys_match_the_cli() {
        let file: FileConfig = toml::from_str(
            r#"
            dial-khz = 10100
            audio-device = "SDR Audio"
            api-token = "t"
            "#,
        )
        .unwrap();
        let settings = resolve(&ServeOverrides::default(), &file, None).unwrap();
        assert_eq!(settings.dial_khz, 10100.0);
        assert_eq!(settings.audio_device.as_deref(), Some("SDR Audio"));
        assert_eq!(settings.api_token.as_deref(), Some("t"));
    }

    #[test]
    fn writing_cat_keeps_the_other_settings() {
        let path = std::env::temp_dir().join(format!("fathom-toml-{}.toml", std::process::id()));
        std::fs::write(
            &path,
            "call = \"W1AMXY\"\n# cat stays commented\ncat = \"old\"\n",
        )
        .unwrap();
        write_cat(&path, Some("rigctld:127.0.0.1:4532")).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("call = \"W1AMXY\""), "{text}");
        assert!(text.contains("# cat stays commented"), "{text}");
        assert!(text.contains("cat = \"rigctld:127.0.0.1:4532\""), "{text}");
        assert!(!text.contains("old"), "{text}");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_missing_explicit_config_is_an_error() {
        let err = load_config(Some(PathBuf::from("/no/such/fathom.toml"))).unwrap_err();
        assert!(err.contains("config"), "{err}");
    }
}
