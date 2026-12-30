// SPDX-License-Identifier: GPL-2.0-or-later

//! Measure how the receiver copes with strong carriers in the band, with
//! its notch filters on and off.
//!
//! Run with `cargo run --release -p fathommodem-rt --example notch_qrm
//! [frames]` (20 frames per point by default).
//!
//! Each point sends `frames` uncoded frames of four long codewords'
//! worth of bits back to back through one channel with interfering
//! carriers. The channel runs for two seconds before the first frame,
//! as a station's receiver would have been listening before a frame
//! arrives. It prints how many frames the receiver found and the raw
//! bit-error rate of the hard decisions on the frames it found, without
//! and with the notch filters. Carrier levels are relative to the
//! signal power; SNR is in 3000 Hz. A carrier left out next to a notch
//! has soft values of zero, which count as errors half the time here;
//! the LDPC decoder treats them as erasures.

use fathommodem_fec::{BlockSize, Rate};
use fathommodem_phy::{
    FrameHeader, FrameType, Modulation, PaprControl, Profile, ProfileId, Receiver, Transmitter,
    AUDIO_RATE,
};
use fathommodem_sim::{Channel, ChannelConfig, Interferer, Keying, Profile as Fading};

/// Seed of the bits, fading, noise and keying.
const SEED: u64 = 1;
/// Seconds of channel before the first frame.
const LEAD_IN_S: usize = 2;

struct Point {
    name: &'static str,
    fading: Option<Fading>,
    modulation: Modulation,
    snr_db: f64,
    carriers: &'static [(f64, f64, bool)],
}

const POINTS: &[Point] = &[
    Point {
        name: "awgn, none",
        fading: None,
        modulation: Modulation::Qam16,
        snr_db: 20.0,
        carriers: &[],
    },
    Point {
        name: "awgn, 1515 Hz +0 dB",
        fading: None,
        modulation: Modulation::Qam16,
        snr_db: 20.0,
        carriers: &[(1515.0, 0.0, false)],
    },
    Point {
        name: "awgn, 1515 Hz +20 dB",
        fading: None,
        modulation: Modulation::Qam16,
        snr_db: 20.0,
        carriers: &[(1515.0, 20.0, false)],
    },
    Point {
        name: "awgn, 1500 Hz +20 dB",
        fading: None,
        modulation: Modulation::Qam16,
        snr_db: 20.0,
        carriers: &[(1500.0, 20.0, false)],
    },
    Point {
        name: "awgn, 2630 Hz +30 dB",
        fading: None,
        modulation: Modulation::Qam16,
        snr_db: 20.0,
        carriers: &[(2630.0, 30.0, false)],
    },
    Point {
        name: "awgn, 3 carriers +20 dB",
        fading: None,
        modulation: Modulation::Qam16,
        snr_db: 20.0,
        carriers: &[
            (611.0, 20.0, false),
            (1217.0, 20.0, false),
            (2071.0, 20.0, false),
        ],
    },
    Point {
        name: "awgn, none",
        fading: None,
        modulation: Modulation::Qam64,
        snr_db: 28.0,
        carriers: &[],
    },
    Point {
        name: "awgn, 1515 Hz +0 dB",
        fading: None,
        modulation: Modulation::Qam64,
        snr_db: 28.0,
        carriers: &[(1515.0, 0.0, false)],
    },
    Point {
        name: "awgn, 1515 Hz +20 dB",
        fading: None,
        modulation: Modulation::Qam64,
        snr_db: 28.0,
        carriers: &[(1515.0, 20.0, false)],
    },
    Point {
        name: "awgn, 1500 Hz +20 dB",
        fading: None,
        modulation: Modulation::Qam64,
        snr_db: 28.0,
        carriers: &[(1500.0, 20.0, false)],
    },
    Point {
        name: "awgn, 2630 Hz +30 dB",
        fading: None,
        modulation: Modulation::Qam64,
        snr_db: 28.0,
        carriers: &[(2630.0, 30.0, false)],
    },
    Point {
        name: "awgn, 3 carriers +20 dB",
        fading: None,
        modulation: Modulation::Qam64,
        snr_db: 28.0,
        carriers: &[
            (611.0, 20.0, false),
            (1217.0, 20.0, false),
            (2071.0, 20.0, false),
        ],
    },
    Point {
        name: "good, none",
        fading: Some(Fading::Good),
        modulation: Modulation::Qam16,
        snr_db: 20.0,
        carriers: &[],
    },
    Point {
        name: "good, 1515 Hz +0 dB",
        fading: Some(Fading::Good),
        modulation: Modulation::Qam16,
        snr_db: 20.0,
        carriers: &[(1515.0, 0.0, false)],
    },
    Point {
        name: "good, 1515 Hz +20 dB",
        fading: Some(Fading::Good),
        modulation: Modulation::Qam16,
        snr_db: 20.0,
        carriers: &[(1515.0, 20.0, false)],
    },
    Point {
        name: "good, 1500 Hz +20 dB",
        fading: Some(Fading::Good),
        modulation: Modulation::Qam16,
        snr_db: 20.0,
        carriers: &[(1500.0, 20.0, false)],
    },
    Point {
        name: "good, 2630 Hz +30 dB",
        fading: Some(Fading::Good),
        modulation: Modulation::Qam16,
        snr_db: 20.0,
        carriers: &[(2630.0, 30.0, false)],
    },
    Point {
        name: "good, 3 carriers +20 dB",
        fading: Some(Fading::Good),
        modulation: Modulation::Qam16,
        snr_db: 20.0,
        carriers: &[
            (611.0, 20.0, false),
            (1217.0, 20.0, false),
            (2071.0, 20.0, false),
        ],
    },
    Point {
        name: "good, none",
        fading: Some(Fading::Good),
        modulation: Modulation::Qam64,
        snr_db: 28.0,
        carriers: &[],
    },
    Point {
        name: "good, 1515 Hz +0 dB",
        fading: Some(Fading::Good),
        modulation: Modulation::Qam64,
        snr_db: 28.0,
        carriers: &[(1515.0, 0.0, false)],
    },
    Point {
        name: "good, 1515 Hz +20 dB",
        fading: Some(Fading::Good),
        modulation: Modulation::Qam64,
        snr_db: 28.0,
        carriers: &[(1515.0, 20.0, false)],
    },
    Point {
        name: "good, 1500 Hz +20 dB",
        fading: Some(Fading::Good),
        modulation: Modulation::Qam64,
        snr_db: 28.0,
        carriers: &[(1500.0, 20.0, false)],
    },
    Point {
        name: "good, 2630 Hz +30 dB",
        fading: Some(Fading::Good),
        modulation: Modulation::Qam64,
        snr_db: 28.0,
        carriers: &[(2630.0, 30.0, false)],
    },
    Point {
        name: "good, 3 carriers +20 dB",
        fading: Some(Fading::Good),
        modulation: Modulation::Qam64,
        snr_db: 28.0,
        carriers: &[
            (611.0, 20.0, false),
            (1217.0, 20.0, false),
            (2071.0, 20.0, false),
        ],
    },
    Point {
        name: "poor, none",
        fading: Some(Fading::Poor),
        modulation: Modulation::Qam16,
        snr_db: 20.0,
        carriers: &[],
    },
    Point {
        name: "poor, 1515 Hz +0 dB",
        fading: Some(Fading::Poor),
        modulation: Modulation::Qam16,
        snr_db: 20.0,
        carriers: &[(1515.0, 0.0, false)],
    },
    Point {
        name: "poor, 1515 Hz +20 dB",
        fading: Some(Fading::Poor),
        modulation: Modulation::Qam16,
        snr_db: 20.0,
        carriers: &[(1515.0, 20.0, false)],
    },
    Point {
        name: "poor, 1500 Hz +20 dB",
        fading: Some(Fading::Poor),
        modulation: Modulation::Qam16,
        snr_db: 20.0,
        carriers: &[(1500.0, 20.0, false)],
    },
    Point {
        name: "poor, 2630 Hz +30 dB",
        fading: Some(Fading::Poor),
        modulation: Modulation::Qam16,
        snr_db: 20.0,
        carriers: &[(2630.0, 30.0, false)],
    },
    Point {
        name: "poor, 3 carriers +20 dB",
        fading: Some(Fading::Poor),
        modulation: Modulation::Qam16,
        snr_db: 20.0,
        carriers: &[
            (611.0, 20.0, false),
            (1217.0, 20.0, false),
            (2071.0, 20.0, false),
        ],
    },
    Point {
        name: "poor, none",
        fading: Some(Fading::Poor),
        modulation: Modulation::Qam64,
        snr_db: 28.0,
        carriers: &[],
    },
    Point {
        name: "poor, 1515 Hz +0 dB",
        fading: Some(Fading::Poor),
        modulation: Modulation::Qam64,
        snr_db: 28.0,
        carriers: &[(1515.0, 0.0, false)],
    },
    Point {
        name: "poor, 1515 Hz +20 dB",
        fading: Some(Fading::Poor),
        modulation: Modulation::Qam64,
        snr_db: 28.0,
        carriers: &[(1515.0, 20.0, false)],
    },
    Point {
        name: "poor, 1500 Hz +20 dB",
        fading: Some(Fading::Poor),
        modulation: Modulation::Qam64,
        snr_db: 28.0,
        carriers: &[(1500.0, 20.0, false)],
    },
    Point {
        name: "poor, 2630 Hz +30 dB",
        fading: Some(Fading::Poor),
        modulation: Modulation::Qam64,
        snr_db: 28.0,
        carriers: &[(2630.0, 30.0, false)],
    },
    Point {
        name: "poor, 3 carriers +20 dB",
        fading: Some(Fading::Poor),
        modulation: Modulation::Qam64,
        snr_db: 28.0,
        carriers: &[
            (611.0, 20.0, false),
            (1217.0, 20.0, false),
            (2071.0, 20.0, false),
        ],
    },
    Point {
        name: "awgn, keyed 1515 Hz +10 dB",
        fading: None,
        modulation: Modulation::Qam16,
        snr_db: 20.0,
        carriers: &[(1515.0, 10.0, true)],
    },
    Point {
        name: "awgn, keyed 1515 Hz +20 dB",
        fading: None,
        modulation: Modulation::Qpsk,
        snr_db: 15.0,
        carriers: &[(1515.0, 20.0, true)],
    },
    Point {
        name: "awgn, keyed 1515 Hz +30 dB",
        fading: None,
        modulation: Modulation::Qpsk,
        snr_db: 15.0,
        carriers: &[(1515.0, 30.0, true)],
    },
    Point {
        name: "good, keyed 1515 Hz +10 dB",
        fading: Some(Fading::Good),
        modulation: Modulation::Qam16,
        snr_db: 20.0,
        carriers: &[(1515.0, 10.0, true)],
    },
    Point {
        name: "good, keyed 1515 Hz +20 dB",
        fading: Some(Fading::Good),
        modulation: Modulation::Qpsk,
        snr_db: 15.0,
        carriers: &[(1515.0, 20.0, true)],
    },
    Point {
        name: "good, keyed 1515 Hz +30 dB",
        fading: Some(Fading::Good),
        modulation: Modulation::Qpsk,
        snr_db: 15.0,
        carriers: &[(1515.0, 30.0, true)],
    },
];

fn main() {
    let frames: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(20);
    println!("{frames} frames per point; found, raw BER without / with notches");
    for point in POINTS {
        // One seed for every point, so points on one channel see the same
        // fading and noise.
        let off = run(point, frames, false, SEED);
        let on = run(point, frames, true, SEED);
        println!(
            "{:<28} {:<7} {:>5.1} dB | {:>3}/{frames} {:.2e} | {:>3}/{frames} {:.2e}",
            point.name,
            point.modulation.name(),
            point.snr_db,
            off.0,
            off.1,
            on.0,
            on.1
        );
    }
}

fn run(point: &Point, count: usize, notch: bool, seed: u64) -> (usize, f64) {
    let header = FrameHeader {
        version: fathommodem_phy::VERSION,
        frame_type: FrameType::ArqData,
        profile: ProfileId::Wide2300,
        modulation: point.modulation,
        rate: Some(Rate::R1_2),
        block_size: BlockSize::Long,
        blocks: 4,
        sequence: 0,
        redundancy: 0,
    };
    let profile = Profile::WIDE_2300;
    let mut tx = Transmitter::new(profile, PaprControl::default());
    let mut audio = vec![0.0f32; LEAD_IN_S * AUDIO_RATE as usize];
    let mut x = seed as u32 | 1;
    let mut sent = Vec::new();
    let mut energy = 0.0f64;
    let mut on_air = 0usize;
    for i in 0..count {
        let bits: Vec<bool> = (0..header.payload_bits())
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x & 1 == 1
            })
            .collect();
        let start = audio.len();
        let h = FrameHeader {
            sequence: i as u8,
            ..header
        };
        tx.modulate(&h, &bits, &mut audio).expect("frame");
        energy += audio[start..]
            .iter()
            .map(|&s| f64::from(s * s))
            .sum::<f64>();
        on_air += audio.len() - start;
        sent.push(bits);
    }
    audio.resize(audio.len() + AUDIO_RATE as usize, 0.0);
    let mut config = ChannelConfig::clean(AUDIO_RATE);
    config.fading = point.fading.map(Fading::params);
    config.snr_db = Some(point.snr_db);
    config.interferers = point
        .carriers
        .iter()
        .map(|&(freq_hz, level_db, keyed)| Interferer {
            freq_hz,
            level_db,
            keying: if keyed {
                Keying::Random { element_s: 0.06 }
            } else {
                Keying::Steady
            },
        })
        .collect();
    let mut channel = Channel::new(&config, energy / on_air as f64, seed).expect("channel");
    let mut rx = Receiver::new(profile);
    rx.set_notch(notch);
    let mut heard = Vec::new();
    for block in audio.chunks(160) {
        let input: Vec<f64> = block.iter().map(|&s| f64::from(s)).collect();
        let out: Vec<f32> = channel.process(&input).iter().map(|&s| s as f32).collect();
        rx.push(&out, &mut heard);
    }
    let mut errors = 0usize;
    let mut bits = 0usize;
    let mut found = 0usize;
    for f in &heard {
        let Some(want) = sent.get(usize::from(f.header.sequence)) else {
            continue;
        };
        if f.header.modulation != header.modulation {
            continue;
        }
        found += 1;
        bits += want.len();
        errors += want
            .iter()
            .zip(&f.llrs)
            .filter(|(&b, &l)| b != (l < 0.0))
            .count();
    }
    (found, errors as f64 / bits.max(1) as f64)
}
