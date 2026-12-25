//! How weak a signal is still read, how often noise is read as a message, and
//! how long a period takes.
//!
//! `cargo run --release -p fathomdigital-modes --example ft_report -- [ft8|ft4] [fast|normal|deep] [periods] [weakest dB] [focus|mine|both|twice|all|band|band-mine]`
//!
//! Those after the last count one signal of the twelve, at the chosen place.
//! `mine` knows the operator's call, `both` the other one as well, `twice` has
//! heard the period before with the same signals, and `all` is the last two.
//! `band` is `twice` for all twelve, with no place chosen. In `band-mine` one of
//! the twelve is for the operator, whose call is known, and only it counts.

use std::time::Instant;

use fathomdigital_core::SampleRate;
use fathomdigital_modes::ft::decode::{Depth, PeriodDecoder};
use fathomdigital_modes::ft::known::Expected;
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

/// The audio of one period.
fn period(
    mode: FtMode,
    noise: &mut Noise,
    signals: &[(String, f64)],
    places: &[(f64, f64)],
) -> Vec<f32> {
    let len = f64::from(mode.period_ms()) / 1_000.0 * RATE;
    let mut audio: Vec<f64> = (0..len as usize).map(|_| noise.next()).collect();
    for ((text, snr), &(base, start_s)) in signals.iter().zip(places) {
        let start = (start_s * RATE) as usize;
        let sent = tones(mode, pack(text).unwrap());
        for (slot, s) in audio[start..]
            .iter_mut()
            .zip(waveform(mode, &sent, base, RATE))
        {
            *slot += height(*snr) * f64::from(s);
        }
    }
    audio.iter().map(|s| (s * 0.05) as f32).collect()
}

/// The lowest tone and the start of `count` signals.
fn places(noise: &mut Noise, count: usize) -> Vec<(f64, f64)> {
    let mut place = |n: usize| {
        let base = 250.0 + (2_600.0 * n as f64 / count as f64) + 20.0 * noise.flat();
        (base, 0.5 + 0.8 * (noise.flat() - 0.5))
    };
    (0..count).map(&mut place).collect()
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
    let chosen = args.next().unwrap_or_default();
    let focus = !chosen.is_empty() && !chosen.starts_with("band");
    let one = focus || chosen == "band-mine";
    let call = |call: &str, when: &[&str]| when.contains(&chosen.as_str()).then(|| call.into());
    let expected = Expected {
        mine: call("K1ABC", &["mine", "both", "all", "band-mine"]),
        other: call("K1ABD", &["both", "all"]),
        contest: None,
    };
    let twice = matches!(chosen.as_str(), "twice" | "all" | "band");
    for mode in modes {
        println!("{}", mode.id());
        for &depth in &depths {
            let mut decoder = PeriodDecoder::new(mode);
            decoder.set_depth(depth);
            decoder.expect(&expected);
            let mut noise = Noise(0x1234_5678_9abc_def1);
            let usual = if mode == FtMode::Ft8 { -23 } else { -20 };
            let weakest = from.unwrap_or(usual);
            print!("  {depth:?}:");
            let mut wrong = Vec::new();
            let started = Instant::now();
            let mut done = 0;
            // Every pair of periods is far from the one before.
            let mut number = 0;
            let length = i64::from(mode.period_ms());
            for snr in weakest..weakest + 6 {
                let (mut read, mut sent, mut off) = (0, 0, 0.0);
                for _ in 0..periods {
                    // Far enough apart not to disturb each other.
                    let signals: Vec<(String, f64)> = (0..12)
                        .map(|n| {
                            let other = chosen == "band-mine" && n != 5;
                            let to = if other { "W9XYZ" } else { "K1ABC" };
                            (format!("{to} K1ABD FN{n:02}"), f64::from(snr))
                        })
                        .collect();
                    let places = places(&mut noise, signals.len());
                    // Not quite the place, as a hand would choose it.
                    let near = places[5].0 + 30.0 * (noise.flat() - 0.5);
                    decoder.set_focus(focus.then_some(near));
                    number += 100;
                    if twice {
                        let audio = period(mode, &mut noise, &signals, &places);
                        decoder.set_start(Some((number - 2) * length));
                        decoder.decode(&audio, SampleRate::HZ_12K, &mut CallBook::default());
                    }
                    let audio = period(mode, &mut noise, &signals, &places);
                    decoder.set_start(twice.then_some(number * length));
                    let found =
                        decoder.decode(&audio, SampleRate::HZ_12K, &mut CallBook::default());
                    done += 1;
                    sent += if one { 1 } else { signals.len() };
                    for f in found {
                        if signals.iter().any(|(text, _)| *text == f.text) {
                            if one && f.text != signals[5].0 {
                                continue;
                            }
                            read += 1;
                            off += f64::from(f.snr_db) - f64::from(snr);
                        } else {
                            wrong.push((f.text, f.quality, (f.assumed, f.combined, f.guessed)));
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
            println!(
                "\n    {} wrong in {done} periods, {each:.0} ms each {wrong:?}",
                wrong.len()
            );
            decoder.set_focus(focus.then_some(1_500.0));
            let noisy = Instant::now();
            let mut false_reads = Vec::new();
            for _ in 0..periods * 4 {
                let audio = period(mode, &mut noise, &[], &[]);
                number += 2;
                decoder.set_start(twice.then_some(number * length));
                for f in decoder.decode(&audio, SampleRate::HZ_12K, &mut CallBook::default()) {
                    let how = (f.assumed, f.combined, f.guessed);
                    false_reads.push((f.text, f.quality, how));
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
