// SPDX-License-Identifier: GPL-2.0-or-later

//! The `serve`, `tx-file` and `rx` subcommands.
//!
//! `serve` serves one station on a radio, with a sound card and
//! push-to-talk through rigctld, or with `--sim` several stations on
//! the channel simulator. `tx-file` writes a broadcast to a WAV file,
//! on any profile, and `rx` reads one back, listening for every profile
//! at once; neither keys a radio.

use std::io::Write;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use clap::{Args, ValueEnum};
use fathommodem_broadcast::{SignatureStatus, SigningKey};
use fathommodem_dsp::Resampler;
use fathommodem_hostif::broadcast::{
    BroadcastFormat, BroadcastReceiver, BroadcastRequest, FrameCodes, OutgoingBroadcast,
};
use fathommodem_hostif::known_keys::{KnownKeys, Signer};
use fathommodem_hostif::server::{self, ServerConfig, StationSetup};
use fathommodem_hostif::{Engine, EngineConfig, RadioNet};
use fathommodem_link::{Callsign, LocalDecoder};
use fathommodem_phy::{PaprControl, Profile, Transmitter, AUDIO_RATE};
use fathommodem_rt::detect::ModeDetector;
use fathommodem_rt::radio::RadioIo;
use fathommodem_sim::{ChannelConfig, Profile as FadingProfile};

use crate::radio::{self, RadioArgs};
use crate::wav;

/// Frame format of broadcasts, on the command line.
#[derive(Clone, Copy, ValueEnum)]
pub enum FormatArg {
    /// BPSK, rate 1/2, 2304-bit codewords.
    Robust,
    /// QPSK, rate 1/2, 1536-bit codewords; about twice as fast.
    Fast,
}

impl FormatArg {
    fn format(self) -> BroadcastFormat {
        match self {
            Self::Robust => BroadcastFormat::Robust,
            Self::Fast => BroadcastFormat::Fast,
        }
    }
}

/// Channel between simulated stations.
#[derive(Clone, Copy, ValueEnum)]
pub enum SimChannel {
    /// No fading.
    Awgn,
    /// Two-path fading, 0.5 ms delay, 0.1 Hz spread.
    Good,
    /// Two-path fading, 1 ms delay, 0.5 Hz spread.
    Moderate,
    /// Two-path fading, 2 ms delay, 1 Hz spread.
    Poor,
}

#[derive(Args)]
pub struct ServeArgs {
    /// Use simulated stations instead of a radio. Nothing is transmitted.
    #[arg(long)]
    sim: bool,
    /// Your station callsign. Only --sim may omit it or use N0CALL.
    #[arg(long, value_name = "CALL")]
    call: Option<String>,
    /// First port: command, then data, KISS and native API on the next
    /// three. 0 lets the system choose.
    #[arg(
        help_heading = "Connections from programs",
        long,
        default_value_t = 8300
    )]
    port: u16,
    /// Address to listen on. Anything but 127.0.0.1 shares the modem on
    /// the network.
    #[arg(
        help_heading = "Connections from programs",
        long,
        value_name = "ADDR",
        default_value = "127.0.0.1"
    )]
    bind: IpAddr,
    /// Another simulated station on the same channel, with its own ports
    /// 10 above the previous station's. Repeat for more.
    #[arg(
        help_heading = "Simulator, with --sim",
        long = "sim-station",
        value_name = "CALL"
    )]
    sim_stations: Vec<String>,
    /// Channel between the stations.
    #[arg(
        help_heading = "Simulator, with --sim",
        long,
        value_enum,
        default_value = "awgn"
    )]
    channel: SimChannel,
    /// Signal-to-noise ratio in 3000 Hz.
    #[arg(
        help_heading = "Simulator, with --sim",
        long,
        value_name = "DB",
        default_value_t = 20.0,
        allow_hyphen_values = true
    )]
    snr_db: f64,
    /// Run the simulated clock this many times faster than real time.
    #[arg(help_heading = "Simulator, with --sim", long, default_value_t = 1.0)]
    speed: f64,
    /// Seed of the channel simulator.
    #[arg(help_heading = "Simulator, with --sim", long, default_value_t = 1)]
    seed: u64,
    /// Frame format of broadcasts and datagrams.
    #[arg(
        help_heading = "Files and messages",
        long,
        value_enum,
        default_value = "robust"
    )]
    format: FormatArg,
    /// OFDM profile of broadcasts and datagrams, by occupied bandwidth.
    /// Connected sessions always use 2300.
    #[arg(
        help_heading = "Files and messages",
        long,
        value_enum,
        default_value = "2300"
    )]
    broadcast_profile: ProfileArg,
    /// Repair packets of broadcasts, in percent.
    #[arg(
        help_heading = "Files and messages",
        long,
        value_name = "PERCENT",
        default_value_t = 50
    )]
    repair: u32,
    /// Sign broadcasts with the ed25519 key whose 32-byte seed is in this
    /// file. Signing proves who sent a file; it does not hide anything.
    /// With --sim, only the --call station signs.
    #[arg(help_heading = "Files and messages", long, value_name = "FILE")]
    key: Option<PathBuf>,
    /// Text file of signing keys you know, one `HEXKEY NAME` a line. A
    /// received file then shows whether one of them signed it. Files are
    /// received either way.
    #[arg(help_heading = "Files and messages", long, value_name = "FILE")]
    known_keys: Option<PathBuf>,
    /// Keep what was heard of unfinished broadcasts in this folder.
    /// After a restart a native client can resume or discard them; until
    /// then nothing is done with them.
    #[arg(help_heading = "Files and messages", long, value_name = "DIR")]
    save_broadcasts: Option<PathBuf>,
    /// Keep sessions in this folder, so that one that breaks can go on
    /// later, also after a restart. Uses a draft of on-air version 4 for
    /// them, which the other station must have on too. Not tried on the air
    /// yet.
    #[arg(help_heading = "Files and messages", long, value_name = "DIR")]
    save_sessions: Option<PathBuf>,
    /// Answer stations that call. On a radio this transmits without
    /// asking, so stay at the controls. A client can turn it on and off
    /// too. The simulator always answers, unless --no-listen is given.
    #[arg(help_heading = "Connections from programs", long)]
    answer: bool,
    /// Do not answer connect requests. On a radio this is so without
    /// --answer.
    #[arg(
        help_heading = "Connections from programs",
        long,
        conflicts_with = "answer"
    )]
    no_listen: bool,
    /// LDPC decoder threads; defaults to up to two, none with
    /// --single-thread.
    #[arg(long, value_name = "N")]
    decode_threads: Option<usize>,
    /// Show connections from programs, and each transmission sent and
    /// heard, on standard error.
    #[arg(long)]
    verbose: bool,
    #[command(flatten)]
    radio: RadioArgs,
}

/// OFDM profile, by occupied bandwidth.
#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ProfileArg {
    /// 31 carriers, 484 Hz occupied.
    #[value(name = "500")]
    Narrow500,
    /// 73 carriers, 2281 Hz occupied.
    #[value(name = "2300")]
    Wide2300,
    /// 87 carriers, 2719 Hz occupied.
    #[value(name = "2800")]
    Wide2800,
}

impl ProfileArg {
    pub fn profile(self) -> fathommodem_phy::Profile {
        match self {
            Self::Narrow500 => Profile::NARROW_500,
            Self::Wide2300 => Profile::WIDE_2300,
            Self::Wide2800 => Profile::WIDE_2800,
        }
    }
}

#[derive(Args)]
pub struct TxFileArgs {
    /// File to send.
    file: PathBuf,
    /// Sending station's callsign, sent in plain text with the file.
    #[arg(long, value_name = "CALL")]
    call: String,
    /// WAV file to write the audio to (mono, 16-bit, 8000 Hz).
    #[arg(long, value_name = "WAV")]
    out: PathBuf,
    /// Name to send; defaults to the file's own name.
    #[arg(long)]
    name: Option<String>,
    /// Type hint to send with the file, such as text/plain.
    #[arg(long = "type", value_name = "TYPE", default_value = "")]
    type_hint: String,
    /// Repair packets, in percent of the source packets.
    #[arg(long, value_name = "PERCENT", default_value_t = 50)]
    repair: u32,
    /// Frame format.
    #[arg(long, value_enum, default_value = "robust")]
    format: FormatArg,
    /// OFDM profile, by occupied bandwidth. `rx` finds every profile on
    /// its own.
    #[arg(long, value_enum, default_value = "2300")]
    profile: ProfileArg,
    /// Send the file as it is, without trying zstd.
    #[arg(long)]
    no_compress: bool,
    /// Sign with the ed25519 key whose 32-byte seed is in this file.
    /// Signing proves who sent the file; it does not hide anything.
    #[arg(long, value_name = "FILE")]
    key: Option<PathBuf>,
}

#[derive(Args)]
pub struct RxArgs {
    /// WAV file to read, at any sample rate from 8000 Hz. Of a stereo file
    /// the first channel is used.
    #[arg(long = "in", value_name = "WAV")]
    input: PathBuf,
    /// Folder to save received files in. It is made if it does not exist.
    #[arg(long, value_name = "DIR", default_value = ".")]
    dir: PathBuf,
    /// Text file of signing keys you know, one `HEXKEY NAME` a line. A
    /// received file then shows whether one of them signed it. Files are
    /// received either way.
    #[arg(long, value_name = "FILE")]
    known_keys: Option<PathBuf>,
}

fn callsign(text: &str) -> Result<Callsign, String> {
    Callsign::new(text).map_err(|_| format!("{text} is not a valid callsign"))
}

fn decode_workers(args: &ServeArgs, single_thread: bool) -> usize {
    if single_thread {
        0
    } else {
        args.decode_threads
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(0, |n| n.get().min(2)))
    }
}

/// Writes one line of the serve banner to stdout. Nobody may be reading it
/// any more (a pipe whose reader has gone), and that must not stop the modem,
/// so a failed write is dropped.
fn say(line: std::fmt::Arguments) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

fn print_ports(server: &server::Server, bind: IpAddr) {
    if !bind.is_loopback() {
        // Like stdout, stderr may be a pipe nobody reads.
        let _ = writeln!(
            std::io::stderr(),
            "warning: listening on {bind}, so other machines on the network can use this modem"
        );
    }
    for p in server.ports() {
        say(format_args!(
            "{}: command {}, data {}, KISS {}, native {}",
            p.call.as_str(),
            p.command,
            p.data.port(),
            p.kiss.port(),
            p.native.port()
        ));
    }
}

/// Says which key signs. Only the public half is ever shown.
fn say_signing(key: Option<&SigningKey>) {
    if let Some(key) = key {
        let public: String = key
            .public_key()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        say(format_args!("broadcasts are signed; public key {public}"));
    }
}

fn radio_callsign(value: Option<&str>) -> Result<Callsign, String> {
    let call = callsign(value.ok_or("radio operation requires --call")?)?;
    if call.as_str().split('/').any(|part| part == "N0CALL") {
        return Err("use your own --call for radio operation; N0CALL is for --sim".into());
    }
    Ok(call)
}

/// Serve one station on a radio.
fn serve_radio(args: &ServeArgs, single_thread: bool) -> Result<(), String> {
    if !args.radio.audio.any() && args.radio.ptt.is_none() {
        return Err(
            "choose a radio with --audio DEVICE and --ptt rigctld|vox, or add --sim to serve stations on the channel simulator"
                .to_string(),
        );
    }
    if !args.sim_stations.is_empty() {
        return Err("--sim-station needs --sim".to_string());
    }
    if args.speed != 1.0 {
        return Err("a radio runs in real time; --speed needs --sim".to_string());
    }
    let call = radio_callsign(args.call.as_deref())?;
    let key = args.key.as_deref().map(read_key).transpose()?;
    let known_keys = args.known_keys.as_deref().map(read_known).transpose()?;
    radio::install_safety();
    let mut engine = EngineConfig::new(call);
    engine.listen = args.answer;
    engine.format = args.format.format();
    engine.broadcast_profile = args.broadcast_profile.profile().id;
    engine.repair_percent = args.repair;
    engine.station.turnaround_ms = args.radio.turnaround_ms;
    engine.station.resumable = args.save_sessions.is_some();
    engine.max_over_ms = args.radio.max_over_ms();
    let mut station = Engine::new(engine).map_err(|e| e.to_string())?;
    station.set_signing_key(key.clone());
    let radio = args.radio.open(single_thread)?;
    let io = RadioIo::start(radio.config).map_err(|e| format!("cannot start the radio: {e}"))?;
    let mut net = RadioNet::new(station, io, decode_workers(args, single_thread));
    net.send_over_others(args.radio.send_over_others);
    let config = ServerConfig {
        bind: args.bind,
        stations: vec![StationSetup {
            engine,
            signing_key: None,
            base_port: args.port,
        }],
        channel: ChannelConfig::clean(AUDIO_RATE),
        seed: 1,
        speed: 1.0,
        decode_workers: 0,
        known_keys: known_keys.clone(),
        save_broadcasts: args.save_broadcasts.clone(),
        save_sessions: args.save_sessions.clone(),
        log: args.verbose,
    };
    let server = server::start_on(config, Box::new(net)).map_err(|e| e.to_string())?;
    print_ports(&server, args.bind);
    say_signing(key.as_ref());
    say_known(args.known_keys.as_deref(), known_keys.as_ref());
    say(format_args!("{}", radio.summary));
    say(format_args!(
        "the radio transmits when a client asks{}; Ctrl-C stops and unkeys it",
        if args.answer {
            " and to answer stations that call"
        } else {
            ". It answers no calls until a client says so or you start it with --answer"
        }
    ));
    // Keep rigctld running as long as the server.
    let _rigctld = radio.rigctld;
    server.wait();
    Ok(())
}

pub fn serve(args: &ServeArgs, single_thread: bool) -> Result<(), String> {
    if !args.sim {
        return serve_radio(args, single_thread);
    }
    if args.radio.audio.any() || args.radio.ptt.is_some() {
        return Err(
            "--sim serves on the channel simulator; leave out --audio and --ptt".to_string(),
        );
    }
    if !(args.speed.is_finite() && args.speed > 0.0) {
        return Err("--speed must be above zero".to_string());
    }
    let key = args.key.as_deref().map(read_key).transpose()?;
    let known_keys = args.known_keys.as_deref().map(read_known).transpose()?;
    let mut channel = ChannelConfig::clean(AUDIO_RATE);
    channel.snr_db = Some(args.snr_db);
    channel.fading = match args.channel {
        SimChannel::Awgn => None,
        SimChannel::Good => Some(FadingProfile::Good.params()),
        SimChannel::Moderate => Some(FadingProfile::Moderate.params()),
        SimChannel::Poor => Some(FadingProfile::Poor.params()),
    };
    let mut stations = Vec::new();
    for (i, call) in std::iter::once(args.call.as_deref().unwrap_or("N0CALL"))
        .chain(args.sim_stations.iter().map(String::as_str))
        .enumerate()
    {
        let mut engine = EngineConfig::new(callsign(call)?);
        engine.listen = !args.no_listen || i > 0;
        engine.station.resumable = args.save_sessions.is_some();
        engine.format = args.format.format();
        engine.broadcast_profile = args.broadcast_profile.profile().id;
        engine.repair_percent = args.repair;
        let base_port = if args.port == 0 {
            0
        } else {
            u16::try_from(u32::from(args.port) + 10 * i as u32)
                .map_err(|_| "--port is too high for that many stations".to_string())?
        };
        stations.push(StationSetup {
            engine,
            signing_key: key.clone().filter(|_| i == 0),
            base_port,
        });
    }
    let decode_workers = decode_workers(args, single_thread);
    let config = ServerConfig {
        bind: args.bind,
        stations,
        channel,
        seed: args.seed,
        speed: args.speed,
        decode_workers,
        known_keys: known_keys.clone(),
        save_broadcasts: args.save_broadcasts.clone(),
        save_sessions: args.save_sessions.clone(),
        log: args.verbose,
    };
    let server = server::start(config).map_err(|e| e.to_string())?;
    print_ports(&server, args.bind);
    say_signing(key.as_ref());
    say_known(args.known_keys.as_deref(), known_keys.as_ref());
    say(format_args!(
        "simulated channel: {}, SNR {} dB, {}x real time; no radio is keyed",
        args.channel
            .to_possible_value()
            .map_or(String::new(), |v| v.get_name().to_string()),
        args.snr_db,
        args.speed
    ));
    server.wait();
    Ok(())
}

fn read_known(path: &Path) -> Result<KnownKeys, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    KnownKeys::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn say_known(path: Option<&Path>, known: Option<&KnownKeys>) {
    if let (Some(path), Some(known)) = (path, known) {
        say(format_args!(
            "{} known signing {} from {}",
            known.len(),
            if known.len() == 1 { "key" } else { "keys" },
            path.display()
        ));
    }
}

fn read_key(path: &Path) -> Result<SigningKey, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let seed: [u8; 32] = bytes
        .as_slice()
        .try_into()
        .map_err(|_| format!("{} must hold exactly 32 bytes", path.display()))?;
    Ok(SigningKey::from_seed(&seed))
}

/// Silence between overs and at each end of the WAV file, in samples.
const GAP: usize = AUDIO_RATE as usize / 2;

pub fn tx_file(args: &TxFileArgs) -> Result<(), String> {
    let call = callsign(&args.call)?;
    let contents = std::fs::read(&args.file)
        .map_err(|e| format!("cannot read {}: {e}", args.file.display()))?;
    let name = match &args.name {
        Some(name) => name.clone(),
        None => args
            .file
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("the file has no usable name; give one with --name")?
            .to_string(),
    };
    let key = args.key.as_deref().map(read_key).transpose()?;
    let format = args.format.format();
    let mut out = OutgoingBroadcast::new(&BroadcastRequest {
        contents: &contents,
        name: &name,
        station: call.as_str(),
        type_hint: &args.type_hint,
        compress: !args.no_compress,
        signing_key: key.as_ref(),
        format,
        repair_percent: args.repair,
    })
    .map_err(|e| format!("cannot send {name}: {e}"))?;
    let profile = args.profile.profile();
    let mut codes = FrameCodes::new();
    let mut tx = Transmitter::new(profile, PaprControl::default());
    let mut audio = vec![0.0f32; GAP];
    let (mut overs, mut frames, mut codewords) = (0, 0, 0);
    while !out.is_done() {
        for frame in out.next_over(&profile, usize::MAX, &mut codes) {
            codewords += usize::from(frame.header.blocks);
            frames += 1;
            tx.modulate(&frame.header, &frame.bits, &mut audio)
                .map_err(|e| format!("cannot modulate: {e:?}"))?;
        }
        overs += 1;
        audio.resize(audio.len() + GAP, 0.0);
    }
    wav::write(&args.out, AUDIO_RATE, &audio)
        .map_err(|e| format!("cannot write {}: {e}", args.out.display()))?;
    println!(
        "{name}: {} bytes from {}, file ID {:08x}, {} data packets in {codewords} codewords, {frames} frames in {overs} transmissions, {:.1} s of audio{}",
        contents.len(),
        call.as_str(),
        out.file_id(),
        out.packets(),
        audio.len() as f64 / f64::from(AUDIO_RATE),
        if key.is_some() { ", signed" } else { "" },
    );
    println!("Wrote {}. Nothing was transmitted.", args.out.display());
    Ok(())
}

fn signature(status: &SignatureStatus, known: Option<&KnownKeys>) -> String {
    let hex = |key: &[u8]| key.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let signer = match known.map_or(Signer::None, |k| k.signer(status)) {
        Signer::Known(name) => format!(" of {name}"),
        Signer::Unknown => " (not in your list)".to_string(),
        Signer::None => String::new(),
    };
    match status {
        SignatureStatus::Unsigned => "unsigned".to_string(),
        SignatureStatus::Valid(key) => format!("signature valid, key {}{signer}", hex(key)),
        SignatureStatus::Invalid(key) => format!("SIGNATURE INVALID, key {}", hex(key)),
    }
}

/// A path in `dir` for `name` that does not exist yet.
fn free_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    (1..)
        .map(|n| dir.join(format!("{name}.{n}")))
        .find(|p| !p.exists())
        .expect("some free name")
}

/// `samples` at the modem's own rate.
fn at_modem_rate(rate: u32, samples: Vec<f32>) -> Result<Vec<f32>, String> {
    if rate == AUDIO_RATE {
        return Ok(samples);
    }
    if rate < AUDIO_RATE {
        return Err(format!("the modem needs at least {AUDIO_RATE} Hz"));
    }
    let mut resampler = Resampler::new(rate, AUDIO_RATE).map_err(|e| e.to_string())?;
    let mut out = vec![0.0; resampler.max_output_len(samples.len())];
    let (_, made) = resampler.process(&samples, &mut out);
    out.truncate(made);
    Ok(out)
}

pub fn rx(args: &RxArgs, single_thread: bool) -> Result<bool, String> {
    let known = args.known_keys.as_deref().map(read_known).transpose()?;
    let (rate, samples) =
        wav::read(&args.input).map_err(|e| format!("cannot read {}: {e}", args.input.display()))?;
    let samples = at_modem_rate(rate, samples).map_err(|e| {
        format!(
            "cannot convert {} from {rate} Hz: {e}",
            args.input.display()
        )
    })?;
    let mut receiver = ModeDetector::all(true, !single_thread);
    let mut broadcast = BroadcastReceiver::new();
    let mut decoder = LocalDecoder::new(20);
    let mut frames = Vec::new();
    let mut done = Vec::new();
    let tail = vec![0.0f32; GAP];
    for chunk in samples.chunks(4096).chain(std::iter::once(&tail[..])) {
        receiver.push(chunk, &mut frames);
        for frame in frames.drain(..) {
            match broadcast.datagram(&frame, &mut decoder) {
                Some(Some(d)) => {
                    let to = d.to.as_ref().map_or("*", Callsign::as_str);
                    let text = String::from_utf8_lossy(&d.data);
                    println!(
                        "datagram from {} to {to}, port {}: {text}",
                        d.from.as_str(),
                        d.port
                    );
                }
                Some(None) => {}
                None => {
                    broadcast.push(&frame, &mut decoder, &mut done);
                }
            }
        }
    }
    let stats = broadcast.stats();
    println!(
        "{} broadcast frames, {} codewords ({} failed), {} packets",
        stats.frames, stats.codewords, stats.failed, stats.packets
    );
    let mut any = false;
    for completed in done {
        let file = match completed.result {
            Ok(file) => file,
            Err(e) => {
                println!("File {:08x} cannot be read: {e}", completed.file_id);
                continue;
            }
        };
        any = true;
        std::fs::create_dir_all(&args.dir)
            .map_err(|e| format!("cannot make the folder {}: {e}", args.dir.display()))?;
        let path = free_path(&args.dir, &file.name);
        std::fs::write(&path, &file.contents)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        println!(
            "{} from {}: {} bytes, {}, saved as {}",
            file.name,
            file.station,
            file.contents.len(),
            signature(&file.signature, known.as_ref()),
            path.display()
        );
    }
    if !any {
        println!("No files received.");
    }
    Ok(any)
}

#[cfg(test)]
mod tests {
    use super::radio_callsign;

    #[test]
    fn radio_requires_an_operator_call() {
        for value in [
            None,
            Some(""),
            Some(" n0call "),
            Some("N0CALL/P"),
            Some("bad"),
        ] {
            assert!(radio_callsign(value).is_err());
        }
        assert_eq!(radio_callsign(Some("k1amxt")).unwrap().as_str(), "K1AMXT");
    }
}
