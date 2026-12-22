//! Finding PSK signals without being told where or how they are keyed.

use fathomdigital_core::{ModeEncoder, SampleRate};
use fathomdigital_modes::psk::{PskConfig, PskEncoder, PskSpeed};
use fathomdigital_modes::psk_find::{PskFinder, PskSignal};
use fathomdigital_modes::rtty_find::Found;

const TEXT: &str = "CQ CQ de N0CALL N0CALL FN31 pse k";
const RATE: SampleRate = SampleRate::HZ_8K;

fn config(speed: PskSpeed, quadrature: bool, centre_hz: f64, reverse: bool) -> PskConfig {
    PskConfig {
        speed,
        quadrature,
        centre_hz,
        reverse,
    }
}

fn encode(config: PskConfig, text: &str, rate: SampleRate) -> Vec<f32> {
    let mut pcm = Vec::new();
    PskEncoder::new(config)
        .encode(text, rate, &mut pcm)
        .unwrap();
    pcm
}

/// Add `signal` into `air` from `at` seconds.
fn mix(air: &mut Vec<f32>, signal: &[f32], rate: SampleRate, at: f64, level: f32) {
    let start = (at * f64::from(rate.hz())) as usize;
    air.resize(air.len().max(start + signal.len()), 0.0);
    for (sum, sample) in air[start..].iter_mut().zip(signal) {
        *sum += sample * level;
    }
}

/// White noise from a fixed seed with the given deviation.
fn add_noise(air: &mut [f32], sigma: f64, mut seed: u64) {
    let mut uniform = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    for sample in air {
        let radius = (-2.0 * (1.0 - uniform()).ln()).sqrt();
        *sample += (sigma * radius * (std::f64::consts::TAU * uniform()).cos()) as f32;
    }
}

/// Deviation of noise that puts a full-level signal `snr_db` above it in 2500 Hz.
fn sigma(rate: SampleRate, snr_db: f64) -> f64 {
    (0.125 / 10f64.powf(snr_db / 10.0) * f64::from(rate.hz()) / 2.0 / 2500.0).sqrt()
}

fn find(air: &[f32], rate: SampleRate) -> Vec<(PskSignal, String)> {
    let mut finder = PskFinder::new();
    let mut found = Vec::new();
    for block in air.chunks(1234) {
        finder.push(block, rate, &mut found).unwrap();
    }
    finder.finish(&mut found).unwrap();
    let mut all: Vec<(u32, PskSignal, String)> = Vec::new();
    for item in found {
        match item {
            Found::Signal { id, config } => all.push((id, config, String::new())),
            Found::Text { id, text } => {
                let entry = all.iter_mut().find(|entry| entry.0 == id).unwrap();
                entry.2.push_str(&text);
            }
            Found::Lost { .. } => {}
        }
    }
    all.sort_by(|a, b| a.1.config.centre_hz.total_cmp(&b.1.config.centre_hz));
    all.into_iter().map(|(_, s, text)| (s, text)).collect()
}

fn assert_like(found: &PskSignal, sent: &PskConfig) {
    let got = found.config;
    assert_eq!(got.speed, sent.speed, "{got:?} for {sent:?}");
    assert_eq!(got.quadrature, sent.quadrature, "{got:?} for {sent:?}");
    if sent.quadrature {
        assert_eq!(got.reverse, sent.reverse, "{got:?} for {sent:?}");
    }
    let off = (got.centre_hz - sent.centre_hz).abs();
    assert!(off < 0.05 * sent.speed.baud(), "{got:?} for {sent:?}");
}

#[test]
fn every_speed_and_kind_is_told_apart() {
    for speed in PskSpeed::ALL {
        for (quadrature, reverse, hz) in [
            (false, false, 8_000),
            (true, false, 11_025),
            (true, true, 48_000),
        ] {
            let rate = SampleRate::new(hz).unwrap();
            let sent = config(speed, quadrature, 1317.0, reverse);
            // The faster the signal, the more text fits in the same time.
            let repeats = (speed.baud() / 31.25 / 2.0).ceil() as usize + 1;
            let text = vec![TEXT; repeats].join(" ");
            let mut air = Vec::new();
            mix(&mut air, &encode(sent, &text, rate), rate, 1.3, 1.0);
            air.extend(vec![0.0; rate.hz() as usize]);
            let snr = 2.0 + 10.0 * (speed.baud() / 31.25).log10();
            add_noise(&mut air, sigma(rate, snr), 5);
            let found = find(&air, rate);
            assert_eq!(found.len(), 1, "{sent:?}: {found:?}");
            assert_like(&found[0].0, &sent);
            assert!(found[0].1.contains(&text), "{sent:?}: {:?}", found[0].1);
            // A few strays may print while the squelch closes.
            assert!(found[0].1.len() <= text.len() + 6, "{:?}", found[0].1);
        }
    }
}

#[test]
fn a_busy_band_is_read_at_once() {
    use PskSpeed::{Baud125, Baud31, Baud63};
    let sent = [
        (config(Baud31, false, 420.0, false), 0.0, 1.0),
        // Two stations as close as they work in practice, one far weaker.
        (config(Baud31, false, 480.0, false), 1.7, 0.2),
        (config(Baud31, true, 700.0, false), 0.4, 0.5),
        (config(Baud63, false, 1000.0, false), 3.0, 0.4),
        (config(Baud125, false, 1400.0, false), 2.0, 0.8),
        (config(Baud31, false, 1800.0, false), 12.0, 0.3),
        (config(Baud31, true, 2100.0, true), 6.0, 0.6),
    ];
    let mut air = Vec::new();
    let mut texts = Vec::new();
    for (n, (config, at, level)) in sent.iter().enumerate() {
        let text = format!("test {n} de N0CALL {}", [TEXT; 3].join(" "));
        mix(&mut air, &encode(*config, &text, RATE), RATE, *at, *level);
        texts.push(text);
    }
    add_noise(&mut air, sigma(RATE, 15.0), 11);
    let found = find(&air, RATE);
    assert_eq!(found.len(), sent.len(), "{found:#?}");
    for (((got, text), (want, _, level)), sent_text) in found.iter().zip(&sent).zip(&texts) {
        assert_like(got, want);
        // The weak one loses its first word to its strong neighbour.
        let whole = if *level < 0.25 { "de N0CALL" } else { "test" };
        let sent_text = &sent_text[sent_text.find(whole).unwrap()..sent_text.len() - 1];
        assert!(text.contains(sent_text), "{want:?}: {text:?}");
        // The shaping takes a quarter of the power, more or less.
        let snr = 15.0 + 20.0 * f64::from(*level).log10();
        assert!((f64::from(got.snr_db) - snr).abs() < 4.0, "{got:?}, {snr}");
    }
}

#[test]
fn a_weak_signal_is_found() {
    for quadrature in [false, true] {
        let sent = config(PskSpeed::Baud31, quadrature, 1500.0, false);
        let mut air = encode(sent, &[TEXT; 3].join(" "), RATE);
        add_noise(&mut air, sigma(RATE, -8.0), 21);
        let found = find(&air, RATE);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_like(&found[0].0, &sent);
        assert!(found[0].1.contains("N0CALL"), "{:?}", found[0].1);
        assert!((found[0].0.snr_db + 8.0).abs() < 3.0, "{:?}", found[0].0);
    }
}

/// Morse keyed at `wpm` words a minute with soft edges.
fn morse(hz: f64, wpm: f64, seconds: f64) -> Vec<f32> {
    // "cq de n0call" over and over, in units: 1 on, 0 off.
    let words = "-.-. --.-/-.. ./-. ----- -.-. .- .-.. .-../";
    let mut units = Vec::new();
    for mark in words.chars() {
        match mark {
            '.' => units.extend([1.0, 0.0]),
            '-' => units.extend([1.0, 1.0, 1.0, 0.0]),
            ' ' => units.extend([0.0; 2]),
            _ => units.extend([0.0; 6]),
        }
    }
    let rate = f64::from(RATE.hz());
    let unit = 1.2 / wpm * rate;
    let mut level = 0.0;
    (0..(seconds * rate) as usize)
        .map(|n| {
            let on: f64 = units[(n as f64 / unit) as usize % units.len()];
            level += (on - level) / (0.004 * rate);
            (0.5 * level * (std::f64::consts::TAU * hz * n as f64 / rate).sin()) as f32
        })
        .collect()
}

#[test]
fn noise_carriers_and_other_modes_are_not_psk() {
    use fathomdigital_modes::open_encoder;
    let hz = f64::from(RATE.hz());
    let seconds = 120.0;
    // Noise alone, a steady carrier and one keyed with even dots.
    let quiet = vec![0.0; (seconds * hz) as usize];
    let carriers: Vec<f32> = (0..quiet.len())
        .map(|n| {
            let t = n as f64 / hz;
            let dots = f64::from(t.fract() * 10.0 % 1.0 < 0.5);
            let tone = |f: f64| (std::f64::consts::TAU * f * t).sin();
            (0.3 * tone(500.0) + 0.3 * dots * tone(800.0)) as f32
        })
        .collect();
    let mut cw = quiet.clone();
    for (n, wpm) in [13.0, 18.0, 22.0, 25.0, 30.0, 36.0, 45.0]
        .iter()
        .enumerate()
    {
        mix(
            &mut cw,
            &morse(500.0 + 300.0 * n as f64, *wpm, seconds),
            RATE,
            0.0,
            0.5,
        );
    }
    let mut others = quiet.clone();
    for id in ["rtty-45", "rtty-75", "packet-300", "packet-1200"] {
        let mut pcm = Vec::new();
        let text = if id.starts_with("rtty") {
            [TEXT; 20].join(" ")
        } else {
            "N0CALL>N0CALL:hello".into()
        };
        let mut encoder = open_encoder(id).unwrap();
        encoder.encode(&text, RATE, &mut pcm).unwrap();
        let at = others.len() as f64 / hz;
        mix(&mut others, &pcm, RATE, at, 0.6);
    }
    std::thread::scope(|scope| {
        for (name, air) in [
            ("noise", quiet),
            ("carriers", carriers),
            ("morse", cw),
            ("others", others),
        ] {
            scope.spawn(move || {
                for (snr, seed) in [(10.0, 9), (25.0, 12)] {
                    let mut air = air.clone();
                    add_noise(&mut air, sigma(RATE, snr), seed);
                    assert_eq!(find(&air, RATE), [], "{name} at {snr} dB");
                }
            });
        }
    });
}

#[test]
fn a_signal_that_goes_is_lost_and_found_again_without_repeats() {
    let sent = config(PskSpeed::Baud63, false, 900.0, false);
    let mut air = encode(sent, TEXT, RATE);
    air.extend(vec![0.0; 15 * RATE.hz() as usize]);
    air.extend(encode(sent, "n0call tu 73", RATE));
    air.extend(vec![0.0; RATE.hz() as usize]);
    add_noise(&mut air, sigma(RATE, 10.0), 3);
    let mut finder = PskFinder::new();
    let mut found = Vec::new();
    finder.push(&air, RATE, &mut found).unwrap();
    finder.finish(&mut found).unwrap();
    let texts: String = found
        .iter()
        .filter_map(|item| match item {
            Found::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(texts.matches(TEXT).count(), 1, "{texts:?}");
    assert_eq!(texts.matches("n0call tu 73").count(), 1, "{texts:?}");
    assert!(texts.len() < TEXT.len() + 12 + 8, "{texts:?}");
    let lost = |item: &&Found<PskSignal>| matches!(item, Found::Lost { id: 1 });
    assert_eq!(found.iter().filter(lost).count(), 1);

    let mut finder = PskFinder::new();
    let low = SampleRate::new(6_000).unwrap();
    assert!(finder.push(&air[..10], low, &mut found).is_err());
}
