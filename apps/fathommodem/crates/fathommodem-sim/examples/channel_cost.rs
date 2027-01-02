// SPDX-License-Identifier: GPL-2.0-or-later

//! Measure the CPU cost of each channel configuration.
//!
//! Run with `cargo run --release -p fathommodem-sim --example channel_cost`.
//! Prints the time to simulate 60 seconds of audio and the resulting
//! speed as a multiple of real time, at 8000 and 48000 Hz.

use std::f64::consts::TAU;
use std::hint::black_box;
use std::time::Instant;

use fathommodem_sim::{Channel, ChannelConfig, Interferer, Keying, Profile};

const SECONDS: usize = 60;

fn configs(sample_rate: u32) -> Vec<(&'static str, ChannelConfig)> {
    let noisy = ChannelConfig {
        snr_db: Some(10.0),
        ..ChannelConfig::clean(sample_rate)
    };
    let poor = ChannelConfig {
        fading: Some(Profile::Poor.params()),
        ..noisy.clone()
    };
    let shifted = ChannelConfig {
        offset_hz: 20.0,
        drift_hz_per_s: 0.1,
        ..poor.clone()
    };
    let everything = ChannelConfig {
        interferers: vec![
            Interferer {
                freq_hz: 1200.0,
                level_db: -10.0,
                keying: Keying::Steady,
            },
            Interferer {
                freq_hz: 2100.0,
                level_db: -6.0,
                keying: Keying::Random { element_s: 0.06 },
            },
        ],
        ..shifted.clone()
    };
    vec![
        ("awgn", noisy),
        ("poor fading + awgn", poor),
        ("poor + offset/drift + awgn", shifted),
        ("poor + offset/drift + 2 qrm + awgn", everything.clone()),
        (
            "everything + 80 ppm sample clock",
            ChannelConfig {
                clock_ppm: 80.0,
                ..everything
            },
        ),
    ]
}

fn main() {
    for sample_rate in [8000, 48000] {
        let fs = f64::from(sample_rate);
        let input: Vec<f64> = (0..SECONDS * sample_rate as usize)
            .map(|n| (TAU * 1500.0 * n as f64 / fs).cos())
            .collect();
        for (name, config) in configs(sample_rate) {
            let mut channel = Channel::new(&config, 0.5, 1).expect("channel");
            let start = Instant::now();
            let output = channel.run(black_box(&input));
            let elapsed = start.elapsed().as_secs_f64();
            black_box(output);
            println!(
                "{sample_rate:>6} Hz  {name:<36} {:>7.1} ms per {SECONDS} s  {:>7.0}x real time",
                elapsed * 1000.0,
                SECONDS as f64 / elapsed
            );
        }
    }
}
