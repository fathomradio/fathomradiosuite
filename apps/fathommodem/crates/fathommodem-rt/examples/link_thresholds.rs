// SPDX-License-Identifier: GPL-2.0-or-later

//! Measure codeword failure against the SNR the PHY reports, per data
//! mode, to set the rate adaptation thresholds.
//!
//! Run with `cargo run --release -p fathommodem-rt --example link_thresholds`.
//!
//! Frames of every mode go through AWGN and the good, moderate and poor
//! fading channels at a range of SNRs. Each received frame is filed by
//! the SNR the receiver reported for it, in 1 dB bins, with how many of
//! its codewords failed. The table shows the failure rate per bin, and
//! the last column the lowest bin from which every bin above fails
//! fewer than 10 % of codewords, which is what `Mode::min_snr_db` is set
//! from. Lost frames count as failed codewords in the bin of the SNR the
//! channel was set to, converted with the mean reported-minus-set offset
//! of the frames that were found.
//!
//! The last column is where the mode's expected goodput, its rate on
//! the air times the share of codewords that decode, passes that of
//! the mode below it in every bin from there up. The slowest modes take
//! their thresholds from that column instead, since near the bottom of
//! the ladder a few failed codewords cost less than halving the rate.

use fathommodem_link::{CodewordDecoder, LocalDecoder, MODES};
use fathommodem_phy::{PaprControl, Profile, Receiver, Transmitter, AUDIO_RATE};
use fathommodem_sim::{Channel, ChannelConfig, Profile as Fading};

const LOW_DB: i32 = -12;
const HIGH_DB: i32 = 35;
const FRAMES: usize = 12;

fn main() {
    let profile = Profile::WIDE_2300;
    let papr = PaprControl::default();
    let channels: [(&str, Option<Fading>); 4] = [
        ("awgn", None),
        ("good", Some(Fading::Good)),
        ("moderate", Some(Fading::Moderate)),
        ("poor", Some(Fading::Poor)),
    ];
    let bins = (HIGH_DB - LOW_DB + 1) as usize;
    println!(
        "mode  modulation  rate  threshold (dB, reported SNR): <10 % codeword failures, goodput above the mode below"
    );
    let mut below: Option<(f64, Vec<u64>, Vec<u64>)> = None;
    for (index, mode) in MODES.iter().enumerate() {
        let mut fails = vec![0u64; bins];
        let mut totals = vec![0u64; bins];
        let code = fathommodem_link::mode::ldpc(mode.code());
        let n = code.codeword_bits();
        let k = code.info_bytes();
        let blocks = usize::from(mode.blocks);
        let il = fathommodem_fec::Interleaver::new(n, blocks).expect("interleaver");
        let mut decoder = LocalDecoder::new(20);
        let mut seed = 1u64;
        for (_, fading) in channels {
            for set_db in (LOW_DB..=HIGH_DB).step_by(2) {
                seed += 1;
                let mut tx = Transmitter::new(profile, papr);
                let mut audio = vec![0.0f32; AUDIO_RATE as usize / 4];
                let mut infos = Vec::new();
                let mut x = seed as u32 | 1;
                for f in 0..FRAMES {
                    let header = mode.header(f as u8);
                    let mut coded = Vec::new();
                    for _ in 0..blocks {
                        let info: Vec<u8> = (0..k)
                            .map(|_| {
                                x ^= x << 13;
                                x ^= x >> 17;
                                x ^= x << 5;
                                x as u8
                            })
                            .collect();
                        let mut word = vec![0u8; code.codeword_bytes()];
                        code.encode(&info, &mut word).expect("encode");
                        coded.extend(
                            word.iter()
                                .flat_map(|&b| (0..8).rev().map(move |i| (b >> i) & 1 == 1)),
                        );
                        infos.push(info);
                    }
                    let mut bits = vec![false; coded.len()];
                    il.interleave(&coded, &mut bits).expect("interleave");
                    tx.modulate(&header, &bits, &mut audio).expect("frame");
                }
                audio.resize(audio.len() + AUDIO_RATE as usize / 4, 0.0);
                let power =
                    audio.iter().map(|&s| f64::from(s * s)).sum::<f64>() / audio.len() as f64;
                let mut config = ChannelConfig::clean(AUDIO_RATE);
                config.fading = fading.map(Fading::params);
                config.snr_db = Some(f64::from(set_db));
                let mut channel = Channel::new(&config, power, seed).expect("channel");
                let input: Vec<f64> = audio.iter().map(|&s| f64::from(s)).collect();
                let out: Vec<f32> = channel.run(&input).iter().map(|&s| s as f32).collect();
                let mut rx = Receiver::new(profile);
                let mut frames = Vec::new();
                rx.push(&out, &mut frames);
                let mut found = 0;
                let mut offset_sum = 0.0;
                for frame in &frames {
                    let i = usize::from(frame.header.sequence);
                    if !mode.matches(&frame.header) || i >= FRAMES {
                        continue;
                    }
                    found += 1;
                    offset_sum += f64::from(frame.snr_db) - f64::from(set_db);
                    let mut llrs = vec![0.0; frame.llrs.len()];
                    il.deinterleave(&frame.llrs, &mut llrs)
                        .expect("deinterleave");
                    let mut got = vec![0u8; blocks * k];
                    let mut ok = vec![false; blocks];
                    decoder.decode(&code, &llrs, &mut got, &mut ok);
                    let bin = (frame.snr_db.round() as i32).clamp(LOW_DB, HIGH_DB) - LOW_DB;
                    for (b, &ok) in ok.iter().enumerate() {
                        let right = ok && got[b * k..(b + 1) * k] == infos[i * blocks + b][..];
                        totals[bin as usize] += 1;
                        fails[bin as usize] += u64::from(!right);
                    }
                }
                // Frames never found fail in the bin of the set SNR.
                let lost = (FRAMES - found) * blocks;
                let offset = if found > 0 {
                    offset_sum / found as f64
                } else {
                    1.0
                };
                let reported = (f64::from(set_db) + offset).round() as i32;
                let bin = (reported.clamp(LOW_DB, HIGH_DB) - LOW_DB) as usize;
                totals[bin] += lost as u64;
                fails[bin] += lost as u64;
            }
        }
        let mut threshold = None;
        for bin in (0..bins).rev() {
            if totals[bin] == 0 {
                continue;
            }
            if fails[bin] * 10 >= totals[bin] {
                break;
            }
            threshold = Some(bin as i32 + LOW_DB);
        }
        let rate = mode.info_rate_bps();
        let goodput = |rate: f64, fails: &[u64], totals: &[u64], bin: usize| {
            rate * (1.0 - fails[bin] as f64 / totals[bin] as f64)
        };
        let mut crossover = None;
        if let Some((low_rate, low_fails, low_totals)) = &below {
            for bin in (0..bins).rev() {
                if totals[bin] == 0 || low_totals[bin] == 0 {
                    continue;
                }
                if goodput(rate, &fails, &totals, bin)
                    < goodput(*low_rate, low_fails, low_totals, bin)
                {
                    break;
                }
                crossover = Some(bin as i32 + LOW_DB);
            }
        }
        let curve: Vec<String> = (0..bins)
            .filter(|&b| totals[b] > 0)
            .map(|b| {
                format!(
                    "{}:{:.0}",
                    b as i32 + LOW_DB,
                    100.0 * fails[b] as f64 / totals[b] as f64
                )
            })
            .collect();
        let (num, den) = mode.rate.fraction();
        let extra = mode.code().2 as u32;
        println!(
            "{index:>4}  {:<10}  {num}/{:<3} {:>4} {:>4}",
            mode.modulation.name(),
            den * (1 + extra),
            threshold.map_or("-".to_string(), |t| t.to_string()),
            crossover.map_or("-".to_string(), |t| t.to_string())
        );
        println!("      {}", curve.join(" "));
        below = Some((rate, fails, totals));
    }
}
