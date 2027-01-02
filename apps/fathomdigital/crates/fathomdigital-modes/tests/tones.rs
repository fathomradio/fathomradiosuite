//! DominoEX, THOR, MFSK, Olivia, Contestia and MT63 against golden recordings and made-up trouble.
//!
//! Rebuild the recordings with
//! `cargo test -p fathomdigital-modes --test tones -- --ignored write`.

use std::f64::consts::TAU;
use std::path::PathBuf;

use fathomdigital_core::{ModeDecoder, ModeEncoder, SampleRate};
use fathomdigital_modes::tones::{Tones, TonesConfig, TonesDecoder, TonesEncoder};

const TEXT: &str = "CQ CQ de N0CALL N0CALL FN31 pse k";
const RATE: SampleRate = SampleRate::HZ_8K;

fn config(id: &str) -> TonesConfig {
    TonesConfig::new(Tones::ALL.into_iter().find(|mode| mode.id == id).unwrap())
}

/// The text as the mode can show it. Contestia has no small letters.
fn shown(id: &str, text: &str) -> String {
    if id.starts_with("contestia") {
        text.to_uppercase()
    } else {
        text.into()
    }
}

fn vector(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/vectors")
        .join(name)
}

fn encode(config: TonesConfig, text: &str, rate: SampleRate) -> Vec<f32> {
    let mut pcm = Vec::new();
    TonesEncoder::new(config)
        .encode(text, rate, &mut pcm)
        .unwrap();
    pcm
}

fn decode(config: TonesConfig, pcm: &[f32], rate: SampleRate) -> String {
    let mut decoder = TonesDecoder::new(config);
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
        radius * (TAU * self.uniform()).cos()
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

/// How many dB weaker a signal is than the tone that noise is set for, because
/// its tones lie over each other.
fn weaker(pcm: &[f32]) -> f64 {
    let power = pcm.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / pcm.len() as f64;
    10.0 * (0.125 / power).log10()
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

/// Silence around it, as on the air.
fn between(pcm: &[f32], rate: SampleRate) -> Vec<f32> {
    let pause = vec![0.0; rate.hz() as usize];
    [&pause, pcm, &pause].concat()
}

#[test]
fn every_mode_reads_what_it_sends() {
    for mode in Tones::ALL {
        let config = TonesConfig::new(mode);
        let read = decode(config, &encode(config, TEXT, RATE), RATE);
        assert_eq!(read, shown(mode.id, TEXT), "{}", mode.id);
    }
}

#[test]
fn golden_recordings_decode_and_still_match_the_encoder() {
    for mode in Tones::ALL {
        let wav = vector(&format!("{}.wav", mode.id));
        let mut wav = hound::WavReader::open(&wav).unwrap();
        let pcm: Vec<f32> = (wav.samples::<i16>())
            .map(|s| f32::from(s.unwrap()) / 32_768.0)
            .collect();
        let text = std::fs::read_to_string(vector(&format!("{}.txt", mode.id))).unwrap();
        let config = TonesConfig::new(mode);
        assert_eq!(decode(config, &pcm, RATE), text.trim_end(), "{}", mode.id);
        let again = encode(config, text.trim_end(), RATE);
        assert_eq!(again.len(), pcm.len());
        assert!(again.iter().zip(&pcm).all(|(a, b)| (a - b).abs() < 1e-3));
    }
}

const EVERY_KIND: [&str; 13] = [
    "dominoex-8",
    "dominoex-16",
    "thor-16",
    "mfsk8",
    "mfsk16",
    "mfsk31",
    "mfsk32",
    "olivia-8-250",
    "olivia-32-1000",
    "contestia-8-250",
    "contestia-32-1000",
    "mt63-500-long",
    "mt63-1000-short",
];

#[test]
fn every_rate_and_place_reads() {
    for id in EVERY_KIND {
        for (hz, centre_hz) in [
            (8_000, 700.0),
            (11_025, 2_400.0),
            (44_100, 1_000.0),
            (48_000, 2_000.0),
        ] {
            let rate = SampleRate::new(hz).unwrap();
            let config = TonesConfig {
                centre_hz,
                ..config(id)
            };
            let read = decode(config, &encode(config, TEXT, rate), rate);
            assert_eq!(read, shown(id, TEXT), "{id} {hz}");
        }
    }
}

#[test]
fn a_signal_beside_the_chosen_place_is_read_and_located() {
    for (id, off) in [
        ("dominoex-11", 45.0),
        ("dominoex-4", -30.0),
        ("thor-11", -40.0),
        ("mfsk16", 25.0),
        ("mfsk16", -29.0),
        ("mfsk8", 14.0),
        ("olivia-4-250", 110.0),
        ("olivia-8-250", -55.0),
        ("olivia-32-1000", 30.0),
        ("contestia-4-250", 110.0),
        ("contestia-16-500", -45.0),
        ("mt63-500-short", -14.0),
        ("mt63-1000-long", 27.0),
    ] {
        let config = config(id);
        let beside = TonesConfig {
            centre_hz: config.centre_hz + off,
            ..config
        };
        let pcm = encode(beside, &[TEXT; 3].join(" "), RATE);
        let pcm = with_noise(&pcm, RATE, -5.0 + weaker(&pcm), 3);
        let mut decoder = TonesDecoder::new(config);
        let mut out = Vec::new();
        decoder.push_samples(&pcm, RATE, &mut out).unwrap();
        let read: String = out.iter().map(|event| event.text.as_str()).collect();
        assert!(
            distance(&read, &shown(id, &[TEXT; 3].join(" "))) < 3,
            "{id}: {read:?}"
        );
        let found = f64::from(out.last().unwrap().offset_hz.unwrap());
        assert!((found - beside.centre_hz).abs() < 6.0, "{id}: {found}");
    }
}

/// Play faster by `millionths` and move up by `drift` Hz a second.
fn off(pcm: &[f32], millionths: f64, drift: f64) -> Vec<f32> {
    let mut at = 0.0;
    let mut played = Vec::new();
    while (at as usize) + 1 < pcm.len() {
        let (n, part) = (at as usize, (at % 1.0) as f32);
        played.push(pcm[n] + (pcm[n + 1] - pcm[n]) * part);
        at += 1.0 + millionths / 1e6;
    }
    // The same a quarter of a turn later, by the usual filter for that.
    let taps: Vec<(usize, f32)> = (1..64)
        .step_by(2)
        .map(|n| {
            let window = (TAU / 4.0 * n as f64 / 64.0).cos().powi(2);
            (n, (4.0 / TAU / n as f64 * window) as f32)
        })
        .collect();
    let of = |n: Option<usize>| n.and_then(|n| played.get(n)).copied().unwrap_or(0.0);
    (0..played.len())
        .map(|n| {
            let late: f32 = (taps.iter())
                .map(|(off, tap)| tap * (of(n.checked_sub(*off)) - of(Some(n + off))))
                .sum();
            let seconds = n as f64 / f64::from(RATE.hz());
            let turn = TAU / 2.0 * drift * seconds * seconds;
            played[n] * turn.cos() as f32 - late * turn.sin() as f32
        })
        .collect()
}

#[test]
fn clocks_that_are_off_and_drift_are_followed() {
    for id in EVERY_KIND {
        let config = config(id);
        let long = shown(id, &[TEXT; 4].join(" "));
        let pcm = encode(config, &long, RATE);
        for (millionths, drift) in [(200.0, 0.0), (-200.0, 0.0), (0.0, 0.15), (0.0, -0.15)] {
            let read = decode(config, &off(&pcm, millionths, drift), RATE);
            assert!(
                distance(&read, &long) < 4,
                "{id} {millionths} {drift}: {read}"
            );
        }
    }
}

#[test]
fn blocks_of_noise_after_a_signal_are_not_text() {
    for id in ["olivia-8-250", "contestia-8-250", "contestia-32-1000"] {
        let pcm = encode(config(id), TEXT, RATE);
        let pcm = [pcm, vec![0.0; 80_000]].concat();
        for seed in 1..=3 {
            let heard = with_noise(&pcm, RATE, 0.0, seed * 77);
            let read = decode(config(id), &heard, RATE);
            let more = read.strip_prefix(&shown(id, TEXT));
            assert!(more.is_some_and(|more| more.len() < 2), "{id}: {read:?}");
        }
    }
}

#[test]
fn lower_sideband_reads_when_reversed() {
    for id in EVERY_KIND {
        let usual = config(id);
        let reverse = TonesConfig {
            reverse: true,
            ..usual
        };
        let pcm = encode(reverse, TEXT, RATE);
        let text = shown(id, TEXT);
        assert_eq!(decode(reverse, &pcm, RATE), text, "{id}");
        assert_ne!(decode(usual, &pcm, RATE), text, "{id}");
    }
}

/// Other programs begin MT63 with two seconds of its outer tones.
#[test]
fn mt63_after_two_steady_tones_loses_no_letter() {
    for id in ["mt63-500-short", "mt63-1000-short", "mt63-2000-long"] {
        let config = config(id);
        let half = config.mode.width_hz() / 2.0;
        let hz = f64::from(RATE.hz());
        let mut pcm: Vec<f32> = (0..16_000)
            .map(|n| {
                let tone = |hz_off: f64| {
                    (TAU * (config.centre_hz + hz_off) * f64::from(n) / hz).sin() as f32
                };
                0.1 * (tone(-half) + tone(half * 63.0 / 64.0))
            })
            .collect();
        pcm.extend(encode(config, TEXT, RATE));
        let read = decode(config, &pcm, RATE);
        assert!(read.trim_start().starts_with(TEXT), "{id}: {read}");
    }
}

#[test]
fn reading_goes_on_after_a_gap() {
    for id in EVERY_KIND {
        let config = config(id);
        let text = shown(id, TEXT);
        let long = [TEXT; 8].join(" ");
        let mut pcm = encode(config, &long, RATE);
        let from = pcm.len() / 2;
        pcm.drain(from..from + 5_432);
        pcm[from - 8_000..from].fill(0.0);
        let read = decode(config, &pcm, RATE);
        assert!(
            read.starts_with(&text) && read.ends_with(&text),
            "{id}: {read}"
        );
    }
}

#[test]
fn text_outside_the_alphabet_is_refused_and_a_rate_must_hold_the_signal() {
    for mode in Tones::ALL {
        let config = TonesConfig::new(mode);
        let mut out = vec![0.5];
        let mut encoder = TonesEncoder::new(config);
        assert!(encoder.encode("\u{4e00}", RATE, &mut out).is_err());
        let place = TonesConfig {
            centre_hz: 60.0,
            ..config
        };
        assert!(TonesEncoder::new(place)
            .encode("K", RATE, &mut out)
            .is_err());
        assert_eq!(out, [0.5]);
        encoder.encode("K", RATE, &mut out).unwrap();
        assert!(out.iter().all(|sample| sample.abs() <= 0.501));
    }
}

#[test]
fn other_signals_and_noise_are_not_text() {
    let seconds = |s: usize| vec![0.0_f32; RATE.hz() as usize * s];
    let tone: Vec<f32> = (0..RATE.hz() as usize * 40)
        .map(|n| 0.5 * (TAU * 1_490.0 * n as f64 / 8_000.0).sin() as f32)
        .collect();
    let mut psk = fathomdigital_modes::psk_config("psk31").unwrap();
    psk.centre_hz = 1_500.0;
    let mut rtty = fathomdigital_modes::rtty::RttyConfig::new(
        fathomdigital_modes::rtty_speed("rtty-45").unwrap(),
    );
    rtty.centre_hz = 1_500.0;
    let (mut a, mut b) = (Vec::new(), Vec::new());
    let long = [TEXT; 6].join(" ");
    fathomdigital_modes::psk::PskEncoder::new(psk)
        .encode(&long, RATE, &mut a)
        .unwrap();
    fathomdigital_modes::rtty::RttyEncoder::new(rtty)
        .encode(&long, RATE, &mut b)
        .unwrap();
    for mode in Tones::ALL {
        let config = TonesConfig::new(mode);
        for (name, pcm) in [
            ("noise", with_noise(&seconds(120), RATE, 0.0, 5)),
            (
                "silence, then noise",
                [seconds(20), with_noise(&seconds(60), RATE, 0.0, 8)].concat(),
            ),
            ("tone", with_noise(&tone, RATE, 10.0, 6)),
            ("psk", with_noise(&a, RATE, 10.0, 7)),
            ("rtty", with_noise(&b, RATE, 10.0, 7)),
        ] {
            let read = decode(config, &pcm, RATE);
            assert!(read.chars().count() < 10, "{} {name}: {read:?}", mode.id);
        }
    }
}

#[test]
#[ignore = "writes the golden recordings"]
fn write() {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE.hz(),
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    for mode in Tones::ALL {
        let path = vector(&format!("{}.wav", mode.id));
        let mut wav = hound::WavWriter::create(path, spec).unwrap();
        for sample in encode(TonesConfig::new(mode), "CQ de N0CALL FN31", RATE) {
            wav.write_sample((sample * 32_768.0).round() as i16)
                .unwrap();
        }
        wav.finalize().unwrap();
        std::fs::write(
            vector(&format!("{}.txt", mode.id)),
            shown(mode.id, "CQ de N0CALL FN31\n"),
        )
        .unwrap();
    }
}

#[test]
#[ignore = "prints how weak a signal can be"]
fn weak() {
    let text = [TEXT; 6].join(" ");
    for mode in Tones::ALL {
        let config = TonesConfig::new(mode);
        let pcm = encode(config, &text, RATE);
        let pcm = between(&pcm, RATE);
        print!("{:12}", mode.id);
        for snr in [-6.0, -8.0, -10.0, -12.0, -14.0, -16.0, -18.0] {
            let wrong: usize = (1..=3)
                .map(|seed| {
                    distance(
                        &decode(config, &with_noise(&pcm, RATE, snr, seed * 77), RATE),
                        &text,
                    )
                })
                .sum();
            print!(
                " {snr}: {:5.1}%",
                100.0 * wrong as f64 / 3.0 / text.len() as f64
            );
        }
        println!();
    }
}

#[test]
#[ignore = "prints what noise reads as"]
fn noise() {
    for mode in Tones::ALL {
        let quiet = vec![0.0; RATE.hz() as usize * 300];
        let read = decode(
            TonesConfig::new(mode),
            &with_noise(&quiet, RATE, 0.0, 5),
            RATE,
        );
        println!("{:12} {} {read:?}", mode.id, read.chars().count());
    }
}

#[test]
#[ignore = "prints how weak Olivia, Contestia and MT63 can be"]
fn weak_with_code() {
    let text = [TEXT; 3].join(" ").to_uppercase();
    let rows = (Tones::ALL.into_iter()).filter(|mode| {
        ["olivia", "contestia", "mt63"]
            .iter()
            .any(|name| mode.id.starts_with(name))
    });
    let lines = rows.map(|mode| {
        let text = text.clone();
        std::thread::spawn(move || {
            let config = TonesConfig::new(mode);
            let pcm = encode(config, &text, RATE);
            let weaker = weaker(&pcm);
            let pcm = between(&pcm, RATE);
            let mut line = format!("{:15}", mode.id);
            for snr in [-11.0, -12.0, -13.0, -14.0, -15.0, -16.0] {
                let wrong: usize = (1..=6)
                    .map(|seed| {
                        let heard = with_noise(&pcm, RATE, snr + weaker, seed * 77);
                        distance(&decode(config, &heard, RATE), &text)
                    })
                    .sum();
                let share = 100.0 * wrong as f64 / 6.0 / text.len() as f64;
                line += &format!(" {snr}:{share:5.1}%");
            }
            line
        })
    });
    for line in lines.collect::<Vec<_>>() {
        println!("{}", line.join().unwrap());
    }
}
