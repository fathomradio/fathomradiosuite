//! Finding RTTY signals without being told where or how they are keyed.

use fathomdigital_core::{ModeEncoder, SampleRate};
use fathomdigital_modes::rtty::{RttyConfig, RttyEncoder, RttySpeed};
use fathomdigital_modes::rtty_find::{Found, RttyFinder};

const TEXT: &str = "CQ CQ DE N0CALL N0CALL FN31 K";

fn config(speed: RttySpeed, shift_hz: f64, centre_hz: f64, reverse: bool) -> RttyConfig {
    RttyConfig {
        speed,
        shift_hz,
        centre_hz,
        reverse,
        unshift_on_space: true,
    }
}

fn encode(config: RttyConfig, text: &str, rate: SampleRate) -> Vec<f32> {
    let mut pcm = Vec::new();
    RttyEncoder::new(config)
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

fn find(air: &[f32], rate: SampleRate) -> Vec<Found> {
    let mut finder = RttyFinder::new();
    let mut out = Vec::new();
    for block in air.chunks(1234) {
        finder.push(block, rate, &mut out).unwrap();
    }
    finder.finish(&mut out).unwrap();
    out
}

/// Settings and text of every signal, by centre frequency.
fn signals(found: &[Found]) -> Vec<(RttyConfig, String)> {
    let mut all: Vec<(u32, RttyConfig, String)> = Vec::new();
    for item in found {
        match item {
            Found::Signal { id, config } => all.push((*id, *config, String::new())),
            Found::Text { id, text } => {
                let entry = all.iter_mut().find(|entry| entry.0 == *id).unwrap();
                entry.2.push_str(text);
            }
            Found::Lost { .. } => {}
        }
    }
    all.sort_by(|a, b| a.1.centre_hz.total_cmp(&b.1.centre_hz));
    all.into_iter().map(|(_, c, text)| (c, text)).collect()
}

fn assert_like(found: &RttyConfig, sent: &RttyConfig) {
    assert_eq!(found.speed, sent.speed, "{found:?} for {sent:?}");
    assert_eq!(found.reverse, sent.reverse, "{found:?} for {sent:?}");
    assert_eq!(found.shift_hz, sent.shift_hz, "{found:?} for {sent:?}");
    assert!(
        (found.centre_hz - sent.centre_hz).abs() < 12.0,
        "{found:?} for {sent:?}"
    );
}

#[test]
fn every_speed_shift_and_sideband_is_told_apart() {
    let text = [TEXT; 2].join(" ");
    let mut cases = Vec::new();
    for speed in RttySpeed::ALL {
        for (shift, centre) in [(170.0, 2210.0), (425.0, 1503.0), (850.0, 1700.0)] {
            for reverse in [false, true] {
                cases.push((config(speed, shift, centre, reverse), 8_000));
            }
        }
    }
    let usual = config(RttySpeed::Baud45, 170.0, 2210.0, false);
    cases.extend([(usual, 11_025), (usual, 48_000)]);
    let mut strays = 0;
    for (sent, hz) in cases {
        let rate = SampleRate::new(hz).unwrap();
        let mut air = Vec::new();
        mix(&mut air, &encode(sent, &text, rate), rate, 1.3, 1.0);
        add_noise(&mut air, sigma(rate, 6.0), 5);
        let found = signals(&find(&air, rate));
        assert_eq!(found.len(), 1, "{sent:?} at {hz}: {found:?}");
        assert_like(&found[0].0, &sent);
        // Noise just before a signal passes for a letter now and then.
        let extra = found[0].1.strip_suffix(text.as_str());
        let extra = extra.unwrap_or_else(|| panic!("{sent:?} at {hz}: {}", found[0].1));
        strays += extra.len();
    }
    assert!(strays <= 2, "{strays} letters before the signals");
}

#[test]
fn signals_side_by_side_are_read_at_once() {
    let rate = SampleRate::HZ_12K;
    let sent = [
        (config(RttySpeed::Baud45, 170.0, 700.0, false), 0.0, 1.0),
        (config(RttySpeed::Baud75, 170.0, 1100.0, false), 2.0, 0.4),
        (config(RttySpeed::Baud50, 425.0, 1700.0, true), 0.7, 0.7),
        (config(RttySpeed::Baud45, 170.0, 2600.0, false), 9.0, 0.25),
    ];
    let mut air = Vec::new();
    let mut texts = Vec::new();
    for (n, (config, at, level)) in sent.iter().enumerate() {
        let text = [format!("TEST {n} DE N0CALL"), TEXT.into(), TEXT.into()].join(" ");
        mix(&mut air, &encode(*config, &text, rate), rate, *at, *level);
        texts.push(text);
    }
    add_noise(&mut air, sigma(rate, 14.0), 11);
    let found = signals(&find(&air, rate));
    assert_eq!(found.len(), sent.len(), "{found:?}");
    for ((found, (config, ..)), text) in found.iter().zip(&sent).zip(&texts) {
        assert_like(&found.0, config);
        assert_eq!(&found.1, text);
    }
}

#[test]
fn a_weak_signal_is_found() {
    let rate = SampleRate::HZ_8K;
    let sent = config(RttySpeed::Baud45, 170.0, 1510.0, false);
    let text = [TEXT; 6].join(" ");
    for seed in 1..=4 {
        let mut air = Vec::new();
        mix(&mut air, &encode(sent, &text, rate), rate, 0.0, 1.0);
        add_noise(&mut air, sigma(rate, -3.0), seed);
        let found = signals(&find(&air, rate));
        assert_eq!(found.len(), 1, "seed {seed}: {found:?}");
        assert_like(&found[0].0, &sent);
        let whole = found[0].1.matches("N0CALL").count();
        assert!(whole >= 10, "seed {seed}: {}", found[0].1);
    }
}

#[test]
fn noise_and_other_signals_are_not_called_rtty() {
    let rate = SampleRate::HZ_8K;
    let minutes = |n: usize| vec![0.0_f32; rate.hz() as usize * 60 * n];
    assert!(find(&minutes(1), rate).is_empty());

    let mut noise = minutes(10);
    add_noise(&mut noise, 0.1, 3);
    assert_eq!(find(&noise, rate), []);

    // Two steady carriers 170 Hz apart, one keyed on and off as slow Morse is,
    // and one that sweeps through both tones' places.
    let tone = |hz: f64, n: usize| (std::f64::consts::TAU * hz * n as f64 / 8000.0).sin();
    let mut others = minutes(2);
    add_noise(&mut others, 0.02, 4);
    for (n, sample) in others.iter_mut().enumerate() {
        let keyed = if n / 640 % 3 == 0 { 0.0 } else { 1.0 };
        let sweep = 500.0 + (n as f64 / 8000.0) * 10.0;
        *sample += (0.2 * tone(1000.0, n)
            + 0.2 * tone(1170.0, n)
            + 0.2 * keyed * tone(2000.0, n)
            + 0.2 * tone(sweep, n)) as f32;
    }
    assert_eq!(find(&others, rate), []);
}

#[test]
fn a_signal_that_ends_is_let_go_and_one_that_returns_is_not_repeated() {
    let rate = SampleRate::HZ_8K;
    let sent = config(RttySpeed::Baud45, 170.0, 1000.0, false);
    let over = encode(sent, TEXT, rate);
    let mut air = Vec::new();
    mix(&mut air, &over, rate, 0.0, 1.0);
    mix(&mut air, &over, rate, 9.0, 1.0);
    mix(&mut air, &over, rate, 40.0, 1.0);
    mix(&mut air, &[0.0], rate, 70.0, 1.0);
    add_noise(&mut air, sigma(rate, 10.0), 8);
    let found = find(&air, rate);
    let heard: String = signals(&found).iter().map(|s| s.1.as_str()).collect();
    assert_eq!(heard.matches("FN31").count(), 3, "{found:?}");
    let count = |want: fn(&Found) -> bool| found.iter().filter(|item| want(item)).count();
    assert_eq!(count(|item| matches!(item, Found::Signal { .. })), 2);
    assert_eq!(count(|item| matches!(item, Found::Lost { .. })), 2);
}

#[test]
fn a_reset_and_a_bad_rate_are_handled() {
    let rate = SampleRate::HZ_8K;
    let pcm = encode(RttyConfig::new(RttySpeed::Baud45), TEXT, rate);
    let mut finder = RttyFinder::new();
    let mut out = Vec::new();
    finder.push(&pcm, rate, &mut out).unwrap();
    out.clear();
    finder.reset(&mut out);
    assert_eq!(out, [Found::Lost { id: 1 }]);
    finder.finish(&mut out).unwrap();
    assert_eq!(out.len(), 1);
    assert!(finder
        .push(&pcm, SampleRate::new(3_000).unwrap(), &mut out)
        .is_err());
    finder.push(&[f32::NAN; 100], rate, &mut out).unwrap();
}
