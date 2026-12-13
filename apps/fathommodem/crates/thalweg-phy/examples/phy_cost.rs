// SPDX-License-Identifier: GPL-2.0-or-later

//! Measure the CPU cost of the OFDM transmitter and receiver.
//!
//! Run with `cargo run --release -p thalweg-phy --example phy_cost`.
//! Each line prints the time to handle 60 seconds of audio and the share
//! of one CPU core that real-time operation would use. The receiver is
//! timed on back-to-back frames with noise, and on noise alone, where it
//! only runs the preamble detector.

use std::hint::black_box;
use std::time::{Duration, Instant};

use thalweg_fec::BlockSize;
use thalweg_phy::{
    FrameHeader, FrameType, Modulation, PaprControl, Profile, ProfileId, Receiver, Transmitter,
};

const SECONDS: f64 = 60.0;

fn time<F: FnMut()>(mut f: F) -> Duration {
    f();
    (0..3)
        .map(|_| {
            let start = Instant::now();
            f();
            start.elapsed()
        })
        .min()
        .unwrap_or_default()
}

fn report(name: &str, elapsed: Duration, audio_s: f64) {
    let per_minute = elapsed.as_secs_f64() * SECONDS / audio_s;
    println!(
        "{name:<44} {:>8.1} ms per 60 s  {:>7.3} % of one core",
        per_minute * 1e3,
        per_minute / SECONDS * 100.0
    );
}

struct Noise(u64);

impl Noise {
    fn next(&mut self) -> f32 {
        // Sum of uniforms: close enough to Gaussian for a load test.
        let mut sum = 0.0;
        for _ in 0..4 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            sum += (self.0 >> 40) as f32 / (1u64 << 24) as f32 - 0.5;
        }
        sum * 0.2
    }
}

fn frames(modulation: Modulation, papr: PaprControl) -> (Vec<f32>, usize) {
    let mut tx = Transmitter::new(Profile::WIDE_2300, papr);
    let mut audio = Vec::new();
    let mut count = 0;
    let mut bit = 1u32;
    while audio.len() < 8000 * SECONDS as usize {
        let header = FrameHeader {
            frame_type: FrameType::ArqData,
            profile: ProfileId::Wide2300,
            modulation,
            rate: None,
            block_size: BlockSize::Long,
            blocks: 4,
            sequence: count as u8,
            redundancy: 0,
        };
        let payload: Vec<bool> = (0..header.payload_bits())
            .map(|_| {
                bit = bit.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                bit >> 31 == 1
            })
            .collect();
        tx.modulate(&header, &payload, &mut audio).unwrap();
        count += 1;
    }
    (audio, count)
}

fn main() {
    for modulation in [Modulation::Qpsk, Modulation::Qam64] {
        for (label, papr) in [
            ("clipped", PaprControl::default()),
            (
                "unclipped",
                PaprControl {
                    clip_db: None,
                    iterations: 0,
                },
            ),
        ] {
            let (audio, _) = frames(modulation, papr);
            let audio_s = audio.len() as f64 / 8000.0;
            let t = time(|| {
                black_box(frames(modulation, papr));
            });
            report(
                &format!("transmit {} ({label})", modulation.name()),
                t,
                audio_s,
            );
        }
    }
    for modulation in [Modulation::Qpsk, Modulation::Qam64] {
        let (mut audio, count) = frames(modulation, PaprControl::default());
        let mut noise = Noise(7);
        for x in &mut audio {
            *x += noise.next() * 0.3;
        }
        let audio_s = audio.len() as f64 / 8000.0;
        let mut found = 0;
        let t = time(|| {
            let mut rx = Receiver::new(Profile::WIDE_2300);
            let mut out = Vec::new();
            for block in audio.chunks(160) {
                rx.push(block, &mut out);
            }
            found = out.len();
            black_box(out);
        });
        assert_eq!(found, count, "every frame received");
        report(&format!("receive {} frames", modulation.name()), t, audio_s);
    }
    let mut noise = Noise(11);
    let audio: Vec<f32> = (0..8000 * SECONDS as usize).map(|_| noise.next()).collect();
    let t = time(|| {
        let mut rx = Receiver::new(Profile::WIDE_2300);
        let mut out = Vec::new();
        for block in audio.chunks(160) {
            rx.push(block, &mut out);
        }
        black_box(out);
    });
    report("receive noise only", t, SECONDS);
    let tone: Vec<f32> = audio
        .iter()
        .enumerate()
        .map(|(t, &x)| x + 0.3 * (std::f32::consts::TAU * 1210.0 * t as f32 / 8000.0).sin())
        .collect();
    let t = time(|| {
        let mut rx = Receiver::new(Profile::WIDE_2300);
        let mut out = Vec::new();
        for block in tone.chunks(160) {
            rx.push(block, &mut out);
        }
        black_box(out);
    });
    report("receive noise and a steady carrier", t, SECONDS);
}
