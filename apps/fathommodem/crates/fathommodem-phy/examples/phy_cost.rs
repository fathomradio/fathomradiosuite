// SPDX-License-Identifier: GPL-2.0-or-later

//! Measure the CPU cost of the OFDM transmitter and receiver.
//!
//! Run with `cargo run --release -p fathommodem-phy --example phy_cost`.
//! Each line prints the time to handle 60 seconds of audio and the share
//! of one CPU core that real-time operation would use. The receiver is
//! timed on back-to-back frames with noise, and on noise alone, where it
//! only runs the preamble detectors. It is timed both as it runs in a
//! station, listening for the 2300 Hz profile and the robust profile
//! together, and listening for one profile alone, and with its notch
//! filters off. Frames under four strong carriers keep four notches
//! busy. The 500 Hz and 2800 Hz receivers are timed on their own frames
//! and on noise; `cargo run --release -p fathommodem-rt --example
//! detect_cost` times all receivers together, as automatic mode
//! detection runs them.

use std::hint::black_box;
use std::time::{Duration, Instant};

use fathommodem_fec::BlockSize;
use fathommodem_phy::{
    FrameHeader, FrameType, Modulation, PaprControl, Profile, ProfileId, Receiver, Transmitter,
};

const SECONDS: f64 = 60.0;

/// Builds one kind of receiver.
type MakeReceiver = fn() -> Receiver;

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
        "{name:<62} {:>8.1} ms per 60 s  {:>7.3} % of one core",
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
    frames_of(ProfileId::Wide2300, modulation, papr)
}

fn frames_of(profile: ProfileId, modulation: Modulation, papr: PaprControl) -> (Vec<f32>, usize) {
    let mut tx = Transmitter::new(profile.profile(), papr);
    let mut audio = Vec::new();
    let mut count = 0;
    let mut bit = 1u32;
    while audio.len() < 8000 * SECONDS as usize {
        let header = FrameHeader {
            version: fathommodem_phy::VERSION,
            frame_type: FrameType::ArqData,
            profile,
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
    let receivers: [(&str, MakeReceiver); 6] = [
        ("both profiles", || Receiver::new(Profile::WIDE_2300)),
        ("both profiles, notches off", || {
            let mut rx = Receiver::new(Profile::WIDE_2300);
            rx.set_notch(false);
            rx
        }),
        ("2300 Hz only", || Receiver::single(Profile::WIDE_2300)),
        ("robust only", || Receiver::single(Profile::ROBUST_2300)),
        ("500 Hz", || Receiver::new(Profile::NARROW_500)),
        ("2800 Hz", || Receiver::new(Profile::WIDE_2800)),
    ];
    let cases: [(&str, ProfileId, Modulation, &[f32]); 7] = [
        ("QPSK frames", ProfileId::Wide2300, Modulation::Qpsk, &[]),
        ("64-QAM frames", ProfileId::Wide2300, Modulation::Qam64, &[]),
        (
            "robust BPSK frames",
            ProfileId::Robust2300,
            Modulation::Bpsk,
            &[],
        ),
        (
            "QPSK frames, 4 carriers",
            ProfileId::Wide2300,
            Modulation::Qpsk,
            &[611.0, 1210.0, 1515.0, 2333.0],
        ),
        (
            "500 Hz QPSK frames",
            ProfileId::Narrow500,
            Modulation::Qpsk,
            &[],
        ),
        (
            "500 Hz 64-QAM frames",
            ProfileId::Narrow500,
            Modulation::Qam64,
            &[],
        ),
        (
            "2800 Hz 64-QAM frames",
            ProfileId::Wide2800,
            Modulation::Qam64,
            &[],
        ),
    ];
    for (name, profile, modulation, carriers) in cases {
        let (mut audio, count) = frames_of(profile, modulation, PaprControl::default());
        let mut noise = Noise(7);
        for (t, x) in audio.iter_mut().enumerate() {
            *x += noise.next() * 0.3;
            for &f in carriers {
                *x += 0.3 * (std::f32::consts::TAU * f * (t % 8000) as f32 / 8000.0).sin();
            }
        }
        let audio_s = audio.len() as f64 / 8000.0;
        for (label, make) in receivers {
            let mut rx = make();
            if !rx.receives(profile) || (!carriers.is_empty() && !rx.notch_enabled()) {
                continue;
            }
            let mut found = 0;
            let t = time(|| {
                rx = make();
                let mut out = Vec::new();
                for block in audio.chunks(160) {
                    rx.push(block, &mut out);
                }
                found = out.len();
                black_box(out);
            });
            assert_eq!(found, count, "every frame received");
            report(&format!("receive {name}, {label}"), t, audio_s);
        }
    }
    let mut noise = Noise(11);
    let audio: Vec<f32> = (0..8000 * SECONDS as usize).map(|_| noise.next()).collect();
    let tone: Vec<f32> = audio
        .iter()
        .enumerate()
        .map(|(t, &x)| x + 0.3 * (std::f32::consts::TAU * 1210.0 * t as f32 / 8000.0).sin())
        .collect();
    for (name, input) in [
        ("noise only", &audio),
        ("noise and a steady carrier", &tone),
    ] {
        for (label, make) in receivers {
            let t = time(|| {
                let mut rx = make();
                let mut out = Vec::new();
                for block in input.chunks(160) {
                    rx.push(block, &mut out);
                }
                black_box(out);
            });
            report(&format!("receive {name}, {label}"), t, SECONDS);
        }
    }
}
