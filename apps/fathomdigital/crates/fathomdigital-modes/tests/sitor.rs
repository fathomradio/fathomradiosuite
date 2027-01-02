//! SITOR-B against its golden recording and against synthetic impairments.
//!
//! Rebuild the recording with
//! `cargo test -p fathomdigital-modes --test sitor -- --ignored`.

use std::path::PathBuf;

use fathomdigital_core::SampleRate;
use fathomdigital_modes::open_encoder;
use fathomdigital_modes::sitor::{Heard, SitorConfig, SitorReceiver, LOST};

const RATE: SampleRate = SampleRate::HZ_8K;
const TEXT: &str = "ZCZC XA07\nTEST MESSAGE. LIGHT BUOY 4 UNLIT IN 41-30.5N 072-10.0W.\nNO REAL WARNING.\nNNNN\n\n";

fn vector(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/vectors")
        .join(name)
}

fn encode(text: &str, rate: SampleRate) -> Vec<f32> {
    let mut pcm = Vec::new();
    open_encoder("sitor-b")
        .unwrap()
        .encode(text, rate, &mut pcm)
        .unwrap();
    pcm
}

fn hear(config: SitorConfig, pcm: &[f32], rate: SampleRate) -> Vec<Heard> {
    let mut receiver = SitorReceiver::new(config);
    let mut out = Vec::new();
    for block in pcm.chunks(777) {
        receiver.push(block, rate, &mut out).unwrap();
    }
    out
}

fn text(heard: &[Heard]) -> String {
    let char = |heard: &Heard| match heard {
        Heard::Character(ch) => Some(*ch),
        _ => None,
    };
    heard.iter().filter_map(char).collect()
}

fn decode(pcm: &[f32]) -> String {
    text(&hear(SitorConfig::default(), pcm, RATE))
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
        radius * (std::f64::consts::TAU * self.uniform()).cos()
    }
}

/// Add white noise for `snr_db` in 2500 Hz. The signal's peak is 0.5.
fn with_noise(pcm: &[f32], snr_db: f64, seed: u64) -> Vec<f32> {
    let in_band = 0.125 / 10f64.powf(snr_db / 10.0);
    let sigma = (in_band * f64::from(RATE.hz()) / 2.0 / 2500.0).sqrt();
    let mut noise = Noise(seed);
    pcm.iter()
        .map(|sample| sample + (sigma * noise.next()) as f32)
        .collect()
}

#[test]
fn the_golden_recording_decodes_and_still_matches_the_encoder() {
    let mut reader = hound::WavReader::open(vector("sitor-b.wav")).unwrap();
    let stored: Vec<i16> = reader.samples().map(Result::unwrap).collect();
    let pcm: Vec<f32> = stored.iter().map(|s| f32::from(*s) / 32767.0).collect();
    let written = std::fs::read_to_string(vector("sitor-b.txt")).unwrap();
    assert_eq!(decode(&pcm), written);
    let made = encode(&written, RATE);
    assert_eq!(made.len(), stored.len());
    for (new, old) in made.iter().zip(&stored) {
        assert!((new * 32767.0 - f32::from(*old)).abs() <= 1.5);
    }
}

#[test]
#[ignore = "writes the golden recording"]
fn write_golden_recording() {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE.hz(),
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(vector("sitor-b.wav"), spec).unwrap();
    for sample in encode(TEXT, RATE) {
        writer
            .write_sample((sample * 32767.0).round() as i16)
            .unwrap();
    }
    writer.finalize().unwrap();
    std::fs::write(vector("sitor-b.txt"), TEXT).unwrap();
}

#[test]
fn rates_clocks_mistuning_and_sidebands() {
    for hz in [8_000, 11_025, 12_000, 48_000] {
        let rate = SampleRate::new(hz).unwrap();
        let heard = hear(SitorConfig::default(), &encode(TEXT, rate), rate);
        assert_eq!(text(&heard), TEXT, "{hz}");
        assert_eq!(heard.first(), Some(&Heard::Pause));
        assert_eq!(heard.last(), Some(&Heard::End));
    }
    let pcm = with_noise(&encode(TEXT, RATE), 3.0, 5);
    for off in [-20.0, 20.0] {
        let config = SitorConfig {
            centre_hz: 1_700.0 + off,
            ..SitorConfig::default()
        };
        assert_eq!(text(&hear(config, &pcm, RATE)), TEXT, "{off} Hz off");
        // On the other sideband nothing is printed as if it were right.
        let swapped = SitorConfig {
            reverse: true,
            ..config
        };
        let read = text(&hear(swapped, &pcm, RATE));
        assert!(!read.contains("ZCZC"), "{read}");
    }
    // The sender's clock is 0.1 % off.
    for hz in [7_992, 8_008] {
        let config = SitorConfig {
            centre_hz: 1_700.0 * f64::from(hz) / 8_000.0,
            ..SitorConfig::default()
        };
        let rate = SampleRate::new(hz).unwrap();
        assert_eq!(text(&hear(config, &encode(TEXT, RATE), rate)), TEXT);
    }
}

#[test]
fn a_station_tuned_in_late_is_read_without_phasing() {
    let long =
        "TEST GALE FORECAST SEA AREA ONE SOUTHWEST 7 TO 8 DECREASING 5 LATER RAIN GOOD\n".repeat(3);
    let pcm = encode(&long, RATE);
    // 3.21 s into the text, in the middle of a bit.
    let from = 72 * 14 * 80 + 25_680;
    let read = decode(&pcm[from..]);
    assert!(long.ends_with(&read), "{read}");
    assert!(read.len() + 32 > long.len(), "{read}");
}

#[test]
fn a_short_fade_loses_nothing_and_a_long_one_says_so() {
    let start = 72 * 14 * 80 + 40_000;
    let mut pcm = encode(TEXT, RATE);
    // 0.25 s, less than the time between the copies.
    pcm[start..start + 2_000].fill(0.0);
    assert_eq!(decode(&with_noise(&pcm, 10.0, 1)), TEXT);
    pcm[start..start + 8_000].fill(0.0);
    let read = decode(&with_noise(&pcm, 10.0, 1));
    assert!(read.contains(LOST) && read.contains("NNNN"), "{read}");
}

#[test]
fn weak_signals() {
    let (mut lost, mut wrong, mut all) = (0, 0, 0);
    for seed in 1..=6 {
        let read = decode(&with_noise(&encode(TEXT, RATE), -4.0, seed));
        assert_eq!(read.len(), TEXT.len(), "{read}");
        for (a, b) in read.chars().zip(TEXT.chars()) {
            all += 1;
            lost += usize::from(a == LOST);
            wrong += usize::from(a != LOST && a != b);
        }
    }
    println!("{lost} lost and {wrong} wrong of {all}");
    assert!(
        lost * 100 <= all * 3 && wrong * 100 <= all,
        "{lost} {wrong} {all}"
    );
}

#[test]
fn noise_silence_and_a_carrier_print_almost_nothing() {
    let quiet = vec![0.0; RATE.hz() as usize * 600];
    assert_eq!(decode(&quiet[..480_000]), "");
    let read = decode(&with_noise(&quiet, 0.0, 9));
    assert!(read.len() < 40, "{read}");
    let carrier: Vec<f32> = (0..480_000)
        .map(|n| 0.3 * (std::f32::consts::TAU * 0.223_125 * (n % 8_000) as f32).sin())
        .collect();
    assert_eq!(decode(&with_noise(&carrier, 10.0, 2)), "");
}

#[test]
#[ignore = "prints how well weak signals are read"]
fn report() {
    let started = std::time::Instant::now();
    let mut seconds = 0.0;
    for snr in [-2.0, -4.0, -5.0, -6.0, -7.0, -8.0, -9.0] {
        let (mut lost, mut wrong, mut all, mut missed) = (0, 0, 0, 0);
        for seed in 1..=30 {
            let pcm = with_noise(&encode(TEXT, RATE), snr, seed);
            seconds += pcm.len() as f64 / 8_000.0;
            let read = decode(&pcm);
            if read.len() != TEXT.len() {
                missed += 1;
                continue;
            }
            for (a, b) in read.chars().zip(TEXT.chars()) {
                all += 1;
                lost += usize::from(a == LOST);
                wrong += usize::from(a != LOST && a != b);
            }
        }
        println!(
            "{snr} dB | {all} characters | {lost} lost | {wrong} wrong | {missed} of 30 not whole"
        );
    }
    println!(
        "{seconds:.0} s of audio in {:.1} s",
        started.elapsed().as_secs_f64()
    );
}

#[test]
fn messages_from_audio() {
    use fathomdigital_modes::navtex::{NavtexReceiver, State};
    let read = |pcm: &[f32]| {
        let mut receiver = NavtexReceiver::new(SitorConfig::default());
        let mut out = Vec::new();
        for block in pcm.chunks(800) {
            receiver.push(block, RATE, 0, &mut out).unwrap();
        }
        receiver.finish(0, &mut out);
        out
    };
    let mut pcm = encode(TEXT, RATE);
    pcm.extend(encode(TEXT, RATE));
    let all = read(&with_noise(&pcm, 3.0, 4));
    let over: Vec<_> = all.iter().filter(|m| m.state != State::Receiving).collect();
    assert_eq!(over.len(), 2);
    assert_eq!(over[0].heading.unwrap().to_string(), "XA07");
    assert_eq!((over[0].state, over[0].repeat), (State::Complete, false));
    assert!(over[1].repeat);
    assert!(all.len() > 4, "lines come out as they are read");

    // Five seconds away in the middle: one message, with a mark in it.
    let start = 72 * 14 * 80 + 24_000;
    pcm.truncate(pcm.len() / 2);
    pcm[start..start + 40_000].fill(0.0);
    let all = read(&with_noise(&pcm, 10.0, 4));
    let last = all.last().unwrap();
    assert_eq!(last.state, State::Complete);
    assert!(last.lost > 0 && last.text.contains(LOST), "{last:?}");
}
