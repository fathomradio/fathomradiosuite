//! AX.100 frames against their golden recording and synthetic impairments.
//!
//! Write the golden recording again after a deliberate change with
//! `cargo test -p fathomdigital-modes --test ax100 -- --ignored write`.
//! `-- --ignored --nocapture weak` prints how weak a signal can be.

use std::path::{Path, PathBuf};

use fathomdigital_core::SampleRate;
use fathomdigital_modes::ax100::{Ax100Encoder, Ax100Receiver, Frame, BAUDS};

const TEXT: &[u8] = b"TEST ONLY. NOT FROM A SATELLITE. DE N0CALL FN31";
const RATE: SampleRate = SampleRate::HZ_48K;

/// A frame with some quiet around it.
fn encode(baud: u32, data: &[u8], rate: SampleRate) -> Vec<f32> {
    let mut pcm = vec![0.0; rate.hz() as usize / 5];
    Ax100Encoder { baud }.frame(data, rate, &mut pcm).unwrap();
    pcm.resize(pcm.len() + rate.hz() as usize / 5, 0.0);
    pcm
}

fn hear(pcm: &[f32], rate: SampleRate) -> Vec<Frame> {
    let mut receiver = Ax100Receiver::new();
    let mut frames = Vec::new();
    for block in pcm.chunks(777) {
        receiver.push(block, rate, &mut frames).unwrap();
    }
    frames
}

/// Noise of about this much, from a fixed seed.
fn noise(pcm: &mut [f32], level: f32, seed: u64) {
    let mut x = seed;
    for sample in pcm {
        let mut sum = 0.0;
        for _ in 0..12 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            sum += (x >> 40) as f32 / (1u32 << 24) as f32 - 0.5;
        }
        *sample += level * sum;
    }
}

fn vector() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/ax100.wav")
}

#[test]
#[ignore = "writes the golden recording"]
fn write() {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE.hz(),
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut wav = hound::WavWriter::create(vector(), spec).unwrap();
    for sample in encode(4_800, TEXT, RATE) {
        wav.write_sample((sample * 32_768.0).round() as i16)
            .unwrap();
    }
    wav.finalize().unwrap();
}

#[test]
fn the_golden_recording_is_read_and_still_made() {
    let mut wav = hound::WavReader::open(vector()).unwrap();
    let pcm: Vec<f32> = (wav.samples::<i16>())
        .map(|s| f32::from(s.unwrap()) / 32_768.0)
        .collect();
    let read = hear(&pcm, RATE);
    assert_eq!(read.len(), 1);
    assert_eq!(
        read[0].title(),
        "AX.100 | 4800 baud | 47 bytes | 0 repaired"
    );
    assert!(read[0]
        .text()
        .starts_with("000  54 45 53 54 20 4f 4e 4c  TEST ONL\n008"));
    let again = encode(4_800, TEXT, RATE);
    assert_eq!(again.len(), pcm.len());
    assert!(again.iter().zip(&pcm).all(|(a, b)| (a - b).abs() < 1e-4));
}

#[test]
fn every_speed_length_and_rate_is_read_either_way_up() {
    let long: Vec<u8> = (0..223).map(|n| (n * 7) as u8).collect();
    for baud in BAUDS {
        for (hz, up) in [(22_050, 1.0), (44_100, -0.1), (48_000, 0.3)] {
            for data in [&long[..1], TEXT, &long] {
                let rate = SampleRate::new(hz).unwrap();
                let mut pcm = encode(baud, data, rate);
                // A radio off tune moves the middle.
                pcm.iter_mut().for_each(|x| *x = up * (*x + 0.3));
                let read = hear(&pcm, rate);
                assert_eq!(read.len(), 1, "{baud} {hz} {}", data.len());
                assert_eq!((read[0].baud, &read[0].data[..]), (baud, data));
            }
        }
    }
}

#[test]
fn a_clock_that_is_off_and_noise_are_no_obstacle() {
    let data = [7; 223];
    for (hz, seed) in [(47_990, 3), (48_010, 5)] {
        let sent = SampleRate::new(hz).unwrap();
        let mut pcm = encode(9_600, &data, sent);
        noise(&mut pcm, 0.15, seed);
        let read = hear(&pcm, RATE);
        assert_eq!(read.len(), 1, "{hz}");
        assert_eq!(read[0].data, data);
    }
}

#[test]
fn a_checksum_is_recognised() {
    let mut data = b"\x01\x02\x03\x04".to_vec();
    data.extend(b"123456789");
    data.extend([0xE3, 0x06, 0x92, 0x83]);
    let read = hear(&encode(9_600, &data, RATE), RATE);
    assert_eq!(read[0].checked(), Some(&data[..13]));
    assert!(read[0].title().contains("checksum right"));
}

#[test]
fn noise_and_audio_too_low_are_not_read() {
    let mut pcm = vec![0.0; 48_000 * 30];
    noise(&mut pcm, 0.3, 11);
    assert_eq!(hear(&pcm, RATE), []);
    let low = SampleRate::new(2_000).unwrap();
    assert!(Ax100Receiver::new()
        .push(&[0.0], low, &mut Vec::new())
        .is_err());
}

#[test]
#[ignore = "prints how weak a signal can be"]
fn weak() {
    for baud in BAUDS {
        print!("{baud:5}");
        for level in [0.2, 0.3, 0.4, 0.5, 0.6, 0.8] {
            let read = (1..=20)
                .filter(|&seed| {
                    let mut pcm = encode(baud, &[42; 100], RATE);
                    noise(&mut pcm, level, seed * 97);
                    !hear(&pcm, RATE).is_empty()
                })
                .count();
            print!("  {level}: {read}/20");
        }
        println!();
    }
}
