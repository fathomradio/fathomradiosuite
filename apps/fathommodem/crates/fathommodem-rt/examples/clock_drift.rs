// SPDX-License-Identifier: GPL-2.0-or-later

//! Measure how the receiver copes with a sample clock offset between
//! the sending and the receiving sound card.
//!
//! Run with `cargo run --release -p fathommodem-rt --example clock_drift
//! [frames]` (12 frames per point by default).
//!
//! Each point sends `frames` uncoded QPSK frames of 16 long codewords'
//! worth of bits, about 12.6 s each, back to back through one channel
//! with the receiving card's clock off by the given amount. It prints
//! how many frames the receiver found, the raw bit-error rate of the
//! hard decisions on the frames it found, and the mean and spread of the
//! clock offset the receiver measured on each frame.

use fathommodem_fec::{BlockSize, Rate};
use fathommodem_phy::{
    FrameHeader, FrameType, Modulation, PaprControl, Profile, ProfileId, Receiver, Transmitter,
    AUDIO_RATE,
};
use fathommodem_sim::{Channel, ChannelConfig, Profile as Fading};

/// Clock offsets measured, in parts per million.
const PPM: [f64; 7] = [-300.0, -100.0, -30.0, 0.0, 30.0, 100.0, 300.0];

fn main() {
    let frames: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(12);
    let header = FrameHeader {
        version: fathommodem_phy::VERSION,
        frame_type: FrameType::ArqData,
        profile: ProfileId::Wide2300,
        modulation: Modulation::Qpsk,
        rate: Some(Rate::R1_2),
        block_size: BlockSize::Long,
        blocks: 16,
        sequence: 0,
        redundancy: 0,
    };
    let seconds = fathommodem_phy::tx::frame_duration_s(&header);
    println!(
        "{frames} QPSK frames of {seconds:.1} s per point; SNR in 3000 Hz; \
         found, raw BER, measured clock offset mean / spread in ppm"
    );
    let channels: [(&str, Option<Fading>, f64); 4] = [
        ("awgn", None, 6.0),
        ("good", Some(Fading::Good), 10.0),
        ("moderate", Some(Fading::Moderate), 10.0),
        ("poor", Some(Fading::Poor), 14.0),
    ];
    for (name, fading, snr_db) in channels {
        println!("\n{name} at {snr_db} dB");
        for (i, ppm) in PPM.into_iter().enumerate() {
            let r = run(&header, frames, fading, snr_db, ppm, 1 + i as u64);
            println!(
                "{ppm:>6} ppm: {:>3}/{frames} found, BER {:.2e}, measured {:>7.1} / {:>5.1}",
                r.found, r.ber, r.mean_ppm, r.spread_ppm
            );
        }
    }
}

struct Outcome {
    found: usize,
    ber: f64,
    mean_ppm: f64,
    spread_ppm: f64,
}

fn run(
    header: &FrameHeader,
    count: usize,
    fading: Option<Fading>,
    snr_db: f64,
    ppm: f64,
    seed: u64,
) -> Outcome {
    let profile = Profile::WIDE_2300;
    let mut tx = Transmitter::new(profile, PaprControl::default());
    let gap = AUDIO_RATE as usize / 4;
    let mut audio = vec![0.0f32; gap];
    let mut x = seed as u32 | 1;
    let mut sent = Vec::new();
    let mut energy = 0.0f64;
    let mut on_air = 0usize;
    for _ in 0..count {
        let bits: Vec<bool> = (0..header.payload_bits())
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x & 1 == 1
            })
            .collect();
        let start = audio.len();
        tx.modulate(header, &bits, &mut audio).expect("frame");
        energy += audio[start..]
            .iter()
            .map(|&s| f64::from(s * s))
            .sum::<f64>();
        on_air += audio.len() - start;
        audio.resize(audio.len() + gap, 0.0);
        sent.push(bits);
    }
    audio.resize(audio.len() + AUDIO_RATE as usize, 0.0);
    let mut config = ChannelConfig::clean(AUDIO_RATE);
    config.fading = fading.map(Fading::params);
    config.snr_db = Some(snr_db);
    config.clock_ppm = ppm;
    let mut channel = Channel::new(&config, energy / on_air as f64, seed).expect("channel");
    let mut rx = Receiver::new(profile);
    let mut heard = Vec::new();
    for block in audio.chunks(160) {
        let input: Vec<f64> = block.iter().map(|&s| f64::from(s)).collect();
        let out: Vec<f32> = channel.process(&input).iter().map(|&s| s as f32).collect();
        rx.push(&out, &mut heard);
    }
    let mut errors = 0usize;
    let mut bits = 0usize;
    let mut found = 0usize;
    let mut measured = Vec::new();
    for f in &heard {
        if f.header != *header {
            continue;
        }
        // Frames are found in order; match each to the nearest one sent
        // by its start.
        let per = header_len(header) + gap;
        let sent_at = f.position as f64 / (1.0 + ppm * 1e-6) - gap as f64;
        let i = (sent_at / per as f64).round().max(0.0) as usize;
        let Some(want) = sent.get(i) else { continue };
        found += 1;
        measured.push(f64::from(f.clock_ppm));
        bits += want.len();
        errors += want
            .iter()
            .zip(&f.llrs)
            .filter(|(&b, &l)| b != (l < 0.0))
            .count();
    }
    let mean = measured.iter().sum::<f64>() / measured.len().max(1) as f64;
    let spread = (measured.iter().map(|m| (m - mean).powi(2)).sum::<f64>()
        / measured.len().max(1) as f64)
        .sqrt();
    Outcome {
        found,
        ber: errors as f64 / bits.max(1) as f64,
        mean_ppm: mean,
        spread_ppm: spread,
    }
}

fn header_len(header: &FrameHeader) -> usize {
    fathommodem_phy::tx::frame_len(header)
}
