//! JS8 against the vectors of its description, and in noise.
//!
//! Rebuild the recording with
//! `cargo test -p fathomdigital-modes --test js8 -- --ignored write`.

use std::f64::consts::TAU;
use std::path::PathBuf;

use fathomdigital_core::{ModeDecoder, ModeEncoder, SampleRate};
use fathomdigital_modes::ft::decode::{Decode, Depth, PeriodDecoder};
use fathomdigital_modes::ft::message::CallBook;
use fathomdigital_modes::ft::{tones, waveform, FtDecoder, FtEncoder, FtMode, USUAL_HZ};

const RATE: SampleRate = SampleRate::HZ_12K;
/// A heartbeat in one frame.
const TEXT: &str = "N0CALL: HB FN31";
const SHOWN: &str = "N0CALL: @HB HEARTBEAT FN31";

struct Noise(u64);

impl Noise {
    fn flat(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn next(&mut self) -> f64 {
        let radius = (-2.0 * (1.0 - self.flat()).ln()).sqrt();
        radius * (TAU * self.flat()).cos()
    }
}

/// `audio` at `snr_db` in 2500 Hz, for the encoder's height of 0.5.
fn noisy(audio: &[f32], snr_db: f64, seed: u64) -> Vec<f32> {
    let mut noise = Noise(seed);
    let rate = f64::from(RATE.hz());
    let power = 0.125 / 10f64.powf(snr_db / 10.0) * (rate / 2.0) / 2_500.0;
    let all = audio.iter();
    all.map(|s| (0.1 * (f64::from(*s) + power.sqrt() * noise.next())) as f32)
        .collect()
}

fn encode(mode: FtMode, text: &str, base_hz: f64, rate: SampleRate) -> Vec<f32> {
    let mut pcm = Vec::new();
    FtEncoder::new(mode, base_hz)
        .encode(text, rate, &mut pcm)
        .unwrap();
    pcm
}

fn read(mode: FtMode, audio: &[f32]) -> Vec<Decode> {
    PeriodDecoder::new(mode).decode(audio, RATE, &mut CallBook::default())
}

/// The bits of a frame in the letters of the description, and its flags.
fn frame(letters: &str, flags: u128) -> u128 {
    const ALL: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz-+";
    let value = |c| ALL.find(c).unwrap() as u128;
    letters.chars().fold(0, |n, c| n << 6 | value(c)) << 3 | flags
}

#[test]
fn the_tones_are_those_of_the_description() {
    let sent = |mode, bits| -> String {
        let tones = tones(mode, bits);
        tones.iter().map(|t| char::from(b'0' + t)).collect()
    };
    assert_eq!(
        sent(FtMode::Js8Normal, frame("000000000000", 0)),
        "4256130435305500546507216224600366624256130000000000000000000000000000524256130"
    );
    let test = frame("SN5-lUuJkby0", 3);
    assert_eq!(
        sent(FtMode::Js8Normal, test),
        "4256130642266077044134604017266636314256130342705765736702356457400316024256130"
    );
    for mode in [FtMode::Js8Slow, FtMode::Js8Fast, FtMode::Js8Turbo] {
        assert_eq!(
            sent(mode, test),
            "0623541642266077044134604017266636311502364342705765736702356457400316022506413"
        );
    }
}

fn vector() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/js8-turbo.wav")
}

/// Two frames, so that the periods between them are in it.
const LONG: &str = "N0CALL: @ALLCALL HELLO FROM FN31 TODAY";

fn golden() -> Vec<i16> {
    let pcm = encode(FtMode::Js8Turbo, LONG, 1_000.0, SampleRate::HZ_8K);
    pcm.iter().map(|s| (32_000.0 * s).round() as i16).collect()
}

#[test]
#[ignore = "writes the golden recording"]
fn write() {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 8_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut wav = hound::WavWriter::create(vector(), spec).unwrap();
    for sample in golden() {
        wav.write_sample(sample).unwrap();
    }
    wav.finalize().unwrap();
}

#[test]
fn the_golden_recording_reads_as_it_was_sent() {
    let mut wav = hound::WavReader::open(vector()).unwrap();
    let kept: Vec<i16> = wav.samples().map(Result::unwrap).collect();
    let now = golden();
    assert_eq!(kept.len(), now.len());
    assert!(kept.iter().zip(&now).all(|(a, b)| a.abs_diff(*b) <= 1));
    let mut pcm: Vec<f32> = kept.iter().map(|s| f32::from(*s) / 32_768.0).collect();
    pcm.resize(pcm.len() + 8_000, 0.0);
    let mut decoder = FtDecoder::new(FtMode::Js8Turbo);
    let mut out = Vec::new();
    decoder
        .push_samples(&pcm, SampleRate::HZ_8K, &mut out)
        .unwrap();
    let shown: Vec<&str> = out.iter().map(|e| e.text.as_str()).collect();
    let last = *shown.last().unwrap();
    assert_eq!(last, "N0CALL: @ALLCALL  HELLO FROM FN31 TODAY", "{shown:?}");
    assert!(shown[..shown.len() - 1].iter().all(|s| s.ends_with('…')));
}

#[test]
fn every_speed_reads_early_late_and_off_the_usual_place() {
    for mode in FtMode::JS8 {
        for (hz, late) in [(400.3, -0.3), (1_500.0, 0.0), (2_711.7, 0.8)] {
            let mut sent = encode(mode, TEXT, hz, RATE);
            let by = (f64::abs(late) * 12_000.0) as usize;
            if late < 0.0 {
                sent.drain(..by);
            } else {
                sent.splice(..0, vec![0.0; by]);
            }
            let found = read(mode, &noisy(&sent, -8.0, 7));
            assert_eq!(found.len(), 1, "{} {hz}: {found:?}", mode.id());
            let one = &found[0];
            assert_eq!(one.text, SHOWN);
            assert!((f64::from(one.freq_hz) - hz).abs() < 1.0, "{one:?}");
            assert!((f64::from(one.dt_s) - late).abs() < 0.02, "{one:?}");
            assert!((one.snr_db + 8.0).abs() < 2.0, "{one:?}");
        }
    }
}

#[test]
fn weak_signals_are_read() {
    // JS8Call names -28, -24, -22 and -20 dB as the least it shows.
    for (mode, snr_db) in FtMode::JS8.into_iter().zip([-23.0, -20.0, -18.0, -15.0]) {
        let sent = encode(mode, TEXT, USUAL_HZ, RATE);
        let good = (1..=10)
            .filter(|seed| {
                let found = read(mode, &noisy(&sent, snr_db, 100 + seed));
                found.iter().any(|d| d.text == SHOWN)
            })
            .count();
        println!("{} {snr_db} dB: {good} of 10", mode.id());
        assert!(good >= 8, "{}: {good} of 10", mode.id());
    }
}

#[test]
fn noise_and_ft8_say_nothing() {
    for mode in FtMode::JS8 {
        let silence = vec![0.0; mode.period_ms() as usize * 12];
        for seed in 1..=8 {
            let mut decoder = PeriodDecoder::new(mode);
            decoder.set_depth(Depth::Deep);
            let audio = noisy(&silence, 0.0, seed);
            let found = decoder.decode(&audio, RATE, &mut CallBook::default());
            assert!(found.is_empty(), "{}: {found:?}", mode.id());
        }
    }
    let ft8 = encode(FtMode::Ft8, "CQ N0CALL", USUAL_HZ, RATE);
    assert!(read(FtMode::Js8Normal, &noisy(&ft8, 0.0, 3)).is_empty());
    let js8 = encode(FtMode::Js8Normal, TEXT, USUAL_HZ, RATE);
    assert!(read(FtMode::Ft8, &noisy(&js8, 0.0, 3)).is_empty());
}

#[test]
fn stations_side_by_side_are_read() {
    let mode = FtMode::Js8Normal;
    let one = encode(mode, TEXT, 1_000.0, RATE);
    let two = encode(mode, "K1ABC: N0CALL SNR -12", 1_060.0, RATE);
    let wave = waveform(FtMode::Ft8, &[0; 79], 2_000.0, 12_000.0);
    let mut both: Vec<f32> = one.iter().map(|s| 0.1 * s).collect();
    both.iter_mut().zip(&two).for_each(|(a, b)| *a += b);
    both.iter_mut().zip(&wave).for_each(|(a, b)| *a += 0.3 * b);
    let found = read(mode, &noisy(&both, 0.0, 11));
    let texts: Vec<&str> = found.iter().map(|d| d.text.as_str()).collect();
    assert!(texts.contains(&SHOWN) && texts.len() >= 2, "{texts:?}");
}
