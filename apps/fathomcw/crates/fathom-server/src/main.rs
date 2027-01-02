//! `fathom` — decode a passband, serve the waterfall, and publish spots.

mod audio_input;
mod rtl_input;
mod stream_input;

use audio_input::run_audio;
use parking_lot::Mutex;
use rtl_input::spawn_rtl;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use stream_input::{
    band_line, band_links, bands_value, show_band, shown, spawn_streams, BandLink, STREAM_SOURCE,
};

use axum::extract::{ConnectInfo, DefaultBodyLimit, Query, Request, State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use fathom_core::{
    copy_recording, format_cluster_spot, format_cluster_spot_now, load_offline, write_wav,
    Analysis, AnalyzeOptions, BandSource, BlankerLevel, ConfirmConfig, CopyLedger, DialChoice,
    DialReference, IqImbalance, MasterList, Monitor, MonitorConfig, QualityUpdate, SampleLayout,
    Sideband, Spot, Tune,
};
use fathom_server::audio::CaptureEvent;
use fathom_server::config::{self, ServeOverrides, ServeSettings};
use fathom_server::iq_stream::SentSpots;
use fathom_server::live::{self, Heard, LiveQueue};
use fathom_server::paired::{self, Caller, Paired};
use fathom_server::recent::{self, Recent};
use fathom_server::spectrum_out::SpectrumOut;
use fathom_server::telnet::{self, SpotHistory, TelnetIdentity};
use fathomcw_rig::{cat_presets, format_link, serial_ports, Radio, RadioLink};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tower_http::services::{ServeDir, ServeFile};

use fathom_server::rtl::{IqDecimator, RtlTcp};

/// A practice MP3 is larger than axum's 2 MB default. The 18 WPM tape is about 17 MB.
const UPLOAD_LIMIT: usize = 32 * 1024 * 1024;

struct ApiError(String);

impl From<String> for ApiError {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (StatusCode::BAD_REQUEST, self.0).into_response()
    }
}

/// Shown after `--help`.
const EXAMPLES: &str = "\
Examples:
  fathom serve --browser --audio --call N0CALL
  fathom decode recording.wav --dial-khz 7030
  fathom practice lesson --help
  fathom send

Only 'send' and the devices that you allow can put your radio on the air.";

#[derive(Parser)]
#[command(
    name = "fathom",
    version,
    about = "FathomCW: decodes every Morse signal in the receiver's passband.",
    help_template = "{name} {version}\n{about}\n\nUsage: {usage}\n\n{all-args}{after-help}",
    after_help = EXAMPLES
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Args)]
struct ServeArgs {
    /// Settings file in TOML format. Without it, `/etc/fathom.toml` is used if
    /// it exists.
    #[arg(long)]
    config: Option<PathBuf>,
    /// Serve the web page and its API. Off by default. `--browser false` turns
    /// off `browser = true` in the settings file.
    #[arg(help_heading = "Connections from programs", long, action = clap::ArgAction::Set, num_args = 0..=1, default_missing_value = "true")]
    browser: Option<bool>,
    /// Serve the page over TLS at this private address of this computer, such
    /// as 192.168.1.20:8788, to devices let in with `fathom devices add`. Off
    /// by default. A device that you allow can send CW from it.
    #[arg(help_heading = "Connections from programs", long, value_name = "ADDR")]
    pair: Option<SocketAddr>,
    /// Folder for the paired devices and the TLS key.
    #[arg(help_heading = "Connections from programs", long, value_name = "DIR")]
    pair_dir: Option<PathBuf>,
    /// Address of the web page. Default 127.0.0.1:8787.
    #[arg(help_heading = "Connections from programs", long)]
    http: Option<SocketAddr>,
    /// Address of the telnet spot port. Default 127.0.0.1:7300.
    #[arg(help_heading = "Connections from programs", long)]
    telnet: Option<SocketAddr>,
    /// Folder of the web page. Default web/dist.
    #[arg(help_heading = "Connections from programs", long)]
    web: Option<PathBuf>,
    /// Decode this WAV file instead of a receiver.
    #[arg(help_heading = "Sound and receivers", long)]
    wav: Option<PathBuf>,
    /// Radio frequency in kHz while no radio is connected. Default 7000.
    #[arg(help_heading = "Radio control", long)]
    dial_khz: Option<f64>,
    /// Your callsign, as the spotter in every spot. Default N0CALL.
    #[arg(help_heading = "Spots", long)]
    call: Option<String>,
    /// Radio control: rigctld:host:port, kenwood:host:port, hamlib:MODEL@port,
    /// or flrig:host:port. With --start-rigctld it defaults to the address of
    /// that rigctld.
    #[arg(help_heading = "Radio control", long)]
    cat: Option<String>,
    /// Listen to a sound card. `--audio false` turns off `audio = true` in the
    /// settings file.
    #[arg(help_heading = "Sound and receivers", long, action = clap::ArgAction::Set, num_args = 0..=1, default_missing_value = "true")]
    audio: Option<bool>,
    /// Sound card, by a part of its name, such as "USB Audio CODEC".
    #[arg(help_heading = "Sound and receivers", long)]
    audio_device: Option<String>,
    /// Read signed 16-bit little-endian mono samples from standard input.
    #[arg(help_heading = "Sound and receivers", long, action = clap::ArgAction::Set, num_args = 0..=1, default_missing_value = "true")]
    raw_s16: Option<bool>,
    /// Sample rate of --raw-s16 in Hz. Default 8000.
    #[arg(help_heading = "Sound and receivers", long)]
    sample_rate: Option<u32>,
    /// RTL-SDR receiver through rtl_tcp, as host:port. --rtl-width sets how
    /// much around the center is decoded.
    #[arg(help_heading = "Sound and receivers", long)]
    rtl_tcp: Option<String>,
    /// Decode a band from an I/Q stream on this computer, such as FathomSDR's:
    /// 127.0.0.1:7312 for all of it, or 127.0.0.1:7312@7030 for 24 kHz
    /// around 7030 kHz (@7030/48 for 48 kHz). tci://ADDR:PORT/RECEIVER reads
    /// a network radio that speaks TCI, and rtl_tcp://ADDR:PORT@7030 a
    /// dongle, which is tuned there. kiwi://HOST@7030 reads 12 kHz from a
    /// KiwiSDR on the network. In a build with SoapySDR,
    /// soapy://driver=NAME,serial=NUMBER@7030 reads a receiver on this
    /// computer; `fathom receivers` lists them. Repeat for more bands. All
    /// their spots go to the one telnet port. Off by default.
    #[arg(
        help_heading = "Sound and receivers",
        long,
        value_name = "ADDR[@KHZ[/WIDTH]]"
    )]
    iq_stream: Vec<String>,
    /// Show the spots heard with a tci:// radio on that radio's own
    /// display. Off by default.
    #[arg(help_heading = "Sound and receivers", long, action = clap::ArgAction::Set, num_args = 0..=1, default_missing_value = "true")]
    radio_spots: Option<bool>,
    /// Send the waterfall's lines as UDP datagrams to another program at
    /// this address, on this computer or a private network. Off by default.
    #[arg(
        help_heading = "Connections from programs",
        long,
        value_name = "ADDR:PORT"
    )]
    spectrum_udp: Option<String>,
    /// Center frequency of the RTL-SDR receiver in Hz. Default 14025000, the CW
    /// part of 20 m.
    #[arg(help_heading = "Sound and receivers", long)]
    center_hz: Option<u64>,
    /// Sample rate of the RTL-SDR receiver in Hz. Default 240000.
    #[arg(help_heading = "Sound and receivers", long)]
    rtl_rate: Option<u32>,
    /// How much of the band around the center to decode, in kHz: 24 to 192.
    /// Default 24. More needs more of the processor.
    #[arg(help_heading = "Sound and receivers", long, value_name = "KHZ")]
    rtl_width: Option<u32>,
    /// Tuner gain in dB. Omit for automatic gain.
    #[arg(help_heading = "Sound and receivers", long)]
    rtl_gain: Option<f32>,
    /// The automatic gain control of the RTL2832 chip. `--rtl-agc false` turns
    /// it off.
    #[arg(help_heading = "Sound and receivers", long, action = clap::ArgAction::Set, num_args = 0..=1, default_missing_value = "true")]
    rtl_agc: Option<bool>,
    /// Direct sampling, for shortwave on some receivers: 0 off, 1 input I, 2
    /// input Q. Default 2.
    #[arg(help_heading = "Sound and receivers", long)]
    rtl_direct: Option<u8>,
    /// Frequency correction of the receiver in parts per million.
    #[arg(help_heading = "Sound and receivers", long)]
    rtl_ppm: Option<i32>,
    /// How readily a weak signal is decoded. Above 1 finds more signals and
    /// more errors. Default 1.
    #[arg(help_heading = "Decoding", long)]
    sensitivity: Option<f32>,
    /// Noise blanker against clicks: off, low, medium, high. Default off.
    #[arg(help_heading = "Decoding", long)]
    noise_blanker: Option<String>,
    /// Correct gain and phase differences between I and Q, which show as mirror
    /// images. For rtl_tcp and I/Q streams. Off by default.
    #[arg(help_heading = "Decoding", long, action = clap::ArgAction::Set, num_args = 0..=1, default_missing_value = "true")]
    iq_balance: Option<bool>,
    /// Hide signals and spots weaker than this, in dB. Default 3. 0 hides none.
    #[arg(help_heading = "Decoding", long)]
    squelch_db: Option<f32>,
    /// Decoder threads. Default 0: one for each processor core but one.
    #[arg(help_heading = "Decoding", long)]
    decode_workers: Option<usize>,
    /// Sample rate of the sound card in Hz. Without it, the card's own rate is
    /// used.
    #[arg(help_heading = "Sound and receivers", long)]
    audio_rate: Option<u32>,
    /// How much to log: error, warn, info, debug, trace. Default info.
    #[arg(long)]
    log_level: Option<String>,
    /// Also write the log to this file.
    #[arg(long)]
    log_file: Option<PathBuf>,
    /// CW pitch of the radio in Hz. Default 600.
    #[arg(help_heading = "Decoding", long)]
    pitch_hz: Option<f64>,
    /// cw, cw-r, usb, lsb, or auto, which follows the radio's mode. Default
    /// auto.
    #[arg(help_heading = "Decoding", long)]
    sideband: Option<String>,
    /// What the radio's frequency shows: carrier (usual in CW), suppressed
    /// (usual in SSB), or auto. Default auto.
    #[arg(help_heading = "Decoding", long)]
    dial_reference: Option<String>,
    /// How often a call must be decoded before it is spotted, when it is not in
    /// the call list. Default 2.
    #[arg(help_heading = "Spots", long)]
    copies: Option<u32>,
    /// The same for a call in the call list. Default 1.
    #[arg(help_heading = "Spots", long)]
    master_copies: Option<u32>,
    /// How long a decoded call counts toward a spot, in seconds. Default 600.
    #[arg(help_heading = "Spots", long)]
    confirm_secs: Option<u64>,
    /// Calls farther apart than this are different spots, in kHz. Default 0.2.
    #[arg(help_heading = "Spots", long)]
    confirm_khz: Option<f64>,
    /// List of known calls (Super Check Partial, MASTER.SCP).
    #[arg(help_heading = "Spots", long)]
    master_scp: Option<PathBuf>,
    /// Password that telnet clients must give.
    #[arg(help_heading = "Connections from programs", long)]
    telnet_password: Option<String>,
    /// Your grid square.
    #[arg(help_heading = "Spots", long)]
    grid: Option<String>,
    /// Your location, as telnet clients see it.
    #[arg(help_heading = "Spots", long)]
    qth: Option<String>,
    /// Minutes of sound to keep for Decode again on the page, 0 to 10. Default
    /// 2 with --browser. At most 64 MB, so wide I/Q keeps less.
    #[arg(help_heading = "Decoding", long)]
    keep_minutes: Option<u32>,
    /// Upload confirmed spots to PSK Reporter (needs --call and --grid). Off by default.
    #[arg(help_heading = "Spots", long, action = clap::ArgAction::Set, num_args = 0..=1, default_missing_value = "true")]
    psk_reporter: Option<bool>,
    /// Your antenna, as PSK Reporter shows it, such as "Inverted V".
    #[arg(help_heading = "Spots", long)]
    antenna: Option<String>,
    /// Secret that clients on other computers must send before they can change
    /// the radio or send sound.
    #[arg(help_heading = "Connections from programs", long)]
    api_token: Option<String>,
    /// Start rigctld for the radio and keep it running. Its settings are
    /// --rigctld-* or the [rigctld] table of the settings file. A rigctld that
    /// already runs at the address is used instead. Off by default.
    #[arg(help_heading = "Radio control", long, action = clap::ArgAction::Set, num_args = 0..=1, default_missing_value = "true")]
    start_rigctld: Option<bool>,
    /// Hamlib model number of the radio. `fathom rig-models` lists them.
    #[arg(help_heading = "Radio control", long)]
    rigctld_model: Option<u32>,
    /// Radio port for the managed rigctld: a serial port (/dev/ttyUSB0,
    /// Port of the radio: a serial port (/dev/ttyUSB0, COM3), or host:port of a
    /// radio on the network.
    #[arg(help_heading = "Radio control", long)]
    rigctld_device: Option<String>,
    /// Serial speed in bits per second. Without it, the model's default is
    /// used.
    #[arg(help_heading = "Radio control", long)]
    rigctld_baud: Option<u32>,
    /// The rigctld program, if it is not on PATH or in the usual install
    /// folders.
    #[arg(help_heading = "Radio control", long)]
    rigctld_path: Option<String>,
}

#[derive(Subcommand)]
enum Command {
    /// Write a test recording with made-up CW signals to a WAV file.
    Generate {
        /// WAV file to write.
        output: PathBuf,
        /// A station as HZ:WPM:TEXT, such as "700:20:CQ DE N0CALL". Repeat it for up to 20.
        #[arg(long = "station", value_name = "HZ:WPM:TEXT")]
        stations: Vec<String>,
        /// Strength of each station above the noise of the whole passband, in dB.
        #[arg(
            long,
            default_value_t = 15.0,
            allow_negative_numbers = true,
            requires = "stations"
        )]
        snr: f32,
    },
    /// Learn Morse: make lessons and score your copy or your sending.
    #[command(subcommand)]
    Practice(fathom_server::learn::PracticeCommand),
    /// Send CW from the keyboard. Nothing is transmitted until you allow it.
    Send(fathom_server::send::SendArgs),
    /// Choose which phones and tablets may open the page and send CW.
    Devices(paired::DevicesArgs),
    /// List the SDR receivers that SoapySDR finds.
    Receivers,
    /// Decode a WAV file and print the text and the spots.
    Decode {
        /// WAV file to read.
        wav: PathBuf,
        /// Radio frequency of the recording, in kHz.
        #[arg(long, default_value_t = 7000.0)]
        dial_khz: f64,
        /// Your callsign, as the spotter in every spot.
        #[arg(long, default_value = "N0CALL")]
        call: String,
        /// CW pitch of the radio in Hz. A signal at this pitch is on the
        /// radio's frequency.
        #[arg(long, default_value_t = 600.0)]
        pitch_hz: f64,
        /// cw, cw-r, usb, lsb, or auto (CW when no radio mode is available).
        #[arg(long, default_value = "auto")]
        sideband: String,
        /// What the radio's frequency shows: carrier, suppressed, or auto, which
        /// is carrier in CW and suppressed in USB and LSB.
        #[arg(long, default_value = "auto")]
        dial_reference: String,
        /// How often a call must be decoded before it is spotted, when it is not
        /// in the call list.
        #[arg(long, default_value_t = 2)]
        copies: u32,
        /// The same for a call in the call list.
        #[arg(long, default_value_t = 1)]
        master_copies: u32,
        /// How long a decoded call counts toward a spot, in seconds.
        #[arg(long, default_value_t = 600)]
        confirm_secs: u64,
        /// Calls farther apart than this are different spots, in kHz.
        #[arg(long, default_value_t = 0.2)]
        confirm_khz: f64,
        /// List of known calls (Super Check Partial). Without it, data/MASTER.SCP
        /// is used if it exists.
        #[arg(long)]
        master_scp: Option<PathBuf>,
    },
    /// Decode live, and serve the spots and the web page to other programs.
    ///
    /// An option that you leave out comes from `--config` or `/etc/fathom.toml`, then from its
    /// default.
    Serve(Box<ServeArgs>),
    /// List the radio models that the installed Hamlib supports.
    RigModels {
        /// Show only makers and models that contain this text.
        search: Option<String>,
        /// The rigctld program to ask. Omit to look for one, else use the linked library.
        #[arg(long)]
        rigctld_path: Option<String>,
    },
    /// Measure the decoder. For developers.
    Bench {
        /// Also write the markdown table to this path.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Time a 192 kHz passband. Use a release build for the number that matters.
        #[arg(long)]
        cpu: bool,
        /// Score the cached code-practice recordings instead of the synthetic passbands.
        #[arg(long)]
        practice: bool,
        /// Directory from scripts/fetch-practice.sh.
        #[arg(long, default_value = "bench/cache/practice")]
        practice_dir: PathBuf,
        /// Manifest with URLs and checksums.
        #[arg(long, default_value = "bench/practice/manifest.json")]
        manifest: PathBuf,
        /// Decode only the first N seconds of each file.
        #[arg(long)]
        seconds: Option<f32>,
        /// Resample to 48 kHz first, as a browser does with a file it opens.
        #[arg(long)]
        browser_path: bool,
        /// Print this many characters of the copy and the answer.
        #[arg(long, default_value_t = 0)]
        preview: usize,
    },
}

#[derive(Clone)]
struct TunePrefs {
    pitch_hz: f64,
    sideband: String,
    dial_reference: String,
}

/// The open radio. The poller and a QSY share it: whoever comes second waits
/// for the other's command instead of finding no radio.
type SharedRadio = Arc<parking_lot::Mutex<Radio>>;

struct CatSession {
    link: Option<RadioLink>,
    radio: Option<SharedRadio>,
    /// `off`, `connected`, or `reconnecting`.
    state: String,
    error: Option<String>,
    frequency_hz: Option<f64>,
    mode: Option<String>,
    backend: Option<String>,
    detail: Option<String>,
    /// A connect or poll is in progress off this lock.
    busy: bool,
}

struct InputStatus {
    kind: String,
    /// `idle`, `starting`, `running`, or `reconnecting`.
    state: String,
    error: Option<String>,
}

struct AudioStatus {
    /// `off`, `running`, or `reconnecting`.
    state: String,
    device: Option<String>,
    sample_rate: Option<u32>,
    error: Option<String>,
}

struct AppState {
    analysis: Mutex<Option<Value>>,
    spots: broadcast::Sender<String>,
    live: broadcast::Sender<String>,
    /// Waterfall lines for another program.
    spectrum: Option<SpectrumOut>,
    spot_history: Arc<Mutex<SpotHistory>>,
    spotter: String,
    dial_khz: Arc<Mutex<f64>>,
    /// `SKIMMER/STATUS` colors and `SKIMMER/STOP` from a logger on the telnet port.
    logger: Arc<fathom_telnet::LoggerDesk>,
    cat: Mutex<CatSession>,
    tune: Mutex<Tune>,
    tune_prefs: Mutex<TunePrefs>,
    rtl_tune: Mutex<Option<std::sync::mpsc::Sender<u64>>>,
    quality: Mutex<CopyLedger>,
    master: MasterList,
    confirm: ConfirmConfig,
    input: Mutex<InputStatus>,
    audio: Mutex<AudioStatus>,
    /// Bumped by each switch. The capture thread records the generation it applied.
    audio_generation: Mutex<u64>,
    audio_applied: Mutex<u64>,
    audio_switch: Mutex<Option<Sender<AudioChoice>>>,
    audio_rate: Mutex<Option<u32>>,
    sensitivity: Mutex<f32>,
    noise_blanker: Mutex<BlankerLevel>,
    iq_balance: Mutex<bool>,
    /// What the decoder last measured of the I/Q input; `None` for real audio.
    iq_imbalance: Mutex<Option<IqImbalance>>,
    squelch_db: Mutex<Option<f32>>,
    /// Decoder threads asked for; 0 picks the default.
    decode_workers: usize,
    /// Threads the running decoder uses.
    decoder_threads: AtomicUsize,
    rtl_hf: Mutex<fathom_server::rtl::RtlHf>,
    rtl_hf_tx: Mutex<Option<std::sync::mpsc::Sender<fathom_server::rtl::RtlHf>>>,
    /// Why a live device change is refused. Empty when a sound card is allowed.
    capture_blocked: &'static str,
    api_token: Option<String>,
    auth_required: bool,
    config_path: Mutex<Option<PathBuf>>,
    telnet_addr: String,
    telnet_password_set: bool,
    telnet_ready: Arc<AtomicBool>,
    telnet_clients: Arc<AtomicUsize>,
    last_sample_ms: AtomicU64,
    /// When the input last went to "running", in Unix ms.
    running_since_ms: AtomicU64,
    /// The stall watchdog has reported the current stall.
    stall_reported: AtomicBool,
    /// Bands copied from I/Q streams. Empty for every other source.
    bands: Vec<Arc<BandLink>>,
    /// The band the page draws, by its place in `bands`.
    shown_band: AtomicUsize,
    /// What those bands sent to the cluster, so overlaps go out once.
    bands_sent: Mutex<SentSpots>,
    /// Spots from bands other than the first, for the next page update.
    bands_shown: Mutex<Vec<Spot>>,
    /// Audio waiting for the live decoder, while one is running.
    live_queue: Mutex<Option<Arc<LiveQueue>>>,
    /// Minutes of input kept for Copy again.
    keep_minutes: u32,
    /// PSK Reporter uploads; off unless turned on.
    psk: fathomcw_pskreporter::PskReporter,
    /// Confirmed spots for the suite station bus, when a station runs.
    station: fathom_server::station::StationSpots,
    psk_grid: Mutex<String>,
    psk_antenna: Mutex<String>,
    /// Bumped by `/api/rig/connect` so the poller stops waiting out the
    /// old link's backoff and tries the new one at once.
    cat_generation: AtomicU64,
    /// The rigctld this listener started, if `--start-rigctld` is on.
    rigctld: fathomcw_rig::RigctldManager,
    /// Its settings, kept so that pointing CAT back at it starts it again.
    rigctld_config: Option<fathomcw_rig::RigctldConfig>,
}

#[derive(Clone)]
struct AudioChoice {
    device: Option<String>,
    generation: u64,
}

enum CatTick {
    Idle,
    Connected,
    Retry,
    /// Another caller already owns the radio for this moment.
    InProgress,
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    match run().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("fathom: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Print a long text. A reader that stops early, such as `head`, ends it.
fn print_all(text: &str) -> std::io::Result<()> {
    use std::io::Write;
    match std::io::stdout().write_all(text.as_bytes()) {
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        done => done,
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    // 80 columns suit every terminal, as in the other Fathom programs.
    let matches = Cli::command().max_term_width(80).get_matches();
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(e) => e.exit(),
    };
    match cli.command {
        Command::Bench {
            out,
            cpu,
            practice,
            practice_dir,
            manifest,
            seconds,
            browser_path,
            preview,
        } => {
            let table = if practice {
                fathom_server::practice::practice_table(
                    &fathom_server::practice::PracticeOptions {
                        manifest,
                        cache: practice_dir,
                        limit_secs: seconds,
                        browser_path,
                        preview_chars: preview,
                    },
                )?
            } else {
                fathom_core::bench_table()
            };
            print!("{table}");
            if cpu {
                let row = fathom_core::bench_cpu(192_000, 1.5);
                println!(
                    "\n192 kHz passband: {audio:.2} s of audio, {channels} channels, {wall:.3} s wall, {ms:.1} ms/channel, {rt:.2}x realtime",
                    audio = row.audio_sec,
                    channels = row.channels,
                    wall = row.wall_sec,
                    ms = row.cpu_ms_per_channel,
                    rt = row.realtime,
                );
            }
            if let Some(path) = out {
                if let Some(parent) = path.parent() {
                    if !parent.as_os_str().is_empty() {
                        std::fs::create_dir_all(parent)?;
                    }
                }
                std::fs::write(&path, &table)?;
                println!("Wrote {}", path.display());
            }
        }
        Command::Practice(command) => println!("{}", fathom_server::learn::run(command)?),
        Command::Send(args) => fathom_server::send::run(&args)?,
        Command::Devices(args) => paired::run_devices(args)?,
        #[cfg(feature = "soapy")]
        Command::Receivers => {
            let found = fathom_server::receiver::list()?;
            if found.is_empty() {
                println!("No receivers found.");
            }
            found.iter().for_each(|line| println!("{line}"));
        }
        #[cfg(not(feature = "soapy"))]
        Command::Receivers => {
            return Err("this build has no SoapySDR. Build it with --features soapy".into());
        }
        Command::Generate {
            output,
            stations,
            snr,
        } => {
            let (audio, rate, expected) = if stations.is_empty() {
                fathom_core::demo_recording()
            } else {
                fathom_server::generate::passband(&stations, snr)?
            };
            if let Some(parent) = output.parent() {
                std::fs::create_dir_all(parent)?;
            }
            write_wav(&output, rate, &audio)
                .map_err(|e| format!("cannot write {}: {e}", output.display()))?;
            println!(
                "wrote {} ({} Hz, {} samples)",
                output.display(),
                rate,
                audio.len()
            );
            for station in expected {
                println!(
                    "  {:>4.0} Hz  {:>4.0} WPM  {:?}  {}",
                    station.freq_hz, station.wpm, station.fist, station.callsign
                );
            }
        }
        Command::Decode {
            wav,
            dial_khz,
            call,
            pitch_hz,
            sideband,
            dial_reference,
            copies,
            master_copies,
            confirm_secs,
            confirm_khz,
            master_scp,
        } => {
            let file = fathom_core::read_wav(&wav)
                .map_err(|e| format!("cannot read {}: {e}", wav.display()))?;
            let tune = tune_from_flags(pitch_hz, &sideband, &dial_reference, None)?;
            let opts = AnalyzeOptions {
                dial_khz,
                spotter: call.clone(),
                tune,
                ..AnalyzeOptions::default()
            };
            let master = MasterList::open(master_scp.as_deref())?;
            let confirm = confirm_config(copies, master_copies, confirm_secs, confirm_khz);
            let (analysis, _) = copy_recording(
                &file.samples,
                None,
                file.sample_rate,
                &opts,
                &mut CopyLedger::default(),
                unix_now(),
                &master,
                &confirm,
            );
            for channel in &analysis.channels {
                println!(
                    "{:7.1} Hz  {:4.1} WPM  {:4.1} dB  {}",
                    channel.frequency_hz, channel.wpm, channel.snr_db, channel.text
                );
            }
            if analysis.channels.is_empty() {
                println!("No Morse found.");
            }
            print_judged(&call, &analysis.spots);
        }
        Command::Serve(args) => {
            let ServeArgs {
                config,
                browser,
                pair,
                pair_dir,
                http,
                telnet,
                web,
                wav,
                dial_khz,
                call,
                cat,
                audio,
                audio_device,
                raw_s16,
                sample_rate,
                rtl_tcp,
                iq_stream,
                radio_spots,
                spectrum_udp,
                center_hz,
                rtl_rate,
                rtl_width,
                rtl_gain,
                rtl_agc,
                rtl_direct,
                rtl_ppm,
                sensitivity,
                noise_blanker,
                iq_balance,
                squelch_db,
                decode_workers,
                audio_rate,
                log_level,
                log_file,
                pitch_hz,
                sideband,
                dial_reference,
                copies,
                master_copies,
                confirm_secs,
                confirm_khz,
                master_scp,
                telnet_password,
                grid,
                qth,
                api_token,
                keep_minutes,
                psk_reporter,
                antenna,
                start_rigctld,
                rigctld_model,
                rigctld_device,
                rigctld_baud,
                rigctld_path,
            } = *args;
            let (file, config_path) = config::load_config(config)?;
            let settings = config::resolve(
                &ServeOverrides {
                    browser,
                    pair,
                    pair_dir,
                    http,
                    telnet,
                    web,
                    wav,
                    dial_khz,
                    call,
                    cat,
                    audio,
                    audio_device,
                    raw_s16,
                    sample_rate,
                    rtl_tcp,
                    iq_stream,
                    radio_spots,
                    spectrum_udp,
                    center_hz,
                    rtl_rate,
                    rtl_width,
                    rtl_gain,
                    rtl_agc,
                    rtl_direct,
                    rtl_ppm,
                    sensitivity,
                    noise_blanker,
                    iq_balance,
                    squelch_db,
                    decode_workers,
                    audio_rate,
                    log_level,
                    log_file,
                    pitch_hz,
                    sideband,
                    dial_reference,
                    copies,
                    master_copies,
                    confirm_secs,
                    confirm_khz,
                    master_scp,
                    telnet_password,
                    grid,
                    qth,
                    api_token,
                    keep_minutes,
                    psk_reporter,
                    antenna,
                    start_rigctld,
                    rigctld_model,
                    rigctld_device,
                    rigctld_baud,
                    rigctld_path,
                },
                &file,
                config_path,
            )?;
            return serve(settings).await;
        }
        Command::RigModels {
            search,
            rigctld_path,
        } => {
            let (models, source) =
                fathomcw_rig::radio_models(rigctld_path.as_deref().unwrap_or(""));
            let mut list = format!("# {} models from {source}\n", models.len());
            for row in fathomcw_rig::search_models(&models, search.as_deref().unwrap_or("")) {
                list += &format!(
                    "{:>6}  {:<24} {:<26} {}\n",
                    row.id, row.maker, row.model, row.status
                );
            }
            print_all(&list)?;
        }
    }
    Ok(())
}

async fn serve(args: ServeSettings) -> Result<(), Box<dyn std::error::Error>> {
    init_log(&args.log_level, args.log_file.as_deref());
    let (spots_tx, _) = broadcast::channel::<String>(64);
    let (live_tx, _) = broadcast::channel::<String>(128);
    let spot_history = Arc::new(Mutex::new(SpotHistory::new()));
    let dial_khz = Arc::new(Mutex::new(args.dial_khz));
    let rigctld = fathomcw_rig::RigctldManager::new();
    let paired = args.paired.as_ref().map(Paired::open).transpose()?;
    if args.rigctld.is_some() || paired.is_some() {
        // The stop handler goes in first, so a stop at any moment also stops
        // rigctld and unkeys.
        stop_on_exit(rigctld.clone(), paired.clone());
    }
    if let Some(config) = args.rigctld.clone() {
        // Ports open at once; rigctld settles in the background and
        // /api/health reports it.
        let manager = rigctld.clone();
        tokio::task::spawn_blocking(move || {
            manager.start(config, Duration::ZERO);
            report_rigctld(&manager.wait_settled(Duration::from_secs(30)));
        });
    }
    let cat_link = match &args.cat {
        Some(text) => Some(RadioLink::parse(text)?),
        None => None,
    };
    if cat_link.is_some() {
        println!(
            "CAT {} — connecting in the background (the listener stays up if the rig is off)",
            args.cat.as_deref().unwrap_or("")
        );
    }
    let prefs = TunePrefs {
        pitch_hz: args.pitch_hz,
        sideband: args.sideband.clone(),
        dial_reference: args.dial_reference.clone(),
    };
    let tune = tune_from_flags(args.pitch_hz, &args.sideband, &args.dial_reference, None)?;
    println!(
        "sidetone {:.0} Hz, {}, {} dial",
        tune.pitch_hz,
        tune.sideband.label(),
        if tune.dial == DialReference::Carrier {
            "carrier"
        } else {
            "suppressed-carrier"
        }
    );

    let confirm = confirm_config(
        args.copies,
        args.master_copies,
        args.confirm_secs,
        args.confirm_khz,
    );
    let master = MasterList::open(args.master_scp.as_deref())?;
    if master.is_empty() {
        println!(
            "no Master.scp loaded; every call needs {} copies",
            confirm.copies
        );
    } else {
        println!(
            "Master.scp {} calls; known calls need {} copy, others need {}",
            master.len(),
            confirm.master_copies,
            confirm.copies
        );
    }
    let mut quality = CopyLedger::default();
    let mut analysis = None;
    let mut source = live_source(&args);
    if let Some(path) = &args.wav {
        let file = fathom_core::read_wav(path)?;
        let opts = AnalyzeOptions {
            dial_khz: args.dial_khz,
            spotter: args.call.clone(),
            tune,
            ..AnalyzeOptions::default()
        };
        let (decoded, publish) = copy_recording(
            &file.samples,
            None,
            file.sample_rate,
            &opts,
            &mut quality,
            unix_now(),
            &master,
            &confirm,
        );
        for spot in &publish {
            let line = format_cluster_spot_now(&args.call, spot);
            println!("{line}");
            spot_history.lock().push(line.clone());
            let _ = spots_tx.send(line);
        }
        analysis = Some(serde_json::to_value(&decoded)?);
        source = format!("file {}", path.display());
        println!(
            "copied {} channel(s) from {}",
            decoded.channels.len(),
            path.display()
        );
    }

    let spectrum = args
        .spectrum_udp
        .map(|to| {
            SpectrumOut::open(to)
                .map_err(|e| format!("cannot send the spectrum to {to}: {e}"))
                .inspect(|_| println!("sending the spectrum to {to} (UDP)"))
        })
        .transpose()?;
    let telnet_ready = Arc::new(AtomicBool::new(false));
    let telnet_clients = Arc::new(AtomicUsize::new(0));
    let input_state = if source.starts_with("file ") || source == "idle" {
        "idle"
    } else {
        "starting"
    };
    let state = Arc::new(AppState {
        analysis: Mutex::new(analysis),
        spots: spots_tx.clone(),
        live: live_tx,
        spectrum,
        spot_history: Arc::clone(&spot_history),
        spotter: args.call.clone(),
        dial_khz: Arc::clone(&dial_khz),
        logger: Arc::new(fathom_telnet::LoggerDesk::new()),
        cat: Mutex::new(CatSession {
            state: if cat_link.is_some() {
                "reconnecting".into()
            } else {
                "off".into()
            },
            link: cat_link,
            radio: None,
            error: None,
            frequency_hz: None,
            mode: None,
            backend: None,
            detail: None,
            busy: false,
        }),
        tune: Mutex::new(tune),
        tune_prefs: Mutex::new(prefs),
        rtl_tune: Mutex::new(None),
        quality: Mutex::new(quality),
        master,
        confirm,
        input: Mutex::new(InputStatus {
            kind: source.clone(),
            state: input_state.into(),
            error: None,
        }),
        audio: Mutex::new(AudioStatus {
            state: "off".into(),
            device: None,
            sample_rate: None,
            error: None,
        }),
        audio_generation: Mutex::new(0),
        audio_applied: Mutex::new(0),
        audio_switch: Mutex::new(None),
        audio_rate: Mutex::new(args.audio_rate),
        sensitivity: Mutex::new(args.sensitivity),
        noise_blanker: Mutex::new(args.noise_blanker),
        iq_balance: Mutex::new(args.iq_balance),
        iq_imbalance: Mutex::new(None),
        squelch_db: Mutex::new(args.squelch_db),
        decode_workers: args.decode_workers,
        decoder_threads: AtomicUsize::new(0),
        rtl_hf: Mutex::new(fathom_server::rtl::RtlHf {
            gain_db: args.rtl_gain,
            agc: args.rtl_agc,
            direct_sampling: args.rtl_direct,
            ppm: args.rtl_ppm,
        }),
        rtl_hf_tx: Mutex::new(None),
        capture_blocked: capture_block_reason(&args),
        api_token: args.api_token.clone(),
        auth_required: config::bind_requires_token(args.http),
        config_path: Mutex::new(args.config_path.clone()),
        telnet_addr: args.telnet.to_string(),
        telnet_password_set: !args.telnet_password.is_empty(),
        telnet_ready: Arc::clone(&telnet_ready),
        telnet_clients: Arc::clone(&telnet_clients),
        last_sample_ms: AtomicU64::new(0),
        running_since_ms: AtomicU64::new(0),
        stall_reported: AtomicBool::new(false),
        bands: if live_source(&args) == STREAM_SOURCE {
            band_links(&args.iq_stream, args.radio_spots, args.rtl_rate)
        } else {
            Vec::new()
        },
        shown_band: AtomicUsize::new(0),
        bands_sent: Mutex::new(SentSpots::default()),
        bands_shown: Mutex::new(Vec::new()),
        live_queue: Mutex::new(None),
        keep_minutes: args.keep_minutes,
        psk: fathomcw_pskreporter::PskReporter::start(concat!(
            "Fathom ",
            env!("CARGO_PKG_VERSION")
        )),
        station: fathom_server::station::StationSpots::start(fathom_server::station::default_addr()),
        psk_grid: Mutex::new(args.grid.clone()),
        psk_antenna: Mutex::new(args.antenna.clone()),
        cat_generation: AtomicU64::new(0),
        rigctld,
        rigctld_config: args.rigctld.clone(),
    });
    if args.psk_reporter {
        match state
            .psk
            .configure(true, &args.call, &args.grid, &args.antenna)
        {
            Ok(_) => println!(
                "PSK Reporter on: reporting as {} in {}",
                args.call, args.grid
            ),
            Err(err) => eprintln!("PSK Reporter stays off: {err}"),
        }
    }

    let telnet_addr = args.telnet.to_string();
    let telnet_tx = spots_tx.clone();
    let telnet_history = Arc::clone(&spot_history);
    let telnet_identity = TelnetIdentity {
        spotter: Arc::new(parking_lot::Mutex::new(args.call.clone())),
        version: env!("CARGO_PKG_VERSION").into(),
        password: if args.telnet_password.is_empty() {
            None
        } else {
            Some(args.telnet_password.clone())
        },
        grid: args.grid.clone(),
        qth: args.qth.clone(),
        dial_khz: Arc::clone(&dial_khz),
        logger: Arc::clone(&state.logger),
        stats: Arc::new(parking_lot::Mutex::new(Vec::new())),
    };
    let telnet_ready_task = Arc::clone(&telnet_ready);
    let telnet_clients_task = Arc::clone(&telnet_clients);
    let (qsy_tx, qsy_rx) = std::sync::mpsc::channel::<telnet::QsyRequest>();
    let qsy_state = Arc::clone(&state);
    std::thread::spawn(move || {
        while let Ok((hz, reply)) = qsy_rx.recv() {
            let _ = reply.send(apply_skimmer_qsy(&qsy_state, hz));
        }
    });
    tokio::spawn(async move {
        if let Err(err) = telnet::serve(
            telnet_addr,
            telnet_tx,
            telnet_history,
            telnet_identity,
            telnet_ready_task,
            telnet_clients_task,
            Some(qsy_tx),
        )
        .await
        {
            tracing::error!(%err, "telnet stopped");
        }
    });

    spawn_cat_poll(state.clone());
    spawn_stall_watch(state.clone());

    if args.audio || args.audio_device.is_some() {
        if let Err(err) = switch_audio(&state, args.audio_device.clone()).await {
            eprintln!("audio: {err}; will keep trying");
        }
    } else if args.raw_s16 {
        println!("reading s16le mono on stdin at {} Hz", args.sample_rate);
        set_input(&state, "stdin pcm", "running", None);
        let rate = args.sample_rate;
        let state = state.clone();
        let queue = Arc::new(live_queue(&state, rate, false));
        *state.live_queue.lock() = Some(Arc::clone(&queue));
        // The reader only queues, so the pipe or socket never backs up while
        // a rescan runs.
        let reader_queue = Arc::clone(&queue);
        let reader_state = Arc::clone(&state);
        std::thread::spawn(move || {
            use std::io::Read;
            let stdin = std::io::stdin();
            let mut handle = stdin.lock();
            let mut buf = [0_u8; 4096];
            let mut pending = Vec::new();
            loop {
                let n = handle.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break;
                }
                pending.extend_from_slice(&buf[..n]);
                let (samples, used) = pcm_s16le(&pending);
                pending.drain(..used);
                reader_queue.push_real(heard_now(&reader_state, false), &samples);
            }
            reader_queue.close();
        });
        tokio::task::spawn_blocking(move || {
            let mut monitor = Monitor::new(live_config(&state, rate, false));
            loop {
                match queue.take(Duration::from_secs(1)) {
                    Some(taken) => decode_live(&state, &queue, &mut monitor, taken, false, None),
                    None if queue.is_closed() => break,
                    None => {}
                }
            }
            set_input(&state, "stdin pcm", "idle", Some("stdin closed".into()));
        });
    } else if let Some(addr) = args.rtl_tcp.clone() {
        spawn_rtl(
            state.clone(),
            addr,
            args.center_hz,
            args.rtl_rate,
            args.rtl_width,
        );
    } else {
        spawn_streams(&state);
    }

    if let Some(path) = state.config_path.lock().as_ref() {
        println!("config  {}", path.display());
    }
    println!("telnet  {}", args.telnet);
    println!("source  {source}");
    if let Some(paired) = paired {
        let app = router(state.clone(), args.web.clone());
        tokio::spawn(async move {
            if let Err(err) = paired.serve(app).await {
                eprintln!("paired devices: {err}");
            }
        });
    }
    if !args.browser {
        println!("browser access off (add --browser or `browser = true` to serve the web page)");
        std::future::pending::<()>().await;
        return Ok(());
    }
    if state.auth_required {
        if state.api_token.is_some() {
            println!("network clients must send the API token to change the radio or upload audio");
        } else {
            eprintln!(
                "HTTP is not loopback and no API token is set; only this machine can change the radio"
            );
        }
    }

    let app = router(state.clone(), args.web.clone());
    println!("web page  http://{}", args.http);
    let listener = tokio::net::TcpListener::bind(args.http).await?;
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}

fn router(state: Arc<AppState>, web: PathBuf) -> Router {
    let index = web.join("index.html");
    let files = ServeDir::new(&web).not_found_service(ServeFile::new(index));
    let mutating = Router::new()
        .route("/api/analyze", post(analyze_body))
        .route("/api/offline", post(offline_body))
        .route("/api/rig/frequency", post(set_frequency))
        .route("/api/rig/qsy", post(qsy))
        .route("/api/rig/connect", post(connect_rig))
        .route("/api/rig/test", post(test_rig))
        .route("/api/tune", post(set_tune))
        .route("/api/audio/device", post(set_audio_device))
        .route("/api/listener", post(set_listener))
        .route("/api/click", post(click_call))
        .route("/api/pick", post(send_pick))
        .route("/api/recent", post(recent_audio))
        .route_layer(middleware::from_fn_with_state(state.clone(), require_token));
    Router::new()
        .route("/api/health", get(health))
        .route("/api/logger", get(logger_status))
        .route("/api/session", get(session))
        .route("/api/analysis", get(analysis_json))
        .route("/api/presets", get(presets))
        .route("/api/devices", get(devices))
        .route("/api/rig", get(rig_status))
        .route("/api/serial-ports", get(serial_port_list))
        .route("/ws", get(ws))
        .merge(mutating)
        .fallback_service(files)
        .layer(DefaultBodyLimit::max(UPLOAD_LIMIT))
        .with_state(state)
}

fn current_tune(state: &AppState, complex: bool) -> Tune {
    let mut tune = *state.tune.lock();
    tune.source = if complex {
        BandSource::Iq
    } else {
        BandSource::Audio
    };
    tune
}

fn live_config(state: &AppState, sample_rate: u32, complex: bool) -> MonitorConfig {
    let dial = *state.dial_khz.lock();
    MonitorConfig {
        sample_rate,
        dial_khz: dial,
        sensitivity: *state.sensitivity.lock(),
        spotter: state.spotter.clone(),
        complex,
        time_utc: None,
        tune: current_tune(state, complex),
        noise_blanker: *state.noise_blanker.lock(),
        workers: state.decode_workers,
        squelch_db: squelch_now(state),
    }
}

/// The listener's squelch in dB, 0 when it is off.
fn squelch_now(state: &AppState) -> f32 {
    state.squelch_db.lock().unwrap_or(0.0).max(0.0)
}

/// A queue for one input, which also keeps what Copy again may ask for.
fn live_queue(state: &AppState, rate: u32, iq: bool) -> LiveQueue {
    let limit = recent::LIMIT_BYTES / state.bands.len().max(1);
    LiveQueue::new(rate, live::MAX_BEHIND_SEC).with_recent(Recent::new(
        rate,
        iq,
        state.keep_minutes * 60,
        limit,
    ))
}

/// The queues of every input running now.
fn live_queues(state: &AppState) -> Vec<Arc<LiveQueue>> {
    if state.bands.is_empty() {
        return state.live_queue.lock().iter().cloned().collect();
    }
    let queue = |band: &Arc<BandLink>| band.status.lock().queue.clone();
    state.bands.iter().filter_map(queue).collect()
}

/// What Copy again can reach back to.
fn recent_value(state: &AppState) -> Value {
    let held = live_queues(state)
        .iter()
        .filter_map(|queue| queue.recent().map(Recent::seconds))
        .fold(0.0, f64::max);
    json!({ "keepMinutes": state.keep_minutes, "seconds": (held * 10.0).round() / 10.0 })
}

/// Decode one batch from the live queue and publish the result.
fn decode_live(
    state: &AppState,
    queue: &LiveQueue,
    monitor: &mut Monitor,
    taken: live::Taken,
    complex: bool,
    band: Option<&BandLink>,
) {
    if taken.dropped > 0 {
        monitor.note_gap();
        // At most one line every ten seconds while it keeps happening.
        static LAST_WARN_MS: AtomicU64 = AtomicU64::new(0);
        let now = unix_now_ms();
        if now.saturating_sub(LAST_WARN_MS.load(Ordering::Relaxed)) >= 10_000 {
            LAST_WARN_MS.store(now, Ordering::Relaxed);
            let lag = queue.stats();
            tracing::warn!(
                dropped_total_sec = lag.dropped_sec,
                max_behind_sec = queue.max_behind_sec(),
                "decoder fell behind; dropping the oldest audio"
            );
        }
    }
    monitor.set_sensitivity(*state.sensitivity.lock());
    monitor.set_noise_blanker(*state.noise_blanker.lock());
    monitor.set_iq_balance(*state.iq_balance.lock());
    // Squelched carriers are not read again until a re-test, so channels
    // nobody sees cost no decoding time.
    monitor.set_squelch_db(squelch_now(state));
    let started = std::time::Instant::now();
    let samples = taken.samples();
    let mut channels = monitor.channels().len();
    for segment in taken.segments {
        if segment.retuned {
            monitor.forget_recent(queue.settle_sec());
        }
        monitor.set_tune(segment.heard.tune);
        monitor.set_dial_khz(segment.heard.dial_khz);
        band.map_or(&state.quality, |band| &band.ledger)
            .lock()
            .set_heard_span(Some(monitor.heard_span_khz()));
        let update = if complex {
            monitor.push_iq(&segment.i, &segment.q)
        } else {
            monitor.push_real(&segment.i)
        };
        channels = update.channels.len();
        publish_live(state, update, band);
    }
    if band.is_none_or(|band| shown(state, band)) {
        *state.iq_imbalance.lock() = if complex {
            monitor.iq_imbalance()
        } else {
            None
        };
    }
    queue.note_decode(samples, started.elapsed(), channels);
    state
        .decoder_threads
        .store(monitor.workers(), Ordering::Relaxed);
}

/// The dial and tune audio arriving now is heard on.
fn heard_now(state: &AppState, complex: bool) -> Heard {
    Heard {
        dial_khz: *state.dial_khz.lock(),
        tune: current_tune(state, complex),
    }
}

fn decoder_value(state: &AppState) -> Value {
    let Some(queue) = state.live_queue.lock().clone() else {
        return Value::Null;
    };
    let mut value = queue_value(&queue);
    value["workers"] = json!(state.decoder_threads.load(Ordering::Relaxed));
    value
}

/// How far behind one decoder is and what its blocks cost.
fn queue_value(queue: &LiveQueue) -> Value {
    let lag = queue.stats();
    let round = |value: f32, per: f64| (f64::from(value) * per).round() / per;
    json!({
        "behindSec": round(lag.behind_sec, 100.0),
        "droppedSec": round(lag.dropped_sec, 10.0),
        "load": round(lag.load, 100.0),
        "maxBehindSec": round(queue.max_behind_sec(), 10.0),
        "settleSec": round(queue.settle_sec(), 10.0),
        "retunes": lag.retunes,
        "channels": lag.channels,
        "blockMs": round(lag.block_ms, 10.0),
        "blockMsAvg": round(lag.block_ms_avg, 10.0),
        "blockMsPeak": round(lag.block_ms_peak, 10.0),
        "blockSec": round(lag.block_sec, 100.0),
    })
}

/// Most spots kept from other bands while the first has no update to carry
/// them.
const MAX_BAND_SPOTS: usize = 500;

fn publish_live(state: &AppState, mut update: fathom_core::MonitorUpdate, band: Option<&BandLink>) {
    note_sample(state);
    if let Some(floor) = state.squelch_db.lock().filter(|floor| *floor > 0.0) {
        update.channels.retain(|channel| channel.snr_db >= floor);
        update.spots.retain(|spot| spot.snr_db >= floor);
    }
    let ledger = band.map_or(&state.quality, |band| &band.ledger);
    let mut judged = judge(state, ledger, &update.spots);
    if let Some(band) = band {
        let mut sent = state.bands_sent.lock();
        judged.publish.retain(|spot| {
            sent.first(
                &spot.callsign,
                spot.frequency_khz,
                unix_now(),
                state.confirm.tolerance_khz,
                state.confirm.window_secs,
            )
        });
        band.status.lock().spots += judged.publish.len() as u64;
        band.show(&judged.publish);
    }
    send_cluster(state, &judged.publish);
    if band.is_some_and(|band| !shown(state, band)) {
        // The page draws one passband in full, so this band adds its spots and
        // a small picture.
        if let Some(line) = band.and_then(|band| band_line(&update, band.index)) {
            let _ = state.live.send(line.to_string());
        }
        let mut shown = state.bands_shown.lock();
        shown.extend(judged.spots);
        let extra = shown.len().saturating_sub(MAX_BAND_SPOTS);
        shown.drain(..extra);
        return;
    }
    if let Some(out) = &state.spectrum {
        out.send(&update);
    }
    update.spots = judged.spots;
    update.spots.append(&mut state.bands_shown.lock());
    for channel in &mut update.channels {
        channel.chars.clear();
    }
    let Ok(value) = serde_json::to_value(&update) else {
        return;
    };
    let payload = json!({
        "type": "update",
        "update": value,
        "tune": tune_value(state),
    });
    *state.analysis.lock() = Some(payload.clone());
    let _ = state.live.send(payload.to_string());
}

fn spawn_cat_poll(state: Arc<AppState>) {
    tokio::spawn(async move {
        let mut outage = fathomcw_rig::Outage::default();
        let mut announced = false;
        loop {
            let tick = {
                let state = Arc::clone(&state);
                match tokio::task::spawn_blocking(move || service_cat(&state)).await {
                    Ok(tick) => tick,
                    Err(_) => CatTick::Retry,
                }
            };
            match tick {
                CatTick::Idle => {
                    outage.clear();
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                CatTick::Connected => {
                    if !announced {
                        announced = true;
                        let cat = state.cat.lock();
                        println!(
                            "CAT connected — {} {}{}",
                            cat.backend.as_deref().unwrap_or(""),
                            cat.detail.as_deref().unwrap_or(""),
                            cat.frequency_hz
                                .map(|hz| format!(
                                    "  {:.3} kHz {}",
                                    hz / 1000.0,
                                    cat.mode.as_deref().unwrap_or("")
                                ))
                                .unwrap_or_default()
                        );
                    }
                    outage.clear();
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                CatTick::Retry => {
                    announced = false;
                    let err = state
                        .cat
                        .lock()
                        .error
                        .clone()
                        .unwrap_or_else(|| "rig not connected".into());
                    let delay = outage.fail();
                    eprintln!("CAT: {err}; retrying in {}s", delay.as_secs());
                    // A new link from /api/rig/connect cuts the wait short.
                    let generation = state.cat_generation.load(Ordering::Relaxed);
                    let until = tokio::time::Instant::now() + delay;
                    while tokio::time::Instant::now() < until {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        if state.cat_generation.load(Ordering::Relaxed) != generation {
                            outage.clear();
                            break;
                        }
                    }
                }
                CatTick::InProgress => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
        }
    });
}

fn service_cat(state: &AppState) -> CatTick {
    {
        let mut cat = state.cat.lock();
        if cat.busy {
            return CatTick::InProgress;
        }
        cat.busy = true;
    }
    let tick = service_cat_unlocked(state);
    state.cat.lock().busy = false;
    tick
}

/// Radio I/O happens without the CAT lock so status, audio, and QSY are not stuck behind a connect.
fn service_cat_unlocked(state: &AppState) -> CatTick {
    let link = {
        let mut cat = state.cat.lock();
        if cat.link.is_none() {
            cat.state = "off".into();
            cat.error = None;
            cat.radio = None;
            return CatTick::Idle;
        }
        cat.link.clone().expect("link")
    };
    let radio = {
        let cat = state.cat.lock();
        if cat.link.as_ref() != Some(&link) {
            return CatTick::Retry;
        }
        cat.radio.clone()
    };
    let radio = match radio {
        Some(radio) => radio,
        None => match Radio::open(link.clone()) {
            Ok(opened) => Arc::new(parking_lot::Mutex::new(opened)),
            Err(err) => {
                let mut cat = state.cat.lock();
                if cat.link.as_ref() == Some(&link) {
                    cat.radio = None;
                    cat.state = "reconnecting".into();
                    cat.error = Some(err);
                    cat.frequency_hz = None;
                    cat.mode = None;
                }
                return CatTick::Retry;
            }
        },
    };
    // Only the radio is locked for the round trip, never the session: a QSY
    // meanwhile waits a few milliseconds for this read and then tunes.
    let (info, hz, mode) = {
        let mut held = radio.lock();
        let info = held.info().clone();
        let hz = held.frequency_hz();
        let mode = if hz.is_ok() {
            held.mode()
        } else {
            Err("mode was not read".into())
        };
        (info, hz, mode)
    };
    let mut cat = state.cat.lock();
    if cat.link.as_ref() != Some(&link) {
        return CatTick::Retry;
    }
    let ours = |cat: &CatSession| {
        cat.radio
            .as_ref()
            .is_none_or(|current| Arc::ptr_eq(current, &radio))
    };
    let hz = match hz {
        Ok(hz) => hz,
        Err(err) => {
            if ours(&cat) {
                cat.radio = None;
                cat.state = "reconnecting".into();
                cat.error = Some(err);
                cat.frequency_hz = None;
                cat.mode = None;
            }
            return CatTick::Retry;
        }
    };
    let mode = match mode {
        Ok(mode) => mode,
        Err(err) => {
            if ours(&cat) {
                cat.radio = None;
                cat.state = "reconnecting".into();
                cat.error = Some(err);
                cat.frequency_hz = None;
                cat.mode = None;
            }
            return CatTick::Retry;
        }
    };
    cat.radio = Some(radio);
    cat.backend = Some(info.backend);
    cat.detail = Some(info.detail);
    cat.frequency_hz = Some(hz);
    cat.mode = Some(mode.clone());
    cat.state = "connected".into();
    cat.error = None;
    drop(cat);
    *state.dial_khz.lock() = hz / 1000.0;
    refresh_tune_from_mode(state, Some(&mode));
    CatTick::Connected
}

fn refresh_tune_from_mode(state: &AppState, mode: Option<&str>) {
    let prefs = state.tune_prefs.lock().clone();
    if prefs.sideband.eq_ignore_ascii_case("auto") && mode.is_none() {
        return;
    }
    if let Ok(tune) = tune_from_flags(prefs.pitch_hz, &prefs.sideband, &prefs.dial_reference, mode)
    {
        *state.tune.lock() = tune;
    }
}

fn next_delay(current: Duration) -> Duration {
    Duration::from_secs(current.as_secs().saturating_mul(2).clamp(1, 30))
}

fn set_input(state: &AppState, kind: &str, status: &str, error: Option<String>) {
    let mut input = state.input.lock();
    if status == "running" && input.state != "running" {
        state
            .running_since_ms
            .store(unix_now_ms(), Ordering::Relaxed);
    }
    input.kind = kind.into();
    input.state = status.into();
    input.error = error;
}

fn note_sample(state: &AppState) {
    state.last_sample_ms.store(unix_now_ms(), Ordering::Relaxed);
}

/// A running source that has delivered no audio for this long is stalled.
/// Decoding runs in batches up to two seconds behind, so a busy band can
/// leave a few seconds between updates on its own.
const STALL_MS: u64 = 5_000;

/// The input's state for health and the page: "stalled" when it says it is
/// running but no audio has been decoded for [`STALL_MS`].
fn source_state(state: &AppState) -> String {
    let input = state.input.lock().state.clone();
    stalled_label(&input, state)
}

fn stalled_label(input_state: &str, state: &AppState) -> String {
    if input_state == "running" && stalled_for_ms(state).is_some() {
        "stalled".into()
    } else {
        input_state.to_string()
    }
}

/// How long a running source has gone without audio, once that is past
/// [`STALL_MS`]. Counted from the last sample, or from when the source
/// started if none has arrived since.
fn stalled_for_ms(state: &AppState) -> Option<u64> {
    let since = state
        .last_sample_ms
        .load(Ordering::Relaxed)
        .max(state.running_since_ms.load(Ordering::Relaxed));
    if since == 0 {
        return None;
    }
    let age = unix_now_ms().saturating_sub(since);
    (age > STALL_MS).then_some(age)
}

/// Once a second: log a stall once when it starts and once when audio comes
/// back, and tell the page so it can show a banner.
fn spawn_stall_watch(state: Arc<AppState>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            tick.tick().await;
            check_stall(&state);
        }
    });
}

/// Reports a change between stalled and not stalled. Returns the message
/// sent to the page, if any.
fn check_stall(state: &AppState) -> Option<Value> {
    let running = state.input.lock().state == "running";
    let stalled = if running { stalled_for_ms(state) } else { None };
    let was = state.stall_reported.load(Ordering::Relaxed);
    if stalled.is_some() == was {
        return None;
    }
    state
        .stall_reported
        .store(stalled.is_some(), Ordering::Relaxed);
    let kind = state.input.lock().kind.clone();
    match stalled {
        Some(age) => tracing::warn!(
            source = %kind,
            last_sample_age_ms = age,
            "no audio from the source; it is stalled"
        ),
        None => tracing::info!(source = %kind, "audio is arriving again"),
    }
    let message = json!({
        "type": "source",
        "source": kind,
        "sourceState": source_state(state),
        "lastSampleAgeMs": sample_age_ms(state),
    });
    let _ = state.live.send(message.to_string());
    Some(message)
}

fn sample_age_ms(state: &AppState) -> Option<u64> {
    let stamp = state.last_sample_ms.load(Ordering::Relaxed);
    if stamp == 0 {
        None
    } else {
        Some(unix_now_ms().saturating_sub(stamp))
    }
}

async fn require_token(
    State(state): State<Arc<AppState>>,
    request: Request,
    next: Next,
) -> Response {
    if mutation_allowed(&state, &request) {
        next.run(request).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "ok": false,
                "reason": "API token required",
            })),
        )
            .into_response()
    }
}

fn mutation_allowed(state: &AppState, request: &Request) -> bool {
    // Letting a device in lets it look, and a grant lets it send CW. The rest
    // needs the token, whatever the plain port is bound to.
    let paired = request.extensions().get::<Caller>().is_some();
    if !state.auth_required && !paired {
        return true;
    }
    let loopback = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0.ip().is_loopback())
        .unwrap_or(false);
    if loopback {
        return true;
    }
    let Some(expected) = state.api_token.as_deref() else {
        return false;
    };
    presented_token(request.headers())
        .map(|got| token_eq(expected, &got))
        .unwrap_or(false)
}

fn presented_token(headers: &HeaderMap) -> Option<String> {
    if let Some(value) = headers
        .get("x-api-token")
        .and_then(|value| value.to_str().ok())
    {
        return Some(value.trim().to_string());
    }
    let auth = headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?;
    let rest = auth
        .strip_prefix("Bearer ")
        .or_else(|| auth.strip_prefix("bearer "))?;
    Some(rest.trim().to_string())
}

fn token_eq(expected: &str, got: &str) -> bool {
    let (a, b) = (expected.as_bytes(), got.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (left, right) in a.iter().zip(b.iter()) {
        diff |= left ^ right;
    }
    diff == 0
}

/// What loggers set over the telnet port: `SKIMMER/STATUS` colors by call,
/// and whether `SKIMMER/STOP` is holding the spots back.
async fn logger_status(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(logger_json(&state.logger))
}

fn logger_json(logger: &fathom_telnet::LoggerDesk) -> Value {
    let marks: Vec<Value> = logger
        .marks()
        .into_iter()
        .map(|mark| json!({ "call": mark.call, "khz": mark.khz, "code": mark.code }))
        .collect();
    json!({ "stopped": logger.stopped(), "marks": marks })
}

async fn health(
    State(state): State<Arc<AppState>>,
    caller: Option<Extension<Caller>>,
) -> Json<Value> {
    let audio = state.audio.lock();
    let cat = state.cat.lock();
    let input = state.input.lock();
    let dial = *state.dial_khz.lock();
    let telnet_state = if state.telnet_ready.load(Ordering::Relaxed) {
        "listening"
    } else {
        "starting"
    };
    let source_state = stalled_label(&input.state, &state);
    Json(json!({
        "ok": source_state != "stalled",
        "name": "fathom",
        "source": input.kind,
        "sourceState": source_state,
        "sourceError": input.error,
        "audioDevice": audio.device,
        "audio": {
            "state": audio.state,
            "device": audio.device,
            "sampleRate": audio.sample_rate,
            "error": audio.error,
        },
        "cat": cat_value(&cat, dial),
        "telnet": {
            "state": telnet_state,
            "address": state.telnet_addr,
            "passwordSet": state.telnet_password_set,
            "stopped": state.logger.stopped(),
            "clients": state.telnet_clients.load(Ordering::Relaxed),
        },
        "lastSampleAgeMs": sample_age_ms(&state),
        "decoder": decoder_value(&state),
        "iqBalance": iq_balance_value(&state),
        "recent": recent_value(&state),
        "bands": bands_value(&state),
        "memory": memory_value(),
        "rigctld": state.rigctld.status(),
        "pskReporter": state.psk.status(),
        "pskGrid": *state.psk_grid.lock(),
        "pskAntenna": *state.psk_antenna.lock(),
        // Whether this device may send CW from the page.
        "maySend": caller.is_some_and(|caller| caller.may_send),
    }))
}

/// The I/Q balance setting and what the input measures before correction.
/// Null for real audio, which has no Q channel.
fn iq_balance_value(state: &AppState) -> Value {
    let Some(measured) = *state.iq_imbalance.lock() else {
        return Value::Null;
    };
    json!({
        "on": *state.iq_balance.lock(),
        "rejectionDb": measured.image_rejection_db,
        "correcting": measured.correcting,
    })
}

/// Resident memory in MB, now and at its peak. Null where the system does
/// not report it.
fn memory_value() -> Value {
    let Some((rss, peak)) = fathom_server::memory::resident() else {
        return Value::Null;
    };
    let mb = |bytes: u64| (bytes as f64 / 1_048_576.0 * 10.0).round() / 10.0;
    json!({
        "rssMb": mb(rss),
        "peakRssMb": mb(peak),
    })
}

fn cat_value(cat: &CatSession, dial_khz: f64) -> Value {
    let khz = cat.frequency_hz.map(|hz| hz / 1000.0).unwrap_or(dial_khz);
    json!({
        "state": cat.state,
        "backend": cat.backend,
        "detail": cat.detail,
        "frequencyHz": cat.frequency_hz,
        "mode": cat.mode,
        "modeNote": fathom_core::rig_mode_note(cat.mode.as_deref()),
        "error": cat.error,
        "band": telnet::band_of(khz),
        "link": cat.link.as_ref().map(format_link),
    })
}

async fn session(
    State(state): State<Arc<AppState>>,
    caller: Option<Extension<Caller>>,
) -> Json<Value> {
    let has = state.analysis.lock().is_some();
    let input = state.input.lock();
    let device = state.audio.lock().device.clone();
    Json(json!({
        "source": input.kind,
        "audioDevice": device,
        "dialKhz": *state.dial_khz.lock(),
        "spotter": state.spotter,
        "hasAnalysis": has,
        "tune": tune_value(&state),
        "tunePreference": pref_value(&state),
        "authRequired": state.auth_required || caller.is_some(),
        "quality": {
            "copies": state.confirm.copies,
            "masterCopies": state.confirm.master_copies,
            "windowSecs": state.confirm.window_secs,
            "toleranceKhz": state.confirm.tolerance_khz,
            "masterCalls": state.master.len(),
        },
    }))
}

async fn analysis_json(State(state): State<Arc<AppState>>) -> Json<Value> {
    let guard = state.analysis.lock();
    Json(guard.clone().unwrap_or_else(|| json!({"type": "empty"})))
}

async fn presets() -> Json<Value> {
    let rows: Vec<Value> = cat_presets()
        .iter()
        .map(|preset| {
            json!({
                "name": preset.name,
                "detail": preset.detail,
                "example": preset.example,
                "kind": preset.kind,
            })
        })
        .collect();
    Json(json!(rows))
}

async fn devices() -> Json<Value> {
    Json(json!(fathom_server::audio::list_inputs()))
}

#[derive(Deserialize)]
struct AudioDeviceBody {
    device: String,
}

/// Open a sound-card input, or move an already running capture onto it.
async fn set_audio_device(
    State(state): State<Arc<AppState>>,
    Json(body): Json<AudioDeviceBody>,
) -> Result<Json<Value>, ApiError> {
    let device = body.device.trim().to_string();
    let name = switch_audio(
        &state,
        if device.is_empty() {
            None
        } else {
            Some(device)
        },
    )
    .await?;
    Ok(Json(json!({"ok": true, "device": name})))
}

fn capture_block_reason(args: &ServeSettings) -> &'static str {
    if args.raw_s16 {
        "This listener is reading stdin PCM."
    } else if args.rtl_tcp.is_some() {
        "This listener is on rtl_tcp."
    } else if !args.iq_stream.is_empty() {
        "This listener is on an I/Q stream."
    } else {
        ""
    }
}

fn audio_control(state: &Arc<AppState>) -> Result<Sender<AudioChoice>, String> {
    if !state.capture_blocked.is_empty() {
        return Err(state.capture_blocked.to_string());
    }
    let mut slot = state.audio_switch.lock();
    if let Some(tx) = slot.as_ref() {
        return Ok(tx.clone());
    }
    let (tx, rx) = mpsc::channel();
    let worker = Arc::clone(state);
    tokio::task::spawn_blocking(move || run_audio(worker, rx));
    *slot = Some(tx.clone());
    Ok(tx)
}

async fn switch_audio(state: &Arc<AppState>, device: Option<String>) -> Result<String, String> {
    let tx = audio_control(state)?;
    let generation = {
        let mut generation = state.audio_generation.lock();
        *generation += 1;
        let mut audio = state.audio.lock();
        audio.error = None;
        audio.device = None;
        audio.state = "reconnecting".into();
        *generation
    };
    tx.send(AudioChoice { device, generation })
        .map_err(|_| "the audio capture stopped".to_string())?;
    for _ in 0..60 {
        let applied = *state.audio_applied.lock();
        if applied == generation {
            let audio = state.audio.lock();
            if let Some(err) = audio.error.clone() {
                return Err(err);
            }
            if let Some(name) = audio.device.clone() {
                return Ok(name);
            }
            return Err("the audio device did not open".into());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Err("the audio device did not open".into())
}

async fn serial_port_list() -> Json<Value> {
    Json(json!(serial_ports()))
}

#[derive(Deserialize)]
struct CatBody {
    cat: Option<String>,
}

async fn connect_rig(
    State(state): State<Arc<AppState>>,
    Json(body): Json<CatBody>,
) -> Result<Json<Value>, ApiError> {
    let text = body.cat.unwrap_or_default();
    let trimmed = text.trim();
    let link = if trimmed.is_empty() {
        None
    } else {
        Some(RadioLink::parse(trimmed).map_err(ApiError)?)
    };
    let path = state
        .config_path
        .lock()
        .clone()
        .unwrap_or_else(|| PathBuf::from("fathom.toml"));
    config::write_cat(
        &path,
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        },
    )?;
    state.cat_generation.fetch_add(1, Ordering::Relaxed);
    // CAT off, or pointed somewhere else: a rigctld this listener started is
    // not needed. Pointed back at it: start it again.
    if let Some(config) = state.rigctld_config.clone() {
        let manager = state.rigctld.clone();
        if config.cat_link() == trimmed {
            if manager.config().is_none() {
                let _ = tokio::task::spawn_blocking(move || {
                    manager.start(config, Duration::from_secs(10))
                })
                .await;
            }
        } else if manager.config().is_some() {
            let _ = tokio::task::spawn_blocking(move || manager.stop()).await;
        }
    }
    {
        let mut cat = state.cat.lock();
        cat.link = link;
        cat.radio = None;
        cat.frequency_hz = None;
        cat.mode = None;
        cat.backend = None;
        cat.detail = None;
        cat.error = None;
        cat.state = if cat.link.is_some() {
            "reconnecting".into()
        } else {
            "off".into()
        };
    }
    let state_for_poll = Arc::clone(&state);
    loop {
        let tick = tokio::task::spawn_blocking({
            let state_for_poll = Arc::clone(&state_for_poll);
            move || service_cat(&state_for_poll)
        })
        .await
        .map_err(|err| err.to_string())?;
        if !matches!(tick, CatTick::InProgress) {
            break;
        }
    }
    let cat = state.cat.lock();
    let dial = *state.dial_khz.lock();
    Ok(Json(cat_value(&cat, dial)))
}

async fn test_rig(Json(body): Json<CatBody>) -> Json<Value> {
    let text = body.cat.unwrap_or_default();
    let trimmed = text.trim().to_string();
    if trimmed.is_empty() {
        return Json(json!({"ok": false, "reason": "Choose a radio first"}));
    }
    let link = match RadioLink::parse(&trimmed) {
        Ok(link) => link,
        Err(err) => return Json(json!({"ok": false, "reason": err})),
    };
    let probed = tokio::task::spawn_blocking(move || probe_radio(link)).await;
    match probed {
        Ok(Ok(value)) => Json(value),
        Ok(Err(err)) => Json(json!({"ok": false, "reason": err})),
        Err(err) => Json(json!({"ok": false, "reason": err.to_string()})),
    }
}

fn probe_radio(link: RadioLink) -> Result<Value, String> {
    let mut radio = Radio::open(link)?;
    let hz = radio.frequency_hz()?;
    let mode = radio.mode()?;
    let info = radio.info().clone();
    Ok(json!({
        "ok": true,
        "frequencyHz": hz,
        "mode": mode,
        "band": telnet::band_of(hz / 1000.0),
        "backend": info.backend,
        "detail": info.detail,
    }))
}

async fn analyze_body(
    State(state): State<Arc<AppState>>,
    body: axum::body::Bytes,
) -> Result<Json<Value>, ApiError> {
    let wav = fathom_core::parse_wav(&body).map_err(|err| err.to_string())?;
    let dial = *state.dial_khz.lock();
    let opts = AnalyzeOptions {
        dial_khz: dial,
        spotter: state.spotter.clone(),
        tune: current_tune(&state, false),
        ..AnalyzeOptions::default()
    };
    copy_upload(state, wav.samples, None, wav.sample_rate, opts).await
}

#[derive(Deserialize)]
struct OfflineQuery {
    format: Option<String>,
    rate: Option<u32>,
    #[serde(rename = "dialKhz")]
    dial_khz: Option<f64>,
}

async fn offline_body(
    State(state): State<Arc<AppState>>,
    Query(query): Query<OfflineQuery>,
    body: axum::body::Bytes,
) -> Result<Json<Value>, ApiError> {
    let hint = query.format.unwrap_or_else(|| "auto".into());
    let recording = load_offline(&body, &hint, query.rate.unwrap_or(0))?;
    let dial = query.dial_khz.unwrap_or_else(|| *state.dial_khz.lock());
    let opts = AnalyzeOptions {
        dial_khz: dial,
        spotter: state.spotter.clone(),
        tune: current_tune(&state, false),
        ..AnalyzeOptions::default()
    };
    let (real, imag) = recording.channels();
    let imag = (recording.layout == SampleLayout::Iq).then(|| imag.unwrap_or_default());
    copy_upload(state, real, imag, recording.sample_rate, opts).await
}

/// Copy an uploaded recording off the web server's own threads: a long one
/// takes minutes.
async fn copy_upload(
    state: Arc<AppState>,
    i: Vec<f32>,
    q: Option<Vec<f32>>,
    sample_rate: u32,
    opts: AnalyzeOptions,
) -> Result<Json<Value>, ApiError> {
    let copied = tokio::task::spawn_blocking(move || {
        let (decoded, _) = copy_recording(
            &i,
            q.as_deref(),
            sample_rate,
            &opts,
            &mut CopyLedger::default(),
            unix_now(),
            &state.master,
            &state.confirm,
        );
        store_local(&state, &decoded)
    });
    Ok(Json(copied.await.map_err(|err| err.to_string())??))
}

/// Uploads are shown to the caller. They never join the telnet or cluster log.
fn store_local(state: &AppState, decoded: &Analysis) -> Result<Value, String> {
    let value = serde_json::to_value(decoded).map_err(|err| err.to_string())?;
    let streaming = state.input.lock().state == "running";
    if !streaming {
        *state.analysis.lock() = Some(value.clone());
    }
    Ok(value)
}

async fn rig_status(State(state): State<Arc<AppState>>) -> Json<Value> {
    let cat = state.cat.lock();
    let dial = *state.dial_khz.lock();
    let mut body = cat_value(&cat, dial);
    if let Some(map) = body.as_object_mut() {
        map.insert("connected".into(), json!(cat.state == "connected"));
        map.insert("tune".into(), tune_value(&state));
    }
    Json(body)
}

#[derive(Deserialize)]
struct FreqBody {
    #[serde(rename = "frequencyHz")]
    frequency_hz: f64,
}

async fn set_frequency(
    State(state): State<Arc<AppState>>,
    Json(body): Json<FreqBody>,
) -> Result<Json<Value>, ApiError> {
    let hz = body.frequency_hz;
    let state = Arc::clone(&state);
    tokio::task::spawn_blocking(move || tune_radio_hz(&state, hz))
        .await
        .map_err(|err| err.to_string())??;
    Ok(Json(json!({"ok": true, "frequencyHz": hz})))
}

#[derive(Deserialize)]
struct TuneBody {
    #[serde(rename = "pitchHz")]
    pitch_hz: f64,
    sideband: String,
    #[serde(rename = "dialReference")]
    dial_reference: String,
}

async fn set_tune(
    State(state): State<Arc<AppState>>,
    Json(body): Json<TuneBody>,
) -> Result<Json<Value>, ApiError> {
    let mode = state.cat.lock().mode.clone();
    *state.tune_prefs.lock() = TunePrefs {
        pitch_hz: body.pitch_hz,
        sideband: body.sideband.clone(),
        dial_reference: body.dial_reference.clone(),
    };
    let tune = tune_from_flags(
        body.pitch_hz,
        &body.sideband,
        &body.dial_reference,
        mode.as_deref(),
    )?;
    *state.tune.lock() = tune;
    Ok(Json(tune_value(&state)))
}

#[derive(Deserialize)]
struct QsyBody {
    /// A station on the air, put on the sidetone.
    #[serde(rename = "rfHz")]
    rf_hz: Option<f64>,
    /// A dial to set as is (a band button). Wins over `rfHz`.
    #[serde(rename = "dialHz")]
    dial_hz: Option<f64>,
    #[serde(rename = "pitchHz")]
    pitch_hz: Option<f64>,
    sideband: Option<String>,
    #[serde(rename = "dialReference")]
    dial_reference: Option<String>,
}

#[derive(Deserialize)]
struct ClickBody {
    call: String,
    khz: f64,
}

/// The operator clicked a call in the page. Loggers on the telnet port get
/// the standard skimmer "Clicked on" line so they can fill their entry window.
async fn click_call(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ClickBody>,
) -> Json<Value> {
    let sent = state
        .spots
        .send(fathom_telnet::click_line(&body.call, body.khz))
        .unwrap_or(0);
    Json(json!({"ok": true, "loggers": sent}))
}

/// Ask FathomLogger on this computer to open a station for review.
async fn send_pick(Json(pick): Json<fathom_server::station::Pick>) -> Json<Value> {
    let sent = tokio::task::spawn_blocking(move || {
        fathom_server::station::send_pick(fathom_server::station::default_addr(), &pick)
    })
    .await
    .unwrap_or_else(|err| Err(err.to_string()));
    match sent {
        Ok(()) => Json(json!({"ok": true})),
        Err(reason) => Json(json!({"ok": false, "reason": reason})),
    }
}

#[derive(Deserialize)]
struct RecentQuery {
    seconds: u32,
}

/// The last seconds of input for the page to copy again. It goes only where
/// the radio may be changed from: what a receiver hears is the operator's.
async fn recent_audio(
    State(state): State<Arc<AppState>>,
    Query(query): Query<RecentQuery>,
) -> Result<Response, ApiError> {
    let seconds = query.seconds.min(recent::MAX_MINUTES * 60);
    let body = tokio::task::spawn_blocking(move || {
        let clips: Vec<_> = live_queues(&state)
            .iter()
            .filter_map(|queue| queue.recent().map(|recent| recent.clips(seconds)))
            .flatten()
            .collect();
        recent::pack(&clips, *state.iq_balance.lock())
    })
    .await
    .map_err(|err| ApiError(err.to_string()))?;
    let kind = [(axum::http::header::CONTENT_TYPE, "application/octet-stream")];
    Ok((kind, body).into_response())
}

async fn qsy(State(state): State<Arc<AppState>>, Json(body): Json<QsyBody>) -> Json<Value> {
    let target = match (body.dial_hz, body.rf_hz) {
        (Some(hz), _) if hz.is_finite() && hz > 0.0 => QsyTarget::Dial(hz),
        (None, Some(hz)) if hz.is_finite() && hz > 0.0 => QsyTarget::Station(hz),
        _ => return Json(json!({"ok": false, "reason": "No frequency to tune to"})),
    };
    // The radio's mode is read again inside the QSY, right before the move:
    // a click right after the operator switched PKTLSB -> CW must not use
    // the old sideband's offset.
    let mode = state.cat.lock().mode.clone();
    let stored = *state.tune.lock();
    let prefs = state.tune_prefs.lock().clone();
    let pitch = body.pitch_hz.unwrap_or(stored.pitch_hz);
    let sideband = body.sideband.unwrap_or(prefs.sideband);
    let dial = body.dial_reference.unwrap_or(prefs.dial_reference);
    let tune = match tune_from_flags(pitch, &sideband, &dial, mode.as_deref()) {
        Ok(tune) => tune,
        Err(err) => return Json(json!({"ok": false, "reason": err})),
    };
    {
        let mut slot = state.tune_prefs.lock();
        *slot = TunePrefs {
            pitch_hz: pitch,
            sideband,
            dial_reference: dial,
        };
    }
    {
        let mut slot = state.tune.lock();
        *slot = tune;
    }
    let has_radio = state.cat.lock().radio.is_some();
    let has_rtl = state.rtl_tune.lock().is_some();
    if !has_radio && !has_rtl {
        let reason = state
            .cat
            .lock()
            .error
            .clone()
            .unwrap_or_else(|| "No radio connected".into());
        return Json(json!({"ok": false, "reason": reason}));
    }
    let (dial_hz, radio_mode) = if has_radio {
        let state = Arc::clone(&state);
        let tuned = tokio::task::spawn_blocking(move || qsy_cat_radio(&state, target)).await;
        match tuned {
            Ok(Ok(done)) => (done.dial_hz, done.mode),
            Ok(Err(err)) => return Json(json!({"ok": false, "reason": err})),
            Err(err) => return Json(json!({"ok": false, "reason": err.to_string()})),
        }
    } else {
        let mut destination = tune;
        destination.source = BandSource::Iq;
        let dial_hz = match target {
            QsyTarget::Dial(hz) => hz,
            QsyTarget::Station(hz) => destination.qsy_hz(hz),
        };
        let Some(tx) = state.rtl_tune.lock().clone() else {
            return Json(json!({"ok": false, "reason": "The rtl_tcp stream is gone"}));
        };
        if tx.send(dial_hz.round() as u64).is_err() {
            return Json(json!({"ok": false, "reason": "The rtl_tcp stream is gone"}));
        }
        *state.dial_khz.lock() = dial_hz / 1000.0;
        (dial_hz, None)
    };
    let mut reply = json!({
        "ok": true,
        "frequencyHz": dial_hz,
        "mode": radio_mode,
    });
    if let QsyTarget::Station(rf_hz) = target {
        reply["rfHz"] = json!(rf_hz);
        reply["spotKhz"] = json!(fathom_core::round_spot_khz(rf_hz));
    }
    Json(reply)
}

async fn ws(
    State(state): State<Arc<AppState>>,
    caller: Option<Extension<Caller>>,
    upgrade: WebSocketUpgrade,
) -> impl IntoResponse {
    // A paired device that is removed loses its connection too.
    let gone = async move {
        match caller {
            Some(Extension(caller)) => caller.gone().await,
            None => std::future::pending().await,
        }
    };
    upgrade.on_upgrade(move |mut socket| async move {
        use axum::extract::ws::Message;
        tokio::pin!(gone);
        let mut live = state.live.subscribe();
        let (source_kind, source_state, audio_device) = {
            let kind = state.input.lock().kind.clone();
            let device = state.audio.lock().device.clone();
            (kind, source_state(&state), device)
        };
        let hello = json!({
            "type": "hello",
            "source": source_kind,
            "sourceState": source_state,
            "audioDevice": audio_device,
            "dialKhz": *state.dial_khz.lock(),
            "tune": tune_value(&state),
            "tunePreference": pref_value(&state),
        });
        if socket
            .send(Message::Text(hello.to_string().into()))
            .await
            .is_err()
        {
            return;
        }
        let snapshot = state.analysis.lock().clone();
        if let Some(analysis) = snapshot {
            let payload = if analysis.get("type").is_some() {
                analysis
            } else {
                json!({"type": "analysis", "analysis": analysis, "tune": tune_value(&state)})
            };
            if socket
                .send(Message::Text(payload.to_string().into()))
                .await
                .is_err()
            {
                return;
            }
        }
        loop {
            tokio::select! {
                () = &mut gone => break,
                incoming = socket.recv() => {
                    match incoming {
                        Some(Ok(Message::Close(_))) | None => break,
                        Some(Ok(Message::Ping(payload))) => {
                            if socket.send(Message::Pong(payload)).await.is_err() {
                                break;
                            }
                        }
                        Some(Err(_)) => break,
                        _ => {}
                    }
                }
                update = live.recv() => {
                    match update {
                        Ok(text) => {
                            if socket.send(Message::Text(text.into())).await.is_err() {
                                break;
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => {}
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        }
    })
}

fn confirm_config(
    copies: u32,
    master_copies: u32,
    window_secs: u64,
    tolerance_khz: f64,
) -> ConfirmConfig {
    ConfirmConfig {
        copies: copies.max(1),
        master_copies: master_copies.max(1),
        window_secs: window_secs.max(1),
        tolerance_khz: if tolerance_khz > 0.0 {
            tolerance_khz
        } else {
            0.2
        },
        ..ConfirmConfig::default()
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|dur| dur.as_secs())
        .unwrap_or(0)
}

fn unix_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|dur| dur.as_millis() as u64)
        .unwrap_or(0)
}

fn judge(state: &AppState, ledger: &Mutex<CopyLedger>, spots: &[Spot]) -> QualityUpdate {
    ledger
        .lock()
        .observe(spots, unix_now(), &state.master, &state.confirm)
}

fn send_cluster(state: &AppState, spots: &[Spot]) {
    // A garbled dial (Kenwood auto-info read as a reply gave 3 Hz) puts
    // stations at 0.3 kHz. Loggers would take those as real.
    let spots: Vec<Spot> = spots
        .iter()
        .filter(|spot| fathom_telnet::plausible_spot_khz(spot.frequency_khz))
        .cloned()
        .collect();
    let spots = spots.as_slice();
    for spot in spots {
        let line = format_cluster_spot_now(&state.spotter, spot);
        println!("{line}");
        state.spot_history.lock().push(line.clone());
        let _ = state.spots.send(line);
    }
    // Nothing happens unless PSK Reporter was turned on.
    state.psk.offer(spots);
    // Loopback only; dropped when no station is running.
    state.station.offer(spots);
}

fn print_judged(spotter: &str, spots: &[Spot]) {
    for spot in spots {
        if spot.confirmed {
            println!("{}", format_cluster_spot(spotter, spot));
        } else {
            println!(
                "# unconfirmed {call} {copies}/{needed} at {freq:.1} kHz",
                call = spot.callsign,
                copies = spot.copies,
                needed = spot.copies_needed,
                freq = spot.frequency_khz
            );
        }
    }
}

fn report_rigctld(status: &fathomcw_rig::RigctldStatus) {
    let listen = status.listen.as_deref().unwrap_or("");
    match status.state.as_str() {
        "external" => {
            println!("rigctld already answers on {listen}; using it and starting nothing")
        }
        "running" => println!(
            "rigctld started on {listen} (pid {}, {})",
            status.pid.unwrap_or(0),
            status.version.as_deref().unwrap_or("Hamlib")
        ),
        other => println!("rigctld {other} on {listen}"),
    }
    if let Some(error) = &status.error {
        eprintln!("rigctld: {error}");
    }
    if let Some(warning) = &status.warning {
        eprintln!("rigctld: {warning}");
    }
}

/// A rigctld this listener started goes when the listener does. The signal
/// handlers are registered before this returns, so a stop that arrives while
/// rigctld is still starting is not missed.
fn stop_on_exit(manager: fathomcw_rig::RigctldManager, paired: Option<Paired>) {
    #[cfg(unix)]
    let (mut term, mut int) = {
        use tokio::signal::unix::{signal, SignalKind};
        (
            signal(SignalKind::terminate()).ok(),
            signal(SignalKind::interrupt()).ok(),
        )
    };
    tokio::spawn(async move {
        #[cfg(unix)]
        {
            async fn recv(signal: &mut Option<tokio::signal::unix::Signal>) {
                match signal {
                    Some(signal) => {
                        signal.recv().await;
                    }
                    None => std::future::pending::<()>().await,
                }
            }
            tokio::select! {
                () = recv(&mut term) => {}
                () = recv(&mut int) => {}
            }
        }
        #[cfg(not(unix))]
        let _ = tokio::signal::ctrl_c().await;
        let _ = tokio::task::spawn_blocking(move || {
            if let Some(paired) = paired {
                paired.stop();
            }
            manager.stop();
        })
        .await;
        std::process::exit(0);
    });
}

fn tune_from_flags(
    pitch_hz: f64,
    sideband: &str,
    dial: &str,
    mode: Option<&str>,
) -> Result<Tune, String> {
    let sideband = if sideband.trim().eq_ignore_ascii_case("auto") {
        Sideband::auto_for_rig(mode)
    } else {
        Sideband::parse(sideband)?
    };
    Ok(Tune::resolve(
        pitch_hz,
        sideband,
        DialChoice::parse(dial)?,
        BandSource::Audio,
    ))
}

fn live_source(args: &ServeSettings) -> String {
    if args.audio || args.audio_device.is_some() {
        "audio input".into()
    } else if args.raw_s16 {
        "stdin pcm".into()
    } else if args.rtl_tcp.is_some() {
        "rtl_tcp".into()
    } else if !args.iq_stream.is_empty() {
        STREAM_SOURCE.into()
    } else {
        "idle".into()
    }
}

/// Decode whole s16le samples and return how many bytes were consumed.
fn pcm_s16le(bytes: &[u8]) -> (Vec<f32>, usize) {
    let used = bytes.len() - (bytes.len() % 2);
    let mut samples = Vec::with_capacity(used / 2);
    let mut i = 0;
    while i < used {
        samples.push(i16::from_le_bytes([bytes[i], bytes[i + 1]]) as f32 / 32768.0);
        i += 2;
    }
    (samples, used)
}

fn tune_value(state: &AppState) -> Value {
    serde_json::to_value(*state.tune.lock()).unwrap_or_else(|_| json!({}))
}

fn pref_value(state: &AppState) -> Value {
    let prefs = state.tune_prefs.lock();
    json!({
        "pitchHz": prefs.pitch_hz,
        "sideband": prefs.sideband,
        "dialReference": prefs.dial_reference,
    })
}

/// `SKIMMER/QSY` from a logger. The logger sends the station's frequency; the
/// radio or rtl_tcp center gets the dial that puts it on the sidetone, the
/// same as click-to-tune in the page.
/// Moves the radio (or the rtl_tcp center) so the station at `station_hz`
/// is on the sidetone. On a radio the mode is read before and after the
/// move: a band change can load the band's own mode, and the dial is set
/// again for it. The note names the radio's mode for the logger's reply.
fn apply_skimmer_qsy(state: &AppState, station_hz: f64) -> Result<Option<String>, String> {
    let has_cat = state.cat.lock().link.is_some();
    if has_cat {
        return match qsy_cat_radio(state, QsyTarget::Station(station_hz)) {
            Ok(done) => {
                tracing::info!(
                    hz = done.dial_hz,
                    station_hz,
                    mode = done.mode.as_deref().unwrap_or("unknown"),
                    "SKIMMER/QSY moved the rig"
                );
                Ok(done.note())
            }
            Err(err) => {
                tracing::warn!(%err, "SKIMMER/QSY did not tune");
                Err(err)
            }
        };
    }
    let hz = skimmer_qsy_dial(state, station_hz, false);
    let Some(tx) = state.rtl_tune.lock().clone() else {
        return Err("no radio connected".into());
    };
    if tx.send(hz.round() as u64).is_err() {
        tracing::warn!("SKIMMER/QSY had no rtl_tcp stream");
        return Err("no rtl_tcp stream".into());
    }
    tracing::info!(hz, station_hz, "SKIMMER/QSY moved the rtl center");
    Ok(None)
}

/// The listener's CAT radio, read and moved directly for a QSY, with the
/// dial from the last poll.
struct CatRadio(Arc<parking_lot::Mutex<Radio>>, Option<f64>);

impl fathomcw_rig::QsyRadio for CatRadio {
    fn mode_now(&self) -> Option<String> {
        self.0.lock().mode().ok()
    }

    fn dial_now(&self) -> Option<f64> {
        self.0.lock().frequency_hz().ok()
    }

    fn last_dial(&self) -> Option<f64> {
        self.1
    }

    fn set_dial(&self, hz: f64) -> Result<(), String> {
        self.0.lock().set_frequency_hz(hz)
    }
}

/// Where a QSY puts the radio.
#[derive(Clone, Copy, Debug)]
enum QsyTarget {
    /// A station's frequency on the air, put on the sidetone with the dial
    /// rule for the radio's mode.
    Station(f64),
    /// A dial as is, in any mode (a band button's band memory).
    Dial(f64),
}

fn qsy_cat_radio(state: &AppState, target: QsyTarget) -> Result<fathomcw_rig::QsyDone, String> {
    let (radio, polled) = {
        let cat = state.cat.lock();
        match cat.radio.clone() {
            Some(radio) => (radio, cat.frequency_hz),
            None => {
                return Err(cat
                    .error
                    .clone()
                    .unwrap_or_else(|| "No radio connected".into()))
            }
        }
    };
    let prefs = state.tune_prefs.lock().clone();
    let pitch = state.tune.lock().pitch_hz;
    let dial_for = |mode: Option<&str>| -> Result<f64, String> {
        match target {
            QsyTarget::Dial(hz) => Ok(hz),
            QsyTarget::Station(station_hz) => {
                let tune = tune_from_flags(pitch, &prefs.sideband, &prefs.dial_reference, mode)?;
                Ok(tune.qsy_hz(station_hz))
            }
        }
    };
    let done = fathomcw_rig::qsy_radio(
        &CatRadio(Arc::clone(&radio), polled),
        dial_for,
        fathomcw_rig::BAND_MEMORY_SETTLE,
    )?;
    {
        let mut cat = state.cat.lock();
        if cat
            .radio
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &radio))
        {
            cat.frequency_hz = Some(done.dial_hz);
            if done.mode.is_some() {
                cat.mode.clone_from(&done.mode);
            }
            cat.state = "connected".into();
        }
    }
    *state.dial_khz.lock() = done.dial_hz / 1000.0;
    refresh_tune_from_mode(state, done.mode.as_deref());
    Ok(done)
}

/// Sets the radio's dial. A poll in progress finishes first; only a radio
/// that is really not connected is an error.
fn tune_radio_hz(state: &AppState, hz: f64) -> Result<(), String> {
    let radio = {
        let cat = state.cat.lock();
        match cat.radio.clone() {
            Some(radio) => radio,
            None => {
                return Err(cat
                    .error
                    .clone()
                    .unwrap_or_else(|| "No radio connected".into()))
            }
        }
    };
    radio.lock().set_frequency_hz(hz)?;
    {
        let mut cat = state.cat.lock();
        if cat
            .radio
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &radio))
        {
            cat.frequency_hz = Some(hz);
            cat.state = "connected".into();
        }
    }
    *state.dial_khz.lock() = hz / 1000.0;
    Ok(())
}

fn skimmer_qsy_dial(state: &AppState, station_hz: f64, cat: bool) -> f64 {
    current_tune(state, !cat).qsy_hz(station_hz)
}

#[derive(Deserialize)]
struct ListenerBody {
    sensitivity: Option<f32>,
    #[serde(rename = "noiseBlanker")]
    noise_blanker: Option<String>,
    #[serde(rename = "iqBalance")]
    iq_balance: Option<bool>,
    #[serde(rename = "squelchDb")]
    squelch_db: Option<f32>,
    #[serde(rename = "clearSquelch")]
    clear_squelch: Option<bool>,
    #[serde(rename = "audioRate")]
    audio_rate: Option<u32>,
    #[serde(rename = "gainDb")]
    gain_db: Option<f32>,
    #[serde(rename = "gainAuto")]
    gain_auto: Option<bool>,
    agc: Option<bool>,
    #[serde(rename = "directSampling")]
    direct_sampling: Option<u8>,
    ppm: Option<i32>,
    #[serde(rename = "centerHz")]
    center_hz: Option<u64>,
    #[serde(rename = "pskReporter")]
    psk_reporter: Option<bool>,
    /// The band to draw, by its place in `bands` of `/api/health`.
    #[serde(rename = "showBand")]
    show_band: Option<usize>,
    #[serde(rename = "pskGrid")]
    psk_grid: Option<String>,
    #[serde(rename = "pskAntenna")]
    psk_antenna: Option<String>,
}

async fn set_listener(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ListenerBody>,
) -> Json<Value> {
    if let Some(sensitivity) = body.sensitivity {
        *state.sensitivity.lock() = sensitivity.clamp(0.4, 3.0);
    }
    if let Some(level) = body.noise_blanker.as_deref().and_then(BlankerLevel::parse) {
        *state.noise_blanker.lock() = level;
    }
    if let Some(on) = body.iq_balance {
        *state.iq_balance.lock() = on;
    }
    if body.clear_squelch == Some(true) {
        *state.squelch_db.lock() = None;
    } else if let Some(db) = body.squelch_db {
        *state.squelch_db.lock() = Some(db);
    }
    if let Some(rate) = body.audio_rate {
        *state.audio_rate.lock() = Some(rate);
    }
    if let Some(index) = body.show_band {
        show_band(&state, index);
    }
    let mut hf = state.rtl_hf.lock().clone();
    let mut hf_changed = false;
    if body.gain_auto == Some(true) {
        hf.gain_db = None;
        hf_changed = true;
    } else if let Some(gain) = body.gain_db {
        hf.gain_db = Some(gain);
        hf_changed = true;
    }
    if let Some(agc) = body.agc {
        hf.agc = agc;
        hf_changed = true;
    }
    if let Some(branch) = body.direct_sampling {
        hf.direct_sampling = branch.min(2);
        hf_changed = true;
    }
    if let Some(ppm) = body.ppm {
        hf.ppm = ppm;
        hf_changed = true;
    }
    if hf_changed {
        *state.rtl_hf.lock() = hf.clone();
        if let Some(tx) = state.rtl_hf_tx.lock().clone() {
            let _ = tx.send(hf);
        }
    }
    if let Some(hz) = body.center_hz {
        if let Some(tx) = state.rtl_tune.lock().clone() {
            let _ = tx.send(hz);
        }
        *state.dial_khz.lock() = hz as f64 / 1000.0;
    }
    let mut psk_error: Option<String> = None;
    if let Some(grid) = body.psk_grid {
        *state.psk_grid.lock() = grid;
    }
    if let Some(antenna) = body.psk_antenna {
        *state.psk_antenna.lock() = antenna;
    }
    if let Some(on) = body.psk_reporter {
        let grid = state.psk_grid.lock().clone();
        let antenna = state.psk_antenna.lock().clone();
        if let Err(err) = state.psk.configure(on, &state.spotter, &grid, &antenna) {
            psk_error = Some(err);
        }
    }
    let hf = state.rtl_hf.lock().clone();
    Json(json!({
        "ok": psk_error.is_none(),
        "reason": psk_error,
        "pskReporter": state.psk.status(),
        "sensitivity": *state.sensitivity.lock(),
        "noiseBlanker": state.noise_blanker.lock().label(),
        "iqBalance": *state.iq_balance.lock(),
        "squelchDb": *state.squelch_db.lock(),
        "audioRate": *state.audio_rate.lock(),
        "rtl": {
            "gainDb": hf.gain_db,
            "agc": hf.agc,
            "directSampling": hf.direct_sampling,
            "ppm": hf.ppm,
        },
    }))
}

fn init_log(level: &str, file: Option<&std::path::Path>) {
    use tracing_subscriber::prelude::*;
    let filter = tracing_subscriber::EnvFilter::try_new(level)
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    // Colors only where somebody reads along, not in a file.
    let stderr = tracing_subscriber::fmt::layer()
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stdout()));
    if let Some(path) = file {
        if let Ok(opened) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let (writer, guard) = tracing_appender::non_blocking(opened);
            // The guard flushes the file when the process exits.
            Box::leak(Box::new(guard));
            let file_layer = tracing_subscriber::fmt::layer()
                .with_writer(writer)
                .with_ansi(false);
            tracing_subscriber::registry()
                .with(filter)
                .with(stderr)
                .with(file_layer)
                .init();
            return;
        }
    }
    tracing_subscriber::registry()
        .with(filter)
        .with(stderr)
        .init();
}

#[cfg(test)]
fn audio_step(event: CaptureEvent) -> &'static str {
    match event {
        CaptureEvent::Samples(samples) if samples.is_empty() => "skip",
        CaptureEvent::Samples(_) => "audio",
        CaptureEvent::Fault(_) => "retry",
    }
}

#[cfg(test)]
#[path = "listener_tests.rs"]
mod tests;
