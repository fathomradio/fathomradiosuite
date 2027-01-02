//! Every made-up signal is heard as what it says it is.

use std::f64::consts::TAU;

use fathomsdr_core::{
    Block, BroadcastReceiver, DeEmphasis, Demod, ReceiverConfig, Scene, Simulation, StationBand,
    StationScan, VirtualReceiver,
};

fn made(scene: Scene, seconds: f64) -> Vec<[f32; 2]> {
    let mut samples = vec![[0.0; 2]; (seconds * scene.sample_rate()) as usize];
    let mut simulation = Simulation::new(scene);
    // In uneven pieces, which must not matter.
    samples
        .chunks_mut(777)
        .for_each(|part| simulation.fill(part));
    samples
}

/// Share of the power in `audio` at `hz`.
fn share(audio: &[f32], hz: f64, rate: f64) -> f64 {
    let (mut re, mut im, mut all) = (0.0, 0.0, 0.0);
    for (n, &s) in audio.iter().enumerate() {
        let (sin, cos) = (TAU * hz * n as f64 / rate).sin_cos();
        re += f64::from(s) * cos;
        im += f64::from(s) * sin;
        all += f64::from(s) * f64::from(s);
    }
    2.0 * (re * re + im * im) / (all * audio.len() as f64)
}

#[test]
fn each_mode_hears_its_tone() {
    let scene = Scene::Modes;
    let samples = made(scene, 2.0);
    for signal in scene.signals() {
        let config = ReceiverConfig {
            dial_hz: signal.dial_hz,
            bandwidth_hz: signal.width_hz,
            demod: signal.demod,
            audio_rate_hz: 8_000.0,
        };
        let mut rx = VirtualReceiver::new(config, scene.center_hz(), scene.sample_rate()).unwrap();
        let mut audio = Vec::new();
        rx.process(&samples, &mut audio);
        let rate = rx.audio_rate();
        let whole = &audio[audio.len() / 2..];
        // Morse is heard only while the key is down, so it is not one tone.
        let (tones, least): (&[f64], f64) = match signal.demod {
            Demod::Cw { pitch_hz } => (&[pitch_hz], 0.3),
            Demod::Lsb => (&[1_200.0], 0.95),
            Demod::Usb => (&[800.0, 1_500.0], 0.95),
            Demod::Am => (&[1_000.0], 0.95),
            Demod::Fm { .. } => (&[600.0], 0.95),
        };
        let heard: f64 = tones.iter().map(|&hz| share(whole, hz, rate)).sum();
        assert!(heard > least, "{}: {heard}", signal.about);
    }
}

#[test]
fn the_stations_are_found_and_one_of_them_is_in_stereo() {
    let scene = Scene::Broadcast;
    let rate = scene.sample_rate();
    let samples = made(scene, 2.0);
    let part = samples[..StationScan::samples_wanted(rate)].to_vec();
    let mut scan = StationScan::new(part, scene.center_hz(), rate, StationBand::Fm100);
    let mut found = Vec::new();
    while let Some(station) = scan.step() {
        found.extend(station.map(|s| (s.hz, s.stereo)));
    }
    assert_eq!(found, [(99.8e6, true), (100.0e6, false), (100.3e6, true)]);
    let block = Block {
        epoch: 0,
        start_sample: 0,
        center_hz: Some(scene.center_hz()),
        sample_rate: rate,
        utc_ns: None,
        gain_db: None,
        discontinuity: false,
        clipped: 0,
        samples,
    };
    let mut rx =
        BroadcastReceiver::new(100.3e6, scene.center_hz(), rate, DeEmphasis::Us50).unwrap();
    let mut audio = Vec::new();
    rx.process_block(&block, &mut audio).unwrap();
    assert!(rx.stereo().pilot && rx.stereo().blend > 0.95);
    // One side after the other.
    let second = rx.audio_rate() as usize;
    let power = |from: f64, side: usize| -> f64 {
        let from = (from * second as f64) as usize;
        let part = &audio[from..from + second / 4];
        part.iter().map(|s| f64::from(s[side]).powi(2)).sum()
    };
    assert!(power(1.1, 0) > 1_000.0 * power(1.1, 1));
    assert!(power(1.6, 1) > 1_000.0 * power(1.6, 0));
}

#[test]
fn the_stations_say_who_they_are() {
    let scene = Scene::Broadcast;
    let rate = scene.sample_rate();
    let samples = made(scene, 7.5);
    let hear = |dial_hz: f64, seconds: f64| {
        let mut rx =
            BroadcastReceiver::new(dial_hz, scene.center_hz(), rate, DeEmphasis::Us50).unwrap();
        for (n, part) in samples[..(seconds * rate) as usize]
            .chunks(16_384)
            .enumerate()
        {
            let block = Block {
                start_sample: n as u64 * 16_384,
                sample_rate: rate,
                center_hz: Some(scene.center_hz()),
                utc_ns: None,
                gain_db: None,
                discontinuity: false,
                clipped: 0,
                epoch: 0,
                samples: part.to_vec(),
            };
            rx.process_block(&block, &mut Vec::new()).unwrap();
        }
        rx
    };
    let strong = hear(100_300_000.0, 7.5);
    let station = strong.station().unwrap();
    assert_eq!(station.identity(), Some(0x0AB2));
    let mut names = station.names();
    names.sort();
    assert_eq!(names, ["FATHOM", "MADE UP"]);
    let text = station.text().unwrap();
    assert!(text.complete, "{text:?}");
    assert!(text.text == "Made up: left, then right");
    // The mono station sends no data.
    let mono = hear(100_000_000.0, 2.0);
    assert!(mono.station().unwrap().identity().is_none() && !mono.has_data());
}
