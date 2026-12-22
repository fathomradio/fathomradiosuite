//! PSK31 and its faster forms against golden recordings and synthetic
//! impairments.
//!
//! Rebuild the recordings with
//! `cargo test -p fathomdigital-modes --test psk -- --ignored write`.

use std::f64::consts::TAU;
use std::path::PathBuf;

use fathomdigital_core::{ModeDecoder, ModeEncoder, SampleRate};
use fathomdigital_modes::psk::{PskConfig, PskDecoder, PskEncoder, PskSpeed};

const TEXT: &str = "CQ CQ de N0CALL N0CALL FN31 pse k";
const RATE: SampleRate = SampleRate::HZ_8K;

fn configs() -> impl Iterator<Item = PskConfig> {
    PskSpeed::ALL
        .into_iter()
        .flat_map(|speed| [false, true].map(|quadrature| PskConfig::new(speed, quadrature)))
}

fn vector(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/vectors")
        .join(name)
}

fn encode(config: PskConfig, text: &str, rate: SampleRate) -> Vec<f32> {
    let mut pcm = Vec::new();
    PskEncoder::new(config)
        .encode(text, rate, &mut pcm)
        .unwrap();
    pcm
}

fn decode(config: PskConfig, pcm: &[f32], rate: SampleRate) -> String {
    let mut decoder = PskDecoder::new(config);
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

#[test]
fn golden_recordings_decode_and_still_match_the_encoder() {
    for config in configs() {
        let name = config.id();
        let mut reader = hound::WavReader::open(vector(&format!("{name}.wav"))).unwrap();
        assert_eq!(reader.spec().sample_rate, RATE.hz());
        let stored: Vec<i16> = reader.samples().map(Result::unwrap).collect();
        let text = std::fs::read_to_string(vector(&format!("{name}.txt"))).unwrap();
        let text = text.trim_end();

        let pcm: Vec<f32> = stored.iter().map(|s| f32::from(*s) / 32767.0).collect();
        assert_eq!(decode(config, &pcm, RATE), text, "{name}");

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
    for config in configs() {
        let name = config.id();
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: RATE.hz(),
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(vector(&format!("{name}.wav")), spec).unwrap();
        for sample in encode(config, TEXT, RATE) {
            writer
                .write_sample((sample * 32767.0).round() as i16)
                .unwrap();
        }
        writer.finalize().unwrap();
        std::fs::write(vector(&format!("{name}.txt")), format!("{TEXT}\n")).unwrap();
    }
}

#[test]
fn tones_sidebands_and_rates_are_parameters() {
    let text = "RST 599 = n0call/p (FN31)\n~73!";
    for config in configs() {
        for (centre_hz, reverse, rate) in [
            (700.0, true, 11_025),
            (1500.0, false, 48_000),
            (2000.0, true, 12_000),
        ] {
            let config = PskConfig {
                centre_hz,
                reverse,
                ..config
            };
            let rate = SampleRate::new(rate).unwrap();
            let pcm = encode(config, text, rate);
            assert_eq!(decode(config, &pcm, rate), text, "{config:?} at {rate:?}");
        }
    }
}

/// Lower sideband turns the audio's phase changes round. BPSK does not mind.
#[test]
fn only_qpsk_needs_the_right_sideband() {
    for quadrature in [false, true] {
        let config = PskConfig::new(PskSpeed::Baud31, quadrature);
        let other = PskConfig {
            reverse: true,
            ..config
        };
        let heard = decode(other, &encode(config, TEXT, RATE), RATE);
        assert_eq!(heard == TEXT, !quadrature, "{heard}");
    }
}

/// Share of characters wrong over four runs of noise.
fn error_rate(config: PskConfig, snr_db: f64) -> f64 {
    let text = [TEXT; 4].join(" ");
    let pcm = encode(config, &text, RATE);
    let errors: usize = (1..=4)
        .map(|seed| {
            distance(
                &text,
                &decode(config, &with_noise(&pcm, RATE, snr_db, seed), RATE),
            )
        })
        .sum();
    errors as f64 / (4 * text.len()) as f64
}

#[test]
fn a_signal_in_noise_is_read() {
    for (speed, quadrature, snr_db) in [
        (PskSpeed::Baud31, false, -9.0),
        (PskSpeed::Baud31, true, -9.0),
        (PskSpeed::Baud125, false, -3.0),
        (PskSpeed::Baud500, false, 3.0),
    ] {
        let rate = error_rate(PskConfig::new(speed, quadrature), snr_db);
        assert!(
            rate < 0.02,
            "{speed:?} {quadrature}: {rate:.3} wrong at {snr_db} dB"
        );
    }
}

/// `cargo test --release -p fathomdigital-modes --test psk -- --ignored --nocapture table`
#[test]
#[ignore = "prints a table"]
fn table_of_errors_by_noise() {
    for config in configs() {
        let baud_db = 10.0 * (config.speed.baud() / 31.25).log10();
        let row: Vec<String> = [-13.0, -12.0, -11.0, -10.0, -9.0, -8.0]
            .iter()
            .map(|snr| format!("{:5.1}%", 100.0 * error_rate(config, snr + baud_db)))
            .collect();
        println!(
            "{:8} from {:5.1} dB: {}",
            config.id(),
            baud_db - 13.0,
            row.join(" ")
        );
    }
}

#[test]
fn noise_silence_and_other_signals_print_almost_nothing() {
    let minutes = 10;
    let hz = RATE.hz() as usize;
    let quiet = vec![0.0; hz * 60 * minutes];
    let noise = with_noise(&quiet, RATE, 0.0, 9);
    let carrier: Vec<f32> = (0..hz * 60)
        .map(|n| (0.5 * (TAU * 1003.0 * n as f64 / hz as f64).sin()) as f32)
        .collect();
    for quadrature in [false, true] {
        let config = PskConfig::new(PskSpeed::Baud31, quadrature);
        assert_eq!(decode(config, &quiet[..hz * 60], RATE), "");
        assert_eq!(decode(config, &carrier, RATE), "");
        let printed = decode(config, &noise, RATE);
        assert!(printed.len() < minutes, "{quadrature}: {printed:?}");
    }
}

/// `pcm` with its carrier moved by a changing amount: `start` hertz, then
/// `drift` more each second.
fn off_tune(config: PskConfig, text: &str, start: f64, drift: f64) -> Vec<f32> {
    // Two carriers a quarter turn apart make a complex signal to turn.
    let at = |centre_hz: f64| {
        let moved = PskConfig {
            centre_hz,
            ..config
        };
        encode(moved, text, RATE)
    };
    if drift == 0.0 {
        return at(config.centre_hz + start);
    }
    // Slow drift, in steps too small to notice: 50 ms pieces of recordings
    // that all share the same symbols, chosen so the phase carries on.
    let hz = f64::from(RATE.hz());
    let low = at(config.centre_hz);
    let mut phase = 0.0;
    // Shift by mixing up and filtering is more than this needs: the signal is
    // narrow, so its quadrature part is itself a quarter cycle earlier.
    let quarter = hz / config.centre_hz / 4.0;
    assert_eq!(quarter.fract(), 0.0);
    let quarter = quarter as usize;
    (0..low.len())
        .map(|n| {
            let (i, q) = (
                f64::from(low[n]),
                f64::from(n.checked_sub(quarter).map_or(0.0, |n| low[n])),
            );
            let out = i * f64::cos(phase) - q * f64::sin(phase);
            phase += TAU * (start + drift * n as f64 / hz) / hz;
            out as f32
        })
        .collect()
}

#[test]
fn mistuning_drift_and_a_wrong_clock_are_tolerated() {
    let long = [TEXT; 6].join(" ");
    for (quadrature, off) in [(false, 5.0), (true, 2.0)] {
        let config = PskConfig::new(PskSpeed::Baud31, quadrature);
        for off in [-off, off] {
            let pcm = with_noise(&off_tune(config, TEXT, off, 0.0), RATE, -5.0, 3);
            assert_eq!(decode(config, &pcm, RATE), TEXT, "{off} Hz off");
            // Drifting away at 6 Hz a minute, for longer than 40 s.
            let pcm = off_tune(config, &long, 0.0, off.signum() * 0.1);
            assert!(pcm.len() > 40 * RATE.hz() as usize);
            let heard = decode(config, &with_noise(&pcm, RATE, -3.0, 4), RATE);
            assert_eq!(heard, long, "drift {off}");
        }
        // 500 parts in a million, several times what a sound card is off by.
        let pcm = with_noise(
            &encode(config, &long, SampleRate::HZ_48K),
            SampleRate::HZ_48K,
            -5.0,
            5,
        );
        for hz in [47_976, 48_024] {
            let rate = SampleRate::new(hz).unwrap();
            assert_eq!(decode(config, &pcm, rate), long, "{hz} Hz clock");
        }
    }
}

#[test]
fn a_neighbour_and_a_second_transmission_do_not_disturb_the_text() {
    for quadrature in [false, true] {
        let config = PskConfig::new(PskSpeed::Baud31, quadrature);
        let near = PskConfig {
            centre_hz: config.centre_hz + 70.0,
            ..config
        };
        // The neighbour is 12 dB stronger.
        let mut pcm: Vec<f32> = encode(config, TEXT, RATE).iter().map(|s| s / 4.0).collect();
        let other = encode(near, &[TEXT; 2].join(" "), RATE);
        for (sample, more) in pcm.iter_mut().zip(other) {
            *sample += more;
        }
        assert_eq!(decode(config, &pcm, RATE), TEXT);

        // Nor does a distant one add to it after the signal has gone.
        for speed in [PskSpeed::Baud31, PskSpeed::Baud63] {
            let config = PskConfig {
                speed,
                centre_hz: 1_800.0,
                ..config
            };
            let mut pcm = encode(config, TEXT, RATE);
            let far = PskConfig::new(PskSpeed::Baud31, false);
            let other = encode(far, &[TEXT; 3].join(" "), RATE);
            pcm.resize(other.len(), 0.0);
            for (sample, more) in pcm.iter_mut().zip(other) {
                *sample = (*sample + more) / 2.0;
            }
            assert_eq!(decode(config, &pcm, RATE), TEXT, "{config:?}");
        }

        // Another station follows at once, its symbols out of step.
        let mut pcm = encode(config, TEXT, RATE);
        pcm.extend(vec![0.0; 4_100]);
        pcm.extend(encode(config, "n0call k", RATE));
        let heard = decode(config, &with_noise(&pcm, RATE, 0.0, 6), RATE);
        assert!(
            heard.starts_with(TEXT) && heard.ends_with("n0call k"),
            "{heard}"
        );
        assert!(heard.len() < TEXT.len() + 12, "{heard}");
    }
}

#[test]
fn bad_input_is_refused_or_ignored() {
    let config = PskConfig::new(PskSpeed::Baud31, false);
    let mut pcm = vec![1.0];
    assert!(PskEncoder::new(config)
        .encode("73 \u{e9}", RATE, &mut pcm)
        .is_err());
    for (speed, centre_hz, rate) in [
        (PskSpeed::Baud31, 20.0, 8_000),
        (PskSpeed::Baud31, f64::NAN, 8_000),
        (PskSpeed::Baud31, 3_900.0, 8_000),
        (PskSpeed::Baud500, 1_000.0, 6_000),
    ] {
        let bad = PskConfig {
            centre_hz,
            ..PskConfig::new(speed, false)
        };
        let rate = SampleRate::new(rate).unwrap();
        assert!(PskEncoder::new(bad).encode("CQ", rate, &mut pcm).is_err());
        assert!(PskDecoder::new(bad)
            .push_samples(&[0.0], rate, &mut Vec::new())
            .is_err());
    }
    assert_eq!(pcm, vec![1.0]);

    // A damaged sample does not deafen the decoder.
    let mut pcm = vec![f32::NAN, f32::INFINITY];
    pcm.extend(encode(config, TEXT, RATE));
    assert_eq!(decode(config, &pcm, RATE), TEXT);
}
