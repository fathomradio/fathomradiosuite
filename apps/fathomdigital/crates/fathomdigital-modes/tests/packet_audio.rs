//! Packet audio against its golden recordings and synthetic impairments.
//!
//! Rebuild the recordings with
//! `cargo test -p fathomdigital-modes --test packet_audio -- --ignored`.

use std::f64::consts::TAU;
use std::path::PathBuf;

use fathomdigital_core::{ModeDecoder, ModeEncoder, SampleRate};
use fathomdigital_modes::packet::audio::{PacketDecoder, PacketEncoder, PacketSpeed};

const GOLDEN: [(PacketSpeed, &str); 2] = [
    (PacketSpeed::Hf300, "N0CALL>APZ001:>FN31\n"),
    (
        PacketSpeed::Vhf1200,
        "N0CALL-9>APZ001,WIDE1-1:!4130.00N/07300.00W>mobile in FN31\n\
         N0CALL-1>APZ001::N0CALL-9 :???? stuffed bits ????{12\n",
    ),
];
const RATE: SampleRate = SampleRate::HZ_12K;
const BEACON: &str = "N0CALL-9>APZ001,WIDE1-1,WIDE2-1:!4130.00N/07300.00W>mobile in FN31\n";

fn vector(speed: PacketSpeed, kind: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/vectors")
        .join(format!("{}.{kind}", speed.id()))
}

fn encode(speed: PacketSpeed, text: &str, rate: SampleRate) -> Vec<f32> {
    let mut pcm = Vec::new();
    PacketEncoder::new(speed)
        .encode(text, rate, &mut pcm)
        .unwrap();
    pcm
}

fn decode(speed: PacketSpeed, pcm: &[f32], rate: SampleRate) -> String {
    let mut decoder = PacketDecoder::new(speed);
    let mut out = Vec::new();
    for block in pcm.chunks(777) {
        decoder.push_samples(block, rate, &mut out).unwrap();
    }
    out.iter().map(|event| event.text.as_str()).collect()
}

/// Add white noise for `snr_db` in 2500 Hz. The signal's peak is 0.5.
fn add_noise(pcm: &mut [f32], rate: SampleRate, snr_db: f64, mut seed: u64) {
    let in_band = 0.125 / 10f64.powf(snr_db / 10.0);
    let sigma = (in_band * f64::from(rate.hz()) / 2.0 / 2500.0).sqrt();
    let mut uniform = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    for sample in pcm {
        let radius = (-2.0 * (1.0 - uniform()).ln()).sqrt();
        *sample += (sigma * radius * (TAU * uniform()).cos()) as f32;
    }
}

/// `count` beacons with silence between them.
fn beacons(speed: PacketSpeed, count: usize, rate: SampleRate) -> Vec<f32> {
    let mut pcm = vec![0.0; 1234];
    for _ in 0..count {
        pcm.extend(encode(speed, BEACON, rate));
        pcm.extend([0.0; 1777]);
    }
    pcm
}

#[test]
fn golden_recordings_decode_and_still_match_the_encoder() {
    for (speed, text) in GOLDEN {
        let mut reader = hound::WavReader::open(vector(speed, "wav")).unwrap();
        assert_eq!(reader.spec().sample_rate, RATE.hz());
        let stored: Vec<i16> = reader.samples().map(Result::unwrap).collect();
        assert_eq!(std::fs::read_to_string(vector(speed, "txt")).unwrap(), text);
        let pcm: Vec<f32> = stored.iter().map(|s| f32::from(*s) / 32767.0).collect();
        assert_eq!(decode(speed, &pcm, RATE), text);

        let made = encode(speed, text, RATE);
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
    for (speed, text) in GOLDEN {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: RATE.hz(),
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(vector(speed, "wav"), spec).unwrap();
        for sample in encode(speed, text, RATE) {
            writer
                .write_sample((sample * 32767.0).round() as i16)
                .unwrap();
        }
        writer.finalize().unwrap();
        std::fs::write(vector(speed, "txt"), text).unwrap();
    }
}

#[test]
fn common_sample_rates_and_a_wrong_clock_are_read() {
    for speed in PacketSpeed::ALL {
        for hz in [8_000, 11_025, 12_000, 44_100, 48_000] {
            let rate = SampleRate::new(hz).unwrap();
            let pcm = beacons(speed, 2, rate);
            assert_eq!(
                decode(speed, &pcm, rate),
                BEACON.repeat(2),
                "{speed:?} {hz}"
            );
            // The receiver's clock is half a percent off.
            for off in [hz - hz / 200, hz + hz / 200] {
                let off = SampleRate::new(off).unwrap();
                assert_eq!(
                    decode(speed, &pcm, off),
                    BEACON.repeat(2),
                    "{speed:?} {off:?}"
                );
            }
        }
    }
}

#[test]
fn an_unequal_pair_of_tones_is_read() {
    let speed = PacketSpeed::Vhf1200;
    let pcm = beacons(speed, 1, SampleRate::HZ_48K);
    // First-order filters like those in FM equipment, one each way.
    let turn = (-TAU * 300.0 / 48_000.0).exp() as f32;
    let (mut low, mut last) = (0.0, 0.0);
    let (mut falling, mut rising) = (Vec::new(), Vec::new());
    for &sample in &pcm {
        low = low * turn + sample * (1.0 - turn);
        falling.push(low);
        rising.push(sample - last);
        last = sample;
    }
    for shaped in [falling, rising] {
        assert_eq!(decode(speed, &shaped, SampleRate::HZ_48K), BEACON);
    }
}

/// Move every frequency by `off` hertz, as a mistuned SSB receiver does.
fn retune(pcm: &[f32], off: f64) -> Vec<f32> {
    // A windowed Hilbert filter gives the quarter-cycle-late copy.
    let half = 50_i64;
    let taps: Vec<f64> = (-half..=half)
        .map(|n| {
            let window = 0.5 + 0.5 * (TAU * n as f64 / (2 * half + 2) as f64).cos();
            if n % 2 == 0 {
                0.0
            } else {
                window * 4.0 / (TAU * n as f64)
            }
        })
        .collect();
    let at = |n: i64| usize::try_from(n).ok().and_then(|n| pcm.get(n)).copied();
    (0..pcm.len() as i64)
        .map(|n| {
            let late: f64 = (-half..=half)
                .zip(&taps)
                .map(|(k, tap)| tap * f64::from(at(n - k).unwrap_or(0.0)))
                .sum();
            let turn = TAU * off * n as f64 / f64::from(RATE.hz());
            (f64::from(at(n).unwrap_or(0.0)) * turn.cos() - late * turn.sin()) as f32
        })
        .collect()
}

#[test]
fn hf_packet_is_read_off_tune() {
    let speed = PacketSpeed::Hf300;
    let pcm = beacons(speed, 1, RATE);
    for off in [-100.0, -65.0, -20.0, 0.0, 30.0, 70.0, 100.0] {
        assert_eq!(decode(speed, &retune(&pcm, off), RATE), BEACON, "{off} Hz");
    }
}

#[test]
fn noisy_packets_are_read_and_noise_is_not() {
    for (speed, snr_db, least) in [
        (PacketSpeed::Hf300, 5.0, 18),
        (PacketSpeed::Vhf1200, 11.0, 18),
    ] {
        let mut pcm = beacons(speed, 20, RATE);
        add_noise(&mut pcm, RATE, snr_db, 7);
        let read = decode(speed, &pcm, RATE);
        assert!(read.lines().all(|line| line == BEACON.trim_end()), "{read}");
        let count = read.lines().count();
        assert!(count >= least, "{speed:?}: {count} of 20");
        let mut noise = vec![0.0; RATE.hz() as usize * 300];
        add_noise(&mut noise, RATE, 0.0, 9);
        assert_eq!(decode(speed, &noise, RATE), "");
    }
}

#[test]
fn bad_input_is_refused_or_ignored() {
    let mut pcm = vec![1.0];
    for text in ["", "no colon", "N0CALL:x", "TOOLONGCALL>APZ001:x"] {
        let mut encoder = PacketEncoder::new(PacketSpeed::Vhf1200);
        assert!(encoder.encode(text, RATE, &mut pcm).is_err(), "{text}");
    }
    assert_eq!(pcm, [1.0]);
    let mut decoder = PacketDecoder::new(PacketSpeed::Vhf1200);
    let mut out = Vec::new();
    let low = SampleRate::new(5_000).unwrap();
    assert!(decoder.push_samples(&[0.0], low, &mut out).is_err());
    decoder
        .push_samples(&[f32::NAN; 50], RATE, &mut out)
        .unwrap();
    let good = encode(PacketSpeed::Vhf1200, BEACON, RATE);
    decoder.push_samples(&good, RATE, &mut out).unwrap();
    assert_eq!(out.len(), 1);
}
