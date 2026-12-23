//! How weak a signal is still read, how often noise is read as a message, and
//! how long a period takes.
//!
//! `cargo run --release -p fathomdigital-modes --example ft_report -- [ft8|ft4] [fast|normal|deep] [periods] [weakest dB] [focus]`
//!
//! `focus` counts one signal of the twelve, at the chosen place.

use std::time::Instant;

use fathomdigital_core::SampleRate;
use fathomdigital_modes::ft::decode::{Depth, PeriodDecoder};
use fathomdigital_modes::ft::message::{pack, CallBook};
use fathomdigital_modes::ft::{tones, waveform, FtMode};

const RATE: f64 = 12_000.0;

/// Gaussian noise from a xorshift generator.
struct Noise(u64);

impl Noise {
    fn flat(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn next(&mut self) -> f64 {
        let radius = (-2.0 * (1.0 - self.flat()).ln()).sqrt();
        radius * (std::f64::consts::TAU * self.flat()).cos()
    }
}

/// Height of a sine at `snr` dB in 2500 Hz over noise of power 1.
fn height(snr: f64) -> f64 {
    (2.0 * 10f64.powf(snr / 10.0) * 2_500.0 / (RATE / 2.0)).sqrt()
}

/// The audio, and the lowest tone of the sixth signal.
fn period(mode: FtMode, noise: &mut Noise, signals: &[(String, f64)]) -> (Vec<f32>, f64) {
    let mut chosen = 1_500.0;
    let len = f64::from(mode.period_ms()) / 1_000.0 * RATE;
    let mut audio: Vec<f64> = (0..len as usize).map(|_| noise.next()).collect();
    for (n, (text, snr)) in signals.iter().enumerate() {
        let base = 250.0 + (2_600.0 * n as f64 / signals.len() as f64) + 20.0 * noise.flat();
        if n == 5 {
            chosen = base;
        }
        let start = ((0.5 + 0.8 * (noise.flat() - 0.5)) * RATE) as usize;
        let sent = tones(mode, pack(text).unwrap());
        for (slot, s) in audio[start..]
            .iter_mut()
            .zip(waveform(mode, &sent, base, RATE))
        {
            *slot += height(*snr) * f64::from(s);
        }
    }
    let audio = audio.iter().map(|s| (s * 0.05) as f32).collect();
    (audio, chosen)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let modes: Vec<FtMode> = match args.next().as_deref() {
        Some("ft4") => vec![FtMode::Ft4],
        Some("ft8") => vec![FtMode::Ft8],
        _ => FtMode::ALL.to_vec(),
    };
    let depths = match args.next().as_deref() {
        Some("fast") => vec![Depth::Fast],
        Some("normal") => vec![Depth::Normal],
        Some("deep") => vec![Depth::Deep],
        _ => vec![Depth::Fast, Depth::Normal, Depth::Deep],
    };
    let periods: usize = args.next().and_then(|n| n.parse().ok()).unwrap_or(10);
    let from: Option<i32> = args.next().and_then(|n| n.parse().ok());
    let focus = args.next().is_some();
    for mode in modes {
        println!("{}", mode.id());
        for &depth in &depths {
            let mut decoder = PeriodDecoder::new(mode);
            decoder.set_depth(depth);
            let mut noise = Noise(0x1234_5678_9abc_def1);
            let usual = if mode == FtMode::Ft8 { -23 } else { -20 };
            let weakest = from.unwrap_or(usual);
            print!("  {depth:?}:");
            let mut wrong = 0;
            let started = Instant::now();
            let mut done = 0;
            for snr in weakest..weakest + 6 {
                let (mut read, mut sent, mut off) = (0, 0, 0.0);
                for _ in 0..periods {
                    // Far enough apart not to disturb each other.
                    let signals: Vec<(String, f64)> = (0..12)
                        .map(|n| (format!("K1ABC K1ABD FN{n:02}"), f64::from(snr)))
                        .collect();
                    let (audio, chosen) = period(mode, &mut noise, &signals);
                    // Not quite the place, as a hand would choose it.
                    let near = chosen + 30.0 * (noise.flat() - 0.5);
                    decoder.set_focus(focus.then_some(near));
                    let found =
                        decoder.decode(&audio, SampleRate::HZ_12K, &mut CallBook::default());
                    done += 1;
                    sent += if focus { 1 } else { signals.len() };
                    for f in found {
                        if signals.iter().any(|(text, _)| *text == f.text) {
                            if focus && f.text != signals[5].0 {
                                continue;
                            }
                            read += 1;
                            off += f64::from(f.snr_db) - f64::from(snr);
                        } else {
                            wrong += 1;
                        }
                    }
                }
                print!(
                    " {snr}:{:.0}%({:+.1})",
                    100.0 * f64::from(read) / sent as f64,
                    off / f64::from(read.max(1))
                );
            }
            let each = started.elapsed().as_secs_f64() * 1_000.0 / f64::from(done);
            println!("\n    {wrong} wrong in {done} periods, {each:.0} ms each");
            let noisy = Instant::now();
            let mut false_reads = Vec::new();
            for _ in 0..periods * 4 {
                let (audio, _) = period(mode, &mut noise, &[]);
                for f in decoder.decode(&audio, SampleRate::HZ_12K, &mut CallBook::default()) {
                    false_reads.push((f.text, f.quality));
                }
            }
            let each = noisy.elapsed().as_secs_f64() * 1_000.0 / (periods * 4) as f64;
            println!(
                "    {} read in {} periods of noise, {each:.0} ms each {false_reads:?}",
                false_reads.len(),
                periods * 4
            );
        }
    }
}
