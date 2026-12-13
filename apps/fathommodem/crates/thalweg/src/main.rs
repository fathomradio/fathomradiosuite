// SPDX-License-Identifier: GPL-2.0-or-later

//! Command-line entry point for the modem, the simulator, and the host interface.
//!
//! `sim` runs the channel simulator and the measurement harness through
//! the threaded receive pipeline, for the OFDM modem or the reference
//! FSK modem, with or without the LDPC code. With `--broadcast FILE` it
//! sends a file as a fountain-coded broadcast instead and reports
//! whether, and how soon, the receiver got it back. `tx-file`, `rx`, and
//! `serve` are accepted and do not run the modem yet.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::{Args, Parser, Subcommand, ValueEnum};
use thalweg_broadcast::{BuildOptions, SignatureStatus, SigningKey, HEADER_LEN};
use thalweg_fec::{BlockSize, LdpcCode, Rate};
use thalweg_phy::{Modulation, PaprControl};
use thalweg_rt::broadcast::{measure_broadcast, packet_stream, BroadcastResult};
use thalweg_rt::ofdm::{CodedOfdm, OfdmModem, OfdmSettings};
use thalweg_rt::sim::{
    measure_coded_pipelined, measure_pipelined, CodedFsk, CodedModem, DecodeStats,
};
use thalweg_rt::{OverrunEvent, PipelineReport, RuntimeConfig, Threading};
use thalweg_sim::{
    channel::DEFAULT_NOISE_BANDWIDTH_HZ, Channel, ChannelConfig, FadingParams, Interferer, Keying,
    Measurement, Profile, ReferenceFsk, SimError, Trial,
};

#[derive(Parser)]
#[command(
    name = "thalweg",
    version,
    about = "HF data modem and broadcast file transfer",
    subcommand_required = true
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
    /// Run the channel simulator and report bit-error rate and throughput.
    Sim(Box<SimArgs>),
    /// Send a file as a broadcast.
    TxFile,
    /// Receive.
    Rx,
    /// Serve the host interface.
    Serve,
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
    /// OFDM, 2300 Hz profile.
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
    #[arg(long, value_enum, default_value = "fsk")]
    modem: ModemKind,
    /// OFDM payload modulation.
    #[arg(long, value_enum, default_value = "qpsk")]
    modulation: ModulationKind,
    /// OFDM peak-to-average power control: clip level in dB above the
    /// mean envelope power, or none.
    #[arg(long, value_name = "DB", default_value = "6.5", value_parser = parse_clip)]
    papr_clip_db: Clip,
    /// Channel model.
    #[arg(long, value_enum, default_value = "awgn")]
    channel: ChannelKind,
    /// Override the fading path delay, in milliseconds.
    #[arg(long, value_name = "MS")]
    delay_ms: Option<f64>,
    /// Override the fading frequency spread, in hertz.
    #[arg(long, value_name = "HZ")]
    spread_hz: Option<f64>,
    /// SNR points in dB, comma-separated.
    #[arg(
        long,
        value_name = "DB",
        value_delimiter = ',',
        allow_hyphen_values = true,
        default_value = "-5,0,5,10,15,20"
    )]
    snr_db: Vec<f64>,
    /// Bandwidth the SNR refers to, in hertz.
    #[arg(long, value_name = "HZ", default_value_t = DEFAULT_NOISE_BANDWIDTH_HZ)]
    noise_bandwidth_hz: f64,
    /// Frequency offset, in hertz.
    #[arg(
        long,
        value_name = "HZ",
        default_value_t = 0.0,
        allow_negative_numbers = true
    )]
    offset_hz: f64,
    /// Frequency drift, in hertz per second.
    #[arg(
        long,
        value_name = "HZ",
        default_value_t = 0.0,
        allow_negative_numbers = true
    )]
    drift_hz_per_s: f64,
    /// Steady interfering carrier as FREQ_HZ:LEVEL_DB, relative to the
    /// signal. Repeat for more carriers.
    #[arg(long, value_name = "FREQ:DB", value_parser = parse_interferer)]
    qrm: Vec<(f64, f64)>,
    /// Randomly keyed interfering carrier as FREQ_HZ:LEVEL_DB. Repeat for
    /// more carriers.
    #[arg(long, value_name = "FREQ:DB", value_parser = parse_interferer)]
    qrm_keyed: Vec<(f64, f64)>,
    /// Element length of keyed carriers, in milliseconds.
    #[arg(long, value_name = "MS", default_value_t = 60.0)]
    keyed_element_ms: f64,
    /// Bits sent at each SNR point.
    #[arg(long, default_value_t = 20_000)]
    bits: usize,
    /// Bits per frame for the frame-error rate and throughput. Defaults
    /// to 256, or with --fec to the information bits of one codeword.
    #[arg(long)]
    frame_bits: Option<usize>,
    /// LDPC code rate: none, 1/2, 2/3, 3/4 or 5/6. With a code, the bits
    /// are information bits and Eb/N0 is per information bit.
    #[arg(long, value_name = "RATE", default_value = "none", value_parser = parse_rate)]
    fec: Coding,
    /// LDPC codeword length. Without a code, OFDM frames still carry
    /// blocks of this many bits.
    #[arg(long, value_enum, default_value = "long")]
    fec_size: CodeSize,
    /// Codewords interleaved together. OFDM sends one interleaver frame
    /// per PHY frame. Defaults to 1 for FSK and 4 for OFDM.
    #[arg(long, value_name = "CODEWORDS")]
    interleave: Option<usize>,
    /// Most LDPC decoder iterations per codeword.
    #[arg(long, default_value_t = 20)]
    ldpc_iterations: u32,
    /// LDPC decoder threads. Defaults to the available cores, at most 4;
    /// --single-thread decodes on the pipeline's thread.
    #[arg(long, value_name = "N")]
    decode_threads: Option<usize>,
    /// Audio sample rate, in hertz.
    #[arg(long, default_value_t = 8000)]
    sample_rate: u32,
    /// Seed for the bits, fading, interference, and noise. Must be non-zero.
    #[arg(long, default_value_t = 1)]
    seed: u64,
    /// Print comma-separated values instead of a table.
    #[arg(long)]
    csv: bool,
    /// Print CPU time per pipeline thread after the results. With --csv
    /// the report goes to standard error.
    #[arg(long)]
    cpu: bool,
    /// Deliver audio to the receiver at this multiple of real time, as a
    /// sound card would, and report capture overruns. Without it the
    /// simulator runs as fast as the receiver takes audio.
    #[arg(long, value_name = "SPEED")]
    pace: Option<f64>,
    #[command(flatten)]
    broadcast: BroadcastArgs,
}

#[derive(Args)]
struct BroadcastArgs {
    /// Send this file as a fountain-coded broadcast instead of random
    /// bits, and report when the receiver recovered it. Needs --fec.
    #[arg(long, value_name = "FILE")]
    broadcast: Option<PathBuf>,
    /// Repair packets to send, as a percentage of the packets that carry
    /// the file once.
    #[arg(long, value_name = "PERCENT", default_value_t = 50)]
    repair: u32,
    /// Codewords per broadcast packet. A packet is lost when any of its
    /// codewords fails to decode, so longer packets save header bytes
    /// on good channels and lose more on poor ones.
    #[arg(long, value_name = "N", default_value_t = 1)]
    packet_codewords: usize,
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
    fn new(args: &SimArgs) -> Result<Self, String> {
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
                if args.sample_rate != thalweg_phy::AUDIO_RATE {
                    return Err(format!(
                        "the OFDM modem runs at {} Hz",
                        thalweg_phy::AUDIO_RATE
                    ));
                }
                let blocks = u8::try_from(depth)
                    .ok()
                    .filter(|&b| b <= thalweg_phy::header::MAX_BLOCKS)
                    .ok_or_else(|| {
                        format!(
                            "OFDM frames hold at most {} blocks",
                            thalweg_phy::header::MAX_BLOCKS
                        )
                    })?;
                let mut settings =
                    OfdmSettings::wide(args.modulation.modulation(), block_size, blocks);
                settings.papr = PaprControl {
                    clip_db: args.papr_clip_db.0,
                    ..PaprControl::default()
                };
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
            format!(
                "OFDM {:.0} Hz, {}, {:.0} bit/s raw, {} blocks of {} bits per frame ({:.2} s), {clip}",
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
    let mut modem = SimModem::new(args)?;
    if args.broadcast.broadcast.is_some() && modem.code().is_none() {
        return Err("--broadcast needs a code: add --fec".into());
    }
    let mut config = ChannelConfig::clean(args.sample_rate);
    config.fading = fading;
    config.offset_hz = args.offset_hz;
    config.drift_hz_per_s = args.drift_hz_per_s;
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
        if b.packet_codewords == 0 {
            return Err("--packet-codewords must be at least 1".into());
        }
        let packet_len = b.packet_codewords * info_bytes;
        if packet_len <= HEADER_LEN || packet_len - HEADER_LEN > usize::from(u16::MAX) {
            return Err("--packet-codewords gives no room for a packet".into());
        }
        let symbol_size = packet_len - HEADER_LEN;
        // A test key, the same for every run with this seed.
        let mut seed = [0u8; 32];
        for (i, chunk) in seed.chunks_mut(8).enumerate() {
            chunk.copy_from_slice(&(args.seed ^ ((i as u64 + 1) * 1_000_003)).to_le_bytes());
        }
        let key = SigningKey::from_seed(&seed);
        let options = BuildOptions {
            compress: !b.no_compress,
            signing_key: b.sign.then_some(&key),
        };
        let (data, flags) = thalweg_broadcast::build(&contents, &name, &b.station, options)
            .map_err(|e| e.to_string())?;
        let transfer_id = (args.seed as u32) ^ 0x7417_0001;
        let mut sender = thalweg_broadcast::Sender::new(transfer_id, &data, flags, symbol_size)
            .map_err(|e| format!("cannot send this file: {e:?}"))?;
        let packets = sender.packets_for(b.repair);
        let blocks = sender.layout().blocks();
        let rounds = packets / blocks as u64;
        let stream = packet_stream(&mut [&mut sender], rounds, info_bytes);
        Ok(Self {
            name,
            data_len: data.len(),
            compressed: flags.bits() & thalweg_broadcast::HeaderFlags::COMPRESSED != 0,
            public_key: b.sign.then(|| key.public_key()),
            blocks,
            symbols: sender.layout().symbols(),
            symbol_size,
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
        println!("snr_db,packets_sent,packets_received,packets_lost,symbols_used,recovered,time_s,airtime_s,goodput_bps,signature");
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
            "fountain: {} symbols of {} bytes in {} block(s), {} packets ({}% repair) of {} codeword(s), {} decoder thread(s)",
            plan.symbols,
            plan.symbol_size,
            plan.blocks,
            plan.packets,
            args.broadcast.repair,
            args.broadcast.packet_codewords,
            fountain_workers.max(1),
        );
        println!();
        println!(
            "{:>7} {:>7} {:>7} {:>6} {:>6} {:>11} {:>9} {:>9}  result",
            "SNR dB", "sent", "rcvd", "lost", "used", "recovered s", "air s", "file b/s"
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
            stats.deframe.packets,
            stats.deframe.lost_packets,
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
            "{snr_db:>7.1} {:>7} {:>7} {:>6} {:>6} {time_text:>11} {:>9.1} {goodput:>9.1}  {outcome}",
            result.packets_sent,
            stats.deframe.packets,
            stats.deframe.lost_packets,
            stats.useful,
            result.airtime_s,
        );
    }
}

fn log_overrun(event: OverrunEvent) {
    match event {
        OverrunEvent::Started { item } => {
            eprintln!("thalweg: capture overrun at block {item}; holding audio");
        }
        OverrunEvent::Ended {
            held,
            peak,
            duration,
        } => eprintln!(
            "thalweg: capture overrun cleared: {held} blocks held, at most {peak} at once, for {:.0} ms",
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
    let cli = Cli::parse();
    let threading = if cli.single_thread {
        Threading::Single
    } else {
        Threading::Threaded
    };
    match cli.command {
        Command::Sim(args) => match run_sim(&args, threading) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("thalweg sim: {message}");
                ExitCode::from(2)
            }
        },
        Command::TxFile | Command::Rx | Command::Serve => {
            println!("not implemented yet");
            ExitCode::SUCCESS
        }
    }
}
