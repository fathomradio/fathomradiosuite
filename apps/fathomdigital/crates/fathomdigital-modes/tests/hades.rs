//! HADES packets against their golden recording and synthetic impairments.
//!
//! Write the golden recording again after a deliberate change with
//! `cargo test -p fathomdigital-modes --test hades -- --ignored write`.

use std::path::{Path, PathBuf};

use fathomdigital_core::SampleRate;
use fathomdigital_modes::hades::{Frame, HadesEncoder, HadesReceiver, Kind, BAUDS};
use fathomdigital_modes::ssdv;

const TEXT: &str = "TEST ONLY. NOT FROM A SATELLITE. DE N0CALL FN31";
const RATE: SampleRate = SampleRate::HZ_12K;

/// A packet with some quiet around it.
fn encode(baud: u32, data: &[u8], rate: SampleRate) -> Vec<f32> {
    let mut pcm = vec![0.0; rate.hz() as usize / 5];
    HadesEncoder { baud }.frame(data, rate, &mut pcm).unwrap();
    pcm.resize(pcm.len() + rate.hz() as usize / 5, 0.0);
    pcm
}

fn hear(pcm: &[f32], rate: SampleRate) -> Vec<Frame> {
    let mut receiver = HadesReceiver::new();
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
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/hades.wav")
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
    for sample in encode(800, &HadesEncoder::message(TEXT), RATE) {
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
        "HADES-L | message | clock 00:01:00 | 800 baud"
    );
    assert_eq!(read[0].text(), format!("Message 1\n{TEXT}"));
    let again = encode(800, &HadesEncoder::message(TEXT), RATE);
    assert_eq!(again.len(), pcm.len());
    assert!(again.iter().zip(&pcm).all(|(a, b)| (a - b).abs() < 1e-4));
}

/// The oldest kind has no size in front.
#[test]
fn both_kinds_are_read_at_every_speed_and_rate_either_way_up() {
    let old: Vec<u8> = (0..15u8)
        .map(|n| if n == 0 { 0x2C } else { 60 + n })
        .collect();
    let new = HadesEncoder::message(TEXT);
    for baud in BAUDS {
        for (hz, up) in [(12_000, 1.0), (44_100, -0.1), (48_000, 0.3)] {
            for (data, kind) in [(&old, Kind::Temperatures), (&new, Kind::Story)] {
                let rate = SampleRate::new(hz).unwrap();
                let mut pcm = encode(baud, data, rate);
                // A radio off tune moves the middle.
                pcm.iter_mut().for_each(|x| *x = up * (*x + 0.3));
                let read = hear(&pcm, rate);
                assert_eq!(read.len(), 1, "{baud} {hz} {kind:?}");
                assert_eq!((read[0].baud, read[0].kind), (baud, kind));
            }
        }
    }
}

#[test]
fn a_clock_that_is_off_and_noise_are_no_obstacle() {
    for (hz, seed) in [(11_997, 3), (12_003, 5)] {
        let sent = SampleRate::new(hz).unwrap();
        let mut pcm = encode(800, &HadesEncoder::message(TEXT), sent);
        noise(&mut pcm, 0.25, seed);
        let read = hear(&pcm, RATE);
        assert_eq!(read.len(), 1, "{hz}");
        assert!(read[0].text().ends_with(TEXT));
    }
}

#[test]
fn a_part_of_a_picture_is_one() {
    // The packet's beginning lies where other senders have a callsign.
    let mut part = vec![
        0x66, 0xBF, 0x35, 251, 0xA3, 9, 0, 4, 20, 15, 0, 0xFF, 0xFF, 0xFF,
    ];
    part.extend((0..205).map(|n| (n * 7) as u8));
    let sum = !part.iter().fold(!0u32, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            crc >> 1 ^ if crc & 1 == 1 { 0xEDB8_8320 } else { 0 }
        })
    });
    part.extend(sum.to_be_bytes());
    part.resize(255, 0);
    assert_eq!(ssdv::packets(&part).len(), 1);
    let read = hear(&encode(800, &part[4..], RATE), RATE);
    assert_eq!(read.len(), 1);
    let packet = read[0].picture().unwrap();
    assert_eq!(
        (packet.call.as_str(), packet.picture, packet.number),
        ("HADES-SA", 9, 4)
    );
}

#[test]
fn noise_and_audio_too_low_are_not_read() {
    let mut pcm = vec![0.0; RATE.hz() as usize * 120];
    noise(&mut pcm, 0.3, 11);
    assert_eq!(hear(&pcm, RATE), []);
    let low = SampleRate::new(300).unwrap();
    assert!(HadesReceiver::new()
        .push(&[0.0], low, &mut Vec::new())
        .is_err());
}
