//! The pass search checked against a dense scan of the same propagator.
//!
//! The search samples coarsely and refines events. A scan that evaluates the
//! elevation every second needs no refinement, so it shows any pass the
//! search missed, any event it placed wrongly and any peak it reported low.
//! This checks the search, not SGP4; the propagator is checked against the
//! published vectors in `prediction.rs`.
//!
//! The polar and Molniya-type sets are synthetic: fictional catalog numbers
//! and round elements chosen for the geometry, not any real satellite.

use fathomsatellite_core::{import_tle, Observer, PassEnd, PassStart, Predictor, SearchOptions};

const ISS_2008: &str = "ISS (ZARYA)
1 25544U 98067A   08264.51782528 -.00002182  00000-0 -11606-4 0  2927
2 25544  51.6416 247.4627 0006703 130.5360 325.0288 15.72125391563537";

/// Near-circular, about 850 km, 98.6 degrees.
const POLAR: &str = "1 99901U 99999A   08264.50000000  .00000000  00000-0  00000-0 0  9998
2 99901  98.6000 120.0000 0001000  90.0000   0.0000 14.30000000    15";

/// Twelve-hour orbit, eccentricity 0.72, apogee over the northern hemisphere.
const MOLNIYA: &str = "1 99902U 99999A   08264.50000000  .00000000  00000-0  00000-0 0  9999
2 99902  63.4000 200.0000 7200000 270.0000   0.0000  2.00600000    13";

/// Element epoch of all three sets, near enough: 2008-09-20 12:00 UTC.
const START: f64 = 1_221_912_000.0;
const SPAN: f64 = 86_400.0;
const SCAN_STEP: f64 = 1.0;
/// The search bisects events to 10 ms.
const REFINE: f64 = 0.01;

fn predictor(text: &str) -> Predictor {
    let import = import_tle(text, "fixture", 0);
    assert!(import.rejected.is_empty(), "{:?}", import.rejected);
    Predictor::new(import.sets.into_iter().next().unwrap()).unwrap()
}

fn observers() -> Vec<(&'static str, Observer)> {
    vec![
        ("FN31", Observer::new(41.5, -73.0, 0.0, 0.0).unwrap()),
        ("equator", Observer::new(0.0, 10.0, 0.0, 0.0).unwrap()),
        ("41N 150W", Observer::new(41.5, -150.0, 0.0, 0.0).unwrap()),
        ("70N", Observer::new(70.0, 25.0, 0.0, 0.0).unwrap()),
        ("78N", Observer::new(78.2, 15.6, 0.0, 5.0).unwrap()),
        ("north pole", Observer::new(90.0, 0.0, 0.0, 0.0).unwrap()),
        ("60S", Observer::new(-60.0, -45.0, 0.0, 0.0).unwrap()),
        (
            "south pole",
            Observer::new(-90.0, 0.0, 2800.0, 0.0).unwrap(),
        ),
    ]
}

/// One pass as the scan sees it: the first and last samples above the mask
/// and the highest sample.
struct Scanned {
    first: f64,
    last: f64,
    peak_el: f64,
}

fn scan(p: &Predictor, observer: &Observer) -> Vec<Scanned> {
    let mut out: Vec<Scanned> = Vec::new();
    let mut open = false;
    let steps = (SPAN / SCAN_STEP) as usize;
    for k in 0..=steps {
        let t = START + k as f64 * SCAN_STEP;
        let el = p.look(observer, t).unwrap().elevation_deg;
        if el > observer.mask_deg {
            if !open {
                out.push(Scanned {
                    first: t,
                    last: t,
                    peak_el: el,
                });
                open = true;
            }
            let pass = out.last_mut().unwrap();
            pass.last = t;
            pass.peak_el = pass.peak_el.max(el);
        } else {
            open = false;
        }
    }
    out
}

fn check(name: &str, text: &str) {
    let p = predictor(text);
    let options = SearchOptions {
        clock_uncertainty_s: Some(0.1),
        ..SearchOptions::default()
    };
    for (place, observer) in observers() {
        let found = p
            .passes(&observer, START, START + SPAN, &options)
            .unwrap()
            .passes;
        let scanned = scan(&p, &observer);
        let what = format!("{name} from {place}");
        assert_eq!(
            found.len(),
            scanned.len(),
            "{what}: search found {} passes, scan {}",
            found.len(),
            scanned.len()
        );
        for (pass, s) in found.iter().zip(&scanned) {
            match pass.start {
                PassStart::AlreadyVisible(t) => assert_eq!(t, START, "{what}"),
                PassStart::Acquired(t) => assert!(
                    t <= s.first + REFINE && s.first - t <= SCAN_STEP,
                    "{what}: AOS {t} against first visible sample {}",
                    s.first
                ),
            }
            match pass.end {
                PassEnd::StillVisible(t) => assert_eq!(t, START + SPAN, "{what}"),
                PassEnd::Lost(t) => assert!(
                    t >= s.last - REFINE && t - s.last <= SCAN_STEP,
                    "{what}: LOS {t} against last visible sample {}",
                    s.last
                ),
            }
            assert!(
                pass.peak.elevation_deg >= s.peak_el - 1e-3,
                "{what}: peak {:.4} below the scan's {:.4}",
                pass.peak.elevation_deg,
                s.peak_el
            );
            let at_peak = p.look(&observer, pass.peak_utc).unwrap().elevation_deg;
            assert!((at_peak - pass.peak.elevation_deg).abs() < 1e-9, "{what}");
        }
    }
}

#[test]
fn low_inclination_leo_matches_a_dense_scan() {
    check("ISS 2008", ISS_2008);
}

#[test]
fn polar_leo_matches_a_dense_scan() {
    check("polar", POLAR);
}

#[test]
fn molniya_orbit_matches_a_dense_scan() {
    check("Molniya", MOLNIYA);
}

#[test]
fn a_pass_that_rises_twice_reports_the_higher_peak() {
    // From 41.5N 150W the Molniya-type orbit climbs to about 81 degrees, sags
    // near apogee for hours, then climbs to about 80 degrees before setting.
    let p = predictor(MOLNIYA);
    let observer = Observer::new(41.5, -150.0, 0.0, 0.0).unwrap();
    let options = SearchOptions {
        clock_uncertainty_s: Some(0.1),
        ..SearchOptions::default()
    };
    let passes = p
        .passes(&observer, START, START + SPAN, &options)
        .unwrap()
        .passes;
    let long = passes
        .iter()
        .find(|pass| pass.end.utc() - pass.start.utc() > 6.0 * 3600.0)
        .expect("a long apogee pass");
    let (a, b) = (long.start.utc(), long.end.utc());
    let (mut early, mut late) = (f64::MIN, f64::MIN);
    let mut t = a;
    while t <= b {
        let el = p.look(&observer, t).unwrap().elevation_deg;
        if t < 0.5 * (a + b) {
            early = early.max(el);
        } else {
            late = late.max(el);
        }
        t += 10.0;
    }
    assert!((early - late).abs() > 0.5, "{early} {late}");
    assert!(
        long.peak.elevation_deg >= early.max(late) - 1e-3,
        "peak {} against {early} and {late}",
        long.peak.elevation_deg
    );
}

#[test]
fn a_pass_still_rising_at_the_window_end_peaks_there() {
    let p = predictor(ISS_2008);
    let observer = Observer::new(-60.0, -45.0, 0.0, 0.0).unwrap();
    let options = SearchOptions {
        clock_uncertainty_s: Some(0.1),
        ..SearchOptions::default()
    };
    let passes = p
        .passes(&observer, START, START + SPAN, &options)
        .unwrap()
        .passes;
    let last = passes.last().unwrap();
    assert_eq!(last.end, PassEnd::StillVisible(START + SPAN));
    let at_end = p.look(&observer, START + SPAN).unwrap().elevation_deg;
    let before = p.look(&observer, START + SPAN - 1.0).unwrap().elevation_deg;
    assert!(at_end > before, "still rising at the window end");
    assert_eq!(last.peak_utc, START + SPAN);
}
