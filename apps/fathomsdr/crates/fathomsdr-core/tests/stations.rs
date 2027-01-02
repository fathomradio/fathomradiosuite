//! A made-up broadcast band, and the stations found in it.

use fathomsdr_core::{FoundStation, StationBand, StationScan};
use std::f64::consts::TAU;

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

const NOISE: f64 = 0.003;

/// FM stations at offsets from the center, as (hertz, height, stereo).
fn fm(rate: f64, stations: &[(f64, f64, bool)]) -> Vec<[f32; 2]> {
    let mut dice = Noise(3);
    let mut phases = vec![0.0f64; stations.len()];
    (0..StationScan::samples_wanted(rate))
        .map(|n| {
            let t = n as f64 / rate;
            let (mut re, mut im) = (NOISE * dice.next(), NOISE * dice.next());
            for (k, (&(offset, height, stereo), phase)) in
                stations.iter().zip(&mut phases).enumerate()
            {
                let sound = 0.8 * (TAU * (700.0 + 150.0 * k as f64) * t).sin();
                let theta = TAU * 19_000.0 * t;
                let sent = if stereo {
                    sound / 2.0 * (1.0 + (2.0 * theta).sin()) + 0.09 * theta.sin()
                } else {
                    sound
                };
                *phase = (*phase + (offset + 75_000.0 * sent) / rate).fract();
                re += height * (TAU * *phase).cos();
                im += height * (TAU * *phase).sin();
            }
            [re as f32, im as f32]
        })
        .collect()
}

fn find(samples: Vec<[f32; 2]>, center: f64, rate: f64, band: StationBand) -> Vec<FoundStation> {
    let mut scan = StationScan::new(samples, center, rate, band);
    let mut found = Vec::new();
    let (mut steps, (_, of)) = (0, scan.progress());
    while let Some(station) = scan.step() {
        steps += 1;
        assert_eq!(scan.progress(), (steps, of));
        found.extend(station);
    }
    assert_eq!(steps, of);
    found
}

#[test]
fn fm_stations_are_found_with_their_stereo() {
    let rate = 2_000_000.0;
    // Neighbours as far apart as ITU-R BS.412 plans for: 20 dB between them
    // at 400 kHz and 7 dB at 300 kHz.
    let stations = [
        (-600_000.0, 0.3, true),
        (-200_000.0, 0.03, true),
        (400_000.0, 0.045, false),
        (700_000.0, 0.02, false),
    ];
    let found = find(fm(rate, &stations), 100.0e6, rate, StationBand::Fm100);
    let seen: Vec<_> = found.iter().map(|s| (s.hz, s.stereo)).collect();
    assert_eq!(
        seen,
        [
            (99.4e6, true),
            (99.8e6, true),
            (100.4e6, false),
            (100.7e6, false)
        ],
        "{found:?}"
    );
    assert!(found[0].snr_db > found[1].snr_db + 15.0, "{found:?}");
    // On the wider raster the even ones are not channels.
    let found = find(
        fm(rate, &[(100_000.0, 0.1, true)]),
        100.0e6,
        rate,
        StationBand::Fm200,
    );
    assert_eq!(found.iter().map(|s| s.hz).collect::<Vec<_>>(), [100.1e6]);
}

#[test]
fn an_empty_band_has_no_stations() {
    let rate = 1_000_000.0;
    assert_eq!(find(fm(rate, &[]), 98.0e6, rate, StationBand::Fm100), []);
    for band in [StationBand::Am9, StationBand::Am10, StationBand::Shortwave] {
        assert_eq!(find(fm(rate, &[]), 1.0e6, rate, band), []);
    }
    // Not enough to look at, and no numbers at all.
    assert_eq!(find(Vec::new(), 98.0e6, rate, StationBand::Fm100), []);
    assert_eq!(
        find(vec![[0.0; 2]; 9], f64::NAN, f64::NAN, StationBand::Am9),
        []
    );
    assert_eq!(
        find(vec![[0.0; 2]; 400_000], 1.0e6, rate, StationBand::Am9),
        []
    );
}

#[test]
fn am_carriers_are_found_on_their_raster() {
    let rate = 1_000_000.0;
    let mut dice = Noise(5);
    // Sent at 999, 1008 a little off, and between channels.
    let samples: Vec<[f32; 2]> = (0..StationScan::samples_wanted(rate))
        .map(|n| {
            let t = n as f64 / rate;
            let (mut re, mut im) = (NOISE * dice.next(), NOISE * dice.next());
            for (offset, height) in [(-1_000.0, 0.2), (8_060.0, 0.02), (103_500.0, 0.2)] {
                let level = height * (1.0 + 0.8 * (TAU * 1_100.0 * t).sin());
                let (sin, cos) = (TAU * offset * t).sin_cos();
                re += level * cos;
                im += level * sin;
            }
            // A constant offset of the receiver, right on a 10 kHz channel.
            [(re + 0.01) as f32, im as f32]
        })
        .collect();
    let found = find(samples.clone(), 1.0e6, rate, StationBand::Am9);
    let seen: Vec<_> = found.iter().map(|s| (s.hz, s.at_center)).collect();
    assert_eq!(
        seen,
        [(999_000.0, false), (1_008_000.0, false)],
        "{found:?}"
    );
    let found = find(samples, 1.0e6, rate, StationBand::Am10);
    assert!(found.iter().all(|s| s.at_center), "{found:?}");
}

#[test]
fn shortwave_stations_are_found_in_their_bands_only() {
    let rate = 1_000_000.0;
    let mut dice = Noise(7);
    // On 5950, 5955 and 6070 kHz, and on 6300, where no broadcast band is.
    let samples: Vec<[f32; 2]> = (0..StationScan::samples_wanted(rate))
        .map(|n| {
            let t = n as f64 / rate;
            let (mut re, mut im) = (NOISE * dice.next(), NOISE * dice.next());
            for (offset, height) in [
                (-102_500.0, 0.2),
                (-97_500.0, 0.05),
                (17_500.0, 0.02),
                (247_500.0, 0.2),
            ] {
                let level = height * (1.0 + 0.5 * (TAU * 900.0 * t).sin());
                let (sin, cos) = (TAU * offset * t).sin_cos();
                re += level * cos;
                im += level * sin;
            }
            [re as f32, im as f32]
        })
        .collect();
    let found = find(samples, 6.0525e6, rate, StationBand::Shortwave);
    let seen: Vec<_> = found.iter().map(|s| s.hz).collect();
    assert_eq!(seen, [5_950e3, 5_955e3, 6_070e3], "{found:?}");
}

#[test]
fn a_few_captures_hold_the_whole_band() {
    let bands = [
        (StationBand::Fm100, 100_000.0),
        (StationBand::Fm200, 100_000.0),
        (StationBand::Am9, 4_000.0),
        (StationBand::Am10, 4_000.0),
        (StationBand::Shortwave, 4_000.0),
    ];
    for (band, room) in bands {
        for rate in [250_000.0, 1_024_000.0, 2_400_000.0, 20_000_000.0] {
            let centers = band.tunings(rate);
            let step = band.step();
            let within = |hz: f64, center: f64| (hz - center).abs() + room <= 0.45 * rate;
            for hz in band.channels() {
                let held = centers.iter().any(|&center| within(hz, center));
                assert!(held, "{band:?} at {rate}: {hz}");
            }
            // None is needless.
            let reach = (0.9 * rate - 2.0 * room - 2.0 * f64::from(step)).max(f64::from(step));
            let pieces = band.pieces().iter();
            let most: f64 = pieces
                .map(|(first, last)| f64::from(last - first) / reach + 2.0)
                .sum();
            assert!(
                centers.len() as f64 <= most,
                "{band:?} at {rate}: {}",
                centers.len()
            );
        }
        assert!(band.tunings(8_000.0).is_empty());
    }
    // No AM carrier at the center, where a receiver makes its own.
    let am = StationBand::Am9.tunings(1_024_000.0);
    assert_eq!(am.len(), 2);
    assert!(am
        .iter()
        .all(|hz| ((hz - 531_000.0) / 9_000.0).fract() == 0.5));
}
