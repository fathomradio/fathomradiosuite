//! Broadcast FM made here from the pilot-tone standard and heard again.

use fathomsdr_core::{BroadcastReceiver, DeEmphasis, MultiplexDecoder, Stereo};
use std::f64::consts::TAU;

const RATE: f64 = 480_000.0;

struct Noise(u64);

impl Noise {
    /// White, with a standard deviation of 1.
    fn next(&mut self) -> f64 {
        let mut uniform = || {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 11) as f64 + 0.5) / (1u64 << 53) as f64
        };
        (-2.0 * uniform().ln()).sqrt() * (TAU * uniform()).cos()
    }
}

/// A station: a tone on the left, one on the right, and a pilot.
#[derive(Clone, Copy)]
struct Station {
    left: (f64, f64),
    right: (f64, f64),
    pilot: f64,
    tau: f64,
    /// Error of the sending clock.
    ppm: f64,
}

const STEREO: Station = Station {
    left: (1_000.0, 0.4),
    right: (400.0, 0.4),
    pilot: 0.09,
    tau: 50e-6,
    ppm: 0.0,
};

impl Station {
    /// The multiplex at time `t`, with the boost of the treble.
    fn at(&self, t: f64) -> f64 {
        let t = t * (1.0 + self.ppm * 1e-6);
        let side = |(hz, height): (f64, f64)| {
            let w = TAU * hz * self.tau;
            height * (1.0 + w * w).sqrt() * (TAU * hz * t + w.atan()).sin()
        };
        let (a, b) = (side(self.left), side(self.right));
        let theta = TAU * 19_000.0 * t + 1.0;
        if self.pilot == 0.0 {
            return (a + b) / 2.0;
        }
        (a + b) / 2.0 + (a - b) / 2.0 * (2.0 * theta).sin() + self.pilot * theta.sin()
    }

    fn multiplex(&self, seconds: f64) -> Vec<f32> {
        (0..(seconds * RATE) as usize)
            .map(|n| self.at(n as f64 / RATE) as f32)
            .collect()
    }

    /// The carrier as I/Q at `offset_hz`, with noise of `noise` on each axis.
    fn iq(&self, seconds: f64, offset_hz: f64, noise: f64) -> Vec<[f32; 2]> {
        let mut dice = Noise(7);
        let mut phase = 0.0f64;
        (0..(seconds * RATE) as usize)
            .map(|n| {
                phase = (phase + (offset_hz + 75_000.0 * self.at(n as f64 / RATE)) / RATE).fract();
                let (sin, cos) = (TAU * phase).sin_cos();
                [
                    (0.5 * cos + noise * dice.next()) as f32,
                    (0.5 * sin + noise * dice.next()) as f32,
                ]
            })
            .collect()
    }
}

/// Height of the tone at `hz` on one side, from the second half of `audio`.
fn tone(audio: &[[f32; 2]], side: usize, hz: f64, rate: f64) -> f64 {
    let half = &audio[audio.len() / 2..];
    // Whole hundredths of a second, so tones do not leak into each other.
    let len = half.len() / (rate / 100.0) as usize * (rate / 100.0) as usize;
    let (mut re, mut im) = (0.0, 0.0);
    for (n, s) in half[..len].iter().enumerate() {
        let (sin, cos) = (TAU * hz * n as f64 / rate).sin_cos();
        re += f64::from(s[side]) * cos;
        im += f64::from(s[side]) * sin;
    }
    2.0 * re.hypot(im) / len as f64
}

fn db(ratio: f64) -> f64 {
    20.0 * ratio.log10()
}

fn decode(station: Station, de_emphasis: DeEmphasis, mono: bool) -> (Vec<[f32; 2]>, Stereo) {
    let mut decoder = MultiplexDecoder::new(RATE, de_emphasis).unwrap();
    assert_eq!(decoder.audio_rate(), 48_000.0);
    decoder.set_mono(mono);
    let mut audio = Vec::new();
    for chunk in station.multiplex(3.0).chunks(777) {
        decoder.process(chunk, &mut audio);
    }
    (audio, decoder.stereo())
}

#[test]
fn left_and_right_come_apart() {
    for ppm in [0.0, 100.0, -100.0] {
        let (audio, stereo) = decode(Station { ppm, ..STEREO }, DeEmphasis::Us50, false);
        assert!(stereo.pilot && stereo.blend > 0.98, "{stereo:?}");
        let clock = 1.0 + ppm * 1e-6;
        for (side, own, other) in [(0, 1_000.0, 400.0), (1, 400.0, 1_000.0)] {
            let own = tone(&audio, side, own * clock, 48_000.0);
            let other = tone(&audio, side, other * clock, 48_000.0);
            assert!((db(own / 0.4)).abs() < 0.3, "side {side}: {own}");
            assert!(
                db(own / other) > 34.0,
                "side {side} at {ppm} ppm: {} dB apart",
                db(own / other)
            );
        }
        // What is left of the pilot and its double.
        assert!(tone(&audio, 0, 19_000.0, 48_000.0) < 0.002);
    }
}

#[test]
fn stereo_comes_at_a_whole_rate_from_any_multiplex() {
    let rate = 1_250_000.0 / 6.0;
    let sent: Vec<f32> = (0..(1.5 * rate) as usize)
        .map(|n| STEREO.at(n as f64 / rate) as f32)
        .collect();
    let mut decoder = MultiplexDecoder::new(rate, DeEmphasis::Us50).unwrap();
    let heard_at = decoder.audio_rate();
    assert_eq!(heard_at, 52_083.0);
    let mut audio = Vec::new();
    decoder.process(&sent, &mut audio);
    let audio = &audio[audio.len() / 2..];
    assert!(db(tone(audio, 0, 1_000.0, heard_at) / 0.4).abs() < 0.5);
    assert!(db(tone(audio, 0, 400.0, heard_at) / 0.4) < -30.0);
}

#[test]
fn the_treble_boost_goes_with_the_right_constant() {
    let loud = |tau, de_emphasis| {
        let station = Station {
            left: (10_000.0, 0.1),
            right: (400.0, 0.1),
            tau,
            ..STEREO
        };
        db(tone(
            &decode(station, de_emphasis, false).0,
            0,
            10_000.0,
            48_000.0,
        ) / 0.1)
    };
    assert!(loud(50e-6, DeEmphasis::Us50).abs() < 0.4);
    assert!(loud(75e-6, DeEmphasis::Us75).abs() < 0.4);
    let wrong = loud(75e-6, DeEmphasis::Us50);
    assert!((2.5..4.0).contains(&wrong), "sounds {wrong} dB too bright");
}

#[test]
fn mono_stays_mono() {
    let same = |audio: &[[f32; 2]]| {
        audio
            .iter()
            .skip(48_000)
            .all(|[l, r]| (l - r).abs() < 0.003)
    };
    let (audio, stereo) = decode(
        Station {
            pilot: 0.0,
            ..STEREO
        },
        DeEmphasis::Us50,
        false,
    );
    assert!(!stereo.pilot && same(&audio), "{stereo:?}");
    assert!((tone(&audio, 0, 1_000.0, 48_000.0) - 0.2).abs() < 0.01);
    let (audio, stereo) = decode(STEREO, DeEmphasis::Us50, true);
    assert!(
        stereo.pilot && stereo.blend == 0.0 && same(&audio),
        "{stereo:?}"
    );
}

/// A capture 100 kHz off the station, with noise.
fn receive(noise: f64) -> (Vec<[f32; 2]>, Stereo) {
    let mut rx = BroadcastReceiver::new(100.1e6, 100.06e6, RATE, DeEmphasis::Us50).unwrap();
    let mut audio = Vec::new();
    let samples = STEREO.iq(3.0, 40_000.0, noise);
    for (n, chunk) in samples.chunks(4_800).enumerate() {
        let block = fathomsdr_core::Block {
            start_sample: n as u64 * 4_800,
            sample_rate: RATE,
            center_hz: Some(100.06e6),
            utc_ns: None,
            epoch: 0,
            gain_db: None,
            discontinuity: n == 0,
            clipped: 0,
            samples: chunk.to_vec(),
        };
        rx.process_block(&block, &mut audio).unwrap();
    }
    (audio, rx.stereo())
}

#[test]
fn a_weak_signal_fades_to_mono_without_a_step() {
    let mut last = f32::INFINITY;
    let mut seen = Vec::new();
    for noise in [0.0, 0.05, 0.1, 0.15, 0.2, 0.25, 0.3] {
        let (audio, stereo) = receive(noise);
        let apart = db(tone(&audio, 0, 1_000.0, 48_000.0) / tone(&audio, 1, 1_000.0, 48_000.0));
        // Everything on the left but its tones, against a full-scale tone.
        let half = &audio[audio.len() / 2..];
        let all = half.iter().map(|s| f64::from(s[0]).powi(2)).sum::<f64>() / half.len() as f64;
        let tones: f64 = [400.0, 1_000.0]
            .map(|hz| tone(&audio, 0, hz, 48_000.0).powi(2) / 2.0)
            .iter()
            .sum();
        let hiss = 10.0 * ((all - tones).max(1e-9) / 0.5).log10();
        assert!(
            stereo.blend < 0.05 || hiss < -32.0,
            "{noise}: {stereo:?}, hiss {hiss:.1} dB"
        );
        assert!(stereo.blend <= last + 0.02, "{noise}: {stereo:?}");
        assert!(
            (tone(&audio, 0, 400.0, 48_000.0) + tone(&audio, 1, 400.0, 48_000.0) - 0.4).abs()
                < 0.03
        );
        last = stereo.blend;
        seen.push((stereo.blend, apart));
    }
    assert!(seen[0].0 > 0.98 && seen[0].1 > 25.0);
    assert!(seen.iter().any(|(blend, _)| (0.1..0.9).contains(blend)));
    assert!(seen.last().unwrap().0 < 0.05);
}

#[test]
fn it_needs_room_for_the_whole_multiplex() {
    assert!(MultiplexDecoder::new(100_000.0, DeEmphasis::Us50).is_err());
    assert!(MultiplexDecoder::new(f64::NAN, DeEmphasis::Us50).is_err());
    assert!(BroadcastReceiver::new(100.0e6, 100.0e6, 240_000.0, DeEmphasis::Us50).is_err());
}
