//! Hell: what is sent comes back as the same picture of letters.

use std::f64::consts::TAU;
use std::path::PathBuf;

use fathomdigital_core::{ModeEncoder, SampleRate};
use fathomdigital_modes::hell::{
    column_count, drawn, Column, HellConfig, HellEncoder, HellKind, HellReceiver, ROWS,
};

const TEXT: &str = "CQ de N0CALL FN31";
const RATE: SampleRate = SampleRate::HZ_12K;

fn at(centre_hz: f64) -> HellConfig {
    HellConfig {
        centre_hz,
        ..HellConfig::default()
    }
}

fn signal(text: &str, centre_hz: f64, rate: SampleRate) -> Vec<f32> {
    let mut pcm = Vec::new();
    HellEncoder::new(at(centre_hz))
        .encode(text, rate, &mut pcm)
        .unwrap();
    pcm
}

fn receive(pcm: &[f32], centre_hz: f64, rate: SampleRate) -> Vec<Column> {
    let mut out = Vec::new();
    let mut receiver = HellReceiver::new(at(centre_hz));
    for block in pcm.chunks(701) {
        receiver.push(block, rate, &mut out).unwrap();
    }
    out
}

/// How alike two pictures are, from -1 to 1, at the best place of the second
/// in the first. The receiver's columns begin anywhere.
fn alike(got: &[Column], sent: &[Column]) -> f64 {
    let (got, sent) = (got.concat(), sent.concat());
    let middle = |s: &[u8]| s.iter().map(|v| f64::from(*v)).sum::<f64>() / s.len() as f64;
    let sent_middle = middle(&sent);
    (0..=got.len().saturating_sub(sent.len()))
        .map(|at| {
            let part = &got[at..at + sent.len()];
            let part_middle = middle(part);
            let (mut both, mut one, mut other) = (0.0, 0.0, 0.0);
            for (a, b) in part.iter().zip(&sent) {
                let (a, b) = (f64::from(*a) - part_middle, f64::from(*b) - sent_middle);
                both += a * b;
                one += a * a;
                other += b * b;
            }
            both / (one * other).sqrt().max(1e-9)
        })
        .fold(-1.0, f64::max)
}

fn noisy(pcm: &[f32], snr_db: f64) -> Vec<f32> {
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut uniform = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    // Against the tone, in 2500 Hz.
    let sigma = (0.32 / 10f64.powf(snr_db / 10.0) * 6_000.0 / 2_500.0).sqrt();
    (pcm.iter())
        .map(|sample| {
            let radius = (-2.0 * (1.0 - uniform()).ln()).sqrt();
            sample + (sigma * radius * (TAU * uniform()).cos()) as f32
        })
        .collect()
}

fn golden() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/hell.wav")
}

#[test]
fn golden_recording_shows_its_letters() {
    let mut wav = hound::WavReader::open(golden()).unwrap();
    let rate = SampleRate::new(wav.spec().sample_rate).unwrap();
    let pcm: Vec<f32> = (wav.samples::<i16>())
        .map(|s| f32::from(s.unwrap()) / 32_768.0)
        .collect();
    let text = std::fs::read_to_string(golden().with_extension("txt")).unwrap();
    assert_eq!(
        text.trim_end(),
        drawn(HellKind::Feld, &receive(&pcm, 1_000.0, rate)).trim_end()
    );
    let again = signal(TEXT, 1_000.0, rate);
    assert_eq!(pcm.len(), again.len());
    assert!(pcm.iter().zip(&again).all(|(a, b)| (a - b).abs() < 1e-3));
}

#[test]
#[ignore = "writes the golden recording"]
fn write() {
    let rate = SampleRate::new(8_000).unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate.hz(),
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let pcm = signal(TEXT, 1_000.0, rate);
    let mut wav = hound::WavWriter::create(golden(), spec).unwrap();
    for sample in &pcm {
        wav.write_sample((sample * 32_767.0).round() as i16)
            .unwrap();
    }
    wav.finalize().unwrap();
    let text = drawn(HellKind::Feld, &receive(&pcm, 1_000.0, rate));
    std::fs::write(golden().with_extension("txt"), text).unwrap();
}

#[test]
fn every_rate_and_place_shows_the_same_letters() {
    let best = receive(&signal(TEXT, 1_000.0, RATE), 1_000.0, RATE);
    assert_eq!(best.len(), column_count(TEXT));
    for (hz, rate) in [
        (8_000, 900.0),
        (12_000, 2_300.0),
        (44_100, 640.0),
        (48_000, 1_500.0),
    ] {
        let (rate, centre) = (SampleRate::new(hz).unwrap(), rate);
        let got = receive(&signal(TEXT, centre, rate), centre, rate);
        assert!(alike(&got, &best) > 0.98, "{hz}: {}", alike(&got, &best));
    }
}

#[test]
fn letters_stay_readable_in_noise_and_beside_the_tone() {
    let pcm = signal(TEXT, 1_000.0, RATE);
    let best = receive(&pcm, 1_000.0, RATE);
    for (snr_db, least) in [(6.0, 0.9), (0.0, 0.7), (-6.0, 0.4)] {
        let got = alike(&receive(&noisy(&pcm, snr_db), 1_000.0, RATE), &best);
        assert!(got > least, "{snr_db} dB: {got}");
    }
    for off in [-40.0, 40.0] {
        let got = alike(&receive(&pcm, 1_000.0 + off, RATE), &best);
        assert!(got > 0.9, "{off} Hz: {got}");
    }
    // Something loud 300 Hz away is left out.
    let mut both = pcm.clone();
    for (n, sample) in both.iter_mut().enumerate() {
        *sample += 0.8 * (TAU * 1_300.0 * n as f64 / 12_000.0).sin() as f32;
    }
    let got = alike(&receive(&both, 1_000.0, RATE), &best);
    assert!(got > 0.9, "{got}");
}

#[test]
fn a_column_may_begin_anywhere_and_a_retune_keeps_it() {
    let pcm = signal(TEXT, 1_000.0, RATE);
    let best = receive(&pcm, 1_000.0, RATE);
    for skip in [100, 333, 500] {
        let got = receive(&pcm[skip..], 1_000.0, RATE);
        assert!(alike(&got, &best[1..best.len() - 1]) > 0.97, "{skip}");
    }
    let mut receiver = HellReceiver::new(at(1_100.0));
    let mut out = Vec::new();
    receiver.push(&pcm[..6_001], RATE, &mut out).unwrap();
    receiver.tune(HellConfig::default());
    receiver.push(&pcm[6_001..], RATE, &mut out).unwrap();
    assert_eq!(out.len(), best.len());
    assert!(alike(&out[12..], &best[12..best.len() - 1]) > 0.97);
    receiver.reset();
    let low = SampleRate::new(2_000).unwrap();
    assert!(receiver.push(&[0.0], low, &mut out).is_err());
}

#[test]
fn silence_and_bad_samples_are_light() {
    let got = receive(&[0.0, f32::NAN, f32::INFINITY].repeat(4_000), 1_000.0, RATE);
    assert!(got.iter().all(|column| *column == [0; ROWS]));
}

#[test]
#[ignore = "prints the letters at several levels"]
fn show() {
    let all = "ABCDEFGHIJKLM NOPQRSTUVWXYZ 0123456789 .,?!/+-=:()'\"@";
    let pcm = signal(all, 1_000.0, RATE);
    for part in receive(&pcm, 1_000.0, RATE).chunks(140) {
        println!("{}", drawn(HellKind::Feld, part));
    }
    for snr in [0.0, -6.0] {
        println!(
            "{snr} dB\n{}",
            drawn(
                HellKind::Feld,
                &receive(&noisy(&signal(TEXT, 1_000.0, RATE), snr), 1_000.0, RATE)
            )
        );
    }
}

const TONES: [HellKind; 2] = [HellKind::Sequential, HellKind::Concurrent];

fn tones(kind: HellKind, text: &str, centre_hz: f64, rate: SampleRate) -> Vec<f32> {
    let mut pcm = Vec::new();
    HellEncoder::new(HellConfig { kind, centre_hz })
        .encode(text, rate, &mut pcm)
        .unwrap();
    pcm
}

fn seen(kind: HellKind, pcm: &[f32], centre_hz: f64, rate: SampleRate) -> Vec<Column> {
    let mut out = Vec::new();
    let mut receiver = HellReceiver::new(HellConfig { kind, centre_hz });
    for block in pcm.chunks(701) {
        receiver.push(block, rate, &mut out).unwrap();
    }
    out
}

fn tones_golden(kind: HellKind) -> PathBuf {
    golden().with_file_name(format!("{}.wav", kind.id()))
}

#[test]
fn golden_recordings_of_the_multi_tone_kinds_show_their_letters() {
    for kind in TONES {
        let mut wav = hound::WavReader::open(tones_golden(kind)).unwrap();
        let rate = SampleRate::new(wav.spec().sample_rate).unwrap();
        let pcm: Vec<f32> = (wav.samples::<i16>())
            .map(|s| f32::from(s.unwrap()) / 32_768.0)
            .collect();
        let text = std::fs::read_to_string(tones_golden(kind).with_extension("txt")).unwrap();
        assert_eq!(text, drawn(kind, &seen(kind, &pcm, 1_000.0, rate)));
        let again = tones(kind, TEXT, 1_000.0, rate);
        assert_eq!(pcm.len(), again.len());
        assert!(pcm.iter().zip(&again).all(|(a, b)| (a - b).abs() < 1e-3));
    }
}

#[test]
#[ignore = "writes the golden recordings"]
fn write_tones() {
    let rate = SampleRate::new(8_000).unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate.hz(),
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    for kind in TONES {
        let pcm = tones(kind, TEXT, 1_000.0, rate);
        let mut wav = hound::WavWriter::create(tones_golden(kind), spec).unwrap();
        for sample in &pcm {
            wav.write_sample((sample * 32_767.0).round() as i16)
                .unwrap();
        }
        wav.finalize().unwrap();
        let text = drawn(kind, &seen(kind, &pcm, 1_000.0, rate));
        std::fs::write(tones_golden(kind).with_extension("txt"), text).unwrap();
    }
}

/// Where most of the power is, from the bottom, in rows.
fn height(columns: &[Column]) -> f64 {
    let (mut sum, mut all) = (0.0, 0.0);
    for (row, shade) in columns.iter().flat_map(|c| c.iter().enumerate()) {
        let power = f64::from(*shade).powi(2);
        sum += row as f64 * power;
        all += power;
    }
    sum / all
}

#[test]
fn multi_tone_letters_stand_upright_at_every_rate_and_place() {
    for kind in TONES {
        let best = seen(kind, &tones(kind, TEXT, 1_000.0, RATE), 1_000.0, RATE);
        for (hz, centre) in [(8_000, 900.0), (44_100, 640.0), (48_000, 1_500.0)] {
            let rate = SampleRate::new(hz).unwrap();
            let got = seen(kind, &tones(kind, TEXT, centre, rate), centre, rate);
            let same = alike(&got, &best[1..best.len() - 1]);
            assert!(same > 0.97, "{kind:?} {hz}: {same}");
        }
        // The bottom row is the lowest tone, and a signal that is higher
        // stands higher, 10 Hz for each row.
        let of =
            |text, centre| height(&seen(kind, &tones(kind, text, centre, RATE), 1_000.0, RATE));
        assert!(
            of("....", 1_000.0) < 10.0 && of("''''", 1_000.0) > 16.0,
            "{kind:?}"
        );
        let higher = of(TEXT, 1_030.0) - height(&best);
        assert!((higher - 3.0).abs() < 0.2, "{kind:?}: {higher}");
        // A click is a vertical line, and the letters stay.
        let mut struck = tones(kind, TEXT, 1_000.0, RATE);
        for sample in struck.iter_mut().step_by(5_000) {
            *sample += 4.0;
        }
        let same = alike(&seen(kind, &struck, 1_000.0, RATE), &best);
        assert!(same > 0.9, "{kind:?}: {same}");
    }
}

#[test]
fn multi_tone_letters_stay_readable_in_noise() {
    for kind in TONES {
        let pcm = tones(kind, TEXT, 1_000.0, RATE);
        let best = seen(kind, &pcm, 1_000.0, RATE);
        // Tones together share the power of the transmitter.
        let levels = match kind {
            HellKind::Sequential => [(6.0, 0.95), (0.0, 0.9), (-6.0, 0.6)],
            _ => [(12.0, 0.9), (6.0, 0.8), (0.0, 0.5)],
        };
        for (snr_db, least) in levels {
            let got = alike(&seen(kind, &noisy(&pcm, snr_db), 1_000.0, RATE), &best);
            assert!(got > least, "{kind:?} {snr_db} dB: {got}");
        }
        let bad = [0.0, f32::NAN, f32::INFINITY].repeat(4_000);
        let got = seen(kind, &bad, 1_000.0, RATE);
        assert!(got.iter().all(|column| *column == [0; ROWS]));
        // Another kind starts over.
        let mut receiver = HellReceiver::new(HellConfig::of(kind));
        let mut out = Vec::new();
        receiver.push(&pcm[..5_000], RATE, &mut out).unwrap();
        receiver.tune(HellConfig::default());
        out.clear();
        receiver.push(&pcm[..12_000], RATE, &mut out).unwrap();
        assert!((17..=18).contains(&out.len()), "{}", out.len());
    }
}
