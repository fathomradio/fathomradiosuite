//! `fathom` — decode a passband, serve the waterfall, and publish spots.

use parking_lot::Mutex;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::extract::{ConnectInfo, DefaultBodyLimit, Query, Request, State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser, Subcommand};
use fathom_core::{
    analyze_audio, analyze_iq, format_cluster_spot, format_cluster_spot_now, load_offline,
    write_wav, Analysis, AnalyzeOptions, BandSource, BlankerLevel, ConfirmConfig, CopyLedger,
    DialChoice, DialReference, MasterList, Monitor, MonitorConfig, QualityUpdate, SampleLayout,
    Sideband, Spot, Tune,
};
use fathom_rig::{cat_presets, format_link, serial_ports, Radio, RadioLink};
use fathom_server::audio::CaptureEvent;
use fathom_server::config::{self, ServeOverrides, ServeSettings};
use fathom_server::live::{self, Heard, LiveQueue};
use fathom_server::telnet::{self, SpotHistory, TelnetIdentity};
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

#[derive(Parser)]
#[command(name = "fathom", about = "Copy every Morse signal in the passband")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Args)]
struct ServeArgs {
    /// TOML file. When omitted, `/etc/fathom.toml` is used if it exists.
    #[arg(long)]
    config: Option<PathBuf>,
    /// Open the HTTP port: the web page, `/ws`, and the API. Off by default.
    /// `--browser false` turns off a config-file `browser = true`.
    #[arg(long, action = clap::ArgAction::Set, num_args = 0..=1, default_missing_value = "true")]
    browser: Option<bool>,
    /// Default 127.0.0.1:8787.
    #[arg(long)]
    http: Option<SocketAddr>,
    /// Default 127.0.0.1:7300.
    #[arg(long)]
    telnet: Option<SocketAddr>,
    /// Default web/dist.
    #[arg(long)]
    web: Option<PathBuf>,
    #[arg(long)]
    wav: Option<PathBuf>,
    /// Default 7000.
    #[arg(long)]
    dial_khz: Option<f64>,
    /// Default N0CALL.
    #[arg(long)]
    call: Option<String>,
    /// rigctld:host:port, kenwood:host:port, hamlib:MODEL@port, or flrig:host:port.
    /// With --start-rigctld it defaults to that rigctld's address.
    #[arg(long)]
    cat: Option<String>,
    /// Sound-card capture. `--audio false` turns off a config-file `audio = true`.
    #[arg(long, action = clap::ArgAction::Set, num_args = 0..=1, default_missing_value = "true")]
    audio: Option<bool>,
    /// Optional substring, e.g. "USB Audio CODEC".
    #[arg(long)]
    audio_device: Option<String>,
    /// Read signed 16-bit little-endian mono PCM from stdin.
    #[arg(long, action = clap::ArgAction::Set, num_args = 0..=1, default_missing_value = "true")]
    raw_s16: Option<bool>,
    /// Default 8000.
    #[arg(long)]
    sample_rate: Option<u32>,
    /// rtl_tcp host:port. IQ is decimated to 24 kHz around the center.
    #[arg(long)]
    rtl_tcp: Option<String>,
    /// Default 14025000, the 20 m CW segment. 14070000 is the FT8 center.
    #[arg(long)]
    center_hz: Option<u64>,
    /// Default 240000.
    #[arg(long)]
    rtl_rate: Option<u32>,
    /// Tuner gain in dB. Omit for automatic gain.
    #[arg(long)]
    rtl_gain: Option<f32>,
    /// RTL2832 AGC. `--rtl-agc false` turns it off.
    #[arg(long, action = clap::ArgAction::Set, num_args = 0..=1, default_missing_value = "true")]
    rtl_agc: Option<bool>,
    /// Direct sampling: 0 off, 1 I, 2 Q. Default 2.
    #[arg(long)]
    rtl_direct: Option<u8>,
    /// Frequency correction in ppm.
    #[arg(long)]
    rtl_ppm: Option<i32>,
    /// Detector openness. 1.0 is normal.
    #[arg(long)]
    sensitivity: Option<f32>,
    /// Impulse noise blanker: off, low, medium, high. Default off.
    #[arg(long)]
    noise_blanker: Option<String>,
    /// Hide carriers and spots quieter than this, in dB. Default 3; 0 is off.
    #[arg(long)]
    squelch_db: Option<f32>,
    /// Decoder threads. Default 0: one per core less one.
    #[arg(long)]
    decode_workers: Option<usize>,
    /// Sound-card sample rate. Omit for the device default.
    #[arg(long)]
    audio_rate: Option<u32>,
    /// tracing level: error, warn, info, debug, trace. Default info.
    #[arg(long)]
    log_level: Option<String>,
    /// Append structured logs to this file as well as stderr.
    #[arg(long)]
    log_file: Option<PathBuf>,
    /// Sidetone, hertz. Default 600.
    #[arg(long)]
    pitch_hz: Option<f64>,
    /// cw, cw-r, usb, lsb, or auto (follow the radio mode, otherwise CW). Default auto.
    #[arg(long)]
    sideband: Option<String>,
    /// auto, carrier, or suppressed. Default auto.
    #[arg(long)]
    dial_reference: Option<String>,
    /// Default 2.
    #[arg(long)]
    copies: Option<u32>,
    /// Default 1.
    #[arg(long)]
    master_copies: Option<u32>,
    /// Default 600.
    #[arg(long)]
    confirm_secs: Option<u64>,
    /// Default 0.2.
    #[arg(long)]
    confirm_khz: Option<f64>,
    #[arg(long)]
    master_scp: Option<PathBuf>,
    #[arg(long)]
    telnet_password: Option<String>,
    #[arg(long)]
    grid: Option<String>,
    #[arg(long)]
    qth: Option<String>,
    /// Upload confirmed spots to PSK Reporter (needs --call and --grid). Off by default.
    #[arg(long, action = clap::ArgAction::Set, num_args = 0..=1, default_missing_value = "true")]
    psk_reporter: Option<bool>,
    /// Antenna description PSK Reporter shows, e.g. "Inverted V".
    #[arg(long)]
    antenna: Option<String>,
    /// Required for mutating requests from a non-loopback client when the HTTP bind is not loopback.
    #[arg(long)]
    api_token: Option<String>,
    /// Start and supervise a rigctld for the radio (settings from the
    /// config file's [rigctld] table and the --rigctld-* flags). If a
    /// rigctld already answers on its listen address, that one is used.
    /// Off by default.
    #[arg(long, action = clap::ArgAction::Set, num_args = 0..=1, default_missing_value = "true")]
    start_rigctld: Option<bool>,
    /// Hamlib model number for the managed rigctld (`fathom rig-models` lists them).
    #[arg(long)]
    rigctld_model: Option<u32>,
    /// Radio port for the managed rigctld: a serial port (/dev/ttyUSB0,
    /// COM3) or host:port of a radio on the network.
    #[arg(long)]
    rigctld_device: Option<String>,
    /// Serial speed for the managed rigctld, in bits per second. Omit for
    /// the model's default.
    #[arg(long)]
    rigctld_baud: Option<u32>,
    /// The rigctld program. Omit to look in PATH and the usual install folders.
    #[arg(long)]
    rigctld_path: Option<String>,
}

#[derive(Subcommand)]
enum Command {
    /// Write the built-in mixed-fist passband to a WAV file.
    Generate { output: PathBuf },
    /// Decode a WAV file and print text plus cluster spots.
    Decode {
        wav: PathBuf,
        #[arg(long, default_value_t = 7000.0)]
        dial_khz: f64,
        #[arg(long, default_value = "N0CALL")]
        call: String,
        /// Sidetone, hertz. A carrier at this pitch is the dial frequency on a CW radio.
        #[arg(long, default_value_t = 600.0)]
        pitch_hz: f64,
        /// cw, cw-r, usb, lsb, or auto (CW when no radio mode is available).
        #[arg(long, default_value = "auto")]
        sideband: String,
        /// auto, carrier, or suppressed. Auto is carrier for CW and CW-R, suppressed for USB and LSB.
        #[arg(long, default_value = "auto")]
        dial_reference: String,
        /// Independent copies before a call that is not in Master.scp is published.
        #[arg(long, default_value_t = 2)]
        copies: u32,
        /// Independent copies before a Master.scp call is published.
        #[arg(long, default_value_t = 1)]
        master_copies: u32,
        /// How long a copy still counts, in seconds.
        #[arg(long, default_value_t = 600)]
        confirm_secs: u64,
        /// Copies farther apart than this are different spots, in kHz.
        #[arg(long, default_value_t = 0.2)]
        confirm_khz: f64,
        /// Super Check Partial MASTER.SCP. Also read from data/MASTER.SCP when this is omitted.
        #[arg(long)]
        master_scp: Option<PathBuf>,
    },
    /// Serve a telnet spot port, an optional live source, and (with `--browser`) the web UI.
    ///
    /// Omitted flags come from `--config` or `/etc/fathom.toml`, then from the built-in defaults.
    Serve(Box<ServeArgs>),
    /// List the radio models the installed Hamlib supports.
    RigModels {
        /// Only rows whose maker or model contains this text.
        search: Option<String>,
        /// The rigctld program to ask. Omit to look for one, else use the linked library.
        #[arg(long)]
        rigctld_path: Option<String>,
    },
    /// Run the decoder scenarios and print the results table.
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
        /// Resample to 48 kHz and decode in 20 second slices, as a browser upload is decoded.
        #[arg(long)]
        browser_path: bool,
        /// Decode in slices of this many seconds at the file's own sample rate.
        #[arg(long)]
        chunk_secs: Option<f32>,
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
    /// Audio waiting for the live decoder, while one is running.
    live_queue: Mutex<Option<Arc<LiveQueue>>>,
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
    rigctld: fathom_rig::RigctldManager,
    /// Its settings, kept so that pointing CAT back at it starts it again.
    rigctld_config: Option<fathom_rig::RigctldConfig>,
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
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    match cli.command {
        Command::Bench {
            out,
            cpu,
            practice,
            practice_dir,
            manifest,
            seconds,
            browser_path,
            chunk_secs,
            preview,
        } => {
            let table = if practice {
                fathom_server::practice::practice_table(
                    &fathom_server::practice::PracticeOptions {
                        manifest,
                        cache: practice_dir,
                        limit_secs: seconds,
                        browser_path,
                        chunk_secs,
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
                println!("wrote {}", path.display());
            }
        }
        Command::Generate { output } => {
            let (audio, rate, expected) = fathom_core::demo_recording();
            if let Some(parent) = output.parent() {
                std::fs::create_dir_all(parent)?;
            }
            write_wav(&output, rate, &audio)?;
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
            let file = fathom_core::read_wav(&wav)?;
            let tune = tune_from_flags(pitch_hz, &sideband, &dial_reference, None)?;
            let opts = AnalyzeOptions {
                dial_khz,
                spotter: call.clone(),
                tune,
                ..AnalyzeOptions::default()
            };
            let analysis = analyze_audio(&file.samples, file.sample_rate, &opts);
            for channel in &analysis.channels {
                println!(
                    "{:7.1} Hz  {:4.1} WPM  {:4.1} dB  {}",
                    channel.frequency_hz, channel.wpm, channel.snr_db, channel.text
                );
            }
            let master = MasterList::open(master_scp.as_deref())?;
            let confirm = confirm_config(copies, master_copies, confirm_secs, confirm_khz);
            let judged =
                CopyLedger::default().observe(&analysis.spots, unix_now(), &master, &confirm);
            print_judged(&call, &judged);
        }
        Command::Serve(args) => {
            let ServeArgs {
                config,
                browser,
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
                center_hz,
                rtl_rate,
                rtl_gain,
                rtl_agc,
                rtl_direct,
                rtl_ppm,
                sensitivity,
                noise_blanker,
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
                    center_hz,
                    rtl_rate,
                    rtl_gain,
                    rtl_agc,
                    rtl_direct,
                    rtl_ppm,
                    sensitivity,
                    noise_blanker,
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
            let (models, source) = fathom_rig::radio_models(rigctld_path.as_deref().unwrap_or(""));
            println!("# {} models from {source}", models.len());
            for row in fathom_rig::search_models(&models, search.as_deref().unwrap_or("")) {
                println!(
                    "{:>6}  {:<24} {:<26} {}",
                    row.id, row.maker, row.model, row.status
                );
            }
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
    let rigctld = fathom_rig::RigctldManager::new();
    if let Some(config) = args.rigctld.clone() {
        // The stop handler goes in first, so a stop at any moment also stops
        // rigctld. Ports open at once; rigctld settles in the background and
        // /api/health reports it.
        stop_rigctld_on_exit(rigctld.clone());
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
        let mut decoded = analyze_audio(&file.samples, file.sample_rate, &opts);
        let judged = quality.observe(&decoded.spots, unix_now(), &master, &confirm);
        for spot in &judged.publish {
            let line = format_cluster_spot_now(&args.call, spot);
            println!("{line}");
            spot_history.lock().push(line.clone());
            let _ = spots_tx.send(line);
        }
        decoded.spots = judged.spots;
        analysis = Some(serde_json::to_value(&decoded)?);
        source = format!("file {}", path.display());
        println!(
            "copied {} channel(s) from {}",
            decoded.channels.len(),
            path.display()
        );
    }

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
        live_queue: Mutex::new(None),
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
        let queue = Arc::new(LiveQueue::new(rate, live::MAX_BEHIND_SEC));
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
                    Some(taken) => decode_live(&state, &queue, &mut monitor, taken, false),
                    None if queue.is_closed() => break,
                    None => {}
                }
            }
            set_input(&state, "stdin pcm", "idle", Some("stdin closed".into()));
        });
    } else if let Some(addr) = args.rtl_tcp.clone() {
        spawn_rtl(state.clone(), addr, args.center_hz, args.rtl_rate);
    }

    if let Some(path) = state.config_path.lock().as_ref() {
        println!("config  {}", path.display());
    }
    println!("telnet  {}", args.telnet);
    println!("source  {source}");
    if !args.browser {
        println!("browser access off (add --browser or `browser = true` to serve the web UI)");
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
    println!("web UI  http://{}", args.http);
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

/// Decode one batch from the live queue and publish the result.
fn decode_live(
    state: &AppState,
    queue: &LiveQueue,
    monitor: &mut Monitor,
    taken: live::Taken,
    complex: bool,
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
        state
            .quality
            .lock()
            .set_heard_span(Some(monitor.heard_span_khz()));
        let update = if complex {
            monitor.push_iq(&segment.i, &segment.q)
        } else {
            monitor.push_real(&segment.i)
        };
        channels = update.channels.len();
        publish_live(state, update);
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
    let lag = queue.stats();
    let round = |value: f32, per: f64| (f64::from(value) * per).round() / per;
    json!({
        "behindSec": round(lag.behind_sec, 100.0),
        "droppedSec": round(lag.dropped_sec, 10.0),
        "load": round(lag.load, 100.0),
        "maxBehindSec": round(queue.max_behind_sec(), 10.0),
        "settleSec": round(queue.settle_sec(), 10.0),
        "retunes": lag.retunes,
        "workers": state.decoder_threads.load(Ordering::Relaxed),
        "channels": lag.channels,
        "blockMs": round(lag.block_ms, 10.0),
        "blockMsAvg": round(lag.block_ms_avg, 10.0),
        "blockMsPeak": round(lag.block_ms_peak, 10.0),
        "blockSec": round(lag.block_sec, 100.0),
    })
}

fn publish_live(state: &AppState, mut update: fathom_core::MonitorUpdate) {
    note_sample(state);
    if let Some(floor) = state.squelch_db.lock().filter(|floor| *floor > 0.0) {
        update.channels.retain(|channel| channel.snr_db >= floor);
        update.spots.retain(|spot| spot.snr_db >= floor);
    }
    let judged = judge(state, &update.spots);
    send_cluster(state, &judged.publish);
    update.spots = judged.spots;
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

fn spawn_rtl(state: Arc<AppState>, addr: String, center_hz: u64, rtl_rate: u32) {
    tokio::task::spawn_blocking(move || {
        let mut delay = Duration::from_secs(1);
        loop {
            let stop = run_rtl_session(&state, &addr, center_hz, rtl_rate);
            if stop.streamed {
                delay = Duration::from_secs(1);
            }
            eprintln!("rtl_tcp: {}; retrying in {}s", stop.error, delay.as_secs());
            set_input(&state, "rtl_tcp", "reconnecting", Some(stop.error));
            std::thread::sleep(delay);
            delay = next_delay(delay);
        }
    });
}

struct RtlStop {
    error: String,
    streamed: bool,
}

fn run_rtl_session(state: &AppState, addr: &str, center_hz: u64, rtl_rate: u32) -> RtlStop {
    let mut rtl = match RtlTcp::connect(addr, center_hz as u32, rtl_rate) {
        Ok(rtl) => rtl,
        Err(err) => {
            return RtlStop {
                error: err,
                streamed: false,
            }
        }
    };
    let factor = (rtl_rate / 24_000).max(1) as usize;
    let out_rate = rtl_rate / factor as u32;
    println!("rtl_tcp {addr} at {rtl_rate} Hz, watching the center {out_rate} Hz");
    *state.dial_khz.lock() = center_hz as f64 / 1000.0;
    let (tx, rx) = std::sync::mpsc::channel();
    *state.rtl_tune.lock() = Some(tx);
    let (hf_tx, hf_rx) = std::sync::mpsc::channel();
    *state.rtl_hf_tx.lock() = Some(hf_tx);
    let initial_hf = state.rtl_hf.lock().clone();
    if let Err(err) = rtl.apply_hf(&initial_hf) {
        tracing::warn!(%err, "rtl_tcp HF setup");
    }
    let _clear = RtlTuneGuard(state);
    set_input(state, "rtl_tcp", "running", None);
    let queue = Arc::new(LiveQueue::new(out_rate, live::MAX_BEHIND_SEC));
    *state.live_queue.lock() = Some(Arc::clone(&queue));
    std::thread::scope(|scope| {
        // Decoding runs beside the reader, so the socket is drained while a
        // rescan runs.
        scope.spawn(|| {
            let mut monitor = Monitor::new(live_config(state, out_rate, true));
            loop {
                match queue.take(Duration::from_secs(1)) {
                    Some(taken) => decode_live(state, &queue, &mut monitor, taken, true),
                    None if queue.is_closed() => break,
                    None => {}
                }
            }
        });
        let stop = read_rtl(state, &mut rtl, &queue, &rx, &hf_rx, factor);
        queue.close();
        stop
    })
}

fn read_rtl(
    state: &AppState,
    rtl: &mut RtlTcp,
    queue: &LiveQueue,
    rx: &Receiver<u64>,
    hf_rx: &Receiver<fathom_server::rtl::RtlHf>,
    factor: usize,
) -> RtlStop {
    let mut decimator = IqDecimator::new(factor);
    loop {
        while let Ok(hz) = rx.try_recv() {
            if let Err(err) = rtl.set_frequency(hz as u32) {
                tracing::warn!(%err, "rtl_tcp tune");
            }
            *state.dial_khz.lock() = hz as f64 / 1000.0;
        }
        while let Ok(hf) = hf_rx.try_recv() {
            if let Err(err) = rtl.apply_hf(&hf) {
                tracing::warn!(%err, "rtl_tcp HF setup");
            } else {
                *state.rtl_hf.lock() = hf;
            }
        }
        let read = rtl.read_iq(factor * 4096);
        let (i, q) = match read {
            Ok(pair) => pair,
            Err(err) => {
                return RtlStop {
                    error: err,
                    streamed: true,
                }
            }
        };
        let (i, q) = decimator.push(&i, &q);
        queue.push_iq(heard_now(state, true), &i, &q);
    }
}

struct RtlTuneGuard<'a>(&'a AppState);

impl Drop for RtlTuneGuard<'_> {
    fn drop(&mut self) {
        {
            let mut slot = self.0.rtl_tune.lock();
            *slot = None;
        }
    }
}

fn spawn_cat_poll(state: Arc<AppState>) {
    tokio::spawn(async move {
        let mut outage = fathom_rig::Outage::default();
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
    if !state.auth_required {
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

async fn health(State(state): State<Arc<AppState>>) -> Json<Value> {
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
        "memory": memory_value(),
        "rigctld": state.rigctld.status(),
        "pskReporter": state.psk.status(),
        "pskGrid": *state.psk_grid.lock(),
        "pskAntenna": *state.psk_antenna.lock(),
    }))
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

async fn session(State(state): State<Arc<AppState>>) -> Json<Value> {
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
        "authRequired": state.auth_required,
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

enum AudioNext {
    Switch(AudioChoice),
    Reopen,
    Stop,
}

fn run_audio(state: Arc<AppState>, commands: Receiver<AudioChoice>) {
    let mut want = match commands.recv() {
        Ok(choice) => choice,
        Err(_) => return,
    };
    // Device needle that is actually open, so a failed switch can go back.
    let mut opened: Option<Option<String>> = None;
    let mut delay = Duration::from_secs(1);
    loop {
        let rate = *state.audio_rate.lock();
        match fathom_server::audio::start(want.device.as_deref(), rate) {
            Ok(capture) => {
                let name = capture.device_name.clone();
                let rate = capture.sample_rate;
                opened = Some(want.device.clone());
                note_audio(&state, &name, "", want.generation, "running", Some(rate));
                println!("listening on {name} at {rate} Hz");
                delay = Duration::from_secs(1);
                match pump_audio(&state, &capture, &commands) {
                    AudioNext::Switch(next) => want = next,
                    AudioNext::Reopen => {
                        let err = state
                            .audio
                            .lock()
                            .error
                            .clone()
                            .unwrap_or_else(|| "audio device closed".into());
                        eprintln!("audio: {err}; retrying in {}s", delay.as_secs());
                        note_audio(
                            &state,
                            &name,
                            &err,
                            want.generation,
                            "reconnecting",
                            Some(rate),
                        );
                        match wait_audio(&commands, delay) {
                            AudioNext::Switch(next) => want = next,
                            AudioNext::Stop => return,
                            AudioNext::Reopen => delay = next_delay(delay),
                        }
                    }
                    AudioNext::Stop => return,
                }
            }
            Err(err) => {
                eprintln!("audio: {err}; retrying in {}s", delay.as_secs());
                let generation = want.generation;
                let previous = opened.clone().filter(|device| device != &want.device);
                if let Some(previous) = previous {
                    let rate = *state.audio_rate.lock();
                    if let Ok(capture) = fathom_server::audio::start(previous.as_deref(), rate) {
                        let name = capture.device_name.clone();
                        let rate = capture.sample_rate;
                        let message = format!("{err} Still listening on {name}.");
                        note_audio(&state, &name, &message, generation, "running", Some(rate));
                        match pump_audio(&state, &capture, &commands) {
                            AudioNext::Switch(next) => {
                                want = next;
                                continue;
                            }
                            AudioNext::Reopen => {
                                want.device = previous;
                                continue;
                            }
                            AudioNext::Stop => return,
                        }
                    }
                }
                note_audio(&state, "", &err, generation, "reconnecting", None);
                match wait_audio(&commands, delay) {
                    AudioNext::Switch(next) => {
                        want = next;
                        delay = Duration::from_secs(1);
                    }
                    AudioNext::Stop => return,
                    AudioNext::Reopen => delay = next_delay(delay),
                }
            }
        }
    }
}

/// Sleep, but wake up if the UI asks for a different device.
fn wait_audio(commands: &Receiver<AudioChoice>, delay: Duration) -> AudioNext {
    match commands.recv_timeout(delay) {
        Ok(choice) => AudioNext::Switch(choice),
        Err(RecvTimeoutError::Timeout) => AudioNext::Reopen,
        Err(RecvTimeoutError::Disconnected) => AudioNext::Stop,
    }
}

fn pump_audio(
    state: &AppState,
    capture: &fathom_server::audio::Capture,
    commands: &Receiver<AudioChoice>,
) -> AudioNext {
    let mut monitor = Monitor::new(live_config(state, capture.sample_rate, false));
    let queue = Arc::new(LiveQueue::new(capture.sample_rate, live::MAX_BEHIND_SEC));
    *state.live_queue.lock() = Some(Arc::clone(&queue));
    loop {
        let mut event = capture.samples.recv_timeout(Duration::from_millis(50));
        // Everything the capture delivered while the last rescan ran goes in
        // one push, and only the newest audio is kept if that is too much.
        while let Ok(CaptureEvent::Samples(block)) = &event {
            queue.push_real(heard_now(state, false), block);
            event = match capture.samples.try_recv() {
                Ok(next) => Ok(next),
                Err(mpsc::TryRecvError::Empty) => Err(RecvTimeoutError::Timeout),
                Err(mpsc::TryRecvError::Disconnected) => Err(RecvTimeoutError::Disconnected),
            };
        }
        if let Some(taken) = queue.take(Duration::ZERO) {
            decode_live(state, &queue, &mut monitor, taken, false);
        }
        match event {
            Ok(CaptureEvent::Samples(_)) => {}
            Ok(CaptureEvent::Fault(err)) => {
                {
                    let mut audio = state.audio.lock();
                    audio.state = "reconnecting".into();
                    audio.error = Some(err);
                }
                return AudioNext::Reopen;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return AudioNext::Reopen,
        }
        match newest_choice(commands) {
            Ok(Some(next)) => return AudioNext::Switch(next),
            Ok(None) => {}
            Err(()) => return AudioNext::Stop,
        }
    }
}

/// `Err` means the UI side is gone and no newer choice was waiting.
fn newest_choice(commands: &Receiver<AudioChoice>) -> Result<Option<AudioChoice>, ()> {
    let mut latest = None;
    loop {
        match commands.try_recv() {
            Ok(choice) => latest = Some(choice),
            Err(mpsc::TryRecvError::Empty) => return Ok(latest),
            Err(mpsc::TryRecvError::Disconnected) => {
                return if latest.is_some() {
                    Ok(latest)
                } else {
                    Err(())
                };
            }
        }
    }
}

fn note_audio(
    state: &AppState,
    device: &str,
    error: &str,
    generation: u64,
    status: &str,
    sample_rate: Option<u32>,
) {
    {
        let mut audio = state.audio.lock();
        if !device.is_empty() {
            audio.device = Some(device.to_string());
        }
        audio.error = if error.is_empty() {
            None
        } else {
            Some(error.to_string())
        };
        audio.state = status.to_string();
        if let Some(rate) = sample_rate {
            audio.sample_rate = Some(rate);
        }
    }
    let kind = "audio input";
    set_input(
        state,
        kind,
        status,
        if error.is_empty() {
            None
        } else {
            Some(error.to_string())
        },
    );
    {
        let mut slot = state.audio_applied.lock();
        *slot = generation;
    }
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
    let decoded = analyze_audio(&wav.samples, wav.sample_rate, &opts);
    Ok(Json(store_local(&state, decoded)?))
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
    let decoded = match recording.layout {
        SampleLayout::Real => analyze_audio(&real, recording.sample_rate, &opts),
        SampleLayout::Iq => analyze_iq(
            &real,
            imag.as_deref().unwrap_or(&[]),
            recording.sample_rate,
            &opts,
        ),
    };
    Ok(Json(store_local(&state, decoded)?))
}

/// Uploads are shown to the caller. They never join the telnet or cluster log.
fn store_local(state: &AppState, mut decoded: Analysis) -> Result<Value, String> {
    let mut ledger = CopyLedger::default();
    let judged = ledger.observe(&decoded.spots, unix_now(), &state.master, &state.confirm);
    decoded.spots = judged.spots;
    let value = serde_json::to_value(&decoded).map_err(|err| err.to_string())?;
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

async fn ws(State(state): State<Arc<AppState>>, upgrade: WebSocketUpgrade) -> impl IntoResponse {
    upgrade.on_upgrade(move |mut socket| async move {
        use axum::extract::ws::Message;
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
        if socket.send(Message::Text(hello.to_string())).await.is_err() {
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
                .send(Message::Text(payload.to_string()))
                .await
                .is_err()
            {
                return;
            }
        }
        loop {
            tokio::select! {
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
                            if socket.send(Message::Text(text)).await.is_err() {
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

fn judge(state: &AppState, spots: &[Spot]) -> QualityUpdate {
    let mut ledger = state.quality.lock();
    ledger.observe(spots, unix_now(), &state.master, &state.confirm)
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

fn print_judged(spotter: &str, judged: &QualityUpdate) {
    for spot in &judged.spots {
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

fn report_rigctld(status: &fathom_rig::RigctldStatus) {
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
fn stop_rigctld_on_exit(manager: fathom_rig::RigctldManager) {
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
        let _ = tokio::task::spawn_blocking(move || manager.stop()).await;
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

impl fathom_rig::QsyRadio for CatRadio {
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

fn qsy_cat_radio(state: &AppState, target: QsyTarget) -> Result<fathom_rig::QsyDone, String> {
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
    let done = fathom_rig::qsy_radio(
        &CatRadio(Arc::clone(&radio), polled),
        dial_for,
        fathom_rig::BAND_MEMORY_SETTLE,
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
    if body.clear_squelch == Some(true) {
        *state.squelch_db.lock() = None;
    } else if let Some(db) = body.squelch_db {
        *state.squelch_db.lock() = Some(db);
    }
    if let Some(rate) = body.audio_rate {
        *state.audio_rate.lock() = Some(rate);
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
    let stderr = tracing_subscriber::fmt::layer();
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
mod tests {
    use super::*;
    use axum::body::{to_bytes, Body};
    use fathom_core::{render_audio, write_wav, Station};
    use futures_util::StreamExt;
    use tower::ServiceExt;

    #[test]
    fn upload_errors_are_bad_requests() {
        let response = ApiError("not a RIFF WAVE file".into()).into_response();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn stdin_keeps_an_odd_byte_for_the_next_read() {
        let (samples, used) = pcm_s16le(&[0x00, 0x40, 0x01]);
        assert_eq!(used, 2);
        assert_eq!(samples.len(), 1);
        assert!((samples[0] - 0.5).abs() < 0.001, "{}", samples[0]);
    }

    #[test]
    fn a_pcm_stream_is_not_labeled_idle() {
        let mut args = ServeSettings::defaults();
        args.raw_s16 = true;
        assert_eq!(live_source(&args), "stdin pcm");
        assert_eq!(
            capture_block_reason(&args),
            "This listener is reading stdin PCM."
        );
    }

    #[test]
    fn a_sound_card_listener_can_change_devices() {
        let mut args = ServeSettings::defaults();
        args.audio = true;
        args.audio_device = Some("USB Audio CODEC".into());
        assert_eq!(capture_block_reason(&args), "");
        assert_eq!(live_source(&args), "audio input");
        args.rtl_tcp = Some("127.0.0.1:1234".into());
        args.audio = false;
        args.audio_device = None;
        assert_eq!(capture_block_reason(&args), "This listener is on rtl_tcp.");
    }

    #[test]
    fn an_audio_fault_retries_instead_of_looking_like_silence() {
        assert_eq!(audio_step(CaptureEvent::Fault("unplugged".into())), "retry");
        assert_eq!(audio_step(CaptureEvent::Samples(vec![0.1])), "audio");
        assert_eq!(audio_step(CaptureEvent::Samples(Vec::new())), "skip");
    }

    #[test]
    fn cat_retries_stay_quick_for_the_first_minute() {
        let secs = |s: u64| fathom_rig::retry_delay(Duration::from_secs(s));
        for s in [0, 1, 5, 20, 59] {
            assert_eq!(secs(s), Duration::from_secs(1), "{s} s in");
        }
        assert_eq!(secs(60), Duration::from_secs(2));
        assert_eq!(secs(90), Duration::from_secs(4));
        assert_eq!(secs(150), Duration::from_secs(16));
        assert_eq!(secs(180), Duration::from_secs(30));
        assert_eq!(secs(4000), Duration::from_secs(30));
    }

    #[test]
    fn two_failures_a_second_still_retry_every_second() {
        // A read failure then a refused connect, ten times over: still the
        // first seconds of the outage.
        let mut outage = fathom_rig::Outage::default();
        for _ in 0..20 {
            assert_eq!(outage.fail(), Duration::from_secs(1));
        }
        outage.clear();
        assert_eq!(outage.delay(), Duration::from_secs(1));
    }

    #[test]
    fn retry_backoff_caps_at_thirty_seconds() {
        assert_eq!(next_delay(Duration::from_secs(1)), Duration::from_secs(2));
        assert_eq!(next_delay(Duration::from_secs(16)), Duration::from_secs(30));
        assert_eq!(next_delay(Duration::from_secs(30)), Duration::from_secs(30));
    }

    /// A slow rigctld: every reply takes 15 ms, like a CI-V round trip.
    fn slow_rigctld() -> (u16, Arc<parking_lot::Mutex<Vec<String>>>) {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let sets = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let seen = Arc::clone(&sets);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { break };
                let seen = Arc::clone(&seen);
                std::thread::spawn(move || {
                    let mut out = stream.try_clone().unwrap();
                    let mut hz = 7_026_000u64;
                    for line in BufReader::new(stream).lines() {
                        let Ok(line) = line else { break };
                        std::thread::sleep(Duration::from_millis(15));
                        let line = line.trim().to_string();
                        let reply = if line == "f" {
                            format!("{hz}\n")
                        } else if line == "m" {
                            "CW\n500\n".to_string()
                        } else if let Some(value) = line.strip_prefix("F ") {
                            hz = value.trim().parse::<f64>().unwrap_or(0.0) as u64;
                            seen.lock().push(value.trim().to_string());
                            "RPRT 0\n".to_string()
                        } else {
                            "RPRT 0\n".to_string()
                        };
                        if out.write_all(reply.as_bytes()).is_err() {
                            break;
                        }
                    }
                });
            }
        });
        (port, sets)
    }

    #[test]
    fn qsy_waits_for_the_poller_instead_of_losing_the_radio() {
        let (port, sets) = slow_rigctld();
        let state = test_state();
        state.cat.lock().link = Some(RadioLink::Rigctld {
            host: "127.0.0.1".into(),
            port,
        });
        assert!(matches!(service_cat(&state), CatTick::Connected));
        let stop = Arc::new(AtomicBool::new(false));
        let poller = {
            let state = Arc::clone(&state);
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    service_cat(&state);
                }
            })
        };
        let mut failures = Vec::new();
        for n in 0..40u64 {
            let hz = 7_000_000.0 + n as f64 * 100.0;
            if let Err(err) = tune_radio_hz(&state, hz) {
                failures.push(err);
            }
            if let Err(err) = apply_skimmer_qsy(&state, 7_010_000.0 + n as f64 * 100.0) {
                failures.push(err);
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        stop.store(true, Ordering::Relaxed);
        poller.join().unwrap();
        assert!(failures.is_empty(), "{failures:?}");
        // Every click and every logger QSY reached the radio.
        assert_eq!(sets.lock().len(), 80);
    }

    /// Audio still queued when the radio moves was heard on the old dial.
    /// Decoding it after the move must not spot its stations on the new one.
    #[test]
    fn queued_audio_is_spotted_on_the_dial_it_was_heard_on() {
        let state = test_state();
        *state.dial_khz.lock() = 28_019.0;
        let tune = current_tune(&state, false);
        let rate = 8_000;
        let text = "CQ TEST K1ABC K1ABC TEST ".repeat(8);
        let mut station = Station::new(text.trim(), 1_100.0, 26.0, 12.0);
        station.seed = 4;
        let heard = render_audio(&[station], rate, 15.0, 0.05, 3);
        let quiet = render_audio(&[], rate, 14.0, 0.05, 5);
        let want_khz = tune.rf_hz(28_019_000.0, 1_100.0) / 1000.0;

        let queue = LiveQueue::new(rate, 60.0);
        let (before, in_flight) = heard.split_at(14 * rate as usize);
        queue.push_real(heard_now(&state, false), before);
        // The radio moves 11 kHz up. The last second of the old audio is
        // still on its way and arrives after the move.
        *state.dial_khz.lock() = 28_030.0;
        queue.push_real(heard_now(&state, false), in_flight);
        queue.push_real(heard_now(&state, false), &quiet);

        let mut monitor = Monitor::new(live_config(&state, rate, false));
        let taken = queue.take(Duration::ZERO).expect("audio");
        assert_eq!(taken.segments.len(), 2);
        // Decode in pieces, the way the live loop sees it.
        for segment in taken.segments {
            for (k, piece) in segment.i.chunks(rate as usize / 2).enumerate() {
                let one = live::Taken {
                    segments: vec![live::Segment {
                        heard: segment.heard,
                        i: piece.to_vec(),
                        q: Vec::new(),
                        retuned: segment.retuned && k == 0,
                    }],
                    dropped: 0,
                };
                decode_live(&state, &queue, &mut monitor, one, false);
            }
        }
        let lines = state.spot_history.lock().lines();
        let spotted: Vec<f64> = lines
            .iter()
            .filter(|line| line.contains("K1ABC"))
            .filter_map(|line| line.split_whitespace().nth(3)?.parse().ok())
            .collect();
        assert!(!spotted.is_empty(), "K1ABC was not spotted: {lines:?}");
        for khz in spotted {
            assert!(
                (khz - want_khz).abs() < 0.15,
                "K1ABC spotted at {khz} kHz, heard at {want_khz:.1}: {lines:?}"
            );
        }
    }

    fn test_state() -> Arc<AppState> {
        test_state_auth(false, None)
    }

    fn test_state_auth(auth_required: bool, api_token: Option<String>) -> Arc<AppState> {
        let (spots, _) = broadcast::channel(16);
        let (live, _) = broadcast::channel(16);
        let dial = Arc::new(Mutex::new(7000.0));
        Arc::new(AppState {
            analysis: Mutex::new(None),
            spots,
            live,
            spot_history: Arc::new(Mutex::new(SpotHistory::new())),
            spotter: "N0CALL".into(),
            dial_khz: dial,
            logger: Arc::new(fathom_telnet::LoggerDesk::new()),
            cat: Mutex::new(CatSession {
                link: None,
                radio: None,
                state: "off".into(),
                error: None,
                frequency_hz: None,
                mode: None,
                backend: None,
                detail: None,
                busy: false,
            }),
            tune: Mutex::new(Tune::cw_audio()),
            tune_prefs: Mutex::new(TunePrefs {
                pitch_hz: 600.0,
                sideband: "auto".into(),
                dial_reference: "auto".into(),
            }),
            rtl_tune: Mutex::new(None),
            quality: Mutex::new(CopyLedger::default()),
            master: MasterList::default(),
            confirm: confirm_config(1, 1, 600, 0.2),
            input: Mutex::new(InputStatus {
                kind: "idle".into(),
                state: "idle".into(),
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
            audio_rate: Mutex::new(None),
            sensitivity: Mutex::new(1.0),
            noise_blanker: Mutex::new(BlankerLevel::Off),
            squelch_db: Mutex::new(None),
            decode_workers: 1,
            decoder_threads: AtomicUsize::new(0),
            rtl_hf: Mutex::new(fathom_server::rtl::RtlHf::default()),
            rtl_hf_tx: Mutex::new(None),
            capture_blocked: "",
            api_token,
            auth_required,
            config_path: Mutex::new(None),
            telnet_addr: "127.0.0.1:7300".into(),
            telnet_password_set: false,
            telnet_ready: Arc::new(AtomicBool::new(true)),
            telnet_clients: Arc::new(AtomicUsize::new(0)),
            last_sample_ms: AtomicU64::new(0),
            running_since_ms: AtomicU64::new(0),
            stall_reported: AtomicBool::new(false),
            live_queue: Mutex::new(None),
            psk: fathomcw_pskreporter::PskReporter::start_to("Fathom test", "127.0.0.1:9".into()),
            station: fathom_server::station::StationSpots::start("127.0.0.1:9".parse().unwrap()),
            psk_grid: Mutex::new(String::new()),
            psk_antenna: Mutex::new(String::new()),
            cat_generation: AtomicU64::new(0),
            rigctld: fathom_rig::RigctldManager::new(),
            rigctld_config: None,
        })
    }

    fn w1amxy() -> Spot {
        Spot {
            callsign: "W1AMXY".into(),
            frequency_khz: 7000.4,
            rf_hz: 7_000_400.0,
            frequency_hz: 400.0,
            wpm: 18.0,
            snr_db: 24.0,
            time_utc: "1730".into(),
            text: "CQ DE W1AMXY W1AMXY".into(),
            confirmed: false,
            copies: 0,
            copies_needed: 0,
            in_master: false,
            stale: false,
            quality: fathom_core::SkimQuality::Valid,
        }
    }

    #[test]
    fn a_confirmed_upload_stays_off_the_cluster() {
        let state = test_state();
        let mut decoded = analyze_placeholder();
        decoded.spots = vec![w1amxy()];
        let value = store_local(&state, decoded).unwrap();
        let spots = value["spots"].as_array().unwrap();
        assert!(spots
            .iter()
            .any(|spot| spot["callsign"] == "W1AMXY" && spot["confirmed"] == true));
        assert!(state.spot_history.lock().is_empty());
        let _ = state.spots.subscribe();
        send_cluster(&state, &[w1amxy_confirmed()]);
        assert_eq!(state.spot_history.lock().len(), 1);
    }

    fn w1amxy_confirmed() -> Spot {
        let mut spot = w1amxy();
        spot.confirmed = true;
        spot.copies = 2;
        spot.copies_needed = 2;
        spot
    }

    fn analyze_placeholder() -> Analysis {
        serde_json::from_value(json!({
            "sampleRate": 8000,
            "dialKhz": 7000.0,
            "spectrogram": {
                "sampleRate": 8000,
                "hop": 128,
                "bins": 1,
                "binHz": 10.0,
                "freqMinHz": 0.0,
                "dbMin": 0.0,
                "dbMax": 40.0,
                "columns": [0],
                "columnCount": 1
            },
            "channels": [],
            "spots": []
        }))
        .unwrap()
    }

    #[tokio::test]
    async fn offline_upload_route_does_not_publish_spots() {
        let state = test_state();
        let app = router(state.clone(), PathBuf::from("web/dist"));
        let station = Station::new("CQ DE K8AXLR K8AXLR", 700.0, 22.0, 40.0);
        let audio = render_audio(&[station], 8_000, 12.0, 0.01, 3);
        let path = std::env::temp_dir().join(format!("fathom-upload-{}.wav", std::process::id()));
        write_wav(&path, 8_000, &audio).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/offline?format=wav&dialKhz=7000")
                    .body(Body::from(bytes))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 8 * 1024 * 1024)
            .await
            .unwrap();
        let value: Value = serde_json::from_slice(&body).unwrap();
        let calls: Vec<_> = value["spots"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|spot| spot["callsign"].as_str())
            .collect();
        assert!(
            calls.contains(&"K8AXLR"),
            "expected the upload to decode K8AXLR, got {value}"
        );
        assert!(
            state.spot_history.lock().is_empty(),
            "an upload must not become a telnet spot"
        );
    }

    #[test]
    fn a_missing_rig_retries_and_a_fake_rigctld_sets_the_dial() {
        let state = test_state();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        state.cat.lock().link = Some(RadioLink::Rigctld {
            host: "127.0.0.1".into(),
            port,
        });
        assert!(matches!(service_cat(&state), CatTick::Retry));
        assert_eq!(state.cat.lock().state, "reconnecting");
        assert!(state.cat.lock().radio.is_none());

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            use std::io::{Read, Write};
            loop {
                let mut buf = Vec::new();
                let mut byte = [0_u8; 1];
                loop {
                    let n = sock.read(&mut byte).unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.push(byte[0]);
                    if byte[0] == b'\n' {
                        break;
                    }
                }
                if buf.starts_with(b"f") {
                    sock.write_all(b"14025000\n").unwrap();
                } else if buf.starts_with(b"m") {
                    sock.write_all(b"USB\n").unwrap();
                } else {
                    sock.write_all(b"RPRT 0\n").unwrap();
                }
            }
        });
        state.cat.lock().link = Some(RadioLink::Rigctld {
            host: "127.0.0.1".into(),
            port,
        });
        state.cat.lock().error = None;
        assert!(matches!(service_cat(&state), CatTick::Connected));
        let dial = *state.dial_khz.lock();
        assert!((dial - 14025.0).abs() < 0.01, "{dial}");
        assert_eq!(state.cat.lock().mode.as_deref(), Some("USB"));
        assert_eq!(state.tune.lock().sideband, Sideband::Usb);
        assert_eq!(state.tune.lock().dial, DialReference::SuppressedCarrier);
        assert_eq!(state.tune_prefs.lock().sideband, "auto");
    }

    /// A radio that loads the band's stored mode (LSB) when the dial moves
    /// to another band, as the FT DX10 does.
    fn band_memory_rigctld() -> (u16, Arc<Mutex<Vec<String>>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let sets = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&sets);
        std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            use std::io::{Read, Write};
            let (mut hz, mut mode) = (28_090_000_u64, "CW");
            loop {
                let mut line = Vec::new();
                let mut byte = [0_u8; 1];
                loop {
                    if sock.read(&mut byte).unwrap_or(0) == 0 {
                        return;
                    }
                    if byte[0] == b'\n' {
                        break;
                    }
                    line.push(byte[0]);
                }
                let line = String::from_utf8_lossy(&line).trim().to_string();
                if line == "f" {
                    sock.write_all(format!("{hz}\n").as_bytes()).unwrap();
                } else if line == "m" {
                    sock.write_all(format!("{mode}\n500\n").as_bytes()).unwrap();
                } else if let Some(arg) = line.strip_prefix("F ") {
                    let to = arg.trim().parse::<f64>().unwrap().round() as u64;
                    if to / 1_000_000 != hz / 1_000_000 {
                        mode = "LSB";
                    }
                    hz = to;
                    seen.lock().push(line.clone());
                    sock.write_all(b"RPRT 0\n").unwrap();
                } else {
                    sock.write_all(b"RPRT 0\n").unwrap();
                }
            }
        });
        (port, sets)
    }

    #[test]
    fn a_logger_qsy_to_another_band_follows_the_bands_stored_mode() {
        let state = test_state();
        let (port, sets) = band_memory_rigctld();
        state.cat.lock().link = Some(RadioLink::Rigctld {
            host: "127.0.0.1".into(),
            port,
        });
        assert!(matches!(service_cat(&state), CatTick::Connected));
        assert_eq!(state.cat.lock().mode.as_deref(), Some("CW"));
        let note = apply_skimmer_qsy(&state, 14_053_615.0).unwrap();
        assert_eq!(note.as_deref(), Some("radio in LSB"));
        // CW puts the station on the dial; in LSB the dial goes the pitch above.
        let pitch = state.tune.lock().pitch_hz;
        let want = 14_053_615.0 + pitch;
        assert_eq!(
            *sets.lock(),
            ["F 14053615".to_string(), format!("F {want:.0}")]
        );
        assert!((*state.dial_khz.lock() - want / 1000.0).abs() < 1e-6);
        assert_eq!(state.tune.lock().sideband, Sideband::Lsb);
    }

    #[test]
    fn a_blackholed_rig_does_not_stop_other_work() {
        let state = test_state();
        state.cat.lock().link = Some(RadioLink::Flrig {
            host: "192.0.2.1".into(),
            port: 12345,
        });
        let ticks = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let ticks_for_decoder = std::sync::Arc::clone(&ticks);
        let decoder = std::thread::spawn(move || {
            let start = std::time::Instant::now();
            while start.elapsed() < std::time::Duration::from_millis(400) {
                ticks_for_decoder.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        });
        let started = std::time::Instant::now();
        assert!(matches!(service_cat(&state), CatTick::Retry));
        assert!(
            started.elapsed() < std::time::Duration::from_millis(700),
            "CAT connect blocked the caller for {:?}",
            started.elapsed()
        );
        decoder.join().unwrap();
        assert!(
            ticks.load(std::sync::atomic::Ordering::Relaxed) > 20,
            "decoder-side work stalled while CAT was dialing"
        );
        assert_eq!(state.cat.lock().state, "reconnecting");
        assert!(state.cat.lock().radio.is_none());
    }

    #[test]
    fn logger_marks_are_served_for_the_page() {
        let state = test_state();
        state
            .logger
            .mark("S52AMXB", 14017.0, "DUPE", SystemTime::now());
        state.logger.set_stopped(true);
        let value = logger_json(&state.logger);
        assert_eq!(value["stopped"], true);
        assert_eq!(value["marks"][0]["call"], "S52AMXB");
        assert_eq!(value["marks"][0]["code"], "DUPE");
    }

    #[test]
    fn a_running_source_with_no_audio_is_reported_stalled_once() {
        let state = test_state();
        set_input(&state, "audio input", "running", None);
        note_sample(&state);
        assert_eq!(source_state(&state), "running");
        assert!(check_stall(&state).is_none());
        // Six seconds with nothing.
        let old = unix_now_ms() - 6_000;
        state.last_sample_ms.store(old, Ordering::Relaxed);
        state.running_since_ms.store(old, Ordering::Relaxed);
        assert_eq!(source_state(&state), "stalled");
        let sent = check_stall(&state).expect("stall reported");
        assert_eq!(sent["type"], "source");
        assert_eq!(sent["sourceState"], "stalled");
        assert!(sent["lastSampleAgeMs"].as_u64().unwrap() >= 6_000);
        assert!(check_stall(&state).is_none(), "reported once");
        // Audio again.
        note_sample(&state);
        assert_eq!(source_state(&state), "running");
        let back = check_stall(&state).expect("recovery reported");
        assert_eq!(back["sourceState"], "running");
        assert!(check_stall(&state).is_none());
        // A source that never delivered anything stalls too.
        let state = test_state();
        set_input(&state, "stdin pcm", "running", None);
        state
            .running_since_ms
            .store(unix_now_ms() - 10_000, Ordering::Relaxed);
        assert_eq!(source_state(&state), "stalled");
        // An idle source is not stalled.
        set_input(&state, "stdin pcm", "idle", Some("stdin closed".into()));
        assert_eq!(source_state(&state), "idle");
    }

    #[tokio::test]
    async fn health_reports_source_audio_cat_and_telnet() {
        let state = test_state();
        state.input.lock().kind = "audio input".into();
        state.input.lock().state = "running".into();
        state.audio.lock().state = "running".into();
        state.audio.lock().device = Some("test".into());
        state.audio.lock().sample_rate = Some(48_000);
        note_sample(&state);
        let queue = Arc::new(LiveQueue::new(48_000, live::MAX_BEHIND_SEC));
        queue.push_real(heard_now(&state, false), &vec![0.0; 24_000]);
        queue.note_decode(48_000, Duration::from_millis(250), 4);
        *state.live_queue.lock() = Some(queue);
        state.decoder_threads.store(3, Ordering::Relaxed);
        let app = router(state, PathBuf::from("web/dist"));
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let value: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["source"], "audio input");
        assert_eq!(value["ok"], true);
        assert_eq!(value["sourceState"], "running");
        assert_eq!(value["audio"]["state"], "running");
        assert_eq!(value["audio"]["device"], "test");
        assert_eq!(value["cat"]["state"], "off");
        assert_eq!(value["telnet"]["state"], "listening");
        assert!(value["lastSampleAgeMs"].as_u64().is_some());
        assert_eq!(value["decoder"]["behindSec"], 0.5);
        assert_eq!(value["decoder"]["droppedSec"], 0.0);
        assert_eq!(value["decoder"]["maxBehindSec"], 2.0);
        assert_eq!(value["decoder"]["workers"], 3);
        assert_eq!(value["decoder"]["channels"], 4);
        assert_eq!(value["decoder"]["blockMs"], 250.0);
        assert_eq!(value["decoder"]["blockMsPeak"], 250.0);
        assert_eq!(value["decoder"]["blockSec"], 1.0);
        if cfg!(target_os = "linux") {
            assert!(value["memory"]["rssMb"].as_f64().unwrap() > 0.0);
            assert!(value["memory"]["peakRssMb"].as_f64().unwrap() > 0.0);
        }
        assert_eq!(value["decoder"]["load"], 0.25);
    }

    #[tokio::test]
    async fn a_network_client_needs_the_api_token() {
        let state = test_state_auth(true, Some("secret".into()));
        let denied = router(Arc::clone(&state), PathBuf::from("web/dist"))
            .oneshot(tune_request(None, "10.1.2.3:9"))
            .await
            .unwrap();
        assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);

        let allowed = router(Arc::clone(&state), PathBuf::from("web/dist"))
            .oneshot(tune_request(Some("secret"), "10.1.2.3:9"))
            .await
            .unwrap();
        assert_eq!(allowed.status(), StatusCode::OK);

        let local = router(state, PathBuf::from("web/dist"))
            .oneshot(tune_request(None, "127.0.0.1:9"))
            .await
            .unwrap();
        assert_eq!(local.status(), StatusCode::OK);
    }

    fn tune_request(token: Option<&str>, peer: &str) -> Request<Body> {
        let mut builder = Request::builder()
            .method("POST")
            .uri("/api/tune")
            .header("content-type", "application/json");
        if let Some(token) = token {
            builder = builder.header("x-api-token", token);
        }
        let mut request = builder
            .body(Body::from(
                r#"{"pitchHz":600,"sideband":"cw","dialReference":"carrier"}"#,
            ))
            .unwrap();
        let addr: SocketAddr = peer.parse().unwrap();
        request.extensions_mut().insert(ConnectInfo(addr));
        request
    }

    #[tokio::test]
    async fn apply_saves_cat_and_a_test_reads_the_fake_rig() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            use std::io::{Read, Write};
            let mut buf = Vec::new();
            let mut byte = [0_u8; 1];
            loop {
                if sock.read(&mut byte).unwrap_or(0) == 0 {
                    return;
                }
                buf.push(byte[0]);
                if byte[0] == b'\n' {
                    if buf.starts_with(b"f") {
                        sock.write_all(b"14025000\n").unwrap();
                    } else if buf.starts_with(b"m") {
                        sock.write_all(b"CW\n").unwrap();
                    } else {
                        sock.write_all(b"RPRT 0\n").unwrap();
                    }
                    buf.clear();
                }
            }
        });
        let state = test_state();
        let path = std::env::temp_dir().join(format!("fathom-apply-{}.toml", std::process::id()));
        std::fs::write(&path, "call = \"N0CALL\"\n").unwrap();
        *state.config_path.lock() = Some(path.clone());
        let link = format!("rigctld:127.0.0.1:{port}");
        let response = router(Arc::clone(&state), PathBuf::from("web/dist"))
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/rig/test")
                    .header("content-type", "application/json")
                    .body(Body::from(format!(r#"{{"cat":"{link}"}}"#)))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let value: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["ok"], true, "{value}");
        assert!((value["frequencyHz"].as_f64().unwrap() - 14_025_000.0).abs() < 1.0);
        assert_eq!(value["mode"], "CW");
        assert_eq!(value["band"], "20");

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            use std::io::{Read, Write};
            let mut buf = Vec::new();
            let mut byte = [0_u8; 1];
            loop {
                if sock.read(&mut byte).unwrap_or(0) == 0 {
                    return;
                }
                buf.push(byte[0]);
                if byte[0] == b'\n' {
                    if buf.starts_with(b"f") {
                        sock.write_all(b"7000000\n").unwrap();
                    } else if buf.starts_with(b"m") {
                        sock.write_all(b"CW\n").unwrap();
                    } else {
                        sock.write_all(b"RPRT 0\n").unwrap();
                    }
                    buf.clear();
                }
            }
        });
        let link = format!("rigctld:127.0.0.1:{port}");
        let response = router(Arc::clone(&state), PathBuf::from("web/dist"))
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/rig/connect")
                    .header("content-type", "application/json")
                    .body(Body::from(format!(r#"{{"cat":"{link}"}}"#)))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains(&link), "{saved}");
        assert!(saved.contains("N0CALL"), "{saved}");
        assert_eq!(state.cat.lock().state, "connected");
        assert!((*state.dial_khz.lock() - 7000.0).abs() < 0.01);
        let _ = std::fs::remove_file(&path);

        let denied = router(
            test_state_auth(true, Some("secret".into())),
            PathBuf::from("web/dist"),
        )
        .oneshot({
            let mut request = Request::builder()
                .method("POST")
                .uri("/api/rig/connect")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"cat":""}"#))
                .unwrap();
            request
                .extensions_mut()
                .insert(ConnectInfo(SocketAddr::from(([10, 0, 0, 8], 9))));
            request
        })
        .await
        .unwrap();
        assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn websocket_streams_waterfall_rows() {
        let state = test_state();
        let app = router(Arc::clone(&state), PathBuf::from("web/dist"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .unwrap();
        });
        let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
            .await
            .unwrap();
        let hello = socket.next().await.unwrap().unwrap();
        let hello = hello.to_text().unwrap();
        assert!(hello.contains("hello"), "{hello}");
        let payload = json!({
            "type": "update",
            "update": {
                "columns": [{"tSec": 0.1, "db": [1, 2, 3]}],
                "channels": [{
                    "id": 1,
                    "frequencyHz": 700.0,
                    "wpm": 18.0,
                    "snrDb": 12.0,
                    "text": "CQ DE W1AMXY",
                    "chars": [],
                    "callsigns": ["W1AMXY"]
                }],
                "spots": [],
                "bins": 3,
                "binHz": 10.0,
                "freqMinHz": 0.0,
                "sampleRate": 8000,
                "dialKhz": 7000.0
            }
        });
        state.live.send(payload.to_string()).unwrap();
        let frame = tokio::time::timeout(Duration::from_secs(2), socket.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let text = frame.to_text().unwrap().to_string();
        assert!(text.contains("CQ DE W1AMXY"), "{text}");
        assert!(text.contains("columns"), "{text}");
    }

    /// A logger's `SKIMMER/QSY` puts the station on the sidetone, like a click.
    #[test]
    fn logger_qsy_moves_the_rtl_center_by_the_pitch() {
        let state = test_state();
        let (tx, rx) = std::sync::mpsc::channel();
        *state.rtl_tune.lock() = Some(tx);
        apply_skimmer_qsy(&state, 14_025_000.0).unwrap();
        assert_eq!(rx.try_recv().unwrap(), 14_024_400, "600 Hz below on CW");
        *state.tune.lock() = tune_from_flags(700.0, "lsb", "suppressed", None).unwrap();
        apply_skimmer_qsy(&state, 7_025_000.0).unwrap();
        assert_eq!(
            rx.try_recv().unwrap(),
            7_025_700,
            "LSB puts the center above"
        );
    }

    /// With no radio and no rtl_tcp stream, a logger's QSY is refused, so the
    /// telnet port can tell the logger instead of acking a tune that never happened.
    #[test]
    fn logger_qsy_with_no_radio_is_refused() {
        let state = test_state();
        let err = apply_skimmer_qsy(&state, 14_025_000.0).unwrap_err();
        assert!(err.contains("no radio"), "{err}");
    }

    #[test]
    fn logger_qsy_dial_matches_click_to_tune_on_a_radio() {
        let state = test_state();
        *state.tune.lock() = tune_from_flags(600.0, "usb", "suppressed", None).unwrap();
        assert_eq!(skimmer_qsy_dial(&state, 14_025_000.0, true), 14_024_400.0);
        *state.tune.lock() = tune_from_flags(600.0, "cw", "carrier", None).unwrap();
        assert_eq!(skimmer_qsy_dial(&state, 14_025_000.0, true), 14_025_000.0);
    }
}
