//! Finding DominoEX, THOR and MFSK signals without knowing the mode or the
//! place.

use std::f64::consts::TAU;

use fathomdigital_core::{ModeEncoder, SampleRate};
use fathomdigital_modes::open_encoder;
use fathomdigital_modes::psk::{PskConfig, PskEncoder, PskSpeed};
use fathomdigital_modes::rtty::{RttyConfig, RttyEncoder, RttySpeed};
use fathomdigital_modes::rtty_find::Found;
use fathomdigital_modes::tones::{Tones, TonesConfig, TonesEncoder, TonesFinder, TonesSignal};

const TEXT: &str = "CQ CQ de N0CALL N0CALL FN31 pse k";
const RATE: SampleRate = SampleRate::HZ_12K;

fn long(times: usize) -> String {
    vec![TEXT; times].join(" ")
}

fn signal(id: &str, centre_hz: f64, text: &str, rate: SampleRate) -> Vec<f32> {
    let mode = Tones::ALL.into_iter().find(|mode| mode.id == id).unwrap();
    let mut config = TonesConfig::new(mode);
    config.centre_hz = centre_hz;
    let mut pcm = Vec::new();
    TonesEncoder::new(config)
        .encode(text, rate, &mut pcm)
        .unwrap();
    pcm
}

/// Gaussian noise from a fixed seed, unit variance.
struct Noise(u64);

impl Noise {
    fn uniform(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn next(&mut self) -> f64 {
        let radius = (-2.0 * (1.0 - self.uniform()).ln()).sqrt();
        radius * (TAU * self.uniform()).cos()
    }
}

/// The signals together, each at its level against noise in 2500 Hz.
fn mix(signals: &[(&[f32], f64)], rate: SampleRate, seed: u64) -> Vec<f32> {
    let length = signals.iter().map(|s| s.0.len()).max().unwrap();
    let sigma = 0.05;
    let in_band = sigma * sigma * 2500.0 / (f64::from(rate.hz()) / 2.0);
    let mut noise = Noise(seed);
    let mut out: Vec<f32> = (0..length + 3 * rate.hz() as usize)
        .map(|_| (sigma * noise.next()) as f32)
        .collect();
    for (pcm, snr_db) in signals {
        let level = (in_band * 10f64.powf(snr_db / 10.0) / 0.125).sqrt() as f32;
        for (out, sample) in out[rate.hz() as usize..].iter_mut().zip(*pcm) {
            *out += level * sample;
        }
    }
    out
}

#[derive(Debug, Default)]
struct Read {
    /// By id: every place and mode it was given, and the text.
    signals: Vec<(u32, Vec<TonesSignal>, String)>,
    lost: usize,
}

fn read(finder: &mut TonesFinder, pcm: &[f32], rate: SampleRate) -> Read {
    let mut out = Vec::new();
    for block in pcm.chunks(1_000) {
        finder.push(block, rate, &mut out).unwrap();
    }
    let mut read = Read::default();
    for found in out {
        match found {
            Found::Signal { id, config } => match read.signals.iter_mut().find(|s| s.0 == id) {
                Some(signal) => signal.1.push(config),
                None => read.signals.push((id, vec![config], String::new())),
            },
            Found::Text { id, text } => {
                let signal = read.signals.iter_mut().find(|s| s.0 == id).unwrap();
                signal.2.push_str(&text);
            }
            Found::Lost { .. } => read.lost += 1,
        }
    }
    read
}

/// Olivia, Contestia, MT63 and MFSK64 are only read at a chosen place.
fn looked_for() -> impl Iterator<Item = Tones> {
    (Tones::ALL.into_iter()).filter(|mode| {
        !["olivia", "contestia", "mt63", "mfsk64"]
            .iter()
            .any(|name| mode.id.starts_with(name))
    })
}

#[test]
fn each_mode_is_named_and_read_wherever_it_is() {
    for (n, mode) in looked_for().enumerate() {
        let centre_hz = 640.0 + 137.0 * (n % 16) as f64;
        let text = long(if mode.baud < 6.0 { 1 } else { 2 });
        let pcm = signal(mode.id, centre_hz, &text, RATE);
        let read = read(
            &mut TonesFinder::default(),
            &mix(&[(&pcm, -4.0)], RATE, 7),
            RATE,
        );
        assert_eq!(read.signals.len(), 1, "{}: {:?}", mode.id, read.signals);
        let (_, places, heard) = &read.signals[0];
        assert!(places.iter().all(|place| place.mode == mode), "{}", mode.id);
        assert!(
            (places[0].centre_hz - centre_hz).abs() < 6.0,
            "{}: {places:?}",
            mode.id
        );
        assert!(heard.contains(&text[3..]), "{}: {heard}", mode.id);
    }
}

#[test]
fn several_signals_are_read_side_by_side() {
    let all = [
        ("dominoex-11", 500.0, 3.0),
        ("thor-16", 1_000.0, -5.0),
        ("mfsk16", 1_450.0, 6.0),
        ("mfsk16", 1_850.0, -6.0),
        ("dominoex-8", 2_350.0, 0.0),
    ];
    let pcm = all.map(|(id, hz, snr)| (signal(id, hz, &long(4), RATE), snr));
    let parts: Vec<(&[f32], f64)> = pcm.iter().map(|(p, snr)| (&p[..], *snr)).collect();
    let read = read(&mut TonesFinder::default(), &mix(&parts, RATE, 3), RATE);
    for (id, hz, _) in all {
        let found: Vec<_> = (read.signals.iter())
            .filter(|s| (s.1[0].centre_hz - hz).abs() < 8.0 && s.1[0].mode.id == id)
            .collect();
        assert_eq!(found.len(), 1, "{id}: {:?}", read.signals);
        assert!(found[0].2.contains(&long(2)), "{id}: {}", found[0].2);
    }
    assert_eq!(read.signals.len(), all.len(), "{:?}", read.signals);
}

#[test]
fn a_signal_that_ends_is_dropped_and_a_reset_drops_the_rest() {
    let pcm = signal("dominoex-16", 1_200.0, &long(2), RATE);
    let mut audio = mix(&[(&pcm, 0.0)], RATE, 5);
    let quiet = mix(&[(&vec![0.0; 12_000 * 20], 0.0)], RATE, 9);
    audio.extend(&quiet);
    let mut finder = TonesFinder::default();
    let first = read(&mut finder, &audio, RATE);
    assert_eq!((first.signals.len(), first.lost), (1, 1), "{first:?}");
    let again = read(&mut finder, &mix(&[(&pcm, 0.0)], RATE, 6), RATE);
    assert_eq!((again.signals.len(), again.lost), (1, 0));
    assert!(again.signals[0].0 > first.signals[0].0);
    let mut out = Vec::new();
    finder.reset(&mut out);
    assert!(matches!(out[..], [Found::Lost { .. }]));
}

#[test]
fn lower_sideband_and_other_rates_read() {
    let rate = SampleRate::HZ_48K;
    let mode = Tones::ALL
        .into_iter()
        .find(|mode| mode.id == "mfsk16")
        .unwrap();
    let mut config = TonesConfig::new(mode);
    config.reverse = true;
    let mut pcm = Vec::new();
    TonesEncoder::new(config)
        .encode(&long(2), rate, &mut pcm)
        .unwrap();
    let audio = mix(&[(&pcm, 0.0)], rate, 5);
    let read = read(&mut TonesFinder::new(true), &audio, rate);
    assert_eq!(read.signals.len(), 1, "{read:?}");
    assert!(read.signals[0].2.contains(TEXT));
    let mut out = Vec::new();
    let low = SampleRate::new(4_000).unwrap();
    assert!(TonesFinder::default().push(&[0.0], low, &mut out).is_err());
}

#[test]
fn noise_and_other_signals_are_not_shown() {
    let mut others: Vec<(String, Vec<f32>)> = Vec::new();
    for (name, speed, hz) in [
        ("psk31", 0, 900.0),
        ("psk63", 1, 1_700.0),
        ("psk125", 2, 1_300.0),
    ] {
        let mut config = PskConfig::new(PskSpeed::ALL[speed], false);
        config.centre_hz = hz;
        let mut pcm = Vec::new();
        PskEncoder::new(config)
            .encode(&long(6), RATE, &mut pcm)
            .unwrap();
        others.push((name.into(), pcm));
    }
    for (speed, hz) in [(RttySpeed::Baud45, 1_100.0), (RttySpeed::Baud75, 2_000.0)] {
        let mut config = RttyConfig::new(speed);
        config.centre_hz = hz;
        let mut pcm = Vec::new();
        RttyEncoder::new(config)
            .encode(&long(6), RATE, &mut pcm)
            .unwrap();
        others.push((speed.id().into(), pcm));
    }
    for (id, text) in [
        ("ft8", "CQ N0CALL FN31"),
        ("ale-2g", "TEST"),
        ("sitor-b", "TEST ONLY TEST ONLY TEST ONLY"),
        ("packet-300", "N0CALL>APRS:>Test signal, not on the air"),
    ] {
        let mut pcm = Vec::new();
        if open_encoder(id)
            .unwrap()
            .encode(text, RATE, &mut pcm)
            .is_ok()
        {
            others.push((id.into(), pcm));
        }
    }
    others.push(("noise".into(), vec![0.0; 12_000 * 180]));
    for (name, pcm) in others {
        let audio = mix(&[(&pcm, 15.0)], RATE, 11);
        let read = read(&mut TonesFinder::default(), &audio, RATE);
        assert!(read.signals.is_empty(), "{name}: {:?}", read.signals);
    }
}

#[test]
#[ignore = "prints how weak a signal can be"]
fn weak() {
    for mode in looked_for().filter(|mode| mode.baud > 5.0) {
        print!("{:12}", mode.id);
        for snr in [-6.0, -8.0, -10.0, -12.0, -14.0, -16.0] {
            let (mut found, mut wrong) = (0, 0);
            for seed in 1..=3 {
                let pcm = signal(
                    mode.id,
                    1_410.0 + 23.0 * seed as f64,
                    &long(1 + usize::from(mode.baud > 6.0)),
                    RATE,
                );
                let audio = mix(&[(&pcm, snr)], RATE, seed * 31);
                let read = read(&mut TonesFinder::default(), &audio, RATE);
                let right = read.signals.iter().any(|s| s.1[0].mode == mode);
                found += usize::from(right);
                wrong += read.signals.len() - usize::from(right);
            }
            print!(" {snr}: {found}/3 +{wrong}");
        }
        println!();
    }
}

#[test]
#[ignore = "prints signals shown that are not there"]
fn wrong() {
    for mode in looked_for() {
        let mut shown = Vec::new();
        for (n, snr) in [30.0, 10.0, 3.0, -3.0, -7.0, -12.0].into_iter().enumerate() {
            let hz = 1_111.0 + 171.0 * n as f64;
            let pcm = signal(mode.id, hz, &long(3), RATE);
            let audio = mix(&[(&pcm, snr)], RATE, 1_000 + n as u64);
            let read = read(&mut TonesFinder::default(), &audio, RATE);
            let mut right = 0;
            for (_, places, text) in read.signals {
                if places[0].mode == mode && (places[0].centre_hz - hz).abs() < 9.0 {
                    right += 1;
                } else {
                    let place = places[0];
                    shown.push(format!(
                        "{snr}: {} {:.0} {text:?}",
                        place.mode.id, place.centre_hz
                    ));
                }
            }
            if right != 1 {
                shown.push(format!("{snr}: right {right} times"));
            }
        }
        println!("{:12} {shown:?}", mode.id);
    }
    let noise = mix(&[(&vec![0.0; 12_000 * 1_200], 0.0)], RATE, 4_242);
    println!(
        "noise {:?}",
        read(&mut TonesFinder::default(), &noise, RATE).signals
    );
}
