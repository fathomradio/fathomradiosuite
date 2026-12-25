//! FUNcube telemetry against its golden recording and against synthetic
//! impairments.
//!
//! Write the golden recording again after a deliberate change with
//! `cargo test -p fathomdigital-modes --test funcube -- --ignored write`.
//! `-- --ignored --nocapture weak` prints how weak a signal can be.

use std::f64::consts::TAU;
use std::path::{Path, PathBuf};

use fathomdigital_core::SampleRate;
use fathomdigital_modes::funcube::{made_up, FuncubeEncoder, FuncubeReceiver, BYTES};

const RATE: SampleRate = SampleRate::HZ_12K;

fn sent() -> [[u8; BYTES]; 2] {
    [
        made_up(
            14,
            1_000,
            100,
            b"TEST ONLY. NOT FROM A SATELLITE. DE N0CALL FN31",
        ),
        made_up(
            13,
            1_001,
            100,
            &std::array::from_fn::<u8, 200, _>(|n| n as u8),
        ),
    ]
}

fn encode(frames: &[[u8; BYTES]], centre_hz: f64, rate: SampleRate) -> Vec<f32> {
    let mut pcm = vec![0.0; rate.hz() as usize / 3];
    FuncubeEncoder { centre_hz }
        .frames(frames, rate, &mut pcm)
        .unwrap();
    pcm.resize(pcm.len() + rate.hz() as usize, 0.0);
    pcm
}

fn hear(pcm: &[f32], rate: SampleRate) -> Vec<[u8; BYTES]> {
    let mut receiver = FuncubeReceiver::new();
    let mut frames = Vec::new();
    for block in pcm.chunks(777) {
        receiver.push(block, rate, &mut frames).unwrap();
    }
    frames.into_iter().map(|frame| frame.data).collect()
}

fn text(pcm: &[f32], rate: SampleRate) -> String {
    let mut receiver = FuncubeReceiver::new();
    let mut frames = Vec::new();
    receiver.push(pcm, rate, &mut frames).unwrap();
    let mut text = String::new();
    for frame in &frames {
        for report in receiver.reports(frame) {
            text += &format!("{}\n{}\n", report.title, report.text);
        }
    }
    text
}

fn vector(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/vectors")
        .join(name)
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

    fn next(&mut self) -> f32 {
        let radius = (-2.0 * (1.0 - self.uniform()).ln()).sqrt();
        (radius * (TAU * self.uniform()).cos()) as f32
    }
}

/// `pcm` with noise, `db` below the signal in 2500 Hz.
fn noisy(pcm: &[f32], rate: SampleRate, db: f32, noise: &mut Noise) -> Vec<f32> {
    let sent: Vec<f32> = pcm.iter().copied().filter(|s| *s != 0.0).collect();
    let power = sent.iter().map(|s| s * s).sum::<f32>() / sent.len() as f32;
    let power = power / 10f32.powf(db / 10.0) * (rate.hz() as f32 / 2.0) / 2_500.0;
    let level = power.sqrt();
    pcm.iter().map(|s| s + level * noise.next()).collect()
}

/// `pcm` played `millionths` too fast.
fn faster(pcm: &[f32], millionths: f64) -> Vec<f32> {
    let each = 1.0 + millionths * 1e-6;
    let count = (pcm.len() as f64 / each) as usize - 1;
    let sample = |n: usize| {
        let at = n as f64 * each;
        let part = at.fract() as f32;
        pcm[at as usize] * (1.0 - part) + pcm[at as usize + 1] * part
    };
    (0..count).map(sample).collect()
}

/// A signal keyed hard, with a tone that drifts, for a sender that does not
/// shape its pulses. A `flip` makes no change of phase a 1.
fn hard(frame: &[u8; BYTES], from_hz: f64, to_hz: f64, flip: bool) -> Vec<f32> {
    // What the encoder keys, read from its own signal at a low place.
    let rate = SampleRate::new(48_000).unwrap();
    let mut pcm = Vec::new();
    FuncubeEncoder { centre_hz: 1_200.0 }
        .frames(&[*frame], rate, &mut pcm)
        .unwrap();
    // Each bit has one turn of the tone, so its first quarter has its sign.
    let count = pcm.len() / 40;
    let levels: Vec<f64> = (0..count)
        .map(|bit| f64::from(pcm[bit * 40 + 2].signum()))
        .enumerate()
        // Turning every other bit over turns each change into none.
        .map(|(n, level)| if flip && n % 2 == 1 { -level } else { level })
        .collect();
    let mut out = vec![0.0; 3_000];
    let mut phase = 0.0;
    out.extend((0..count * 10).map(|n| {
        let part = n as f64 / (count * 10) as f64;
        phase += (from_hz + (to_hz - from_hz) * part) / 12_000.0;
        (0.5 * levels[n / 10] * (TAU * phase).sin()) as f32
    }));
    out.resize(out.len() + 12_000, 0.0);
    out
}

#[test]
fn the_golden_recording_reads_as_written() {
    let mut reader = hound::WavReader::open(vector("funcube.wav")).unwrap();
    let rate = SampleRate::new(reader.spec().sample_rate).unwrap();
    let pcm: Vec<f32> = reader
        .samples::<i16>()
        .map(|s| f32::from(s.unwrap()) / 32_768.0)
        .collect();
    let written = std::fs::read_to_string(vector("funcube.txt")).unwrap();
    assert_eq!(text(&pcm, rate), written);
    let sent = encode(&sent(), 1_500.0, rate);
    let same = |(a, b): (&f32, &f32)| (a - b).abs() < 1e-3;
    assert!(sent.len() == pcm.len() && sent.iter().zip(&pcm).all(same));
}

#[test]
#[ignore = "writes the golden recording"]
fn write_the_golden_recording() {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE.hz(),
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(vector("funcube.wav"), spec).unwrap();
    let pcm = encode(&sent(), 1_500.0, RATE);
    for sample in &pcm {
        writer.write_sample((sample * 32_767.0) as i16).unwrap();
    }
    writer.finalize().unwrap();
    std::fs::write(vector("funcube.txt"), text(&pcm, RATE)).unwrap();
}

#[test]
fn every_rate_and_place_reads() {
    let sent = sent();
    for rate in [8_000, 11_025, 12_000, 44_100, 48_000] {
        let rate = SampleRate::new(rate).unwrap();
        assert_eq!(hear(&encode(&sent, 1_500.0, rate), rate), sent, "{rate:?}");
    }
    for centre in [1_000.0, 1_111.0, 1_300.0, 1_390.0, 1_905.0, 2_250.0] {
        assert_eq!(
            hear(&encode(&sent, centre, RATE), RATE),
            sent,
            "{centre} Hz"
        );
    }
    let low = SampleRate::new(4_000).unwrap();
    assert!(FuncubeReceiver::new()
        .push(&[0.0], low, &mut Vec::new())
        .is_err());
}

#[test]
fn a_clock_that_is_off_and_noise_are_no_trouble() {
    let sent = sent();
    let pcm = encode(&sent, 1_555.0, RATE);
    let mut noise = Noise(11);
    for millionths in [
        -190.0, -150.0, -100.0, -60.0, 0.0, 60.0, 100.0, 150.0, 190.0,
    ] {
        let pcm = noisy(&faster(&pcm, millionths), RATE, 1.0, &mut noise);
        assert_eq!(hear(&pcm, RATE), sent, "{millionths}");
    }
}

#[test]
fn hard_keying_drift_and_the_other_sense_are_read() {
    let frame = sent()[0];
    let mut noise = Noise(5);
    for flip in [false, true] {
        // The Doppler shift near the closest point of a low pass on 2 m.
        for (from, to) in [(1_500.0, 1_500.0), (1_700.0, 1_450.0), (1_000.0, 1_300.0)] {
            let pcm = noisy(&hard(&frame, from, to, flip), RATE, 2.0, &mut noise);
            assert_eq!(hear(&pcm, RATE), [frame], "{flip} {from} {to}");
        }
    }
}

#[test]
fn deep_spin_fading_is_read() {
    let sent = sent();
    let mut noise = Noise(9);
    let mut pcm = noisy(&encode(&sent, 1_500.0, RATE), RATE, 60.0, &mut noise);
    for (n, sample) in pcm.iter_mut().enumerate() {
        // Two nulls in three seconds.
        *sample *= (TAU * n as f64 / 36_000.0).sin().abs() as f32;
    }
    let pcm = noisy(&pcm, RATE, 4.0, &mut noise);
    assert_eq!(hear(&pcm, RATE), sent);
}

#[test]
fn noise_tones_and_silence_are_no_frames() {
    let mut noise = Noise(3);
    let seconds = 60 * RATE.hz() as usize;
    let hiss: Vec<f32> = (0..seconds).map(|_| 0.2 * noise.next()).collect();
    assert_eq!(hear(&hiss, RATE), Vec::<[u8; BYTES]>::new());
    let tone = |n: usize| (0.5 * (TAU * 1_500.0 * n as f64 / 12_000.0).sin()) as f32;
    assert_eq!(
        hear(&(0..seconds).map(tone).collect::<Vec<_>>(), RATE),
        Vec::<[u8; BYTES]>::new()
    );
    assert_eq!(hear(&vec![0.0; seconds], RATE), Vec::<[u8; BYTES]>::new());
}

#[test]
#[ignore = "prints how weak a signal can be"]
fn weak() {
    let sent = sent();
    let shaped = encode(&sent, 1_555.0, RATE);
    let keyed: Vec<Vec<f32>> = sent
        .iter()
        .map(|f| hard(f, 1_555.0, 1_545.0, false))
        .collect();
    for tenths in (-50..=20).step_by(5) {
        let db = tenths as f32 / 10.0;
        let mut noise = Noise(77);
        let (mut a, mut b) = (0, 0);
        for _ in 0..10 {
            a += hear(&noisy(&shaped, RATE, db, &mut noise), RATE).len();
            for pcm in &keyed {
                b += hear(&noisy(pcm, RATE, db, &mut noise), RATE).len();
            }
        }
        println!("{db:5.1} dB  shaped {a:2} of 20  hard {b:2} of 20");
    }
}
