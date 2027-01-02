//! How weak a JT65, JT9 or JT4 signal is still read, how often noise is read as a message,
//! and how long a period takes.
//!
//! `cargo run --release -p fathomdigital-modes --example jt_report -- MODE [periods] [weakest dB] [steps] [short]`
//!
//! A weakest level above 0 tries noise alone. `short` sends the shorthand messages of JT65.

use std::time::Instant;

use fathomdigital_core::SampleRate;
use fathomdigital_modes::jt::decode::PeriodDecoder;
use fathomdigital_modes::jt::{Jt, PERIOD_MS};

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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = Jt::ALL
        .into_iter()
        .find(|mode| Some(mode.id) == args.first().map(String::as_str));
    let mode = mode.expect("the first word is a mode, such as jt65-a");
    // As many as fit beside each other, with some noise between them.
    let apart = (mode.width_hz() * 1.2).max(250.0);
    let signals = ((2_600.0 / apart) as usize).clamp(1, 10);
    let number = |at: usize, or: f64| args.get(at + 1).and_then(|a| a.parse().ok()).unwrap_or(or);
    let (periods, weakest) = (number(0, 10.0) as usize, number(1, -29.0));
    let steps = number(2, 5.0);
    let rate = SampleRate::new(RATE as u32).unwrap();
    let len = f64::from(PERIOD_MS) / 1_000.0 * RATE;
    let mut noise = Noise(0x1234_5678_9abc_def1);
    let mut decoder = PeriodDecoder::new(mode);
    println!("dB\tread\twrong\tseconds");
    let mut level = Some(weakest);
    while let Some(snr) = level {
        let (mut good, mut wrong, mut time) = (0, 0, 0.0);
        let mut off = 0.0;
        for _ in 0..periods {
            let mut audio: Vec<f64> = (0..len as usize).map(|_| noise.next()).collect();
            let mut sent = Vec::new();
            for n in 0..if snr > 0.0 { 0 } else { signals } {
                let text = match args.get(4) {
                    Some(_) => ["RO", "RRR", "73"][n % 3].to_string(),
                    None => format!("K1ABC K1ABD FN{n:02}"),
                };
                let lowest = 250.0 + apart * n as f64 + 5.0 * noise.flat();
                let start = ((0.5 + 2.0 * noise.flat()) * RATE) as usize;
                let height = (2.0 * 10f64.powf(snr / 10.0) * 2_500.0 / (RATE / 2.0)).sqrt();
                let wave = mode.waveform(&mode.tones(&text).unwrap(), lowest, RATE);
                for (slot, s) in audio[start..].iter_mut().zip(wave) {
                    *slot += height * f64::from(s);
                }
                sent.push(text);
            }
            let audio: Vec<f32> = audio.iter().map(|s| (s * 0.05) as f32).collect();
            let started = Instant::now();
            let found = decoder.decode(&audio, rate);
            time += started.elapsed().as_secs_f64();
            for decode in found {
                if sent.contains(&decode.text) {
                    good += 1;
                    off += f64::from(decode.snr_db) - snr;
                } else {
                    wrong += 1;
                    println!("  wrong: {decode:?}");
                }
            }
        }
        let share = 100.0 * good as f64 / (periods * signals) as f64;
        let name = if snr > 0.0 {
            "noise".into()
        } else {
            format!("{snr}")
        };
        println!(
            "{name}\t{share:.0} %\t{wrong}\t{:.2}\tsnr off by {:.1}",
            time / periods as f64,
            off / f64::from(good.max(1))
        );
        level = match snr {
            s if s > 0.0 => None,
            s if s >= weakest + steps => Some(1.0),
            s => Some(s + 1.0),
        };
    }
}
