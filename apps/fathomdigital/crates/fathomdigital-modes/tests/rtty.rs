//! RTTY against its golden recordings and against synthetic impairments.
//!
//! Rebuild the recordings with
//! `cargo test -p fathomdigital-modes --test rtty -- --ignored`.

use std::path::PathBuf;

use fathomdigital_core::{ModeDecoder, ModeEncoder, SampleRate};
use fathomdigital_modes::rtty::{RttyConfig, RttyDecoder, RttyEncoder, RttySpeed};

const TEXT: &str = "CQ CQ DE N0CALL N0CALL FN31 K";
const RATE: SampleRate = SampleRate::HZ_8K;

fn vector(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/vectors")
        .join(name)
}

fn encode(config: RttyConfig, text: &str, rate: SampleRate) -> Vec<f32> {
    let mut pcm = Vec::new();
    RttyEncoder::new(config)
        .encode(text, rate, &mut pcm)
        .unwrap();
    pcm
}

fn decode(config: RttyConfig, pcm: &[f32], rate: SampleRate) -> String {
    let mut decoder = RttyDecoder::new(config);
    let mut out = Vec::new();
    for block in pcm.chunks(777) {
        decoder.push_samples(block, rate, &mut out).unwrap();
    }
    out.iter().map(|event| event.text.as_str()).collect()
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
fn with_noise(pcm: &[f32], rate: SampleRate, snr_db: f64, seed: u64) -> Vec<f32> {
    let in_band = 0.125 / 10f64.powf(snr_db / 10.0);
    let sigma = (in_band * f64::from(rate.hz()) / 2.0 / 2500.0).sqrt();
    let mut noise = Noise(seed);
    pcm.iter()
        .map(|sample| sample + (sigma * noise.next()) as f32)
        .collect()
}

/// Edits that turn `a` into `b`.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut diagonal = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let next = (diagonal + usize::from(x != *y))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            diagonal = std::mem::replace(&mut row[j + 1], next);
        }
    }
    row[b.len()]
}

const GOLDEN: [(RttySpeed, &str); 3] = [
    (RttySpeed::Baud45, "rtty-45"),
    (RttySpeed::Baud50, "rtty-50"),
    (RttySpeed::Baud75, "rtty-75"),
];

#[test]
fn golden_recordings_decode_and_still_match_the_encoder() {
    for (speed, name) in GOLDEN {
        let config = RttyConfig::new(speed);
        let mut reader = hound::WavReader::open(vector(&format!("{name}.wav"))).unwrap();
        assert_eq!(reader.spec().sample_rate, RATE.hz());
        let stored: Vec<i16> = reader.samples().map(Result::unwrap).collect();
        let text = std::fs::read_to_string(vector(&format!("{name}.txt"))).unwrap();
        let text = text.trim_end();

        let pcm: Vec<f32> = stored.iter().map(|s| f32::from(*s) / 32767.0).collect();
        assert_eq!(decode(config, &pcm, RATE), text);

        let made = encode(config, text, RATE);
        assert_eq!(made.len(), stored.len());
        for (new, old) in made.iter().zip(&stored) {
            // One step of slack for the last bit of a platform's sine.
            assert!((new * 32767.0 - f32::from(*old)).abs() <= 1.5);
        }
    }
}

#[test]
#[ignore = "writes the golden recordings"]
fn write_golden_recordings() {
    std::fs::create_dir_all(vector("")).unwrap();
    for (speed, name) in GOLDEN {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: RATE.hz(),
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(vector(&format!("{name}.wav")), spec).unwrap();
        for sample in encode(RttyConfig::new(speed), TEXT, RATE) {
            writer
                .write_sample((sample * 32767.0).round() as i16)
                .unwrap();
        }
        writer.finalize().unwrap();
        std::fs::write(vector(&format!("{name}.txt")), format!("{TEXT}\n")).unwrap();
    }
}

#[test]
fn shifts_tones_sidebands_and_rates_are_parameters() {
    let text = "RST 599 599 = N0CALL/P (FN31)\nBK";
    for speed in RttySpeed::ALL {
        for (shift_hz, centre_hz) in [
            (170.0, 2210.0),
            (200.0, 1000.0),
            (425.0, 1500.0),
            (850.0, 1700.0),
        ] {
            for (reverse, rate) in [(false, 8_000), (true, 11_025), (false, 48_000)] {
                let config = RttyConfig {
                    shift_hz,
                    centre_hz,
                    reverse,
                    ..RttyConfig::new(speed)
                };
                let rate = SampleRate::new(rate).unwrap();
                let pcm = encode(config, text, rate);
                assert_eq!(decode(config, &pcm, rate), text, "{config:?} at {rate:?}");
            }
        }
    }
}

#[test]
fn a_signal_in_noise_is_read() {
    let config = RttyConfig::new(RttySpeed::Baud45);
    let text = [TEXT; 6].join(" ");
    let pcm = encode(config, &text, RATE);
    let errors: usize = (1..=4)
        .map(|seed| {
            distance(
                &text,
                &decode(config, &with_noise(&pcm, RATE, -4.0, seed), RATE),
            )
        })
        .sum();
    let rate = errors as f64 / (4 * text.len()) as f64;
    assert!(rate < 0.02, "{rate:.3} of characters wrong at -4 dB");
}

#[test]
fn noise_and_silence_print_almost_nothing() {
    let config = RttyConfig::new(RttySpeed::Baud45);
    let minutes = 10;
    let quiet = vec![0.0; RATE.hz() as usize * 60 * minutes];
    assert_eq!(decode(config, &quiet[..RATE.hz() as usize * 60], RATE), "");
    let printed = decode(config, &with_noise(&quiet, RATE, 0.0, 9), RATE);
    assert!(
        printed.len() < minutes,
        "{} characters: {printed}",
        printed.len()
    );
}

#[test]
fn mistuning_a_faded_tone_and_a_wrong_clock_are_tolerated() {
    let config = RttyConfig::new(RttySpeed::Baud45);
    let pcm = with_noise(&encode(config, TEXT, RATE), RATE, 6.0, 3);
    for off in [-15.0, 15.0] {
        let tuned = RttyConfig {
            centre_hz: config.centre_hz + off,
            ..config
        };
        assert_eq!(decode(tuned, &pcm, RATE), TEXT, "{off} Hz off");
    }

    // The receiver's clock is 1 % off, far more than any sound card.
    for hz in [7_920, 8_080] {
        assert_eq!(
            decode(config, &pcm, SampleRate::new(hz).unwrap()),
            TEXT,
            "{hz} Hz clock"
        );
    }

    // Each tone in turn 14 dB down, as selective fading leaves it. A gentle
    // slope across the two tones does it: the sum of a sample and a delayed one.
    let clean = encode(config, TEXT, RATE);
    let (mark, space) = config.tones();
    for null in [mark, space] {
        let turn = std::f64::consts::TAU * null / f64::from(RATE.hz());
        let faded: Vec<f32> = (0..clean.len())
            .map(|n| {
                let at = |back: usize| n.checked_sub(back).map_or(0.0, |i| f64::from(clean[i]));
                let notch = at(0) - 2.0 * turn.cos() * at(1) + at(2);
                (notch * 4.0 + 0.2 * at(1)) as f32
            })
            .collect();
        assert_eq!(decode(config, &faded, RATE), TEXT, "{null} Hz faded");
    }
}

#[test]
fn bad_input_is_refused_or_ignored() {
    let config = RttyConfig::new(RttySpeed::Baud45);
    let mut pcm = vec![1.0];
    let mut encoder = RttyEncoder::new(config);
    assert!(encoder.encode("50%", RATE, &mut pcm).is_err());
    let low = SampleRate::new(4_000).unwrap();
    assert!(encoder.encode("CQ", low, &mut pcm).is_err());
    for (shift_hz, centre_hz) in [
        (20.0, 2210.0),
        (f64::NAN, 2210.0),
        (170.0, f64::NAN),
        (850.0, 300.0),
    ] {
        let bad = RttyConfig {
            shift_hz,
            centre_hz,
            ..config
        };
        assert!(RttyEncoder::new(bad).encode("CQ", RATE, &mut pcm).is_err());
        assert!(RttyDecoder::new(bad)
            .push_samples(&[0.0], RATE, &mut Vec::new())
            .is_err());
    }
    assert_eq!(pcm, vec![1.0]);

    // A damaged sample does not deafen the decoder.
    let mut pcm = vec![f32::NAN, f32::INFINITY];
    pcm.extend(encode(config, TEXT, RATE));
    assert_eq!(decode(config, &pcm, RATE), TEXT);
}
