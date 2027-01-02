//! Doppler and transponder preview checks, all offline. Times are fixed
//! Unix seconds; the observer is the centre of the suite's fictional grid
//! FN31. The transponder is a made-up 100 kHz linear one.

use fathomsatellite_core::{
    downlink_hz, heard_hz, import_tle, sent_hz, Calibration, DopplerOptions, Observer, Predictor,
    SearchOptions, Strategy, TrackError, Transponder, TuningError,
};

const ISS_2008: &str = "ISS (ZARYA)
1 25544U 98067A   08264.51782528 -.00002182  00000-0 -11606-4 0  2927
2 25544  51.6416 247.4627 0006703 130.5360 325.0288 15.72125391563537";

const C: f64 = 299_792_458.0;

fn predictor() -> Predictor {
    Predictor::new(import_tle(ISS_2008, "fixture", 0).sets.remove(0)).unwrap()
}

fn fn31() -> Observer {
    Observer::new(41.5, -73.0, 0.0, 0.0).unwrap()
}

/// 145.900–146.000 MHz up, 435.900–435.800 MHz down (inverting).
fn inverting() -> Transponder {
    Transponder::new((145_900_000, 146_000_000), (435_900_000, 435_800_000)).unwrap()
}

/// 435.000–435.100 MHz up, 145.800–145.900 MHz down.
fn linear() -> Transponder {
    Transponder::new((435_000_000, 435_100_000), (145_800_000, 145_900_000)).unwrap()
}

#[test]
fn transponders_map_both_ways() {
    let inv = inverting();
    assert!(inv.inverting());
    assert_eq!(inv.downlink_for(145_900_000.0), Some(435_900_000.0));
    assert_eq!(inv.downlink_for(146_000_000.0), Some(435_800_000.0));
    assert_eq!(inv.downlink_for(145_950_000.0), Some(435_850_000.0));
    assert_eq!(inv.uplink_for(435_810_000.0), Some(145_990_000.0));
    assert_eq!(inv.downlink_for(145_899_999.0), None);
    assert_eq!(inv.uplink_for(435_900_001.0), None);

    let lin = linear();
    assert!(!lin.inverting());
    assert_eq!(lin.downlink_for(435_010_000.0), Some(145_810_000.0));
    assert_eq!(lin.uplink_for(145_890_000.0), Some(435_090_000.0));
    assert_eq!(lin.uplink_for(145_700_000.0), None);

    for t in [inv, lin] {
        for up in [
            t.uplink().0 as f64,
            145_912_345.5,
            435_054_321.0,
            t.uplink().1 as f64,
        ] {
            if let Some(down) = t.downlink_for(up) {
                assert_eq!(t.uplink_for(down), Some(up));
            }
        }
    }
}

#[test]
fn transponders_must_be_linear() {
    let bad = |up, down| Transponder::new(up, down).err();
    assert_eq!(
        bad((146_000_000, 145_900_000), (435_800_000, 435_900_000)),
        Some(TuningError::Transponder)
    );
    assert_eq!(
        bad((145_900_000, 146_000_000), (435_800_000, 435_850_000)),
        Some(TuningError::Transponder)
    );
    assert_eq!(
        bad((145_900_000, 145_900_000), (435_800_000, 435_800_000)),
        Some(TuningError::Transponder)
    );
    assert_eq!(
        bad((0, 100_000), (435_800_000, 435_900_000)),
        Some(TuningError::Transponder)
    );
    assert_eq!(
        bad((100_000, 200_000), (100_000, 0)),
        Some(TuningError::Transponder)
    );
}

#[test]
fn doppler_signs_and_sizes() {
    // Approaching at 7 km/s: the 70 cm downlink is heard 10157 Hz high,
    // and the 2 m uplink must be sent 3407 Hz low.
    let heard = heard_hz(435e6, -7.0).unwrap();
    assert!((heard - 435e6 - 10_157.03).abs() < 0.01, "{heard}");
    let sent = sent_hz(145.9e6, -7.0).unwrap();
    assert!((sent - 145.9e6 + 3_406.61).abs() < 0.01, "{sent}");
    // Receding reverses both.
    assert!(heard_hz(435e6, 7.0).unwrap() < 435e6);
    assert!(sent_hz(145.9e6, 7.0).unwrap() > 145.9e6);
    assert_eq!(heard_hz(435e6, 0.0).unwrap(), 435e6);
    // Agrees with the integer preview.
    assert_eq!(
        heard_hz(145_800_000.0, -5.0).unwrap().round() as u64,
        downlink_hz(145_800_000, -5000).unwrap()
    );
    assert_eq!(heard_hz(1e8, 12.5), Err(TuningError::RangeRate));
    assert_eq!(sent_hz(1e8, f64::NAN), Err(TuningError::RangeRate));
}

#[test]
fn a_pass_keeps_the_satellite_frequency_fixed() {
    let predictor = predictor();
    let observer = fn31();
    let search = predictor
        .passes(
            &observer,
            1_222_000_000.0,
            1_222_000_000.0 + 12.0 * 3600.0,
            &SearchOptions::default(),
        )
        .unwrap();
    let pass = search.passes[0];
    let (aos, los) = (pass.start.utc(), pass.end.utc());
    for transponder in [inverting(), linear()] {
        let down_at_sat = if transponder.inverting() {
            435_850_000.0
        } else {
            145_850_000.0
        };
        let up_at_sat = transponder.uplink_for(down_at_sat).unwrap();
        let points = predictor
            .doppler_preview(&observer, &transponder, down_at_sat, aos, los, 5.0)
            .unwrap();
        assert_eq!(points.first().unwrap().utc, aos);
        assert_eq!(points.last().unwrap().utc, los);

        // Approaching at AOS, receding at LOS: the downlink falls through
        // the pass and crosses its satellite frequency near the peak.
        let first = points.first().unwrap();
        let last = points.last().unwrap();
        assert!(first.downlink_shift_hz(down_at_sat) > 0.0);
        assert!(last.downlink_shift_hz(down_at_sat) < 0.0);
        assert!(points
            .windows(2)
            .all(|w| w[1].downlink_hz < w[0].downlink_hz));
        let crossing = points
            .windows(2)
            .find(|w| w[0].downlink_hz >= down_at_sat && w[1].downlink_hz < down_at_sat)
            .unwrap()[0]
            .utc;
        assert!(
            (crossing - pass.peak_utc).abs() < 15.0,
            "crossing {crossing} peak {}",
            pass.peak_utc
        );

        // No shift beyond what orbital speed allows at that frequency.
        let limit = down_at_sat * 7.8e3 / C;
        assert!(points
            .iter()
            .all(|p| p.downlink_shift_hz(down_at_sat).abs() < limit));

        for p in &points {
            // The uplink moves the other way from the downlink...
            assert!((p.uplink_hz - up_at_sat) * p.downlink_shift_hz(down_at_sat) <= 0.0);
            // ...and what the station sends arrives at the satellite on the
            // chosen uplink, which comes down where the station listens.
            let beta = p.range_rate_km_s * 1000.0 / C;
            let arrives = p.uplink_hz * (1.0 - beta);
            assert!((arrives - up_at_sat).abs() < 1e-3);
            let down = transponder.downlink_for(arrives).unwrap();
            assert!((down - down_at_sat).abs() < 1e-3);
            assert!((down * (1.0 - beta) - p.downlink_hz).abs() < 1e-3);
            assert!(p.elevation_deg > -0.5);
        }
    }
}

#[test]
fn bad_requests_are_refused() {
    let predictor = predictor();
    let observer = fn31();
    let t = inverting();
    let start = 1_222_000_000.0;
    assert_eq!(
        predictor.doppler_preview(&observer, &t, 145_850_000.0, start, start + 60.0, 5.0),
        Err(TuningError::OutsidePassband)
    );
    assert_eq!(
        predictor.doppler_preview(&observer, &t, 435_850_000.0, start, start + 60.0, 0.5),
        Err(TuningError::Window(TrackError::Step))
    );
    assert!(matches!(
        predictor.doppler_preview(&observer, &t, 435_850_000.0, start, start + 1e9, 1.0),
        Err(TuningError::Window(TrackError::TooLong { .. }))
    ));
    assert_eq!(
        predictor.doppler_preview(&observer, &t, 435_850_000.0, start, start - 1.0, 5.0),
        Ok(Vec::new())
    );
}

/// The first FN31 pass of the 2008 ISS elements.
fn first_pass(predictor: &Predictor, observer: &Observer) -> (f64, f64) {
    let search = predictor
        .passes(
            observer,
            1_222_000_000.0,
            1_222_000_000.0 + 12.0 * 3600.0,
            &SearchOptions::default(),
        )
        .unwrap();
    (search.passes[0].start.utc(), search.passes[0].end.utc())
}

fn with(strategy: Strategy, calibration: Calibration) -> DopplerOptions {
    DopplerOptions {
        strategy,
        calibration,
    }
}

#[test]
fn every_strategy_closes_the_loop() {
    let predictor = predictor();
    let observer = fn31();
    let (aos, los) = first_pass(&predictor, &observer);
    for transponder in [inverting(), linear()] {
        let listen = if transponder.inverting() {
            435_850_000.0
        } else {
            145_850_000.0
        };
        let matching_up = transponder.uplink_for(listen).unwrap();
        for strategy in [
            Strategy::Satellite,
            Strategy::HoldDownlink,
            Strategy::HoldUplink,
        ] {
            let points = predictor
                .doppler_preview_with(
                    &observer,
                    &transponder,
                    listen,
                    aos,
                    los,
                    5.0,
                    &with(strategy, Calibration::default()),
                )
                .unwrap();
            assert!(points.len() > 50);
            for p in &points {
                let beta = p.range_rate_km_s * 1000.0 / C;
                // Hand-computed, independently of the library's helpers.
                let (down_sat, up_sat) = match strategy {
                    Strategy::Satellite => (listen, matching_up),
                    Strategy::HoldDownlink => {
                        let d = listen / (1.0 - beta);
                        let along = (d - transponder.downlink().0 as f64).abs();
                        (d, transponder.uplink().0 as f64 + along)
                    }
                    Strategy::HoldUplink => {
                        let u = matching_up * (1.0 - beta);
                        let along = u - transponder.uplink().0 as f64;
                        let d0 = transponder.downlink().0 as f64;
                        (
                            if transponder.inverting() {
                                d0 - along
                            } else {
                                d0 + along
                            },
                            u,
                        )
                    }
                };
                assert!(
                    (p.downlink_at_satellite_hz - down_sat).abs() < 1e-3,
                    "{strategy:?}"
                );
                assert!(
                    (p.uplink_at_satellite_hz - up_sat).abs() < 1e-3,
                    "{strategy:?}"
                );
                assert!((p.downlink_hz - down_sat * (1.0 - beta)).abs() < 1e-3);
                assert!((p.uplink_hz - up_sat / (1.0 - beta)).abs() < 1e-3);
                // The loop closes: what is sent arrives, crosses the
                // transponder and comes down where it is heard.
                let arrives = p.uplink_hz * (1.0 - beta);
                let down = transponder.downlink_for(arrives).unwrap();
                assert!((down * (1.0 - beta) - p.downlink_hz).abs() < 1e-3);
                // No calibration: the dials read true.
                assert_eq!(p.downlink_dial_hz, p.downlink_hz);
                assert_eq!(p.uplink_dial_hz, p.uplink_hz);
                match strategy {
                    Strategy::Satellite => {}
                    Strategy::HoldDownlink => assert!((p.downlink_hz - listen).abs() < 1e-3),
                    Strategy::HoldUplink => assert!((p.uplink_hz - matching_up).abs() < 1e-3),
                }
            }
        }
        // The default options are the original preview.
        assert_eq!(
            predictor
                .doppler_preview_with(
                    &observer,
                    &transponder,
                    listen,
                    aos,
                    los,
                    5.0,
                    &DopplerOptions::default()
                )
                .unwrap(),
            predictor
                .doppler_preview(&observer, &transponder, listen, aos, los, 5.0)
                .unwrap()
        );
    }
}

#[test]
fn held_frequencies_move_the_spot_at_the_satellite() {
    let predictor = predictor();
    let observer = fn31();
    let (aos, los) = first_pass(&predictor, &observer);
    let t = inverting();
    let held = predictor
        .doppler_preview_with(
            &observer,
            &t,
            435_850_000.0,
            aos,
            los,
            60.0,
            &with(Strategy::HoldDownlink, Calibration::default()),
        )
        .unwrap();
    // Approaching at AOS: the satellite must send below the listening
    // frequency to be heard on it, and above it at LOS.
    assert!(held.first().unwrap().downlink_at_satellite_hz < 435_850_000.0);
    assert!(held.last().unwrap().downlink_at_satellite_hz > 435_850_000.0);
}

#[test]
fn calibration_shifts_only_the_dials() {
    let predictor = predictor();
    let observer = fn31();
    let (aos, los) = first_pass(&predictor, &observer);
    let t = inverting();
    let cal = Calibration {
        uplink_hz: -250.0,
        downlink_hz: 600.0,
    };
    for strategy in [
        Strategy::Satellite,
        Strategy::HoldDownlink,
        Strategy::HoldUplink,
    ] {
        let plain = predictor
            .doppler_preview_with(
                &observer,
                &t,
                435_850_000.0,
                aos,
                los,
                30.0,
                &with(strategy, Calibration::default()),
            )
            .unwrap();
        let calibrated = predictor
            .doppler_preview_with(
                &observer,
                &t,
                435_850_000.0,
                aos,
                los,
                30.0,
                &with(strategy, cal),
            )
            .unwrap();
        for (a, b) in plain.iter().zip(&calibrated) {
            assert_eq!(a.downlink_hz, b.downlink_hz);
            assert_eq!(a.uplink_hz, b.uplink_hz);
            assert_eq!(b.downlink_dial_hz - a.downlink_hz, 600.0);
            assert_eq!(b.uplink_dial_hz - a.uplink_hz, -250.0);
        }
    }
    for bad in [f64::NAN, f64::INFINITY] {
        assert_eq!(
            predictor.doppler_preview_with(
                &observer,
                &t,
                435_850_000.0,
                aos,
                los,
                30.0,
                &with(
                    Strategy::Satellite,
                    Calibration {
                        uplink_hz: bad,
                        downlink_hz: 0.0
                    }
                ),
            ),
            Err(TuningError::Calibration)
        );
    }
}

#[test]
fn a_held_frequency_can_leave_a_narrow_passband() {
    let predictor = predictor();
    let observer = fn31();
    let (aos, los) = first_pass(&predictor, &observer);
    // 2 kHz wide: the ±10 kHz drift on 70 cm leaves it at once.
    let narrow = Transponder::new((145_950_000, 145_952_000), (435_851_000, 435_849_000)).unwrap();
    for strategy in [Strategy::HoldDownlink, Strategy::HoldUplink] {
        assert_eq!(
            predictor.doppler_preview_with(
                &observer,
                &narrow,
                435_850_000.0,
                aos,
                los,
                30.0,
                &with(strategy, Calibration::default()),
            ),
            Err(TuningError::LeavesPassband { utc: aos })
        );
    }
    // Fixed at the satellite never leaves it.
    assert!(predictor
        .doppler_preview_with(
            &observer,
            &narrow,
            435_850_000.0,
            aos,
            los,
            30.0,
            &DopplerOptions::default(),
        )
        .is_ok());
}
