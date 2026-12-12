// SPDX-License-Identifier: GPL-2.0-or-later

//! Command-line entry point for the modem, the simulator, and the host interface.
//!
//! `sim` runs the channel simulator and the measurement harness. `tx-file`,
//! `rx`, and `serve` are accepted and do not run the modem yet.

#![forbid(unsafe_code)]

use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};
use thalweg_sim::{
    channel::DEFAULT_NOISE_BANDWIDTH_HZ, measure, Channel, ChannelConfig, FadingParams, Interferer,
    Keying, Measurement, Profile, ReferenceFsk, SimError, Trial,
};

#[derive(Parser)]
#[command(
    name = "thalweg",
    version,
    about = "HF data modem and broadcast file transfer",
    subcommand_required = true
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the channel simulator and report bit-error rate and throughput.
    Sim(SimArgs),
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

#[derive(Args)]
struct SimArgs {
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
    /// Bits per frame for the frame-error rate and throughput.
    #[arg(long, default_value_t = 256)]
    frame_bits: usize,
    /// Audio sample rate, in hertz.
    #[arg(long, default_value_t = 8000)]
    sample_rate: u32,
    /// Seed for the bits, fading, interference, and noise. Must be non-zero.
    #[arg(long, default_value_t = 1)]
    seed: u64,
    /// Print comma-separated values instead of a table.
    #[arg(long)]
    csv: bool,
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

fn run_sim(args: &SimArgs) -> Result<(), String> {
    let fading = args.fading()?;
    let mut modem = ReferenceFsk::new(args.sample_rate).map_err(|e| e.to_string())?;
    let mut config = ChannelConfig::clean(args.sample_rate);
    config.fading = fading;
    config.offset_hz = args.offset_hz;
    config.drift_hz_per_s = args.drift_hz_per_s;
    config.interferers = args.interferers();
    config.noise_bandwidth_hz = args.noise_bandwidth_hz;
    let trial = Trial {
        bit_count: args.bits,
        frame_bits: args.frame_bits,
        seed: args.seed,
    };
    // Check the settings before printing anything.
    if args.bits == 0 || args.frame_bits == 0 {
        return Err(SimError::BadTrial.to_string());
    }
    for &snr_db in &args.snr_db {
        config.snr_db = Some(snr_db);
        Channel::new(&config, 1.0, args.seed).map_err(|e| e.to_string())?;
    }

    if args.csv {
        println!("snr_db,eb_n0_db,bits,bit_errors,ber,frames,frame_errors,fer,throughput_bps");
    } else {
        println!("channel: {}", args.describe_channel(fading));
        println!(
            "modem: reference 2-FSK, {} bit/s, {} Hz sample rate",
            ReferenceFsk::BAUD,
            args.sample_rate
        );
        println!(
            "SNR in {} Hz; {} bits per point, {}-bit frames, seed {}",
            args.noise_bandwidth_hz, args.bits, args.frame_bits, args.seed
        );
        println!();
        println!(
            "{:>7} {:>8} {:>9} {:>10} {:>7} {:>8} {:>10}",
            "SNR dB", "Eb/N0 dB", "bits", "errors", "BER", "FER", "bit/s"
        );
    }
    for &snr_db in &args.snr_db {
        config.snr_db = Some(snr_db);
        let m = measure(&mut modem, &config, trial).map_err(|e| e.to_string())?;
        print_row(&m, args.csv);
    }
    Ok(())
}

fn print_row(m: &Measurement, csv: bool) {
    let snr = m.snr_db.unwrap_or(f64::INFINITY);
    let eb_n0 = m.eb_n0_db().unwrap_or(f64::INFINITY);
    let fer = m.fer().map_or(String::from("-"), |fer| format!("{fer:.4}"));
    if csv {
        println!(
            "{snr},{eb_n0:.2},{},{},{:.6e},{},{},{fer},{:.2}",
            m.bits,
            m.bit_errors,
            m.ber(),
            m.frames,
            m.frame_errors,
            m.throughput_bps()
        );
    } else {
        println!(
            "{snr:>7.1} {eb_n0:>8.1} {:>9} {:>10} {:>7.1e} {fer:>8} {:>10.1}",
            m.bits,
            m.bit_errors,
            m.ber(),
            m.throughput_bps()
        );
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Sim(args) => match run_sim(&args) {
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
