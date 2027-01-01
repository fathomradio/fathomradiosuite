// SPDX-License-Identifier: GPL-2.0-or-later

//! Command-line entry point for the modem, the simulator, and the host interface.
//!
//! `sim` runs the channel simulator and the measurement harness through
//! the threaded receive pipeline, for the OFDM modem or the reference
//! FSK modem, with or without the LDPC code. With `--broadcast FILE` it
//! sends a file as a fountain-coded broadcast instead and reports
//! whether, and how soon, the receiver got it back. With `--session` it
//! runs a connected session between two stations instead, with the
//! handshake, acknowledgements and rate adaptation of the link layer,
//! and reports how long the transfer took.
//!
//! `serve` serves a station on a radio through the host interface: a
//! sound card, and push-to-talk through rigctld. It keys the radio only
//! when given `--ptt`. `serve --sim` serves stations on the channel
//! simulator instead. `tx-file` writes a broadcast to a WAV file, and
//! `rx` receives broadcasts from one. `audio-devices` lists sound
//! cards, and `rig-status` asks the radio for its frequency, mode and
//! PTT state without keying it.

#![forbid(unsafe_code)]

mod host;
mod manual;
mod radio;
mod wav;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use fathommodem_broadcast::{BuildOptions, SignatureStatus, SigningKey, DATA_OVERHEAD};
use fathommodem_fec::{BlockSize, LdpcCode, Rate};
use fathommodem_phy::{Modulation, PaprControl};
use fathommodem_rt::broadcast::{measure_broadcast, packet_stream, BroadcastResult};
use fathommodem_rt::ofdm::{CodedOfdm, OfdmModem, OfdmSettings};
use fathommodem_rt::sim::{
    measure_coded_pipelined, measure_pipelined, CodedFsk, CodedModem, DecodeStats,
};
use fathommodem_rt::{OverrunEvent, PipelineReport, RuntimeConfig, Threading};
use fathommodem_sim::{
    channel::DEFAULT_NOISE_BANDWIDTH_HZ, Channel, ChannelConfig, FadingParams, Interferer, Keying,
    Measurement, Profile, ReferenceFsk, SimError, Trial,
};

/// Shown after `--help`, from the first try to a station on the air.
const EXAMPLES: &str = "\
Examples:
  fathommodem serve --sim --sim-station K1AMXT
  fathommodem tx-file notice.txt --call N0CALL --out notice.wav
  fathommodem rx --in notice.wav --dir received
  fathommodem devices
  fathommodem rig-status
  fathommodem manual

Only 'serve' with --ptt and 'two-tone' can put your radio on the air.";

#[derive(Parser)]
#[command(
    name = "fathommodem",
    version,
    about = "Sends files and messages between stations over HF radio.",
    help_template = "{name} {version}\n{about}\n\nUsage: {usage}\n\n{all-args}{after-help}",
    subcommand_required = true,
    after_help = EXAMPLES
)]
struct Cli {
    /// Run the receive and transmit pipelines on one thread, for small
    /// boards. Results are the same as with threads.
    #[arg(long, global = true)]
    single_thread: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Measure the modem on a simulated radio channel.
    ///
    /// Reports the bit-error rate and the throughput at each signal-to-noise
    /// ratio (SNR).
    Sim(Box<SimArgs>),
    /// Write a file as modem audio to a WAV file. Nothing is transmitted.
    TxFile(host::TxFileArgs),
    /// Receive files from a WAV recording.
    Rx(host::RxArgs),
    /// Run the modem for other programs. Use --sim to try it without a radio.
    Serve(Box<host::ServeArgs>),
    /// List the sound cards and receive streams.
    #[command(visible_alias = "devices")]
    AudioDevices,
    /// Read or search the manual.
    Manual {
        /// Enter a topic number or search terms. Omit both to list all topics.
        words: Vec<String>,
    },
    /// Show the radio's frequency, mode and transmit state. Never transmits.
    RigStatus(radio::RigStatusArgs),
    /// Transmit two tones to set the drive level. This puts your radio on
    /// the air.
    ///
    /// Use a dummy load or a clear frequency.
    TwoTone(Box<radio::TwoToneArgs>),
}

#[derive(Clone, Copy, ValueEnum)]
enum ChannelKind {
    /// No fading.
    Awgn,
    /// Two-path fading, 0.5 ms delay, 0.1 Hz spread.
    Good,
    /// Two-path fading, 1 ms delay, 0.5 Hz spread.
    Moderate,
    /// Two-path fading, 2 ms delay, 1 Hz spread.
    Poor,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ModemKind {
    /// Reference 2-FSK at 100 bit/s, a yardstick for the simulator.
    Fsk,
    /// OFDM, on the profile chosen with --profile.
    Ofdm,
}

#[derive(Clone, Copy, ValueEnum)]
enum ModulationKind {
    /// One bit per carrier.
    Bpsk,
    /// Two bits per carrier.
    Qpsk,
    /// Four bits per carrier.
    #[value(name = "16qam")]
    Qam16,
    /// Six bits per carrier.
    #[value(name = "64qam")]
    Qam64,
}

impl ModulationKind {
    fn modulation(self) -> Modulation {
        match self {
            Self::Bpsk => Modulation::Bpsk,
            Self::Qpsk => Modulation::Qpsk,
            Self::Qam16 => Modulation::Qam16,
            Self::Qam64 => Modulation::Qam64,
        }
    }
}

/// Clip level for PAPR control, or none.
#[derive(Clone, Copy)]
struct Clip(Option<f32>);

fn parse_clip(text: &str) -> Result<Clip, String> {
    match text.trim() {
        "none" => Ok(Clip(None)),
        value => {
            let db: f32 = value
                .parse()
                .map_err(|_| "expected a level in dB or none".to_string())?;
            if db.is_finite() && db > 0.0 {
                Ok(Clip(Some(db)))
            } else {
                Err("the clip level must be above 0 dB".to_string())
            }
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum CodeSize {
    /// 768-bit codewords.
    Short,
    /// 1536-bit codewords.
    Medium,
    /// 2304-bit codewords.
    Long,
}

impl CodeSize {
    fn block_size(self) -> BlockSize {
        match self {
            Self::Short => BlockSize::Short,
            Self::Medium => BlockSize::Medium,
            Self::Long => BlockSize::Long,
        }
    }
}

/// The code the simulator uses, if any.
#[derive(Clone, Copy)]
struct Coding(Option<Rate>);

fn parse_rate(text: &str) -> Result<Coding, String> {
    let rate = match text.trim() {
        "none" => None,
        "1/2" => Some(Rate::R1_2),
        "2/3" => Some(Rate::R2_3),
        "3/4" => Some(Rate::R3_4),
        "5/6" => Some(Rate::R5_6),
        _ => return Err("expected none, 1/2, 2/3, 3/4 or 5/6".to_string()),
    };
    Ok(Coding(rate))
}

#[derive(Args)]
struct SimArgs {
    /// Modem under test.
    #[arg(help_heading = "Modem", long, value_enum, default_value = "fsk")]
    modem: ModemKind,
    /// OFDM profile, by occupied bandwidth.
    #[arg(help_heading = "Modem", long, value_enum, default_value = "2300")]
    profile: host::ProfileArg,
    /// Have the OFDM receiver listen for every profile, one receiver per
    /// set of carriers, as for automatic mode detection. Each receiver
    /// runs on a thread of its own unless --single-thread is given.
    #[arg(help_heading = "Modem", long)]
    detect_all: bool,
    /// OFDM payload modulation.
    #[arg(help_heading = "Modem", long, value_enum, default_value = "qpsk")]
    modulation: ModulationKind,
    /// OFDM peak-to-average power control: clip level in dB above the
    /// mean envelope power, or none.
    #[arg(help_heading = "Modem", long, value_name = "DB", default_value = "6.5", value_parser = parse_clip)]
    papr_clip_db: Clip,
    /// Channel model.
    #[arg(
        help_heading = "Radio channel",
        long,
        value_enum,
        default_value = "awgn"
    )]
    channel: ChannelKind,
    /// Override the fading path delay, in milliseconds.
    #[arg(help_heading = "Radio channel", long, value_name = "MS")]
    delay_ms: Option<f64>,
    /// Override the fading frequency spread, in hertz.
    #[arg(help_heading = "Radio channel", long, value_name = "HZ")]
    spread_hz: Option<f64>,
    /// SNR points in dB, comma-separated.
    #[arg(
        help_heading = "Radio channel",
        long,
        value_name = "DB",
        value_delimiter = ',',
        allow_hyphen_values = true,
        default_value = "-5,0,5,10,15,20"
    )]
    snr_db: Vec<f64>,
    /// Bandwidth the SNR refers to, in hertz.
    #[arg(help_heading = "Radio channel", long, value_name = "HZ", default_value_t = DEFAULT_NOISE_BANDWIDTH_HZ)]
    noise_bandwidth_hz: f64,
    /// Frequency offset, in hertz.
    #[arg(
        help_heading = "Radio channel",
        long,
        value_name = "HZ",
        default_value_t = 0.0,
        allow_negative_numbers = true
    )]
    offset_hz: f64,
    /// Frequency drift, in hertz per second.
    #[arg(
        help_heading = "Radio channel",
        long,
        value_name = "HZ",
        default_value_t = 0.0,
        allow_negative_numbers = true
    )]
    drift_hz_per_s: f64,
    /// Sample clock offset between the sound cards: how far the
    /// receiving card runs fast, in parts per million.
    #[arg(
        help_heading = "Radio channel",
        long,
        value_name = "PPM",
        default_value_t = 0.0,
        allow_negative_numbers = true
    )]
    clock_ppm: f64,
    /// Steady interfering carrier as FREQ_HZ:LEVEL_DB, relative to the
    /// signal. Repeat for more carriers.
    #[arg(help_heading = "Radio channel", long, value_name = "FREQ:DB", value_parser = parse_interferer)]
    qrm: Vec<(f64, f64)>,
    /// Randomly keyed interfering carrier as FREQ_HZ:LEVEL_DB. Repeat for
    /// more carriers.
    #[arg(help_heading = "Radio channel", long, value_name = "FREQ:DB", value_parser = parse_interferer)]
    qrm_keyed: Vec<(f64, f64)>,
    /// Element length of keyed carriers, in milliseconds.
    #[arg(
        help_heading = "Radio channel",
        long,
        value_name = "MS",
        default_value_t = 60.0
    )]
    keyed_element_ms: f64,
    /// Turn off the OFDM receiver's notch filters for strong carriers in
    /// the band, to measure what they do.
    #[arg(help_heading = "Modem", long)]
    no_notch: bool,
    /// Bits sent at each SNR point.
    #[arg(help_heading = "Measurement", long, default_value_t = 20_000)]
    bits: usize,
    /// Bits per frame for the frame-error rate and throughput. Defaults
    /// to 256, or with --fec to the information bits of one codeword.
    #[arg(help_heading = "Measurement", long)]
    frame_bits: Option<usize>,
    /// LDPC code rate: none, 1/2, 2/3, 3/4 or 5/6. With a code, the bits
    /// are information bits and Eb/N0 is per information bit.
    #[arg(help_heading = "Modem", long, value_name = "RATE", default_value = "none", value_parser = parse_rate)]
    fec: Coding,
    /// LDPC codeword length. Without a code, OFDM frames still carry
    /// blocks of this many bits.
    #[arg(help_heading = "Modem", long, value_enum, default_value = "long")]
    fec_size: CodeSize,
    /// Codewords interleaved together. OFDM sends one interleaver frame
    /// per PHY frame. Defaults to 1 for FSK and 4 for OFDM.
    #[arg(help_heading = "Modem", long, value_name = "CODEWORDS")]
    interleave: Option<usize>,
    /// Largest number of LDPC decoder iterations per codeword.
    #[arg(help_heading = "Modem", long, default_value_t = 20)]
    ldpc_iterations: u32,
    /// LDPC decoder threads. Defaults to the available cores, at most 4;
    /// --single-thread decodes on the pipeline's thread.
    #[arg(help_heading = "Modem", long, value_name = "N")]
    decode_threads: Option<usize>,
    /// Audio sample rate, in hertz.
    #[arg(help_heading = "Modem", long, default_value_t = 8000)]
    sample_rate: u32,
    /// Seed for the bits, fading, interference, and noise. Must be non-zero.
    #[arg(help_heading = "Measurement", long, default_value_t = 1)]
    seed: u64,
    /// Print comma-separated values instead of a table.
    #[arg(help_heading = "Measurement", long)]
    csv: bool,
    /// Print CPU time per pipeline thread after the results. With --csv
    /// the report goes to standard error.
    #[arg(help_heading = "Measurement", long)]
    cpu: bool,
    /// Deliver audio to the receiver at this multiple of real time, as a
    /// sound card would, and report capture overruns. Without it the
    /// simulator runs as fast as the receiver takes audio.
    #[arg(help_heading = "Measurement", long, value_name = "SPEED")]
    pace: Option<f64>,
    #[command(flatten)]
    broadcast: BroadcastArgs,
    #[command(flatten)]
    session: SessionArgs,
}

#[derive(Args)]
#[command(next_help_heading = "Connected session")]
struct SessionArgs {
    /// Send this file from one station to another in a connected session
    /// with ARQ and rate adaptation, over the same channel model in both
    /// directions. The session chooses its own modulation and code, so
    /// --modulation, --fec and --interleave do not apply. Needs
    /// --modem ofdm.
    #[arg(long, value_name = "FILE", conflicts_with_all = ["broadcast", "session_bytes"])]
    session: Option<PathBuf>,
    /// Send this many pseudo-random bytes in a connected session instead
    /// of a file.
    #[arg(long, value_name = "BYTES", conflicts_with = "broadcast")]
    session_bytes: Option<usize>,
    /// Have the called station send this file back in the same session,
    /// once the session is up, so data goes both ways.
    #[arg(long, value_name = "FILE", conflicts_with = "reply_bytes")]
    reply: Option<PathBuf>,
    /// Have the called station send this many pseudo-random bytes back
    /// in the same session.
    #[arg(long, value_name = "BYTES")]
    reply_bytes: Option<usize>,
    /// Longest time a station keeps the channel while the other one
    /// wants it, in milliseconds.
    #[arg(long, value_name = "MS", default_value_t = 60_000)]
    max_hold_ms: u64,
    /// Time from the end of one over to the start of the reply, in
    /// milliseconds.
    #[arg(long, value_name = "MS", default_value_t = 300)]
    turnaround_ms: u64,
    /// Fastest data mode, 0 to 11.
    #[arg(long, value_name = "MODE", default_value_t = fathommodem_link::TOP_MODE)]
    top_mode: u8,
    /// Break the session after this many overs, restart both stations and
    /// resume it, in on-air version 4.
    #[arg(long, value_name = "OVERS")]
    interrupt: Option<usize>,
    /// Print every over of the session.
    #[arg(long)]
    session_log: bool,
}

#[derive(Args)]
#[command(next_help_heading = "File broadcast")]
struct BroadcastArgs {
    /// Send this file as a fountain-coded broadcast instead of random
    /// bits, and report when the receiver recovered it. Needs --fec.
    #[arg(long, value_name = "FILE")]
    broadcast: Option<PathBuf>,
    /// Repair packets to send, as a percentage of the packets that carry
    /// the file once.
    #[arg(long, value_name = "PERCENT", default_value_t = 50)]
    repair: u32,
    /// Callsign of the sending station, sent in plain text with the file.
    #[arg(long, value_name = "CALL", default_value = "N0CALL")]
    station: String,
    /// Send the file without zstd compression.
    #[arg(long)]
    no_compress: bool,
    /// Sign the broadcast with an ed25519 key made from --seed, so the
    /// receiver's signature check is exercised. Signing never encrypts.
    #[arg(long)]
    sign: bool,
    /// Fountain decoder threads. Defaults to the available cores, at
    /// most 2; --single-thread decodes on the pipeline's thread.
    #[arg(long, value_name = "N")]
    fountain_threads: Option<usize>,
}

fn parse_interferer(text: &str) -> Result<(f64, f64), String> {
    let (freq, level) = text
        .split_once(':')
        .ok_or_else(|| "expected FREQ_HZ:LEVEL_DB".to_string())?;
    let freq: f64 = freq
        .trim()
        .parse()
        .map_err(|_| "bad frequency".to_string())?;
    let level: f64 = level.trim().parse().map_err(|_| "bad level".to_string())?;
    Ok((freq, level))
}

impl SimArgs {
    fn fading(&self) -> Result<Option<FadingParams>, String> {
        let profile = match self.channel {
            ChannelKind::Awgn => {
                if self.delay_ms.is_some() || self.spread_hz.is_some() {
                    return Err(
                        "--delay-ms and --spread-hz need a fading channel (good, moderate, or poor)"
                            .into(),
                    );
                }
                return Ok(None);
            }
            ChannelKind::Good => Profile::Good,
            ChannelKind::Moderate => Profile::Moderate,
            ChannelKind::Poor => Profile::Poor,
        };
        let mut params = profile.params();
        if let Some(delay_ms) = self.delay_ms {
            params.delay_s = delay_ms / 1000.0;
        }
        if let Some(spread_hz) = self.spread_hz {
            params.spread_hz = spread_hz;
        }
        Ok(Some(params))
    }

    fn interferers(&self) -> Vec<Interferer> {
        let steady = self.qrm.iter().map(|&(freq_hz, level_db)| Interferer {
            freq_hz,
            level_db,
            keying: Keying::Steady,
        });
        let keyed = self
            .qrm_keyed
            .iter()
            .map(|&(freq_hz, level_db)| Interferer {
                freq_hz,
                level_db,
                keying: Keying::Random {
                    element_s: self.keyed_element_ms / 1000.0,
                },
            });
        steady.chain(keyed).collect()
    }

    fn describe_channel(&self, fading: Option<FadingParams>) -> String {
        let mut text = match fading {
            None => "awgn".to_string(),
            Some(params) => format!(
                "{} fading, delay {:.3} ms, spread {:.3} Hz",
                self.channel
                    .to_possible_value()
                    .map_or("custom".to_string(), |v| v.get_name().to_string()),
                params.delay_s * 1000.0,
                params.spread_hz
            ),
        };
        text.push_str(&format!(
            "; offset {} Hz, drift {} Hz/s",
            self.offset_hz, self.drift_hz_per_s
        ));
        if self.clock_ppm != 0.0 {
            text.push_str(&format!("; sample clock {} ppm", self.clock_ppm));
        }
        for (freq, level) in &self.qrm {
            text.push_str(&format!("; carrier {freq} Hz at {level} dB"));
        }
        for (freq, level) in &self.qrm_keyed {
            text.push_str(&format!(
                "; keyed carrier {freq} Hz at {level} dB, {} ms elements",
                self.keyed_element_ms
            ));
        }
        text
    }
}

/// The modem a simulation runs.
enum SimModem {
    Fsk(ReferenceFsk),
    CodedFsk(Box<CodedFsk>),
    Ofdm(OfdmModem),
    CodedOfdm(Box<CodedOfdm>),
}

impl SimModem {
    fn new(args: &SimArgs, single_thread: bool) -> Result<Self, String> {
        let depth = args.interleave.unwrap_or(match args.modem {
            ModemKind::Fsk => 1,
            ModemKind::Ofdm => 4,
        });
        if depth == 0 {
            return Err("--interleave must be at least 1".into());
        }
        let block_size = args.fec_size.block_size();
        Ok(match args.modem {
            ModemKind::Fsk => {
                let fsk = ReferenceFsk::new(args.sample_rate).map_err(|e| e.to_string())?;
                match args.fec.0 {
                    Some(rate) => Self::CodedFsk(Box::new(
                        CodedFsk::new(
                            fsk,
                            LdpcCode::new(rate, block_size),
                            depth,
                            args.ldpc_iterations,
                        )
                        .map_err(|e| e.to_string())?,
                    )),
                    None => Self::Fsk(fsk),
                }
            }
            ModemKind::Ofdm => {
                if args.sample_rate != fathommodem_phy::AUDIO_RATE {
                    return Err(format!(
                        "the OFDM modem runs at {} Hz",
                        fathommodem_phy::AUDIO_RATE
                    ));
                }
                let blocks = u8::try_from(depth)
                    .ok()
                    .filter(|&b| b <= fathommodem_phy::header::MAX_BLOCKS)
                    .ok_or_else(|| {
                        format!(
                            "OFDM frames hold at most {} blocks",
                            fathommodem_phy::header::MAX_BLOCKS
                        )
                    })?;
                let mut settings = OfdmSettings::for_profile(
                    args.profile.profile(),
                    args.modulation.modulation(),
                    block_size,
                    blocks,
                );
                settings.detect_all = args.detect_all;
                settings.detect_threads = !single_thread;
                settings.papr = PaprControl {
                    clip_db: args.papr_clip_db.0,
                    ..PaprControl::default()
                };
                settings.notch = !args.no_notch;
                match args.fec.0 {
                    Some(rate) => Self::CodedOfdm(Box::new(
                        CodedOfdm::new(settings, rate, args.ldpc_iterations)
                            .map_err(|e| e.to_string())?,
                    )),
                    None => Self::Ofdm(OfdmModem::new(settings)),
                }
            }
        })
    }

    /// The code: rate, codeword bits, interleaver depth, iterations.
    fn code(&self) -> Option<(Rate, usize, usize, u32)> {
        match self {
            Self::CodedFsk(m) => Some((
                m.code().rate(),
                m.code().codeword_bits(),
                m.interleaver().depth(),
                m.max_iterations(),
            )),
            Self::CodedOfdm(m) => Some((
                m.code().rate(),
                m.code().codeword_bits(),
                usize::from(m.settings().blocks),
                m.max_iterations(),
            )),
            Self::Fsk(_) | Self::Ofdm(_) => None,
        }
    }

    fn info_bits(&self) -> Option<usize> {
        match self {
            Self::CodedFsk(m) => Some(m.code().info_bits()),
            Self::CodedOfdm(m) => Some(m.code().info_bits()),
            Self::Fsk(_) | Self::Ofdm(_) => None,
        }
    }

    fn describe(&self, sample_rate: u32) -> String {
        let ofdm = |s: &OfdmSettings| {
            let clip = s.papr.clip_db.map_or("no PAPR clipping".to_string(), |db| {
                format!("PAPR clipped at {db} dB")
            });
            let notch = if s.notch { "" } else { ", notch off" };
            let detect = match (s.detect_all, s.detect_threads) {
                (false, _) => "",
                (true, true) => ", every profile's receiver, one thread each",
                (true, false) => ", every profile's receiver",
            };
            format!(
                "OFDM {:.0} Hz, {}, {:.0} bit/s raw, {} blocks of {} bits per frame ({:.2} s), {clip}{notch}{detect}",
                s.profile.occupied_bandwidth_hz(),
                s.modulation.name(),
                s.raw_bit_rate(),
                s.blocks,
                s.block_size.codeword_bits(),
                s.frame_duration_s(),
            )
        };
        match self {
            Self::Fsk(_) | Self::CodedFsk(_) => format!(
                "reference 2-FSK, {} bit/s, {sample_rate} Hz sample rate",
                ReferenceFsk::BAUD
            ),
            Self::Ofdm(m) => ofdm(m.settings()),
            Self::CodedOfdm(m) => ofdm(m.settings()),
        }
    }

    fn measure(
        &mut self,
        config: &ChannelConfig,
        trial: Trial,
        runtime: &RuntimeConfig,
        workers: usize,
        pace: Option<f64>,
    ) -> Result<(Measurement, Option<DecodeStats>, PipelineReport), SimError> {
        let coded = |r: (Measurement, DecodeStats, PipelineReport)| (r.0, Some(r.1), r.2);
        let plain = |r: (Measurement, PipelineReport)| (r.0, None, r.1);
        Ok(match self {
            Self::Fsk(m) => plain(measure_pipelined(
                m,
                config,
                trial,
                runtime,
                pace,
                &log_overrun,
            )?),
            Self::Ofdm(m) => plain(measure_pipelined(
                m,
                config,
                trial,
                runtime,
                pace,
                &log_overrun,
            )?),
            Self::CodedFsk(m) => coded(measure_coded_pipelined(
                m.as_mut(),
                config,
                trial,
                runtime,
                workers,
                pace,
                &log_overrun,
            )?),
            Self::CodedOfdm(m) => coded(measure_coded_pipelined(
                m.as_mut(),
                config,
                trial,
                runtime,
                workers,
                pace,
                &log_overrun,
            )?),
        })
    }
}

fn run_sim(args: &SimArgs, threading: Threading) -> Result<(), String> {
    let fading = args.fading()?;
    if let Some(pace) = args.pace {
        if !(pace.is_finite() && pace > 0.0) {
            return Err("--pace must be a positive number".into());
        }
    }
    let mut modem = SimModem::new(args, threading == Threading::Single)?;
    if args.broadcast.broadcast.is_some() && modem.code().is_none() {
        return Err("--broadcast needs a code: add --fec".into());
    }
    let mut config = ChannelConfig::clean(args.sample_rate);
    config.fading = fading;
    config.offset_hz = args.offset_hz;
    config.drift_hz_per_s = args.drift_hz_per_s;
    config.clock_ppm = args.clock_ppm;
    config.interferers = args.interferers();
    config.noise_bandwidth_hz = args.noise_bandwidth_hz;
    let frame_bits = args
        .frame_bits
        .unwrap_or_else(|| modem.info_bits().unwrap_or(256));
    let trial = Trial {
        bit_count: args.bits,
        frame_bits,
        seed: args.seed,
    };
    // Check the settings before printing anything.
    if args.bits == 0 || frame_bits == 0 {
        return Err(SimError::BadTrial.to_string());
    }
    for &snr_db in &args.snr_db {
        config.snr_db = Some(snr_db);
        Channel::new(&config, 1.0, args.seed).map_err(|e| e.to_string())?;
    }
    let workers = match threading {
        Threading::Single => 0,
        Threading::Threaded => args
            .decode_threads
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get().min(4))),
    };
    if args.broadcast.broadcast.is_some() {
        return run_broadcast(args, &mut modem, &mut config, threading, workers);
    }
    if args.session.session.is_some() || args.session.session_bytes.is_some() {
        if args.modem != ModemKind::Ofdm {
            return Err("--session needs --modem ofdm".into());
        }
        return run_session(args, &mut config, workers);
    }

    if args.csv {
        let mut header = String::from(
            "snr_db,eb_n0_db,bits,bit_errors,ber,frames,frame_errors,fer,throughput_bps",
        );
        if modem.code().is_some() {
            header.push_str(",codewords,codeword_failures,mean_iterations");
        }
        println!("{header}");
    } else {
        println!("channel: {}", args.describe_channel(fading));
        println!("modem: {}", modem.describe(args.sample_rate));
        if let Some((rate, bits, depth, iterations)) = modem.code() {
            let (num, den) = rate.fraction();
            println!(
                "code: LDPC rate {num}/{den}, {bits} bits per codeword, interleaved {depth} deep, at most {iterations} iterations, {} decoder thread(s)",
                workers.max(1)
            );
        }
        println!(
            "SNR in {} Hz; {} bits per point, {}-bit frames, seed {}",
            args.noise_bandwidth_hz, args.bits, frame_bits, args.seed
        );
        println!();
        let mut header = format!(
            "{:>7} {:>8} {:>9} {:>10} {:>7} {:>8} {:>10}",
            "SNR dB", "Eb/N0 dB", "bits", "errors", "BER", "FER", "bit/s"
        );
        if modem.code().is_some() {
            header.push_str(&format!(" {:>9} {:>6}", "cw fail", "iter"));
        }
        println!("{header}");
    }
    let runtime = RuntimeConfig {
        threading,
        ..RuntimeConfig::default()
    };
    let mut total: Option<PipelineReport> = None;
    let mut audio_s = 0.0;
    for &snr_db in &args.snr_db {
        config.snr_db = Some(snr_db);
        let (m, stats, report) = modem
            .measure(&config, trial, &runtime, workers, args.pace)
            .map_err(|e| e.to_string())?;
        print_row(&m, stats.as_ref(), args.csv);
        audio_s += m.airtime_s;
        match total.as_mut() {
            Some(total) => total.merge(&report),
            None => total = Some(report),
        }
    }
    if let Some(report) = total.filter(|_| args.cpu) {
        let text = cpu_report(&report, audio_s);
        if args.csv {
            eprint!("{text}");
        } else {
            println!();
            print!("{text}");
        }
    }
    Ok(())
}

/// A file ready to broadcast in the simulator.
struct BroadcastPlan {
    name: String,
    contents: Vec<u8>,
    data_len: usize,
    compressed: bool,
    public_key: Option<[u8; 32]>,
    blocks: usize,
    symbols: usize,
    symbol_size: usize,
    meta_packets: usize,
    packets: u64,
    stream: Vec<u8>,
}

impl BroadcastPlan {
    fn new(args: &SimArgs, info_bytes: usize) -> Result<Self, String> {
        let b = &args.broadcast;
        let path = b.broadcast.as_ref().expect("broadcast mode");
        let contents =
            std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("the file name is not valid UTF-8")?
            .to_string();
        let symbol_size = info_bytes.saturating_sub(DATA_OVERHEAD);
        // A test key, the same for every run with this seed.
        let mut seed = [0u8; 32];
        for (i, chunk) in seed.chunks_mut(8).enumerate() {
            chunk.copy_from_slice(&(args.seed ^ ((i as u64 + 1) * 1_000_003)).to_le_bytes());
        }
        let key = SigningKey::from_seed(&seed);
        let options = BuildOptions {
            compress: !b.no_compress,
            signing_key: b.sign.then_some(&key),
            type_hint: "",
        };
        let prepared = fathommodem_broadcast::build(&contents, &name, &b.station, options)
            .map_err(|e| e.to_string())?;
        let mut sender = fathommodem_broadcast::Sender::new(&prepared, info_bytes)
            .map_err(|e| format!("cannot send this file: {e:?}"))?;
        let packets = sender.units_for(sender.packets_for(b.repair));
        let blocks = sender.layout().blocks();
        let stream = packet_stream(&mut [&mut sender], packets);
        Ok(Self {
            name,
            data_len: prepared.content.len(),
            compressed: prepared.compressed(),
            public_key: b.sign.then(|| key.public_key()),
            blocks,
            symbols: sender.layout().symbols(),
            symbol_size,
            meta_packets: sender.meta_packets(),
            packets,
            stream,
            contents,
        })
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[allow(clippy::too_many_arguments)]
fn broadcast_point<M: CodedModem>(
    modem: &mut M,
    plan: &BroadcastPlan,
    config: &ChannelConfig,
    args: &SimArgs,
    runtime: &RuntimeConfig,
    workers: usize,
    fountain_workers: usize,
) -> Result<(BroadcastResult, PipelineReport), SimError> {
    measure_broadcast(
        modem,
        &plan.stream,
        plan.packets,
        config,
        args.seed,
        runtime,
        workers,
        fountain_workers,
        args.pace,
        &log_overrun,
    )
}

fn run_broadcast(
    args: &SimArgs,
    modem: &mut SimModem,
    config: &mut ChannelConfig,
    threading: Threading,
    workers: usize,
) -> Result<(), String> {
    let info_bytes = modem.info_bits().expect("coded") / 8;
    let plan = BroadcastPlan::new(args, info_bytes)?;
    let fountain_workers = match threading {
        Threading::Single => 0,
        Threading::Threaded => args
            .broadcast
            .fountain_threads
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get().min(2))),
    };
    let fading = config.fading;
    if args.csv {
        println!("snr_db,packets_sent,packets_received,codewords_damaged,symbols_used,recovered,time_s,airtime_s,goodput_bps,signature");
    } else {
        println!("channel: {}", args.describe_channel(fading));
        println!("modem: {}", modem.describe(args.sample_rate));
        if let Some((rate, bits, depth, iterations)) = modem.code() {
            let (num, den) = rate.fraction();
            println!(
                "code: LDPC rate {num}/{den}, {bits} bits per codeword, interleaved {depth} deep, at most {iterations} iterations, {} decoder thread(s)",
                workers.max(1)
            );
        }
        let signing = plan.public_key.map_or("unsigned".to_string(), |key| {
            format!("signed by test key {}", hex(&key[..8]))
        });
        println!(
            "broadcast: {} ({} bytes), {} bytes to send{}, {signing}, station {}",
            plan.name,
            plan.contents.len(),
            plan.data_len,
            if plan.compressed { " after zstd" } else { "" },
            args.broadcast.station,
        );
        println!(
            "fountain: {} symbols of {} bytes in {} block(s), {} packets of one codeword ({}% repair, metadata in {} packet(s) repeated every {} data packets), {} decoder thread(s)",
            plan.symbols,
            plan.symbol_size,
            plan.blocks,
            plan.packets,
            args.broadcast.repair,
            plan.meta_packets,
            fathommodem_broadcast::META_INTERVAL,
            fountain_workers.max(1),
        );
        println!();
        println!(
            "{:>7} {:>7} {:>7} {:>7} {:>6} {:>11} {:>9} {:>9}  result",
            "SNR dB", "sent", "rcvd", "damaged", "used", "recovered s", "air s", "file b/s"
        );
    }
    let runtime = RuntimeConfig {
        threading,
        ..RuntimeConfig::default()
    };
    let mut total: Option<PipelineReport> = None;
    let mut audio_s = 0.0;
    for &snr_db in &args.snr_db {
        config.snr_db = Some(snr_db);
        let point = match modem {
            SimModem::CodedFsk(m) => broadcast_point(
                m.as_mut(),
                &plan,
                config,
                args,
                &runtime,
                workers,
                fountain_workers,
            ),
            SimModem::CodedOfdm(m) => broadcast_point(
                m.as_mut(),
                &plan,
                config,
                args,
                &runtime,
                workers,
                fountain_workers,
            ),
            SimModem::Fsk(_) | SimModem::Ofdm(_) => unreachable!("checked for a code"),
        };
        let (result, report) = point.map_err(|e| e.to_string())?;
        print_broadcast_row(snr_db, &plan, &result, args.csv);
        audio_s += result.airtime_s;
        match total.as_mut() {
            Some(total) => total.merge(&report),
            None => total = Some(report),
        }
    }
    if let Some(report) = total.filter(|_| args.cpu) {
        let text = cpu_report(&report, audio_s);
        if args.csv {
            eprint!("{text}");
        } else {
            println!();
            print!("{text}");
        }
    }
    Ok(())
}

/// Contents to send in a session, and what to call them.
fn session_contents(args: &SimArgs) -> Result<(Vec<u8>, String), String> {
    if let Some(path) = &args.session.session {
        let contents =
            std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        return Ok((contents, path.display().to_string()));
    }
    let len = args.session.session_bytes.unwrap_or(0);
    let mut x = args.seed | 1;
    let contents = (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 32) as u8
        })
        .collect();
    Ok((contents, format!("{len} pseudo-random bytes")))
}

/// Contents the called station sends back, and what to call them.
fn reply_contents(args: &SimArgs) -> Result<(Vec<u8>, String), String> {
    if let Some(path) = &args.session.reply {
        let contents =
            std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        return Ok((contents, path.display().to_string()));
    }
    let len = args.session.reply_bytes.unwrap_or(0);
    let mut x = args.seed.wrapping_mul(31) | 1;
    let contents = (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 32) as u8
        })
        .collect();
    Ok((contents, format!("{len} pseudo-random bytes")))
}

fn run_session(args: &SimArgs, config: &mut ChannelConfig, workers: usize) -> Result<(), String> {
    use fathommodem_link::{Mode, MODES, TOP_MODE};
    use fathommodem_rt::link::SessionConfig;

    if args.session.top_mode > TOP_MODE {
        return Err(format!("--top-mode is 0 to {TOP_MODE}"));
    }
    let (contents, name) = session_contents(args)?;
    let (reply, reply_name) = reply_contents(args)?;
    for c in [&contents, &reply] {
        if c.len() > fathommodem_link::station::MAX_TRANSFER_BYTES {
            return Err("the file is too large for one session".into());
        }
    }
    let two_way = !reply.is_empty();
    let fading = config.fading;
    let profile = fathommodem_phy::Profile::WIDE_2300;
    if args.csv {
        println!("snr_db,delivered,transfer_s,goodput_bps,airtime_s,overs,bursts,repeats,ack_timeouts,codewords,codeword_failures,combined_recoveries,modes,forward_s,reply_s,turns,reply_modes");
    } else {
        println!(
            "channel: {} (both directions)",
            args.describe_channel(fading)
        );
        println!(
            "session: {name} from N0CALL to K1AMXT, OFDM {:.0} Hz, modes 0 to {}, {} ms turnaround, {} decoder thread(s)",
            profile.occupied_bandwidth_hz(),
            args.session.top_mode,
            args.session.turnaround_ms,
            workers.max(1),
        );
        if two_way {
            println!(
                "reply: {reply_name} from K1AMXT to N0CALL in the same session, {} ms longest hold",
                args.session.max_hold_ms
            );
        }
        if let Some(overs) = args.session.interrupt {
            println!("interrupted after {overs} overs, both stations restarted, resumed");
        }
        println!("modes:");
        for (i, m) in MODES
            .iter()
            .enumerate()
            .take(usize::from(args.session.top_mode) + 1)
        {
            let (num, den) = m.rate.fraction();
            let extra = m.code().2;
            println!(
                "  {i}: {}{} rate {num}/{}, {} x {} bits per frame, {:.0} bit/s on the air, from {} dB",
                if extra > 0 { "robust " } else { "" },
                m.modulation.name(),
                den * (1 + extra as u32),
                m.blocks,
                m.block_size.codeword_bits() * (1 + extra),
                m.info_rate_bps(),
                if i == 0 {
                    "-".to_string()
                } else {
                    format!("{:.0}", m.min_snr_db)
                }
            );
        }
        println!();
        if two_way {
            println!(
                "{:>7} {:>10} {:>9} {:>8} {:>8} {:>8} {:>6} {:>5} {:>7} {:>7} {:>9} {:>9}  modes used (mode:bursts)",
                "SNR dB",
                "time s",
                "b/s",
                "fwd s",
                "reply s",
                "air s",
                "overs",
                "turns",
                "repeat",
                "timeout",
                "cw fail",
                "combined"
            );
        } else {
            println!(
                "{:>7} {:>10} {:>9} {:>8} {:>6} {:>7} {:>7} {:>9} {:>9}  modes used (mode:bursts)",
                "SNR dB",
                "time s",
                "file b/s",
                "air s",
                "overs",
                "repeat",
                "timeout",
                "cw fail",
                "combined"
            );
        }
    }
    let mut total_air = 0.0;
    let mut total_cpu = std::time::Duration::ZERO;
    let mut parts = [std::time::Duration::ZERO; 5];
    for &snr_db in &args.snr_db {
        config.snr_db = Some(snr_db);
        let mut session = SessionConfig::new(config.clone(), args.seed);
        session.decode_workers = workers;
        session.max_iterations = args.ldpc_iterations;
        session.papr = PaprControl {
            clip_db: args.papr_clip_db.0,
            ..PaprControl::default()
        };
        session.notch = !args.no_notch;
        session.interrupt_after = args.session.interrupt;
        for station in [&mut session.caller, &mut session.called] {
            station.turnaround_ms = args.session.turnaround_ms;
            station.top_mode = args.session.top_mode;
            station.max_hold_ms = args.session.max_hold_ms;
        }
        let result = fathommodem_rt::link::run_session(&session, &contents, &reply)
            .map_err(|e| e.to_string())?;
        let a = &result.caller_stats;
        let b = &result.called_stats;
        let mode_list = |s: &fathommodem_link::LinkStats| -> String {
            s.bursts_per_mode
                .iter()
                .enumerate()
                .filter(|(_, &n)| n > 0)
                .map(|(i, n)| format!("{i}:{n}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let modes = mode_list(a);
        let reply_modes = mode_list(b);
        let secs = |ms: Option<u64>| ms.map(|ms| ms as f64 / 1000.0);
        let time = secs(result.transfer_ms);
        let goodput = result.goodput_bps(contents.len() + reply.len());
        // Codewords received: at the called station, and at both when
        // data goes both ways.
        let (codewords, failed, combined) = if two_way {
            (
                a.decoded + a.failed + b.decoded + b.failed,
                a.failed + b.failed,
                a.combined_recoveries + b.combined_recoveries,
            )
        } else {
            (b.decoded + b.failed, b.failed, b.combined_recoveries)
        };
        let repeats = a.burst_repeats + b.burst_repeats;
        let timeouts = a.ack_timeouts + b.ack_timeouts;
        let turns = a.turns + b.turns;
        let opt =
            |t: Option<f64>, digits: usize| t.map_or("-".to_string(), |t| format!("{t:.digits$}"));
        if args.csv {
            println!(
                "{snr_db},{},{},{},{:.1},{},{},{repeats},{timeouts},{codewords},{failed},{combined},{modes},{},{},{turns},{reply_modes}",
                result.delivered,
                opt(time, 2),
                opt(goodput, 1),
                result.airtime_s,
                result.log.overs.len(),
                a.bursts + b.bursts,
                opt(secs(result.forward_ms), 2),
                opt(secs(result.reply_ms), 2),
            );
        } else if two_way {
            let outcome = if result.delivered {
                String::new()
            } else {
                "  not delivered".to_string()
            };
            println!(
                "{snr_db:>7.1} {:>10} {:>9} {:>8} {:>8} {:>8.1} {:>6} {:>5} {:>7} {:>7} {:>9} {:>9}  N0CALL {modes}, K1AMXT {reply_modes}{outcome}",
                opt(time, 1),
                opt(goodput, 0),
                opt(secs(result.forward_ms), 1),
                opt(secs(result.reply_ms), 1),
                result.airtime_s,
                result.log.overs.len(),
                turns,
                repeats,
                timeouts,
                format!("{failed}/{codewords}"),
                combined,
            );
        } else {
            let outcome = if result.delivered {
                String::new()
            } else {
                "  not delivered".to_string()
            };
            println!(
                "{snr_db:>7.1} {:>10} {:>9} {:>8.1} {:>6} {:>7} {:>7} {:>9} {:>9}  {}{outcome}",
                time.map_or("-".to_string(), |t| format!("{t:.1}")),
                goodput.map_or("-".to_string(), |g| format!("{g:.0}")),
                result.airtime_s,
                result.log.overs.len(),
                a.burst_repeats,
                a.ack_timeouts,
                format!("{failed}/{codewords}"),
                combined,
                modes,
            );
        }
        if args.session.session_log {
            for o in &result.log.overs {
                let who = match o.from {
                    fathommodem_link::exchange::Side::A => "N0CALL",
                    fathommodem_link::exchange::Side::B => "K1AMXT",
                };
                let what = match o.kind {
                    fathommodem_link::OverKind::Data {
                        burst,
                        mode,
                        repeat,
                    } => format!(
                        "data burst {burst}, mode {mode} ({} {}/{}){}",
                        Mode::get(mode).modulation.name(),
                        Mode::get(mode).rate.fraction().0,
                        Mode::get(mode).rate.fraction().1,
                        if repeat { ", repeat" } else { "" }
                    ),
                    kind => format!("{kind:?}"),
                };
                let line = format!(
                    "  {:>8.2} s {:>8.2} s  {who}  {what}, {}/{} frames heard{}",
                    o.start_ms as f64 / 1000.0,
                    o.end_ms as f64 / 1000.0,
                    o.frames_heard,
                    o.frames_sent,
                    if o.identifies { ", identifies" } else { "" },
                );
                if args.csv {
                    eprintln!("{line}");
                } else {
                    println!("{line}");
                }
            }
        }
        let t = &result.timing;
        total_air += result.airtime_s;
        total_cpu += t.modem_cpu();
        parts[0] += t.transmit;
        parts[1] += t.demodulate;
        parts[2] += t.link;
        parts[3] += t.decode_workers_cpu;
        parts[4] += t.channel;
    }
    if args.cpu {
        let pct = |d: std::time::Duration| 100.0 * d.as_secs_f64() / total_air.max(1e-9);
        let mut text =
            format!("\nsession CPU over {total_air:.1} s of audio (both stations together):\n");
        for (name, d) in [
            ("modulate", parts[0]),
            ("demodulate", parts[1]),
            ("link layer and decoding on the main thread", parts[2]),
            ("decoder threads", parts[3]),
        ] {
            text.push_str(&format!(
                "  {name:<44} {:>9.1} ms {:>7.2} %\n",
                millis(d),
                pct(d)
            ));
        }
        text.push_str(&format!(
            "  {:<44} {:>9.1} ms {:>7.2} % of one core at real time\n",
            "modem total",
            millis(total_cpu),
            pct(total_cpu)
        ));
        text.push_str(&format!(
            "  {:<44} {:>9.1} ms (not part of the modem)\n",
            "channel simulator",
            millis(parts[4])
        ));
        if args.csv {
            eprint!("{text}");
        } else {
            print!("{text}");
        }
    }
    Ok(())
}

fn print_broadcast_row(snr_db: f64, plan: &BroadcastPlan, result: &BroadcastResult, csv: bool) {
    let stats = &result.stats;
    let got = result.received.first();
    let (outcome, signature) = match got.map(|r| &r.completed.result) {
        None => ("not recovered".to_string(), "-"),
        Some(Err(e)) => (format!("failed: {e}"), "-"),
        Some(Ok(file)) => {
            let outcome = if file.contents == plan.contents && file.name == plan.name {
                "ok"
            } else {
                "wrong file"
            };
            let signature = match file.signature {
                SignatureStatus::Unsigned => "unsigned",
                SignatureStatus::Valid(_) => "valid",
                SignatureStatus::Invalid(_) => "INVALID",
            };
            (outcome.to_string(), signature)
        }
    };
    let time = got.map(|r| r.time_s);
    let goodput = time.map_or(0.0, |t| plan.contents.len() as f64 * 8.0 / t);
    let time_text = time.map_or("-".to_string(), |t| format!("{t:.1}"));
    if csv {
        println!(
            "{snr_db},{},{},{},{},{},{},{:.1},{goodput:.1},{signature}",
            result.packets_sent,
            stats.packets,
            stats.damaged,
            stats.useful,
            outcome,
            time.map_or("-".to_string(), |t| format!("{t:.2}")),
            result.airtime_s,
        );
    } else {
        let outcome = if signature == "-" || signature == "unsigned" {
            outcome
        } else {
            format!("{outcome}, signature {signature}")
        };
        println!(
            "{snr_db:>7.1} {:>7} {:>7} {:>7} {:>6} {time_text:>11} {:>9.1} {goodput:>9.1}  {outcome}",
            result.packets_sent,
            stats.packets,
            stats.damaged,
            stats.useful,
            result.airtime_s,
        );
    }
}

fn log_overrun(event: OverrunEvent) {
    match event {
        OverrunEvent::Started { item } => {
            eprintln!("fathommodem: capture overrun at block {item}; holding audio");
        }
        OverrunEvent::Ended {
            held,
            peak,
            duration,
        } => eprintln!(
            "fathommodem: capture overrun cleared: {held} blocks held, at most {peak} at once, for {:.0} ms",
            duration.as_secs_f64() * 1000.0
        ),
    }
}

fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// Per-thread CPU table. Load is CPU time over audio time, as a
/// percentage of one core: what the thread needs to keep up in real time.
fn cpu_report(report: &PipelineReport, audio_s: f64) -> String {
    let mode = match report.threading {
        Threading::Threaded => "threaded",
        Threading::Single => "single thread",
    };
    let wall_s = report.wall.as_secs_f64();
    let mut text = format!(
        "pipeline: {mode}, {} thread(s); {audio_s:.1} s of audio in {wall_s:.3} s ({:.0}x real time)\n",
        report.threads.len(),
        audio_s / wall_s.max(1e-9),
    );
    text.push_str(&format!(
        "{:<10} {:<28} {:>9} {:>9} {:>11} {:>7}\n",
        "thread", "stages", "cpu ms", "busy ms", "blocked ms", "load %"
    ));
    let mut total_cpu = Duration::ZERO;
    let mut have_cpu = true;
    for thread in &report.threads {
        let stages: Vec<&str> = thread.stages.iter().map(|s| s.name).collect();
        let blocked: Duration = thread.stages.iter().map(|s| s.blocked).sum();
        let cpu = thread
            .cpu
            .map_or_else(|| "-".to_string(), |cpu| format!("{:.1}", millis(cpu)));
        have_cpu &= thread.cpu.is_some();
        total_cpu += thread.cpu_or_busy();
        text.push_str(&format!(
            "{:<10} {:<28} {cpu:>9} {:>9.1} {:>11.1} {:>7.2}\n",
            thread.name,
            stages.join(","),
            millis(thread.busy()),
            millis(blocked),
            100.0 * thread.cpu_or_busy().as_secs_f64() / audio_s.max(1e-9),
        ));
    }
    text.push_str(&format!(
        "total {} {:.1} ms, {:.2}% of one core at real time\n",
        if have_cpu { "cpu" } else { "busy" },
        millis(total_cpu),
        100.0 * total_cpu.as_secs_f64() / audio_s.max(1e-9),
    ));
    let o = report.overruns;
    if o.episodes == 0 {
        text.push_str("capture overruns: none\n");
    } else {
        text.push_str(&format!(
            "capture overruns: {} ({} blocks held, at most {} at once, longest {:.0} ms); no audio dropped\n",
            o.episodes,
            o.held,
            o.peak,
            millis(o.max_delay)
        ));
    }
    text
}

fn print_row(m: &Measurement, stats: Option<&DecodeStats>, csv: bool) {
    let snr = m.snr_db.unwrap_or(f64::INFINITY);
    let eb_n0 = m.eb_n0_db().unwrap_or(f64::INFINITY);
    let fer = m.fer().map_or(String::from("-"), |fer| format!("{fer:.4}"));
    let mean_iterations = |s: &DecodeStats| s.iterations as f64 / s.codewords.max(1) as f64;
    if csv {
        let mut row = format!(
            "{snr},{eb_n0:.2},{},{},{:.6e},{},{},{fer},{:.2}",
            m.bits,
            m.bit_errors,
            m.ber(),
            m.frames,
            m.frame_errors,
            m.throughput_bps()
        );
        if let Some(s) = stats {
            row.push_str(&format!(
                ",{},{},{:.2}",
                s.codewords,
                s.failed,
                mean_iterations(s)
            ));
        }
        println!("{row}");
    } else {
        let mut row = format!(
            "{snr:>7.1} {eb_n0:>8.1} {:>9} {:>10} {:>7.1e} {fer:>8} {:>10.1}",
            m.bits,
            m.bit_errors,
            m.ber(),
            m.throughput_bps()
        );
        if let Some(s) = stats {
            row.push_str(&format!(
                " {:>9} {:>6.1}",
                format!("{}/{}", s.failed, s.codewords),
                mean_iterations(s)
            ));
        }
        println!("{row}");
    }
}

fn main() -> ExitCode {
    // 80 columns suit every terminal, as in the other Fathom programs.
    let matches = Cli::command().max_term_width(80).get_matches();
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(e) => e.exit(),
    };
    let threading = if cli.single_thread {
        Threading::Single
    } else {
        Threading::Threaded
    };
    match cli.command {
        Command::Sim(args) => match run_sim(&args, threading) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("fathommodem sim: {message}");
                ExitCode::from(2)
            }
        },
        Command::TxFile(args) => match host::tx_file(&args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("fathommodem tx-file: {message}");
                ExitCode::from(2)
            }
        },
        Command::Rx(args) => match host::rx(&args, cli.single_thread) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::from(1),
            Err(message) => {
                eprintln!("fathommodem rx: {message}");
                ExitCode::from(2)
            }
        },
        Command::Serve(args) => match host::serve(&args, cli.single_thread) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("fathommodem serve: {message}");
                ExitCode::from(2)
            }
        },
        Command::Manual { words } => match manual::answer(&words) {
            Ok(text) => {
                // A pager that was closed early is no error.
                let _ = std::io::Write::write_all(&mut std::io::stdout(), text.as_bytes());
                ExitCode::SUCCESS
            }
            Err(message) => {
                eprintln!("fathommodem manual: {message}");
                ExitCode::from(1)
            }
        },
        Command::AudioDevices => match radio::list_devices() {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("fathommodem audio-devices: {message}");
                ExitCode::from(2)
            }
        },
        Command::TwoTone(args) => match radio::play_two_tone(&args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("fathommodem two-tone: {message}");
                ExitCode::from(2)
            }
        },
        Command::RigStatus(args) => match radio::rig_status(&args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("fathommodem rig-status: {message}");
                ExitCode::from(2)
            }
        },
    }
}
