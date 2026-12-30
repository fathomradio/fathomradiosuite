// SPDX-License-Identifier: GPL-2.0-or-later

//! Measure the CPU cost of automatic mode detection: every profile's
//! receiver on the same audio.
//!
//! Run with `cargo run --release -p fathommodem-rt --example detect_cost`.
//! The audio is 60 seconds of each profile's QPSK frames with noise at
//! 10 dB, then noise alone, fed in 20 ms blocks as a sound card
//! delivers it. Each line gives the CPU time per thread, per 60 seconds
//! of audio, and the share of one core that real-time operation would
//! use. In threaded mode the 2300 Hz receiver runs on the caller's
//! thread (the pipeline's demodulator thread) and the 500 Hz and 2800 Hz
//! receivers on threads of their own. The caller's line includes handing
//! each block to the other threads and merging their frames.

use std::hint::black_box;
use std::time::{Duration, Instant};

use fathommodem_fec::BlockSize;
use fathommodem_phy::{FrameHeader, FrameType, Modulation, PaprControl, ProfileId, Transmitter};
use fathommodem_rt::cpu::thread_cpu_time;
use fathommodem_rt::detect::ModeDetector;

const SECONDS: f64 = 60.0;
const BLOCK: usize = 160;

/// CPU time of the caller's thread, of each receiver thread by name, and
/// the wall time of one run.
type Timing = (Duration, Vec<(&'static str, Duration)>, Duration);

struct Noise(u64);

impl Noise {
    fn next(&mut self) -> f32 {
        let mut sum = 0.0;
        for _ in 0..4 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            sum += (self.0 >> 40) as f32 / (1u64 << 24) as f32 - 0.5;
        }
        sum
    }
}

/// 60 s of back-to-back frames of `profile` with noise, and the number
/// of frames.
fn frames_of(profile: ProfileId) -> (Vec<f32>, usize) {
    let mut tx = Transmitter::new(profile.profile(), PaprControl::default());
    let mut audio = Vec::new();
    let mut count = 0;
    let mut bit = 1u32;
    while audio.len() < 8000 * SECONDS as usize {
        let header = FrameHeader {
            version: fathommodem_phy::VERSION,
            frame_type: FrameType::ArqData,
            profile,
            modulation: Modulation::Qpsk,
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
    audio.extend(std::iter::repeat_n(0.0, 8000));
    let power = audio.iter().map(|x| x * x).sum::<f32>() / audio.len() as f32;
    // 10 dB in 3000 Hz; the noise below has variance 1/3 and fills 4000 Hz.
    let sigma = (power / 10.0 * 4.0 / 3.0 * 3.0).sqrt();
    let mut noise = Noise(5);
    for x in &mut audio {
        *x += sigma * noise.next();
    }
    (audio, count)
}

fn cpu() -> Duration {
    thread_cpu_time().unwrap_or_default()
}

fn line(name: &str, cpu: Duration, audio_s: f64) -> String {
    let per_minute = cpu.as_secs_f64() * SECONDS / audio_s;
    format!(
        "  {name:<10} {:>8.1} ms per 60 s  {:>6.3} % of one core",
        per_minute * 1e3,
        per_minute / SECONDS * 100.0
    )
}

fn run(label: &str, audio: &[f32], expect: Option<usize>, threaded: bool) {
    let audio_s = audio.len() as f64 / 8000.0;
    // Best of three runs, by the caller thread's CPU time.
    let mut best: Option<Timing> = None;
    for _ in 0..3 {
        let mut detector = ModeDetector::all(true, threaded);
        let start = cpu();
        let wall = Instant::now();
        let mut frames = Vec::new();
        for block in audio.chunks(BLOCK) {
            detector.push(block, &mut frames);
        }
        let caller = cpu().saturating_sub(start);
        let wall = wall.elapsed();
        if let Some(count) = expect {
            assert_eq!(frames.len(), count, "{label}: every frame received");
        }
        black_box(&frames);
        let workers = detector
            .shutdown()
            .into_iter()
            .map(|r| (r.name, r.cpu_or_busy()))
            .collect();
        if best.as_ref().is_none_or(|b| caller < b.0) {
            best = Some((caller, workers, wall));
        }
    }
    let (caller, workers, wall) = best.expect("ran");
    let mode = if threaded { "threaded" } else { "one thread" };
    println!(
        "{label}, {mode} ({:.0}x real time):",
        audio_s / wall.as_secs_f64()
    );
    let name = if threaded { "rx-2300" } else { "all" };
    println!("{}", line(name, caller, audio_s));
    let mut total = caller;
    for (name, t) in &workers {
        println!("{}", line(name, *t, audio_s));
        total += *t;
    }
    if !workers.is_empty() {
        println!("{}", line("total", total, audio_s));
    }
}

fn main() {
    if thread_cpu_time().is_none() {
        eprintln!("this OS does not report per-thread CPU time");
        return;
    }
    let mut noise = Noise(11);
    let quiet: Vec<f32> = (0..8000 * SECONDS as usize)
        .map(|_| 0.2 * noise.next())
        .collect();
    for threaded in [true, false] {
        for id in [
            ProfileId::Wide2300,
            ProfileId::Narrow500,
            ProfileId::Wide2800,
        ] {
            let (audio, count) = frames_of(id);
            let label = format!("{} Hz QPSK frames", id.name());
            run(&label, &audio, Some(count), threaded);
        }
        run("noise only", &quiet, None, threaded);
    }
}
