//! Measure the noise blanker and noise reducer on synthetic signals, with
//! their CPU cost on this computer. Run with `--release`.

use std::time::Instant;

use fathomsdr_core::{Demod, Iq, NoiseBlanker, NoiseReducer, ReceiverConfig, VirtualReceiver};

const RATE: f64 = 192_000.0;
const SECONDS: f64 = 12.0;
const TAU: f64 = std::f64::consts::TAU;

type Source = fn(f64) -> Iq;

struct Rng(u64);

impl Rng {
    fn uniform(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    }

    fn gauss(&mut self) -> f64 {
        (-2.0 * self.uniform().ln()).sqrt() * (TAU * self.uniform()).cos()
    }
}

/// SNR in dB of `got` as a scaled copy of `clean` plus everything else.
fn snr(got: &[f32], clean: &[f32]) -> f64 {
    let dot =
        |a: &[f32], b: &[f32]| -> f64 { a.iter().zip(b).map(|(x, y)| f64::from(x * y)).sum() };
    let signal = dot(got, clean).powi(2) / dot(clean, clean);
    10.0 * (signal / (dot(got, got) - signal)).log10()
}

/// Voice-like: a gliding harmonic series in syllables, as USB.
fn voice(t: f64) -> Iq {
    let syllable = (TAU * 1.7 * t).sin().max(0.0).sqrt() * (TAU * 0.23 * t).cos().abs();
    let phase = TAU * (140.0 * t + 6.0 * (TAU * 0.4 * t).sin());
    (3..18).fold([0.0; 2], |s, k| {
        let level = syllable / (1.0 + (f64::from(k) - 5.0).abs() / 3.0);
        let p = phase * f64::from(k);
        [
            s[0] + (level * p.cos()) as f32,
            s[1] + (level * p.sin()) as f32,
        ]
    })
}

/// 20 WPM dots and dashes with 5 ms edges, on the dial.
fn morse(t: f64) -> Iq {
    const KEY: &[u8] = b"1110101110001010111000111011101110001110100000";
    let units = t / 0.06;
    let at = |u: f64| f64::from(KEY[u as usize % KEY.len()] == b'1');
    let edge = (units.fract() * 0.06 / 0.005).min(1.0);
    let before = if units < 1.0 { 0.0 } else { at(units - 1.0) };
    [(before + (at(units) - before) * edge) as f32, 0.0]
}

fn receive(config: ReceiverConfig, samples: &[Iq]) -> (Vec<f32>, f64) {
    let mut rx = VirtualReceiver::new(config, 7_100_000.0, RATE).expect("valid");
    let mut audio = Vec::new();
    rx.process(samples, &mut audio);
    (audio, rx.audio_rate())
}

fn main() {
    let len = (RATE * SECONDS) as usize;
    let usb = ReceiverConfig {
        dial_hz: 7_100_000.0,
        bandwidth_hz: 2_700.0,
        demod: Demod::Usb,
        audio_rate_hz: 8_000.0,
    };
    let cw = ReceiverConfig {
        bandwidth_hz: 500.0,
        demod: Demod::Cw { pitch_hz: 600.0 },
        ..usb
    };
    println!("SNR of the audio after the receiver, dB");
    println!("signal | noise in passband | impulses/s | off | blanker | reducer | both");
    let modes: [(&str, ReceiverConfig, Source); 2] = [("voice", usb, voice), ("cw", cw, morse)];
    for (name, config, make) in modes {
        let clean_iq: Vec<Iq> = (0..len).map(|n| make(n as f64 / RATE)).collect();
        let power = clean_iq
            .iter()
            .map(|s| f64::from(s[0] * s[0] + s[1] * s[1]))
            .sum::<f64>()
            / len as f64;
        let (clean, audio_rate) = receive(config, &clean_iq);
        for wanted_db in [50.0, 20.0, 10.0, 3.0] {
            let density = power / 10f64.powf(wanted_db / 10.0) / config.bandwidth_hz;
            let sigma = (density * RATE / 2.0).sqrt();
            for rate in [0.0, 100.0] {
                let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
                let mut iq = clean_iq.clone();
                for s in &mut iq {
                    s[0] += (sigma * rng.gauss()) as f32;
                    s[1] += (sigma * rng.gauss()) as f32;
                }
                // Each impulse lasts 25 us, 40 dB above the noise.
                for _ in 0..(rate * SECONDS) as usize {
                    let at = (rng.uniform() * (len - 5) as f64) as usize;
                    let phase = TAU * rng.uniform();
                    for s in &mut iq[at..at + 5] {
                        s[0] += (100.0 * sigma * phase.cos()) as f32;
                        s[1] += (100.0 * sigma * phase.sin()) as f32;
                    }
                }
                let mut quiet = iq.clone();
                let mut blanker = NoiseBlanker::new(RATE);
                blanker.process(&mut quiet);
                quiet.drain(..blanker.delay());
                let reduce = |audio: &[f32]| {
                    let mut out = Vec::new();
                    NoiseReducer::new(audio_rate, 12.0).process(audio, &mut out);
                    out
                };
                // Compare after the first 2 s, once the noise is learned.
                let score = |audio: &[f32]| {
                    let from = (2.0 * audio_rate) as usize;
                    let to = audio.len().min(clean.len());
                    snr(&audio[from..to], &clean[from..to])
                };
                let off = receive(config, &iq).0;
                let blanked = receive(config, &quiet).0;
                println!(
                    "{name} | {wanted_db:.0} | {rate:.0} | {:.1} | {:.1} | {:.1} | {:.1}",
                    score(&off),
                    score(&blanked),
                    score(&reduce(&off)),
                    score(&reduce(&blanked))
                );
            }
        }
    }

    println!("\nCPU, % of one core at real time");
    let mut rng = Rng(7);
    for rate in [192_000.0, 2_400_000.0] {
        let mut iq: Vec<Iq> = (0..(2.0 * rate) as usize)
            .map(|_| [rng.gauss() as f32, rng.gauss() as f32])
            .collect();
        let start = Instant::now();
        NoiseBlanker::new(rate).process(&mut iq);
        println!(
            "blanker, {rate:.0} samples/s | {:.2}",
            start.elapsed().as_secs_f64() * 50.0
        );
    }
    for rate in [8_000.0, 48_000.0] {
        let audio: Vec<f32> = (0..(20.0 * rate) as usize)
            .map(|_| rng.gauss() as f32)
            .collect();
        let mut out = Vec::new();
        let start = Instant::now();
        NoiseReducer::new(rate, 12.0).process(&audio, &mut out);
        println!(
            "reducer, {rate:.0} Hz audio | {:.3}",
            start.elapsed().as_secs_f64() * 5.0
        );
    }
}
