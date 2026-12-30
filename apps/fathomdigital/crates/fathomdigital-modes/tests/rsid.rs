//! Mode identifiers in simulated trouble.

use std::f64::consts::TAU;

use fathomdigital_core::{ModeEncoder, SampleRate};
use fathomdigital_modes::rsid::{number_of, signal, Heard, Receiver, LENGTH_S, LIST};
use fathomdigital_modes::tones::TonesEncoder;
use fathomdigital_modes::tones_config;

const RATE: SampleRate = SampleRate::HZ_8K;

fn read(pcm: &[f32], rate: SampleRate) -> Vec<Heard> {
    let mut receiver = Receiver::new();
    let mut out = Vec::new();
    for (n, block) in pcm.chunks(777).enumerate() {
        let from = out.len();
        receiver.push(block, rate, &mut out).unwrap();
        // From the end of the block to the start of the audio.
        for heard in &mut out[from..] {
            heard.ago = n * 777 + block.len() - heard.ago;
        }
    }
    out
}

struct Noise(u64);

impl Noise {
    fn flat(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn next(&mut self) -> f64 {
        let radius = (-2.0 * (1.0 - self.flat()).ln()).sqrt();
        radius * (TAU * self.flat()).cos()
    }
}

/// A signal of height 1 after a second, in noise for `snr_db` in 2500 Hz.
fn in_noise(pcm: &[f32], rate: SampleRate, snr_db: f64, noise: &mut Noise) -> Vec<f32> {
    let hz = f64::from(rate.hz());
    let sigma = (0.5 / 10f64.powf(snr_db / 10.0) * hz / 2.0 / 2_500.0).sqrt();
    let second = rate.hz() as usize;
    (0..pcm.len() + 2 * second)
        .map(|n| {
            let own = n
                .checked_sub(second)
                .and_then(|n| pcm.get(n))
                .unwrap_or(&0.0);
            (0.1 * (f64::from(*own) + sigma * noise.next())) as f32
        })
        .collect()
}

#[test]
fn every_number_is_read_where_it_is() {
    let mut noise = Noise(77);
    for (n, one) in LIST.iter().enumerate() {
        let centre_hz = 300.0 + 24.7 * n as f64;
        let reversed = n % 2 == 1;
        let pcm = signal(one.number, centre_hz, reversed, RATE);
        let found = read(&in_noise(&pcm, RATE, -8.0, &mut noise), RATE);
        if centre_hz > 3_700.0 {
            // Its edge may lie past what is looked at.
            continue;
        }
        assert_eq!(found.len(), 1, "{one:?} {found:?}");
        let Some(heard) = found.first() else { continue };
        assert_eq!((heard.named, heard.reversed), (*one, reversed));
        assert!(
            (heard.centre_hz - centre_hz).abs() < 2.0,
            "{centre_hz} {heard:?}"
        );
        let end = (1.0 + LENGTH_S) * f64::from(RATE.hz());
        assert!((heard.ago as f64 - end).abs() < 200.0, "{heard:?}");
    }
}

#[test]
fn every_rate_will_do() {
    for hz in [8_000, 11_025, 12_000, 44_100, 48_000] {
        let rate = SampleRate::new(hz).unwrap();
        let pcm = signal(69, 1_234.0, false, rate);
        let found = read(&in_noise(&pcm, rate, -10.0, &mut Noise(5)), rate);
        assert_eq!(found.len(), 1, "{hz}");
        assert_eq!(found[0].named.mode, Some("olivia-8-250"));
        assert!((found[0].centre_hz - 1_234.0).abs() < 3.0);
    }
}

#[test]
fn one_after_another_and_side_by_side_are_told_apart() {
    let (a, b) = (
        signal(1, 900.0, false, RATE),
        signal(57, 2_000.0, false, RATE),
    );
    let after = [a.clone(), vec![0.0; 800], b.clone()].concat();
    let numbers = |pcm: &[f32]| -> Vec<u16> {
        let found = read(&in_noise(pcm, RATE, 0.0, &mut Noise(9)), RATE);
        found.iter().map(|heard| heard.named.number).collect()
    };
    assert_eq!(numbers(&after), [1, 57]);
    let beside: Vec<f32> = a.iter().zip(&b).map(|(a, b)| a + b).collect();
    let mut both = numbers(&beside);
    both.sort_unstable();
    assert_eq!(both, [1, 57]);
}

#[test]
fn text_is_no_identifier() {
    let text = "CQ CQ de N0CALL N0CALL FN31 pse k ".repeat(6);
    for id in [
        "mfsk16",
        "mfsk8",
        "dominoex-11",
        "thor-11",
        "thor-22",
        "olivia-8-250",
        "olivia-32-1000",
        "mt63-500-short",
    ] {
        let mut pcm = Vec::new();
        TonesEncoder::new(tones_config(id).unwrap())
            .encode(&text, RATE, &mut pcm)
            .unwrap();
        assert_eq!(read(&pcm, RATE), [], "{id}");
        assert!(number_of(id).is_some());
    }
}

#[test]
fn noise_and_silence_are_none() {
    let quiet = vec![0.0; 8_000 * 300];
    assert_eq!(read(&in_noise(&quiet, RATE, 0.0, &mut Noise(3)), RATE), []);
    assert_eq!(read(&quiet, RATE), []);
    let tone: Vec<f32> = (0..80_000)
        .map(|n| (TAU * 1_000.0 * f64::from(n) / 8_000.0).sin() as f32)
        .collect();
    assert_eq!(read(&tone, RATE), []);
}

#[test]
#[ignore = "prints how weak one may be, and what noise reads as in some hours"]
fn measure() {
    let mut noise = Noise(12_345);
    for snr in [-12.0, -14.0, -15.0, -16.0, -17.0, -18.0, -19.0, -20.0] {
        let read = (0..100)
            .filter(|n| {
                let one = LIST[n % LIST.len()];
                let pcm = signal(one.number, 700.0 + 20.3 * *n as f64, false, RATE);
                let found = read(&in_noise(&pcm, RATE, snr, &mut noise), RATE);
                found.iter().any(|heard| heard.named == one)
            })
            .count();
        println!("{snr} dB: {read} of 100");
    }
    let wrong: Vec<Heard> = std::thread::scope(|scope| {
        let hours: Vec<_> = (1..=4)
            .map(|seed| {
                scope.spawn(move || {
                    let mut noise = Noise(seed * 991);
                    let mut receiver = Receiver::new();
                    let mut out = Vec::new();
                    for _ in 0..1_800 {
                        let second: Vec<f32> = (0..8_000).map(|_| noise.next() as f32).collect();
                        receiver.push(&second, RATE, &mut out).unwrap();
                    }
                    out
                })
            })
            .collect();
        hours.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    println!("2 hours of noise: {wrong:?}");
}
