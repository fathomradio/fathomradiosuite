//! AM stereo made here from 47 CFR 73.128 and heard again.

use fathomsdr_core::{AmStereoDecoder, AmStereoReceiver, Block, Demod, ReceiverConfig, Stereo};
use fathomsdr_core::{Iq, VirtualReceiver};
use std::f64::consts::TAU;

const RATE: f64 = 24_000.0;
const SECONDS: f64 = 5.0;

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

/// A station with a tone on the left and one on the right.
#[derive(Clone, Copy)]
struct Station {
    left: (f64, f64),
    right: (f64, f64),
    pilot: f64,
    pilot_hz: f64,
    offset_hz: f64,
    noise: f64,
}

const STEREO: Station = Station {
    left: (1_000.0, 0.4),
    right: (400.0, 0.4),
    pilot: 0.05,
    pilot_hz: 25.0,
    offset_hz: 0.0,
    noise: 0.0,
};

impl Station {
    /// The carrier is 0.5 high.
    fn iq(&self, rate: f64) -> Vec<Iq> {
        let mut dice = Noise(7);
        (0..(SECONDS * rate) as usize)
            .map(|n| {
                let t = n as f64 / rate;
                let side = |(hz, height): (f64, f64)| height * (TAU * hz * t).sin();
                let (left, right) = (side(self.left), side(self.right));
                let envelope = 1.0 + left + right;
                let pilot = self.pilot * (TAU * self.pilot_hz * t).sin();
                let phase = ((left - right + pilot) / envelope).atan();
                let (sin, cos) = (TAU * (self.offset_hz * t).fract() + phase + 2.0).sin_cos();
                [
                    (0.5 * envelope * cos + self.noise * dice.next()) as f32,
                    (0.5 * envelope * sin + self.noise * dice.next()) as f32,
                ]
            })
            .collect()
    }

    fn heard(&self, mono: bool) -> (Vec<[f32; 2]>, Stereo, f64) {
        let mut decoder = AmStereoDecoder::new(RATE).unwrap();
        decoder.set_mono(mono);
        let mut audio = Vec::new();
        for chunk in self.iq(RATE).chunks(777) {
            decoder.process(chunk, &mut audio);
        }
        assert_eq!(audio.len(), (SECONDS * RATE) as usize);
        (audio, decoder.stereo(), decoder.offset_hz())
    }
}

/// Height of the tone at `hz` on one side in the last second, in decibels.
fn tone(audio: &[[f32; 2]], side: usize, hz: f64, rate: f64) -> f64 {
    let last = &audio[audio.len() - rate as usize..];
    let (mut re, mut im) = (0.0, 0.0);
    for (n, s) in last.iter().enumerate() {
        let (sin, cos) = (TAU * hz * n as f64 / rate).sin_cos();
        re += f64::from(s[side]) * cos;
        im += f64::from(s[side]) * sin;
    }
    20.0 * (2.0 * re.hypot(im) / rate).max(1e-9).log10()
}

/// Everything but the two tones on one side in the last second, in decibels.
fn hiss(audio: &[[f32; 2]], side: usize, rate: f64) -> f64 {
    let last = &audio[audio.len() - rate as usize..];
    let all = last.iter().map(|s| f64::from(s[side]).powi(2)).sum::<f64>() / rate;
    let tones: f64 = [400.0, 1_000.0]
        .map(|hz| 10f64.powf(tone(audio, side, hz, rate) / 10.0) / 2.0)
        .iter()
        .sum();
    10.0 * (all - tones).max(1e-9).log10()
}

#[test]
fn left_and_right_come_apart() {
    for (offset_hz, pilot_hz) in [(0.0, 25.0), (37.0, 25.1), (-80.0, 24.9)] {
        let (audio, stereo, off) = Station {
            offset_hz,
            pilot_hz,
            ..STEREO
        }
        .heard(false);
        assert!(stereo.pilot && stereo.blend > 0.95, "{stereo:?}");
        assert!((off - offset_hz).abs() < 0.3, "{off}");
        // 0.4 of a carrier of 0.5, on one side only, twice as high as in mono.
        let sent = 20.0 * 0.4f64.log10();
        assert!((tone(&audio, 0, 1_000.0, RATE) - sent).abs() < 0.5);
        assert!((tone(&audio, 1, 400.0, RATE) - sent).abs() < 0.5);
        for (side, hz) in [(1, 1_000.0), (0, 400.0)] {
            let left_over = tone(&audio, side, hz, RATE);
            assert!(left_over < sent - 30.0, "{offset_hz}: {left_over}");
        }
        // Sent at -32 dB, which nobody hears at 25 Hz. A clock that is off
        // leaves a little more of it.
        let pilot = tone(&audio, 0, 25.0, RATE);
        assert!(pilot < -40.0, "{pilot}");
    }
}

#[test]
fn one_side_alone_stays_on_its_side() {
    // The deepest the standard allows, where the phase goes to 1.25 radians.
    let station = Station {
        left: (1_000.0, 0.72),
        right: (400.0, 0.0),
        ..STEREO
    };
    let (audio, stereo, _) = station.heard(false);
    assert!(stereo.blend > 0.9, "{stereo:?}");
    let apart = tone(&audio, 0, 1_000.0, RATE) - tone(&audio, 1, 1_000.0, RATE);
    assert!(apart > 25.0, "{apart}");
}

#[test]
fn mono_is_what_an_am_receiver_gives() {
    let signal = STEREO.iq(RATE);
    let config = ReceiverConfig {
        dial_hz: 0.0,
        bandwidth_hz: 10_000.0,
        demod: Demod::Am,
        audio_rate_hz: RATE,
    };
    let mut plain = Vec::new();
    let mut am = VirtualReceiver::new(config, 0.0, RATE).unwrap();
    am.process(&signal, &mut plain);
    let plain: Vec<[f32; 2]> = plain.iter().map(|&s| [s, s]).collect();
    let (forced, stereo, _) = STEREO.heard(true);
    assert!(stereo.pilot && stereo.blend == 0.0, "{stereo:?}");
    let silent = Station {
        pilot: 0.0,
        ..STEREO
    };
    let (none, stereo, _) = silent.heard(false);
    assert!(!stereo.pilot && stereo.blend == 0.0, "{stereo:?}");
    for audio in [forced, none] {
        assert!(audio.iter().all(|[left, right]| left == right));
        for hz in [400.0, 1_000.0] {
            let off = tone(&audio, 0, hz, RATE) - tone(&plain, 0, hz, RATE);
            assert!(off.abs() < 0.1, "{off}");
        }
    }
}

#[test]
fn noise_takes_the_stereo_away_little_by_little() {
    let mut last = 1.01;
    for noise in [0.003, 0.02, 0.05, 0.15, 0.4] {
        let (audio, stereo, _) = Station { noise, ..STEREO }.heard(false);
        assert!(stereo.blend <= last, "{noise}: {stereo:?}");
        // Without the way back to mono, the last two would be 4 dB louder.
        let (mono, ..) = Station { noise, ..STEREO }.heard(true);
        let added = hiss(&audio, 0, RATE) - hiss(&mono, 0, RATE);
        assert!(noise < 0.1 || added < 0.5, "{noise}: {added}");
        last = stereo.blend;
    }
    assert!(last < 0.05, "{last}");
    // Noise alone is no station.
    let mut decoder = AmStereoDecoder::new(RATE).unwrap();
    let mut dice = Noise(3);
    let mut audio = Vec::new();
    for _ in 0..60 {
        let noise: Vec<Iq> = (0..RATE as usize / 2)
            .map(|_| [dice.next() as f32, dice.next() as f32])
            .collect();
        decoder.process(&noise, &mut audio);
        assert!(!decoder.stereo().pilot);
        assert!(audio.iter().flatten().all(|s| s.is_finite()));
        audio.clear();
    }
}

#[test]
fn a_station_is_taken_out_of_a_capture_and_found_again_after_a_gap() {
    let station = Station {
        offset_hz: 20_000.0,
        ..STEREO
    };
    let samples = station.iq(96_000.0);
    let mut rx = AmStereoReceiver::new(1_020e3, 10_000.0, 1_000e3, 96_000.0, 16_000.0).unwrap();
    assert!(AmStereoReceiver::new(1_060e3, 10_000.0, 1_000e3, 96_000.0, 16_000.0).is_err());
    for _ in 0..2 {
        let mut audio = Vec::new();
        let block = Block {
            epoch: 0,
            start_sample: 0,
            utc_ns: None,
            gain_db: None,
            clipped: Default::default(),
            sample_rate: 96_000.0,
            center_hz: Some(1_000e3),
            discontinuity: true,
            samples: samples.clone(),
        };
        rx.process_block(&block, &mut audio).unwrap();
        assert!(rx.stereo().blend > 0.95, "{:?}", rx.stereo());
        let rate = rx.audio_rate();
        assert!(tone(&audio, 0, 1_000.0, rate) - tone(&audio, 1, 1_000.0, rate) > 25.0);
    }
}
