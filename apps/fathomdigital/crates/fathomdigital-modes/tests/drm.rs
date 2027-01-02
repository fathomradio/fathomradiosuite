//! Digital pictures against their golden recording and synthetic impairments.
//!
//! Write the golden recording again after a deliberate change with
//! `cargo test -p fathomdigital-modes --test drm -- --ignored write`.

use std::path::{Path, PathBuf};

use fathomdigital_core::SampleRate;
use fathomdigital_modes::drm::{
    DrmEvent, DrmReceiver, DrmSend, File, Form, Points, Robustness, Signal,
};

const RATE: SampleRate = SampleRate::HZ_12K;
const NAME: &str = "N0CALL test.txt";
const TEXT: &[u8] = b"TEST ONLY. DE N0CALL FN31. A digital picture is a file, and this is one.";

fn usual() -> DrmSend {
    DrmSend {
        robustness: Robustness::B,
        form: Form {
            wide: false,
            long: true,
            points: Points::Sixteen,
            strong: true,
        },
        call: "N0CALL".into(),
        spare: 0,
    }
}

fn hear(pcm: &[f32], rate: SampleRate) -> Vec<DrmEvent> {
    let mut receiver = DrmReceiver::new();
    let mut events = Vec::new();
    // The end of a signal is known once there is something after it.
    for block in pcm
        .chunks(4_801)
        .chain([&vec![0.0; 5 * rate.hz() as usize][..]])
    {
        receiver.push(block, rate, &mut events).unwrap();
    }
    events
}

fn whole(events: &[DrmEvent]) -> Option<&File> {
    events.iter().find_map(|event| match event {
        DrmEvent::File(file) if file.data.is_some() => Some(file),
        _ => None,
    })
}

fn signals(events: &[DrmEvent]) -> Vec<&Signal> {
    let all = events.iter().filter_map(|event| match event {
        DrmEvent::Signal(signal) => Some(signal),
        _ => None,
    });
    all.collect()
}

struct Dice(u64);

impl Dice {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u32 << 24) as f32 - 0.5
    }

    /// Noise this many dB below the signal in 2,500 Hz.
    fn noise(&mut self, pcm: &mut [f32], rate: SampleRate, snr_db: f32) {
        let power = pcm.iter().map(|s| s * s).sum::<f32>() / pcm.len() as f32;
        let wide = rate.hz() as f32 / 5_000.0;
        let level = (power * wide / 10f32.powf(snr_db / 10.0)).sqrt();
        for sample in pcm {
            *sample += level * (0..12).map(|_| self.next()).sum::<f32>();
        }
    }
}

fn vector() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/hamdrm.wav")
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
    for sample in usual().audio(NAME, TEXT, RATE).unwrap() {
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
    let events = hear(&pcm, RATE);
    let file = whole(&events).unwrap();
    assert_eq!((&file.name[..], file.data.as_deref()), (NAME, Some(TEXT)));
    assert_eq!(file.safe_name(), "N0CALL_test.txt");
    let said = signals(&events);
    let middle = said[said.len() / 2];
    assert_eq!((&middle.call[..], middle.good), ("N0CALL", true));
    assert_eq!(
        (middle.robustness, middle.form),
        (usual().robustness, usual().form)
    );
    assert!((middle.zero_hz - 350.0).abs() < 0.1 && middle.snr_db > 15.0);
    assert_eq!(events.last(), Some(&DrmEvent::Lost));
    let again = usual().audio(NAME, TEXT, RATE).unwrap();
    assert_eq!(again.len(), pcm.len());
    assert!(again.iter().zip(&pcm).all(|(a, b)| (a - b).abs() < 1e-3));
}

#[test]
fn every_form_is_read_at_every_rate() {
    let file: Vec<u8> = (0..1_500u32).map(|n| ((n * n) >> 3) as u8).collect();
    let rates = [8_000, 11_025, 12_000, 44_100, 48_000];
    let mut turn = 0;
    for robustness in Robustness::ALL {
        for points in [Points::Four, Points::Sixteen, Points::SixtyFour] {
            for n in 0..8 {
                let form = Form {
                    wide: n & 1 > 0,
                    long: n & 2 > 0,
                    strong: n & 4 > 0,
                    points,
                };
                let send = DrmSend {
                    robustness,
                    form,
                    ..usual()
                };
                turn += 1;
                let rate = SampleRate::new(rates[turn % 5]).unwrap();
                let pcm = send.audio("a.jpg", &file, rate).unwrap();
                let seconds = pcm.len() as f64 / f64::from(rate.hz());
                let told = send.seconds("a.jpg", file.len()).unwrap();
                assert!((seconds - told).abs() < 0.01, "{seconds} {told}");
                let events = hear(&pcm, rate);
                let read = whole(&events).and_then(|f| f.data.as_deref());
                assert_eq!(read, Some(&file[..]), "{robustness:?} {form:?} {rate:?}");
            }
        }
    }
}

/// A clock that is off, an echo that fades, and noise, all at once.
#[test]
fn a_poor_path_is_no_obstacle() {
    for (seed, robustness) in (5..).zip(Robustness::ALL) {
        let send = DrmSend {
            robustness,
            ..usual()
        };
        let file: Vec<u8> = (0..1_500u32).map(|n| ((n * n) >> 3) as u8).collect();
        let sent = send
            .audio("a.jpg", &file, SampleRate::new(11_999).unwrap())
            .unwrap();
        let echo = 24;
        let mut pcm: Vec<f32> = vec![0.0; 3_000];
        pcm.extend((0..sent.len()).map(|n| {
            let fade = (n as f32 * 0.4 * std::f32::consts::TAU / 12_000.0).cos();
            sent[n]
                + if n < echo {
                    0.0
                } else {
                    0.7 * fade * sent[n - echo]
                }
        }));
        Dice(seed).noise(&mut pcm, RATE, 15.0);
        let events = hear(&pcm, RATE);
        let read = whole(&events).and_then(|f| f.data.as_deref());
        assert_eq!(read, Some(&file[..]), "{robustness:?}");
    }
}

#[test]
fn parts_to_spare_take_the_place_of_lost_ones() {
    let file: Vec<u8> = (0..3_000u32).map(|n| ((n * n) >> 3) as u8).collect();
    for spare in [0, 2] {
        let send = DrmSend { spare, ..usual() };
        let mut pcm = send.audio("a.jpg", &file, RATE).unwrap();
        // Two seconds are gone, where parts come that are sent only once.
        let from = pcm.len() * 2 / 3;
        pcm[from..from + 2 * RATE.hz() as usize].fill(0.0);
        let events = hear(&pcm, RATE);
        let read = whole(&events);
        assert_eq!(read.is_some(), spare > 0);
        if let Some(read) = read {
            assert_eq!(read.name, "a.jpg");
            assert!(read.data.as_deref().unwrap().starts_with(&file));
        }
    }
}

#[test]
fn noise_and_steady_tones_are_no_signal() {
    let mut pcm: Vec<f32> = (0..60 * 12_000)
        .map(|n| 0.2 * (n as f32 * 0.7).sin() + 0.2 * (n as f32 * 0.9).sin())
        .collect();
    Dice(3).noise(&mut pcm, RATE, 0.0);
    assert!(hear(&pcm, RATE).is_empty());
    assert!(hear(&[f32::NAN; 30_000], RATE).is_empty());
}

#[test]
fn what_cannot_be_sent_says_why() {
    let why = |send: DrmSend, name: &str, file: &[u8]| {
        send.audio(name, file, RATE).unwrap_err().to_string()
    };
    let nobody = DrmSend {
        call: " ".into(),
        ..usual()
    };
    assert!(why(nobody, "a.jpg", b"a").contains("callsign"));
    assert!(why(usual(), "a.jpg", b"").contains("empty"));
    let spare = DrmSend {
        spare: 1,
        ..usual()
    };
    assert!(why(spare, "a", b"a").contains("ending"));
    assert!(DrmReceiver::new()
        .push(&[0.0], SampleRate::new(6_000).unwrap(), &mut Vec::new())
        .is_err());
}

#[test]
fn names_from_the_air_are_made_safe() {
    let named = |name: &str| {
        let file = File {
            id: 1,
            name: name.into(),
            parts: 1,
            of: Some(1),
            missing: vec![],
            data: None,
        };
        file.safe_name()
    };
    for (name, safe) in [
        ("../../a b.JPG", "_.._a_b.JPG"),
        ("run.exe", "run.exe.bin"),
        ("", "file.bin"),
        (".png", "png.bin"),
        ("C:\\a.png", "C__a.png"),
    ] {
        assert_eq!(named(name), safe);
    }
}
