//! Receiver noise that is not CW must not open channels: static crashes,
//! the AGC pumping after them, and frequency-shift keyed signals. CW
//! stations in the same audio must still be read.

use fathom_core::{analyze_audio, render_audio, AnalyzeOptions, Station};

const RATE: u32 = 8000;
const SECONDS: f32 = 12.0;

struct Rng(u64);

impl Rng {
    fn uniform(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) as u32) as f32 / u32::MAX as f32
    }

    fn gaussian(&mut self) -> f32 {
        let a = self.uniform().clamp(1e-7, 1.0);
        let b = self.uniform();
        (-2.0 * a.ln()).sqrt() * (std::f32::consts::TAU * b).cos()
    }
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

/// Second-order high or low pass section, run in f64.
fn biquad(x: &mut [f64], f0: f64, high: bool) {
    let w = std::f64::consts::TAU * f0 / f64::from(RATE);
    let (s, c) = w.sin_cos();
    let alpha = s / (2.0 * std::f64::consts::FRAC_1_SQRT_2);
    let (b0, b1, b2) = if high {
        ((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0)
    } else {
        ((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0)
    };
    let (a0, a1, a2) = (1.0 + alpha, -2.0 * c, 1.0 - alpha);
    let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
    for v in x.iter_mut() {
        let y = (b0 * *v + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2) / a0;
        x2 = x1;
        x1 = *v;
        y2 = y1;
        y1 = y;
        *v = y;
    }
}

/// A receiver's 300-3300 Hz filter.
fn passband(x: &mut [f32]) {
    let mut d: Vec<f64> = x.iter().map(|&v| f64::from(v)).collect();
    for _ in 0..3 {
        biquad(&mut d, 300.0, true);
        biquad(&mut d, 3300.0, false);
    }
    for (v, y) in x.iter_mut().zip(d) {
        *v = y as f32;
    }
}

/// Fast attack, slow release: the gain drops on a crash and recovers over
/// a few hundred milliseconds, so the whole passband pumps.
fn agc(x: &mut [f32], reference: f32) {
    let rate = RATE as f32;
    let attack = (-1.0 / (0.002 * rate)).exp();
    let release = (-1.0 / (0.3 * rate)).exp();
    let mut power = reference * reference;
    for v in x.iter_mut() {
        let e = *v * *v;
        let k = if e > power { attack } else { release };
        power = k * power + (1.0 - k) * e;
        *v *= (reference / power.sqrt().max(1e-9)).min(1.0);
    }
}

/// Static crashes: broadband bursts with a decaying tail, at random times.
fn crashes(x: &mut [f32], per_sec: f32, amp: f32, seed: u64) {
    let mut rng = Rng(seed);
    let rate = RATE as f32;
    let mut t = 0.0f32;
    loop {
        t += -rng.uniform().max(1e-6).ln() / per_sec;
        let at = (t * rate) as usize;
        if at >= x.len() {
            break;
        }
        let a = amp * (0.3 + 1.7 * rng.uniform());
        let tau = (0.003 + 0.02 * rng.uniform()) * rate;
        for i in 0..(tau * 5.0) as usize {
            if let Some(v) = x.get_mut(at + i) {
                *v += a * rng.gaussian() * (-(i as f32) / tau).exp();
            }
        }
    }
}

/// An 8-tone FSK signal, 6.25 Hz apart, 160 ms per symbol.
fn fsk(x: &mut [f32], base_hz: f32, amp: f32, seed: u64) {
    let mut rng = Rng(seed);
    let rate = RATE as f32;
    let symbol = (0.16 * rate) as usize;
    let start = (rng.uniform() * 0.5 * rate) as usize;
    let mut phase = 0.0f32;
    let mut tone = 0usize;
    for (i, v) in x.iter_mut().enumerate().skip(start) {
        if (i - start).is_multiple_of(symbol) {
            tone = (rng.uniform() * 8.0) as usize % 8;
        }
        let f = base_hz + 6.25 * tone as f32;
        phase = (phase + std::f32::consts::TAU * f / rate) % std::f32::consts::TAU;
        *v += amp * phase.sin();
    }
}

/// One step of a slow random wander: two one-pole low passes in a row.
fn wander(state: &mut [f32; 2], rng: &mut Rng, cutoff_hz: f32) -> f32 {
    let k = 1.0 - (-std::f32::consts::TAU * cutoff_hz / RATE as f32).exp();
    state[0] += k * (rng.gaussian() - state[0]);
    state[1] += k * (state[0] - state[1]);
    state[1]
}

/// Noise that stands out in a few narrow humps, each swelling and sinking on
/// its own, as a receiver hands it over from a fading band.
fn humps(x: &mut [f32], centers_hz: &[f32], seed: u64) {
    /// Cutoff and gain of the noise and of its swell.
    const CHAIN: [(f32, f32); 2] = [(80.0, 1.0), (1.0, 5.0)];
    for (k, center) in centers_hz.iter().enumerate() {
        let mut rng = Rng(seed * 101 + k as u64);
        let mut state = [[[0.0f32; 2]; 2]; 2];
        let hump: Vec<f32> = (0..x.len())
            .map(|n| {
                let w = std::f32::consts::TAU * center * n as f32 / RATE as f32;
                let mut part = |s: &mut [[f32; 2]; 2], (hz, gain): (f32, f32)| {
                    let re = gain * wander(&mut s[0], &mut rng, hz);
                    (re, gain * wander(&mut s[1], &mut rng, hz))
                };
                let [fast, slow] = &mut state;
                let (a, b) = part(fast, CHAIN[0]);
                let (c, d) = part(slow, CHAIN[1]);
                (a * w.cos() - b * w.sin()) * c.hypot(d)
            })
            .collect();
        let gain = 0.05 / rms(&hump);
        for (v, h) in x.iter_mut().zip(hump) {
            *v += gain * h;
        }
    }
}

fn station(text: &str, freq_hz: f32, wpm: f32, snr_db: f32, seed: u64) -> Station {
    Station {
        seed,
        ..Station::new(text, freq_hz, wpm, snr_db)
    }
}

/// Band noise (or CW in band noise) through the receiver, with the sound
/// card's own floor added after it.
fn receive(stations: &[Station], seed: u64, add: impl FnOnce(&mut [f32], f32)) -> Vec<f32> {
    let mut audio = if stations.is_empty() {
        let mut rng = Rng(seed);
        (0..(SECONDS * RATE as f32) as usize)
            .map(|_| 0.05 * rng.gaussian())
            .collect()
    } else {
        render_audio(stations, RATE, SECONDS, 0.05, seed * 7 + 1)
    };
    let level = rms(&audio);
    add(&mut audio, level);
    passband(&mut audio);
    let floor = rms(&audio) * 0.003;
    let mut rng = Rng(seed + 999);
    for v in &mut audio {
        *v += floor * rng.gaussian();
    }
    audio
}

fn with_crashes_and_agc(audio: &mut [f32], level: f32, seed: u64) {
    crashes(audio, 4.0, level * 15.0, seed + 100);
    let mut filtered = audio.to_vec();
    passband(&mut filtered);
    agc(audio, rms(&filtered) * 1.5);
}

fn with_fsk(audio: &mut [f32], level: f32, seed: u64) {
    for k in 0..8u64 {
        fsk(audio, 900.0 + 230.0 * k as f32, level * 0.25, seed * 31 + k);
    }
}

fn options() -> AnalyzeOptions {
    AnalyzeOptions {
        max_channels: 16,
        time_utc: Some("0000".into()),
        ..AnalyzeOptions::default()
    }
}

fn copied(audio: &[f32], calls: &[&str]) -> Vec<String> {
    let analysis = analyze_audio(audio, RATE, &options());
    calls
        .iter()
        .filter(|call| !analysis.channels.iter().any(|ch| ch.text.contains(**call)))
        .map(|call| (*call).to_string())
        .collect()
}

#[test]
fn static_crashes_and_agc_pumping_open_no_channels() {
    for seed in 1..=3 {
        let audio = receive(&[], seed, |a, level| with_crashes_and_agc(a, level, seed));
        let analysis = analyze_audio(&audio, RATE, &options());
        assert!(
            analysis.channels.is_empty(),
            "seed {seed}: {:?}",
            analysis
                .channels
                .iter()
                .map(|c| (c.frequency_hz, c.snr_db))
                .collect::<Vec<_>>()
        );
    }
}

/// A dozen rows in each of these clips came from the letter reader, which took
/// the swelling for a station's fade.
#[test]
fn swelling_noise_is_hardly_ever_read_as_text() {
    let mut rows = Vec::new();
    for seed in 1..=6 {
        let mut audio = receive(&[], seed, |_, _| {});
        audio.iter_mut().for_each(|v| *v *= 0.3);
        humps(&mut audio, &[500.0, 900.0, 1400.0, 1900.0], seed);
        let analysis = analyze_audio(&audio, RATE, &options());
        assert!(analysis.spots.is_empty(), "{:?}", analysis.spots);
        rows.extend(analysis.channels.into_iter().map(|c| c.text));
    }
    assert!(rows.len() <= 6, "{rows:?}");
}

#[test]
fn fsk_tones_open_no_channels() {
    for seed in 1..=3 {
        let audio = receive(&[], seed, |a, level| with_fsk(a, level, seed));
        let analysis = analyze_audio(&audio, RATE, &options());
        assert!(
            analysis.channels.is_empty(),
            "seed {seed}: {:?}",
            analysis
                .channels
                .iter()
                .map(|c| (c.frequency_hz, c.snr_db))
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn cw_beside_fsk_is_still_read() {
    let stations = [
        station("CQ TEST K1AMXT K1AMXT TEST", 700.0, 24.0, 8.0, 1),
        station("CQ CQ DE W1AMXY W1AMXY K", 1840.0, 20.0, 4.0, 2),
    ];
    for seed in 1..=2 {
        let audio = receive(&stations, seed, |a, level| with_fsk(a, level, seed));
        let missed = copied(&audio, &["K1AMXT", "W1AMXY"]);
        assert!(missed.is_empty(), "seed {seed}: missed {missed:?}");
    }
}

#[test]
fn two_cw_stations_35_hz_apart_both_stay() {
    let stations = [
        station("CQ TEST K1AMXT K1AMXT TEST", 700.0, 24.0, 8.0, 1),
        station("CQ CQ DE W1AMXY W1AMXY K", 735.0, 19.0, 8.0, 5),
    ];
    for seed in 1..=2 {
        let audio = receive(&stations, seed, |_, _| {});
        let missed = copied(&audio, &["K1AMXT", "W1AMXY"]);
        assert!(missed.is_empty(), "seed {seed}: missed {missed:?}");
    }
}

#[test]
fn a_busy_band_keeps_every_station() {
    let calls = [
        "K1AMXT", "W1AMXY", "K8AXLR", "N7AMQX", "N7AXZR", "K6AXSS", "W8IXAA", "K9DXTE",
    ];
    let stations: Vec<Station> = calls
        .iter()
        .enumerate()
        .map(|(k, call)| {
            station(
                &format!("CQ TEST {call} {call} TEST"),
                600.0 + 290.0 * k as f32,
                18.0 + 3.0 * k as f32,
                2.0 + 2.0 * (k % 4) as f32,
                k as u64 + 2,
            )
        })
        .collect();
    for seed in 1..=2 {
        let audio = receive(&stations, seed, |_, _| {});
        let missed = copied(&audio, &calls);
        assert!(missed.is_empty(), "seed {seed}: missed {missed:?}");
    }
}
