//! WSPR against its golden recording and synthetic impairments.
//!
//! Rebuild the recording with
//! `cargo test -p fathomdigital-modes --test wspr -- --ignored write`.

use std::f64::consts::TAU;
use std::path::PathBuf;

use fathomdigital_core::{ModeDecoder, ModeEncoder, SampleRate};
use fathomdigital_modes::wspr::decode::{Decode, PeriodDecoder};
use fathomdigital_modes::wspr::message::pack;
use fathomdigital_modes::wspr::{tones, waveform, WsprDecoder, WsprEncoder, PERIOD_MS};

/// `N0CALL` has too many letters for a message. The calls are made up.
const TEXT: &str = "K1ABC FN31 37";
/// Enough for what is below 1800 Hz, and a small file.
const RATE: u32 = 4_000;

fn vector(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/vectors")
        .join(name)
}

fn rate(hz: u32) -> SampleRate {
    SampleRate::new(hz).unwrap()
}

fn encode(text: &str, rate: SampleRate) -> Vec<f32> {
    let mut pcm = Vec::new();
    WsprEncoder::default().encode(text, rate, &mut pcm).unwrap();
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
#[derive(Clone, Debug)]
struct Signal {
    text: String,
    snr_db: f64,
    centre_hz: f64,
    start_s: f64,
    drift_hz: f64,
}

fn signal(text: &str, snr_db: f64, centre_hz: f64) -> Signal {
    Signal {
        text: text.into(),
        snr_db,
        centre_hz,
        start_s: 2.0,
        drift_hz: 0.0,
    }
}

/// A period with noise of power 1 before scaling.
fn period(hz: u32, seed: u64, signals: &[Signal]) -> Vec<f32> {
    let hz = f64::from(hz);
    let mut noise = Noise(seed);
    let len = (f64::from(PERIOD_MS) / 1_000.0 * hz) as usize;
    let mut audio: Vec<f64> = (0..len).map(|_| noise.next()).collect();
    for signal in signals {
        let height = (2.0 * 10f64.powf(signal.snr_db / 10.0) * 2_500.0 / (hz / 2.0)).sqrt();
        let sent = tones(pack(&signal.text).unwrap());
        // Two waves a quarter turn apart make one that can be shifted.
        let wave = waveform(&sent, signal.centre_hz, hz);
        let quarter = (hz / signal.centre_hz / 4.0).round() as usize;
        let total = wave.len();
        let start = (signal.start_s * hz) as usize;
        for n in 0..total {
            let t = n as f64 / hz;
            let whole = total as f64 / hz;
            let turn = TAU * signal.drift_hz * (t * t / (2.0 * whole) - t / 2.0);
            let own = f64::from(wave[n]) * turn.cos()
                + f64::from(*wave.get(n + quarter).unwrap_or(&0.0)) * turn.sin();
            if let Some(slot) = audio.get_mut(start + n) {
                *slot += height * own;
            }
        }
    }
    audio.iter().map(|s| (s * 0.03) as f32).collect()
}

fn read(audio: &[f32], hz: u32) -> Vec<Decode> {
    PeriodDecoder::default().decode(audio, rate(hz))
}

#[test]
#[ignore = "writes the golden recording"]
fn write() {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(vector("wspr.wav"), spec).unwrap();
    // The silence at the end is left out, but for what is waited for.
    for sample in &encode(TEXT, rate(RATE))[..RATE as usize * 116] {
        let value = (sample * f32::from(i16::MAX)).round() as i16;
        writer.write_sample(value).unwrap();
    }
    writer.finalize().unwrap();
    std::fs::write(vector("wspr.txt"), format!("{TEXT}\n")).unwrap();
}

#[test]
fn the_golden_recording_reads_as_it_was_sent() {
    let mut reader = hound::WavReader::open(vector("wspr.wav")).unwrap();
    let rate = rate(reader.spec().sample_rate);
    let samples: Vec<f32> = reader
        .samples::<i16>()
        .map(|s| f32::from(s.unwrap()) / 32_768.0)
        .collect();
    let expected = std::fs::read_to_string(vector("wspr.txt")).unwrap();
    let mut decoder = WsprDecoder::default();
    let mut events = Vec::new();
    for block in samples.chunks(777) {
        decoder.push_samples(block, rate, &mut events).unwrap();
    }
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].text, expected.trim_end());
    assert!((events[0].offset_hz.unwrap() - 1_500.0).abs() < 0.1);
    let sent = encode(TEXT, rate);
    let same = |(a, b): (&f32, &f32)| (a - b).abs() < 1.0e-3;
    assert!(samples.iter().zip(&sent).all(same));
}

/// The published limit is about -27 dB.
#[test]
fn weak_signals_are_read() {
    let mut good = 0;
    for seed in 1..=3 {
        let signals: Vec<Signal> = (0..10)
            .map(|n| Signal {
                start_s: 1.0 + 0.2 * f64::from(n),
                ..signal(
                    &format!("K1ABC FN{n:02} 37"),
                    -28.0,
                    1_405.3 + 20.1 * f64::from(n),
                )
            })
            .collect();
        for d in read(&period(RATE, seed * 77_771, &signals), RATE) {
            let sent = signals.iter().find(|s| s.text == d.text);
            let sent = sent.unwrap_or_else(|| panic!("nobody sent {}", d.text));
            good += 1;
            assert!((d.freq_hz - sent.centre_hz).abs() < 0.3, "{d:?}");
            assert!(
                (f64::from(d.dt_s) - (sent.start_s - 2.0)).abs() < 0.15,
                "{d:?}"
            );
            assert!((f64::from(d.snr_db) + 28.0).abs() < 3.0, "{d:?}");
        }
    }
    assert!(good >= 26, "{good} of 30");
}

#[test]
fn drift_and_strong_neighbours_are_no_obstacle() {
    let signals = [
        Signal {
            drift_hz: 2.5,
            ..signal("K1ABC FN31 37", -22.0, 1_430.0)
        },
        Signal {
            drift_hz: -3.4,
            ..signal("K1ABD FN31 30", -22.0, 1_460.0)
        },
        signal("K1ABC FN42 10", 0.0, 1_520.0),
        // Partly under the strong one.
        signal("K1ABD FN42 0", -18.0, 1_523.0),
    ];
    let found = read(&period(RATE, 5_550_123, &signals), RATE);
    for sent in &signals {
        let d = found
            .iter()
            .find(|d| d.text == sent.text)
            .unwrap_or_else(|| panic!("{} is missing from {found:?}", sent.text));
        assert!((f64::from(d.drift_hz) - sent.drift_hz).abs() < 0.5, "{d:?}");
    }
    assert_eq!(found.len(), signals.len());
}

#[test]
fn any_rate_and_a_late_receiver_will_do() {
    for hz in [8_000, 11_025, 48_000] {
        let audio = period(hz, 41, &[signal(TEXT, -20.0, 1_555.0)]);
        // The first ten seconds are missing, and nothing after the end is needed.
        let mut audio = audio[..hz as usize * 113].to_vec();
        audio[..hz as usize * 10].fill(0.0);
        let found = read(&audio, hz);
        assert_eq!(found.len(), 1, "{hz}: {found:?}");
        assert_eq!(found[0].text, TEXT);
    }
}

#[test]
fn noise_is_not_read() {
    for seed in 1..=8 {
        assert_eq!(read(&period(RATE, seed * 9_176_131, &[]), RATE), []);
    }
    assert_eq!(read(&[], RATE), []);
    assert_eq!(read(&vec![0.0; 480_000], RATE), []);
    assert_eq!(read(&vec![f32::NAN; 60_000], RATE), []);
    // A steady tone is not one either.
    let tone: Vec<f32> = (0..480_000)
        .map(|n| (TAU * 1_500.0 * f64::from(n) / 4_000.0).sin() as f32)
        .collect();
    assert_eq!(read(&tone, RATE), []);
}

#[test]
fn longer_calls_and_squares_are_read_over_two_periods() {
    let mut decoder = PeriodDecoder::default();
    let first = [
        signal("PJ4/K1ABC 37", -24.0, 1_450.0),
        signal("K1ABD FN31 23", -24.0, 1_500.0),
    ];
    let second = [
        signal("<PJ4/K1ABC> FN31AB 37", -24.0, 1_450.0),
        signal("<K1ABD> FN31CD 23", -24.0, 1_500.0),
        signal("<K1ABC/P> FN31EF 0", -24.0, 1_550.0),
    ];
    let mut texts = |signals: &[Signal], seed| -> Vec<String> {
        let found = decoder.decode(&period(RATE, seed, signals), rate(RATE));
        found.into_iter().map(|d| d.text).collect()
    };
    assert_eq!(texts(&first, 71), ["PJ4/K1ABC 37", "K1ABD FN31 23"]);
    assert_eq!(
        texts(&second, 72),
        [
            "<PJ4/K1ABC> FN31AB 37",
            "<K1ABD> FN31CD 23",
            "<...> FN31EF 0"
        ]
    );
}
