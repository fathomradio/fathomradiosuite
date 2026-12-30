// SPDX-License-Identifier: GPL-2.0-or-later

//! Measure how often a control frame gets through, against the channel
//! SNR, for both control formats.
//!
//! Run with `cargo run --release -p fathommodem-rt --example control_margin
//! [frames]` (100 frames per point by default, about a minute).
//!
//! Each point sends `frames` control frames of one message each through
//! AWGN or the good, moderate or poor fading channel at one SNR, in
//! 3000 Hz, measured over the frames' own air time. A frame counts when
//! the receiver finds it and its message decodes to the bytes sent, so
//! the table covers detection, the header and the codeword together.

use fathommodem_fec::Interleaver;
use fathommodem_link::mode::{ldpc, FAST_CONTROL};
use fathommodem_link::{CodewordDecoder, LocalDecoder, Mode, CONTROL};
use fathommodem_phy::{PaprControl, Profile, Receiver, Transmitter, AUDIO_RATE};
use fathommodem_sim::{Channel, ChannelConfig, Profile as Fading};

const LOW_DB: i32 = -12;
const HIGH_DB: i32 = 6;

fn main() {
    let frames: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(100);
    let channels: [(&str, Option<Fading>); 4] = [
        ("awgn", None),
        ("good", Some(Fading::Good)),
        ("moderate", Some(Fading::Moderate)),
        ("poor", Some(Fading::Poor)),
    ];
    println!("control frames decoded, % of {frames} per point; SNR in 3000 Hz");
    for (name, mode) in [("fast", FAST_CONTROL), ("robust", CONTROL)] {
        let header = mode.header(0);
        let ms = fathommodem_phy::tx::frame_duration_s(&{
            let mut h = header;
            h.blocks = mode.copies() as u8;
            h
        }) * 1000.0;
        println!("\n{name} control format, {ms:.0} ms per one-message frame");
        print!("{:>9}", "SNR dB");
        for snr in (LOW_DB..=HIGH_DB).step_by(2) {
            print!("{snr:>5}");
        }
        println!();
        for (seed, (channel, fading)) in channels.iter().enumerate() {
            print!("{channel:>9}");
            for snr in (LOW_DB..=HIGH_DB).step_by(2) {
                let seed = 1000 * seed as u64 + (snr - LOW_DB) as u64 + 1;
                let ok = run(&mode, frames, *fading, f64::from(snr), seed);
                print!("{:>5.0}", 100.0 * ok as f64 / frames as f64);
            }
            println!();
        }
    }
}

/// Send `count` one-message control frames in `mode` and return how
/// many decoded.
fn run(mode: &Mode, count: usize, fading: Option<Fading>, snr_db: f64, seed: u64) -> usize {
    let profile = Profile::WIDE_2300;
    let code = ldpc(mode.code());
    let n = code.codeword_bits();
    let k = code.info_bytes();
    let copies = mode.copies();
    let il = Interleaver::new(n, copies).expect("interleaver");
    let mut header = mode.header(0);
    header.blocks = copies as u8;
    let gap = AUDIO_RATE as usize / 2;
    let mut tx = Transmitter::new(profile, PaprControl::default());
    let mut audio = vec![0.0f32; gap];
    let mut sent = Vec::new();
    let mut starts = Vec::new();
    let mut x = seed as u32 | 1;
    let mut energy = 0.0f64;
    let mut on_air = 0usize;
    for _ in 0..count {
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
        let bits: Vec<bool> = word
            .iter()
            .flat_map(|&b| (0..8).rev().map(move |i| (b >> i) & 1 == 1))
            .collect();
        let repeated: Vec<bool> = (0..copies).flat_map(|_| bits.iter().copied()).collect();
        let mut air = vec![false; repeated.len()];
        il.interleave(&repeated, &mut air).expect("interleave");
        let start = audio.len();
        starts.push(start as u64);
        tx.modulate(&header, &air, &mut audio).expect("frame");
        energy += audio[start..]
            .iter()
            .map(|&s| f64::from(s * s))
            .sum::<f64>();
        on_air += audio.len() - start;
        audio.resize(audio.len() + gap, 0.0);
        sent.push(info);
    }
    let mut config = ChannelConfig::clean(AUDIO_RATE);
    config.fading = fading.map(Fading::params);
    config.snr_db = Some(snr_db);
    let mut channel = Channel::new(&config, energy / on_air as f64, seed).expect("channel");
    let input: Vec<f64> = audio.iter().map(|&s| f64::from(s)).collect();
    let out: Vec<f32> = channel.run(&input).iter().map(|&s| s as f32).collect();
    let mut rx = Receiver::new(profile);
    let mut heard = Vec::new();
    rx.push(&out, &mut heard);
    let mut decoder = LocalDecoder::new(20);
    let mut done = vec![false; count];
    for f in &heard {
        if f.header != header {
            continue;
        }
        // The frame this one is, by where it starts.
        let Some(i) = starts
            .iter()
            .position(|&s| f.position.abs_diff(s) < u64::from(AUDIO_RATE) / 10)
        else {
            continue;
        };
        let mut llrs = vec![0.0; f.llrs.len()];
        il.deinterleave(&f.llrs, &mut llrs).expect("deinterleave");
        let mut summed = vec![0.0f32; n];
        for copy in llrs.chunks_exact(n) {
            for (s, l) in summed.iter_mut().zip(copy) {
                *s += l;
            }
        }
        let mut info = vec![0u8; k];
        let mut ok = [false];
        decoder.decode(&code, &summed, &mut info, &mut ok);
        done[i] |= ok[0] && info == sent[i];
    }
    done.iter().filter(|&&d| d).count()
}
