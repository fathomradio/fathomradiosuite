// SPDX-License-Identifier: GPL-2.0-or-later

//! Measure the CPU cost of the DSP blocks.
//!
//! Run with `cargo run --release -p fathommodem-dsp --example dsp_cost`.
//! FFT lines print the time per transform. Streaming lines print the
//! time to process 60 seconds of audio and the share of one CPU core
//! that real-time operation would use.

use std::f64::consts::TAU;
use std::hint::black_box;
use std::time::{Duration, Instant};

use fathommodem_dsp::fir::{bandpass, lowpass};
use fathommodem_dsp::window::kaiser_beta;
use fathommodem_dsp::{Complex32, Fft, Fir, Nco, RealFft, Resampler, Window};

const SECONDS: usize = 60;

fn time<F: FnMut()>(mut f: F) -> Duration {
    // Warm up, then take the best of three runs.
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

fn report_stream(name: &str, elapsed: Duration) {
    let share = elapsed.as_secs_f64() / SECONDS as f64 * 100.0;
    println!(
        "{name:<40} {:>9.1} ms per {SECONDS} s  {share:>7.3} % of one core",
        elapsed.as_secs_f64() * 1e3
    );
}

fn audio(rate: usize) -> Vec<f32> {
    (0..SECONDS * rate)
        .map(|n| (TAU * 1500.0 * n as f64 / rate as f64).cos() as f32)
        .collect()
}

fn ffts() {
    for n in [256usize, 512, 1024, 2048, 4096] {
        let fft = Fft::new(n).unwrap();
        let mut buf: Vec<Complex32> = (0..n)
            .map(|i| Complex32::from_angle(i as f32 * 0.1))
            .collect();
        let reps = 4_000_000 / n;
        let t = time(|| {
            for _ in 0..reps {
                fft.forward(black_box(&mut buf));
            }
        });
        let per = t.as_secs_f64() / reps as f64 * 1e6;
        println!("complex FFT {n:>5} points                  {per:>9.2} us per transform");
    }
    for n in [1024usize, 2048, 4096] {
        let fft = RealFft::new(n).unwrap();
        let input: Vec<f32> = (0..n).map(|i| (i as f32 * 0.1).sin()).collect();
        let mut spectrum = vec![Complex32::ZERO; fft.spectrum_len()];
        let reps = 4_000_000 / n;
        let t = time(|| {
            for _ in 0..reps {
                fft.forward(black_box(&input), &mut spectrum);
            }
        });
        let per = t.as_secs_f64() / reps as f64 * 1e6;
        println!("real FFT    {n:>5} points                  {per:>9.2} us per transform");
    }
}

fn streams() {
    let a48 = audio(48000);
    let a12 = audio(12000);
    let a441 = audio(44100);

    let mut taps = vec![0.0f32; 255];
    bandpass(
        200.0 / 12000.0,
        3000.0 / 12000.0,
        Window::Kaiser {
            beta: kaiser_beta(70.0),
        },
        &mut taps,
    )
    .unwrap();
    let mut fir = Fir::<f32>::new(&taps).unwrap();
    let mut out = vec![0.0f32; a12.len()];
    report_stream(
        "real FIR, 255 taps at 12 kHz",
        time(|| fir.process(black_box(&a12), &mut out)),
    );

    let mut taps = vec![0.0f32; 63];
    lowpass(0.125, Window::Hamming, &mut taps).unwrap();
    let mut cfir = Fir::<Complex32>::new(&taps).unwrap();
    let c12: Vec<Complex32> = a12.iter().map(|&x| Complex32::new(x, -x)).collect();
    let mut cout = vec![Complex32::ZERO; c12.len()];
    report_stream(
        "complex FIR, 63 taps at 12 kHz",
        time(|| cfir.process(black_box(&c12), &mut cout)),
    );

    let mut nco = Nco::new(-1500.0, 12000.0).unwrap();
    report_stream(
        "NCO real-to-complex mix at 12 kHz",
        time(|| nco.mix_real(black_box(&a12), &mut cout)),
    );

    for (name, fin, fout, input) in [
        ("resample 48000 -> 12000", 48000, 12000, &a48),
        ("resample 12000 -> 48000", 12000, 48000, &a12),
        ("resample 44100 -> 12000", 44100, 12000, &a441),
        ("resample 12000 -> 44100", 12000, 44100, &a12),
    ] {
        let mut r = Resampler::<f32>::new(fin, fout).unwrap();
        let mut out = vec![0.0f32; r.max_output_len(input.len())];
        report_stream(
            name,
            time(|| {
                r.process(black_box(input), &mut out);
            }),
        );
    }
}

fn main() {
    ffts();
    streams();
}
