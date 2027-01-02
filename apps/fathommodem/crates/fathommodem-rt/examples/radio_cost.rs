// SPDX-License-Identifier: GPL-2.0-or-later

//! CPU cost of the radio's audio path.
//!
//! Run with `cargo run --release -p fathommodem-rt --example radio_cost`.
//!
//! First the sample rate conversions alone, as a fraction of real time:
//! card rate to the modem's 8000 Hz for receiving, and back for
//! sending. Then a live run: one radio plays frames back to back for
//! `SECONDS` into a fake audio cable, another receives them through the
//! full receive chain (capture, conversion, OFDM receiver, hand-off).
//! The report gives each thread's CPU time as a share of one core. No
//! radio is keyed: push-to-talk is a fake.

use std::time::{Duration, Instant};

use fathommodem_audio::fake::{cable, Recorder, Silence};
use fathommodem_dsp::Resampler;
use fathommodem_fec::{BlockSize, Rate};
use fathommodem_phy::{
    FrameHeader, Modulation, PaprControl, Profile, ProfileId, Transmitter, AUDIO_RATE,
};
use fathommodem_rig::ptt::{FakePtt, PttSwitch};
use fathommodem_rt::radio::{RadioConfig, RadioIo};

const SECONDS: u64 = 20;

fn convert(from: u32, to: u32, seconds: usize) -> f64 {
    let mut r = Resampler::<f32>::new(from, to).unwrap();
    let block = from as usize / 50;
    let input: Vec<f32> = (0..block).map(|i| (i as f32 * 0.37).sin() * 0.25).collect();
    let mut out = vec![0.0; r.max_output_len(block)];
    let start = Instant::now();
    for _ in 0..seconds * 50 {
        let mut rest = input.as_slice();
        while !rest.is_empty() {
            let (used, _) = r.process(rest, &mut out);
            rest = &rest[used..];
        }
    }
    start.elapsed().as_secs_f64() / seconds as f64
}

fn frames(seconds: f64) -> Vec<f32> {
    let mut tx = Transmitter::new(Profile::WIDE_2300, PaprControl::default());
    let mut audio = Vec::new();
    let mut seq = 0u8;
    while (audio.len() as f64) < seconds * f64::from(AUDIO_RATE) {
        let header = FrameHeader {
            version: fathommodem_phy::VERSION,
            frame_type: fathommodem_phy::FrameType::ArqData,
            profile: ProfileId::Wide2300,
            modulation: Modulation::Qpsk,
            rate: Some(Rate::R1_2),
            block_size: BlockSize::Long,
            blocks: 4,
            sequence: seq,
            redundancy: 0,
        };
        let bits: Vec<bool> = (0..header.payload_bits()).map(|i| i % 3 == 0).collect();
        tx.modulate(&header, &bits, &mut audio).unwrap();
        seq = seq.wrapping_add(1);
    }
    audio
}

fn main() {
    println!("rate conversion, share of one core (lower is better):");
    for (from, to) in [
        (48_000, 8000),
        (8000, 48_000),
        (44_100, 8000),
        (8000, 44_100),
    ] {
        println!(
            "  {from:>5} -> {to:>5} Hz: {:.4} %",
            convert(from, to, 60) * 100.0
        );
    }

    let rate = 48_000;
    let (out, input) = cable(rate, Duration::from_millis(60), 1);
    let ptt = PttSwitch::new(Box::new(FakePtt::new()), Duration::from_secs(SECONDS + 10)).unwrap();
    let mut config = RadioConfig::new(Box::new(Silence::new(rate, 2)), Box::new(out), ptt);
    config.ptt_lead = Duration::from_millis(10);
    let sender = RadioIo::start(config).unwrap();
    let ptt = PttSwitch::new(Box::new(FakePtt::new()), Duration::from_secs(5)).unwrap();
    let receiver = RadioIo::start(RadioConfig::new(
        Box::new(input),
        Box::new(Recorder::new(rate)),
        ptt,
    ))
    .unwrap();
    sender.transmit(frames(SECONDS as f64)).unwrap();
    let start = Instant::now();
    let mut heard = 0;
    while start.elapsed() < Duration::from_secs(SECONDS + 2) {
        while let Some(over) = receiver.try_heard() {
            heard += over.frames.len();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let tx = sender.stop();
    let rx = receiver.stop();
    let wall = rx.rx.wall.as_secs_f64();
    println!("\nlive receive, {wall:.1} s of audio at {rate} Hz, {heard} frames heard:");
    for t in &rx.rx.threads {
        let cpu = t.cpu_or_busy().as_secs_f64();
        let stages: Vec<&str> = t.stages.iter().map(|s| s.name).collect();
        println!(
            "  {:<10} {:>6.2} % of a core  ({})",
            t.name,
            cpu / wall * 100.0,
            stages.join(", ")
        );
    }
    println!(
        "  overruns: {} ({} blocks held, longest {} ms); nothing is ever dropped",
        rx.rx.overruns.episodes,
        rx.rx.overruns.held,
        rx.rx.overruns.max_delay.as_millis()
    );
    if let Some(cpu) = tx.tx_cpu {
        println!(
            "transmit thread: {:.2} % of a core over the run (conversion and playback of {SECONDS} s)",
            cpu.as_secs_f64() / tx.rx.wall.as_secs_f64() * 100.0
        );
    }
}
