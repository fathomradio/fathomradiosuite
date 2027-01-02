//! JT65, JT9 and JT4 against their golden recordings and synthetic
//! impairments.
//!
//! Rebuild the recordings with
//! `cargo test -p fathomdigital-modes --test jt -- --ignored write`.

use std::f64::consts::TAU;
use std::path::PathBuf;

use fathomdigital_core::{ModeDecoder, ModeEncoder, SampleRate};
use fathomdigital_modes::jt::decode::{Decode, PeriodDecoder};
use fathomdigital_modes::jt::{Jt, JtDecoder, JtEncoder, PERIOD_MS};
use fathomdigital_modes::jt_mode;

/// `N0CALL` has too many letters for a message of calls. The calls are made up.
const TEXT: &str = "CQ K1ABC FN31";
const GOLDEN: [&str; 3] = ["jt65-a", "jt9-a", "jt4-a"];
/// Enough for what is below 1800 Hz, and a small file.
const RATE: u32 = 4_000;

fn named(id: &str) -> Jt {
    jt_mode(id).unwrap()
}

fn vector(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/vectors")
        .join(name)
}

fn rate(hz: u32) -> SampleRate {
    SampleRate::new(hz).unwrap()
}

fn encode(mode: Jt, rate: SampleRate) -> Vec<f32> {
    let mut pcm = Vec::new();
    JtEncoder::new(mode, mode.usual_hz())
        .encode(TEXT, rate, &mut pcm)
        .unwrap();
    pcm
}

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

/// One signal of a made-up period.
#[derive(Clone, Copy, Debug)]
struct Signal {
    text: &'static str,
    snr_db: f64,
    hz: f64,
    start_s: f64,
    drift_hz: f64,
}

fn signal(text: &'static str, snr_db: f64, hz: f64) -> Signal {
    Signal {
        text,
        snr_db,
        hz,
        start_s: 1.0,
        drift_hz: 0.0,
    }
}

/// A period with noise of power 1 before scaling.
fn period(mode: Jt, hz: u32, seed: u64, signals: &[Signal]) -> Vec<f32> {
    let hz = f64::from(hz);
    let mut noise = Noise(seed);
    let len = (f64::from(PERIOD_MS) / 1_000.0 * hz) as usize;
    let mut audio: Vec<f64> = (0..len).map(|_| noise.next()).collect();
    for signal in signals {
        let height = (2.0 * 10f64.powf(signal.snr_db / 10.0) * 2_500.0 / (hz / 2.0)).sqrt();
        let wave = mode.waveform(&mode.tones(signal.text).unwrap(), signal.hz, hz);
        // Two waves a quarter turn apart make one that can be shifted.
        let quarter = (hz / signal.hz / 4.0).round() as usize;
        let start = (signal.start_s * hz) as usize;
        for n in 0..wave.len() {
            let t = n as f64 / hz;
            let whole = wave.len() as f64 / hz;
            let turn = TAU * signal.drift_hz * (t * t / (2.0 * whole) - t / 2.0);
            let later = f64::from(*wave.get(n + quarter).unwrap_or(&0.0));
            if let Some(slot) = audio.get_mut(start + n) {
                *slot += height * (f64::from(wave[n]) * turn.cos() + later * turn.sin());
            }
        }
    }
    audio.iter().map(|s| (s * 0.03) as f32).collect()
}

fn read(mode: Jt, audio: &[f32], hz: u32) -> Vec<Decode> {
    PeriodDecoder::new(mode).decode(audio, rate(hz))
}

#[test]
#[ignore = "writes the golden recordings"]
fn write() {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    for id in GOLDEN {
        let mode = named(id);
        let mut writer = hound::WavWriter::create(vector(&format!("{id}.wav")), spec).unwrap();
        // The silence at the end is left out, but for what is waited for.
        let kept = ((mode.timing().listened_s + 0.5) * f64::from(RATE)) as usize;
        for sample in &encode(mode, rate(RATE))[..kept] {
            let value = (sample * f32::from(i16::MAX)).round() as i16;
            writer.write_sample(value).unwrap();
        }
        writer.finalize().unwrap();
        std::fs::write(vector(&format!("{id}.txt")), format!("{TEXT}\n")).unwrap();
    }
}

#[test]
fn golden_recordings_read_as_they_were_sent() {
    for id in GOLDEN {
        let mode = named(id);
        let mut reader = hound::WavReader::open(vector(&format!("{id}.wav"))).unwrap();
        let rate = rate(reader.spec().sample_rate);
        let samples: Vec<f32> = reader
            .samples::<i16>()
            .map(|s| f32::from(s.unwrap()) / 32_768.0)
            .collect();
        let expected = std::fs::read_to_string(vector(&format!("{id}.txt"))).unwrap();
        let mut decoder = JtDecoder::new(mode);
        let mut events = Vec::new();
        for block in samples.chunks(777) {
            decoder.push_samples(block, rate, &mut events).unwrap();
        }
        assert_eq!(events.len(), 1, "{events:?}");
        assert_eq!(events[0].text, expected.trim_end());
        assert!((f64::from(events[0].offset_hz.unwrap()) - mode.usual_hz()).abs() < 0.2);
        let sent = encode(mode, rate);
        let same = |(a, b): (&f32, &f32)| (a - b).abs() < 1.0e-3;
        assert!(samples.iter().zip(&sent).all(same));
    }
}

/// The usual limits are about -25 dB for JT65A, -27 dB for JT9A and -23 dB
/// for JT4A.
#[test]
fn weak_signals_are_read() {
    const TEXTS: [&str; 5] = [
        "CQ K1ABC FN31",
        "K1ABC K1ABD FN42",
        "K1ABD K1ABC -24",
        "K1ABC K1ABD R-22",
        "TNX N0CALL 73",
    ];
    for (id, snr_db) in [("jt65-a", -23.0), ("jt9-a", -25.0), ("jt4-a", -22.5)] {
        let mode = named(id);
        let signals: [Signal; 5] = std::array::from_fn(|n| Signal {
            start_s: 0.6 + 0.6 * n as f64,
            ..signal(TEXTS[n], snr_db, 303.7 + 270.3 * n as f64)
        });
        let mut good = 0;
        for seed in 1..=2 {
            for d in read(mode, &period(mode, RATE, seed * 77_771, &signals), RATE) {
                let sent = signals.iter().find(|s| s.text == d.text);
                let sent = sent.unwrap_or_else(|| panic!("nobody sent {}", d.text));
                good += 1;
                assert!((d.freq_hz - sent.hz).abs() < 1.0, "{d:?}");
                let late = f64::from(d.dt_s) - (sent.start_s - 1.0);
                assert!(late.abs() < 0.15, "{d:?}");
                assert!((f64::from(d.snr_db) - snr_db).abs() < 2.0, "{d:?}");
            }
        }
        assert!(good >= 9, "{id}: {good} of 10");
    }
}

#[test]
fn every_spacing_is_read_at_any_rate() {
    for (n, mode) in Jt::ALL.into_iter().enumerate() {
        let hz = if n == 5 {
            48_000
        } else {
            [8_000, 11_025][n % 2]
        };
        let sent = signal("K1ABC K1ABD RRR", -15.0, 400.0);
        let mut audio = period(mode, hz, 41 + n as u64, &[sent]);
        // The first six seconds are missing, and nothing after the end is needed.
        audio.truncate((mode.timing().listened_s * f64::from(hz)) as usize);
        audio[..hz as usize * 6].fill(0.0);
        let found = read(mode, &audio, hz);
        assert_eq!(found.len(), 1, "{}: {found:?}", mode.id);
        assert_eq!(found[0].text, sent.text);
    }
}

#[test]
fn a_very_strong_signal_is_read_once() {
    for (n, mode) in Jt::ALL.into_iter().enumerate() {
        let sent = signal("CQ K1ABC FN31", 35.0, 700.0);
        let found = read(mode, &period(mode, 11_025, 60 + n as u64, &[sent]), 11_025);
        assert_eq!(found.len(), 1, "{}: {found:?}", mode.id);
        assert_eq!(found[0].text, sent.text);
        assert!(found[0].snr_db > 0.0, "{}: {found:?}", mode.id);
    }
}

#[test]
fn drift_and_strong_neighbours_are_no_obstacle() {
    for id in GOLDEN {
        let mode = named(id);
        let signals = [
            Signal {
                drift_hz: 2.5,
                ..signal("CQ K1ABC FN31", -15.0, 430.0)
            },
            Signal {
                drift_hz: -3.4,
                ..signal("CQ K1ABD FN31", -15.0, 760.0)
            },
            signal("K1ABC K1ABD 73", 0.0, 1_120.0),
            // Partly under the strong one.
            signal("K1ABD K1ABC RRR", -12.0, 1_131.0),
        ];
        let found = read(mode, &period(mode, RATE, 5_550_123, &signals), RATE);
        for sent in &signals {
            let d = found
                .iter()
                .find(|d| d.text == sent.text)
                .unwrap_or_else(|| panic!("{id}: {} is missing from {found:?}", sent.text));
            assert!((f64::from(d.drift_hz) - sent.drift_hz).abs() < 1.0, "{d:?}");
        }
        assert_eq!(found.len(), signals.len(), "{found:?}");
    }
}

#[test]
fn ooo_is_read_from_the_order_of_the_tones() {
    let mode = named("jt65-b");
    let sent = signal("K1ABC K1ABD FN31 OOO", -20.0, 1_270.5);
    let found = read(mode, &period(mode, RATE, 99, &[sent]), RATE);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].text, sent.text);
}

#[test]
fn shorthand_is_two_tones_in_turn() {
    // 1270.5 Hz, and 26.917 Hz times 2, 3 or 4 above it, for 1.486 s each.
    let mode = named("jt65-a");
    let tones = mode.tones("rrr").unwrap();
    assert_eq!(tones[..9], [0, 0, 0, 0, 29, 29, 29, 29, 0]);
    let wave = mode.waveform(&tones, 1_270.5, 11_025.0);
    let ups = |from: usize| {
        let run = &wave[from..from + 16_384];
        run.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f64 / 1.486_077
    };
    assert!((ups(0) - 1_270.5).abs() < 1.0);
    assert!((ups(16_384) - 1_270.5 - 3.0 * 26.917).abs() < 1.0);

    for id in ["jt65-a", "jt65-b", "jt65-c"] {
        let mode = named(id);
        for (text, hz) in [("RO", 1_270.5), ("RRR", 700.0), ("73", 1_400.0)] {
            for snr_db in [-24.0, 5.0] {
                // Each kind once strong and once weak.
                if (snr_db > 0.0) != (id == "jt65-a") && text != "RO" {
                    continue;
                }
                let mut sent = signal(text, snr_db, hz);
                sent.start_s = 1.9;
                let found = read(mode, &period(mode, RATE, 77, &[sent]), RATE);
                assert_eq!(found.len(), 1, "{id} {sent:?} {found:?}");
                assert_eq!(found[0].text, text);
                assert!((found[0].freq_hz - hz).abs() < 1.5, "{found:?}");
                assert!((found[0].dt_s - 0.9).abs() < 0.3, "{found:?}");
                assert!(f64::from(found[0].snr_db) - snr_db < 3.0, "{found:?}");
            }
        }
    }
    // The other modes send these words as a text.
    assert_ne!(named("jt9-a").tones("73").unwrap()[..4], [0; 4]);
}

#[test]
fn shorthand_is_read_beside_a_whole_message() {
    let mode = named("jt65-a");
    let sent = [
        signal("K1ABC K1ABD FN31", -10.0, 1_000.0),
        signal("73", -20.0, 1_300.0),
    ];
    let found = read(mode, &period(mode, RATE, 5, &sent), RATE);
    let texts: Vec<_> = found.iter().map(|d| d.text.as_str()).collect();
    assert_eq!(texts, ["K1ABC K1ABD FN31", "73"]);
}

#[test]
fn noise_is_not_read() {
    for id in ["jt65-a", "jt65-c", "jt9-a", "jt9-d", "jt4-a", "jt4-e"] {
        let mode = named(id);
        assert_eq!(read(mode, &period(mode, RATE, 9_176_131, &[]), RATE), []);
    }
    let tone: Vec<f32> = (0..240_000)
        .map(|n| (TAU * 1_500.0 * f64::from(n) / 4_000.0).sin() as f32)
        .collect();
    for id in GOLDEN {
        let mode = named(id);
        assert_eq!(read(mode, &[], RATE), []);
        assert_eq!(read(mode, &vec![0.0; 240_000], RATE), []);
        assert_eq!(read(mode, &vec![f32::NAN; 60_000], RATE), []);
        // A steady tone is no message either.
        assert_eq!(read(mode, &tone, RATE), []);
    }
}
