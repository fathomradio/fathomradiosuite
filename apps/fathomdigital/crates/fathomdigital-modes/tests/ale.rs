//! ALE against its golden recording and against synthetic impairments.
//!
//! Write the golden recording again after a deliberate change with
//! `cargo test -p fathomdigital-modes --test ale -- --ignored write`.

use std::path::{Path, PathBuf};

use fathomdigital_core::SampleRate;
use fathomdigital_modes::ale::{AleEncoder, AleReceiver, Call, Kind, Quality, Word};

const RATE: SampleRate = SampleRate::HZ_12K;
const TEXT: &str = "TEST ONLY. N0CALL DE K1ABC/7: 73?";

fn to(name: &str) -> Vec<Word> {
    AleEncoder::address(Kind::To, name).unwrap()
}

fn is(name: &str) -> Vec<Word> {
    AleEncoder::address(Kind::ThisIs, name).unwrap()
}

fn was(name: &str) -> Vec<Word> {
    AleEncoder::address(Kind::ThisWas, name).unwrap()
}

/// A call, its answer, a message with a report, and a sound.
fn sent() -> [Vec<Word>; 4] {
    let quality = Quality {
        asks: true,
        multipath: 7,
        sinad: 21,
        errors: 5,
    };
    [
        [to("K1ABC").repeat(4), is("N0CALL")].concat(),
        [to("N0CALL").repeat(2), is("K1ABC")].concat(),
        [
            to("K1ABC").repeat(2),
            vec![AleEncoder::quality(quality)],
            AleEncoder::message(TEXT).unwrap(),
            is("N0CALL"),
        ]
        .concat(),
        was("K1ABD").repeat(3),
    ]
}

const HEARD: &str = "\
TO K1ABC | THIS IS N0CALL
TO N0CALL | THIS IS K1ABC
TO K1ABC | THIS IS N0CALL | Link quality: SINAD 21, errors 5, multipath 7 (codes), \
asks for a report | TEST ONLY. N0CALL DE K1ABC/7: 73?
THIS WAS K1ABD
";

/// Each after a pause that is no whole number of tones.
fn encode(rate: SampleRate) -> Vec<f32> {
    let mut pcm = Vec::new();
    for (n, words) in sent().iter().enumerate() {
        pcm.resize(pcm.len() + rate.hz() as usize * (7 + 3 * n) / 11, 0.0);
        AleEncoder.words(words, rate, &mut pcm).unwrap();
    }
    pcm
}

fn hear(pcm: &[f32], rate: SampleRate) -> Vec<Call> {
    let mut receiver = AleReceiver::new();
    let mut out = Vec::new();
    for block in pcm.chunks(777) {
        receiver.push(block, rate, &mut out).unwrap();
    }
    receiver.reset(&mut out);
    out
}

fn lines(calls: &[Call]) -> String {
    let line = |call: &Call| {
        let text = call.text().replace('\n', " | ");
        let gap = if text.is_empty() { "" } else { " | " };
        format!("{}{gap}{text}\n", call.title())
    };
    calls.iter().map(line).collect()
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
        (radius * (std::f64::consts::TAU * self.uniform()).cos()) as f32
    }
}

/// `pcm` with noise, `db` below the signal in 3 kHz.
fn noisy(pcm: &[f32], rate: SampleRate, db: f32, noise: &mut Noise) -> Vec<f32> {
    // A tone of 0.5 has a power of 1/8.
    let power = 0.125 / 10f32.powf(db / 10.0) * (rate.hz() as f32 / 2.0) / 3_000.0;
    let level = power.sqrt();
    pcm.iter().map(|s| s + level * noise.next()).collect()
}

#[test]
fn the_golden_recording_reads_as_written() {
    let mut reader = hound::WavReader::open(vector("ale-2g.wav")).unwrap();
    let rate = SampleRate::new(reader.spec().sample_rate).unwrap();
    let pcm: Vec<f32> = reader
        .samples::<i16>()
        .map(|s| f32::from(s.unwrap()) / 32_768.0)
        .collect();
    let written = std::fs::read_to_string(vector("ale-2g.txt")).unwrap();
    assert_eq!(lines(&hear(&pcm, rate)), written);
    let sent = encode(rate);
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
    let mut writer = hound::WavWriter::create(vector("ale-2g.wav"), spec).unwrap();
    for sample in encode(RATE) {
        writer
            .write_sample((sample * 32_767.0).round() as i16)
            .unwrap();
    }
    writer.finalize().unwrap();
    std::fs::write(vector("ale-2g.txt"), HEARD).unwrap();
}

#[test]
fn every_rate_and_level_reads_the_same() {
    for hz in [8_000, 11_025, 12_000, 22_050, 44_100, 48_000] {
        let rate = SampleRate::new(hz).unwrap();
        for level in [1.0, 0.002] {
            let pcm: Vec<f32> = encode(rate).iter().map(|s| s * level).collect();
            assert_eq!(lines(&hear(&pcm, rate)), HEARD, "{hz} {level}");
        }
    }
    let low = SampleRate::new(6_000).unwrap();
    let mut out = Vec::new();
    assert!(AleReceiver::new().push(&[0.0], low, &mut out).is_err());
}

#[test]
fn a_dial_that_is_off_and_a_wrong_clock_do_no_harm() {
    let rate = SampleRate::HZ_48K;
    let sent = encode(rate);
    // Read as if the sound card ran 300 parts in a million fast.
    let count = (sent.len() as f64 / 1.0003) as usize;
    let drifted: Vec<f32> = (0..count)
        .map(|n| sent[(n as f64 * 1.0003) as usize])
        .collect();
    assert_eq!(lines(&hear(&drifted, rate)), HEARD);

    // A dial that is 30 Hz off moves every tone by as much.
    let one = [to("K1ABC"), is("N0CALL")].concat();
    for hz in [-30.0, 30.0] {
        let mut pcm = Vec::new();
        AleEncoder.words(&one, rate, &mut pcm).unwrap();
        let moved = shifted(&pcm, hz, rate);
        assert_eq!(lines(&hear(&moved, rate)), "TO K1ABC | THIS IS N0CALL\n");
    }
}

/// Every frequency of `pcm` moved by `hz`, as a wrong dial does: up to the
/// band above and down again by a little less or more.
fn shifted(pcm: &[f32], hz: f64, rate: SampleRate) -> Vec<f32> {
    // The Hilbert transform by a long filter.
    const HALF: i64 = 200;
    let turn = std::f64::consts::TAU * hz / f64::from(rate.hz());
    (0..pcm.len() as i64)
        .map(|n| {
            let mut side = 0.0f64;
            let mut k = -HALF + 1;
            while k < HALF {
                if let Some(s) = usize::try_from(n - k).ok().and_then(|at| pcm.get(at)) {
                    let window = 0.5 + 0.5 * (std::f64::consts::PI * k as f64 / HALF as f64).cos();
                    side += f64::from(*s) * window * std::f64::consts::FRAC_2_PI / k as f64;
                }
                k += 2;
            }
            let angle = turn * n as f64;
            (f64::from(pcm[n as usize]) * angle.cos() - side * angle.sin()) as f32
        })
        .collect()
}

#[test]
fn a_late_start_gives_what_is_left() {
    let pcm = encode(RATE);
    // In the middle of a word, while the caller repeats the address.
    let word = 49 * 96;
    let from = 12_000 * 7 / 11 + 2 * word + word / 2;
    let calls = hear(&pcm[from..], RATE);
    assert_eq!(lines(&calls), HEARD);
    // In the first message, after its address.
    let mut only = Vec::new();
    AleEncoder.words(&sent()[2], RATE, &mut only).unwrap();
    let calls = hear(&only[6 * word..], RATE);
    assert_eq!(lines(&calls), "THIS IS N0CALL\n");
}

#[test]
fn a_fade_costs_what_it_covers_and_says_so() {
    let word = 49 * 96;
    let mut pcm = Vec::new();
    AleEncoder.words(&sent()[2], RATE, &mut pcm).unwrap();
    // Four words of address, the report, and the second word of the message.
    pcm[6 * word..7 * word].fill(0.0);
    let calls = hear(&pcm, RATE);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].title(), "TO K1ABC | THIS IS N0CALL | 1 word lost");
    let message = TEXT.replacen("T O", "***", 1);
    assert!(calls[0].text().ends_with(&message), "{calls:?}");

    // The end of the caller's name is gone: what is left has a mark.
    let mut pcm = Vec::new();
    let words = [to("K1ABC"), is("N0CALLN0CALL")].concat();
    AleEncoder.words(&words, RATE, &mut pcm).unwrap();
    pcm[3 * word..4 * word].fill(0.0);
    assert_eq!(hear(&pcm, RATE)[0].from.as_deref(), Some("N0C*N0CALL"));
}

#[test]
fn a_group_and_an_empty_place_are_read() {
    let add = |chars: &[u8; 3]| Word {
        kind: Kind::Repeat,
        chars: *chars,
    };
    let words = [
        to("ABC"),
        vec![add(b"@@@")],
        to("DEF"),
        vec![add(b"GHI")],
        is("N0CALL"),
    ]
    .concat();
    let mut pcm = Vec::new();
    AleEncoder.words(&words, RATE, &mut pcm).unwrap();
    let calls = hear(&pcm, RATE);
    assert_eq!(calls[0].to, ["ABC", "DEF", "GHI"]);
}

#[test]
fn noise_and_tones_are_no_calls() {
    let mut noise = Noise(9);
    let mut pcm: Vec<f32> = (0..300 * 12_000).map(|_| 0.4 * noise.next()).collect();
    pcm.extend((0..120_000).map(|n| (n as f32 * 0.52).sin() * 0.5));
    pcm.extend((0..120_000).map(|n| if n / 5 % 2 == 0 { 0.5 } else { -0.5 }));
    pcm.extend([0.0; 60_000]);
    assert_eq!(hear(&pcm, RATE), []);
}

#[test]
fn a_call_is_read_out_of_noise_as_strong_as_it() {
    let mut noise = Noise(3);
    let pcm = noisy(&encode(RATE), RATE, 0.0, &mut noise);
    assert_eq!(lines(&hear(&pcm, RATE)), HEARD);
}

#[test]
fn only_what_an_address_may_hold_is_encoded() {
    for name in ["", "k1abc", "K1ABC/P", "N0CALLN0CALLN0CA"] {
        assert!(AleEncoder::address(Kind::To, name).is_err(), "{name}");
    }
    assert!(AleEncoder::message("test").is_err());
}

#[test]
#[ignore = "a measurement; run it with --release"]
fn measure_noise_and_speed() {
    for db in [-8.0f32, -7.0, -6.0, -5.0, -4.0, -3.0, -2.0, 0.0] {
        let mut noise = Noise(7);
        let (mut right, mut wrong) = (0, 0);
        for _ in 0..50 {
            let pcm = noisy(&encode(RATE), RATE, db, &mut noise);
            for call in hear(&pcm, RATE) {
                let line = lines(std::slice::from_ref(&call));
                if HEARD.contains(line.as_str()) {
                    right += 1;
                } else if call.lost == 0 {
                    wrong += 1;
                }
            }
        }
        println!("{db} dB in 3 kHz: {right} of 200 whole, {wrong} wrong without a mark");
    }
    let mut noise = Noise(11);
    let mut false_calls = 0;
    for _ in 0..60 {
        let pcm: Vec<f32> = (0..60 * 12_000).map(|_| 0.4 * noise.next()).collect();
        false_calls += hear(&pcm, RATE).len();
    }
    println!("{false_calls} calls in an hour of noise");
    let rate = SampleRate::HZ_48K;
    let pcm: Vec<f32> = (0..48_000 * 60).map(|_| 0.4 * noise.next()).collect();
    let begun = std::time::Instant::now();
    hear(&pcm, rate);
    let share = begun.elapsed().as_secs_f64() / 60.0 * 100.0;
    println!("{share:.2} % of one core at 48000 samples a second");
}
