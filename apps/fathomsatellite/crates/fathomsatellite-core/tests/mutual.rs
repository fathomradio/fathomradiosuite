//! Shared windows, checked against the look angles of both stations.

use fathomsatellite_core::{import_tle, Observer, Predictor, SearchOptions};

const ISS_2008: &str = "ISS (ZARYA)
1 25544U 98067A   08264.51782528 -.00002182  00000-0 -11606-4 0  2927
2 25544  51.6416 247.4627 0006703 130.5360 325.0288 15.72125391563537";
const START: f64 = 1_222_038_000.0;

fn iss() -> Predictor {
    Predictor::new(import_tle(ISS_2008, "fixture", 0).sets.remove(0)).unwrap()
}

fn at(lat: f64, lon: f64, mask: f64) -> Observer {
    Observer::new(lat, lon, 0.0, mask).unwrap()
}

#[test]
fn both_stations_see_it_exactly_in_the_window() {
    let sat = iss();
    let home = at(41.5, -73.0, 5.0);
    for partner in [
        at(41.5, -93.0, 0.0),
        at(50.0, -60.0, 10.0),
        at(20.0, -73.0, 3.0),
    ] {
        assert!(sat.can_be_shared(&home, &partner));
        let day = sat
            .passes(&home, START, START + 86_400.0, &SearchOptions::default())
            .unwrap();
        let mut shared = 0;
        for pass in day.passes {
            let (from, to) = (pass.start.utc(), pass.end.utc());
            let windows = sat.shared_windows(&partner, from, to, 0.0).unwrap();
            shared += windows.len();
            let mut t = from;
            while t <= to {
                let up = |o: &Observer| sat.look(o, t).unwrap().elevation_deg > o.mask_deg;
                let inside = windows.iter().any(|w| t > w.start && t < w.end);
                // Leave out the instants at which either one crosses.
                let edge = windows
                    .iter()
                    .flat_map(|w| [w.start, w.end])
                    .chain([from, to])
                    .any(|e| (t - e).abs() < 0.1);
                assert!(edge || inside == (up(&home) && up(&partner)), "{t}");
                t += 1.0;
            }
            for w in &windows {
                let long = w.end - w.start;
                assert!(w.peak.elevation_deg >= partner.mask_deg);
                let kept = |min| sat.shared_windows(&partner, from, to, min).unwrap();
                assert!(kept(long).contains(w));
                assert!(!kept(long + 0.1).contains(w));
            }
        }
        assert!(shared > 0);
    }
}

#[test]
fn stations_too_far_apart_never_share_a_low_orbit() {
    let sat = iss();
    // The 2008 ISS was some 350 km up.
    assert!((330.0..380.0).contains(&sat.apogee_km()));
    let home = at(41.5, -73.0, 0.0);
    let far = at(48.0, 2.0, 0.0);
    assert!(!sat.can_be_shared(&home, &far));
    let day = sat
        .passes(
            &home,
            START,
            START + 3.0 * 86_400.0,
            &SearchOptions::default(),
        )
        .unwrap();
    for pass in day.passes {
        let (from, to) = (pass.start.utc(), pass.end.utc());
        assert!(sat.shared_windows(&far, from, to, 0.0).unwrap().is_empty());
    }
    // A higher mask brings the limit closer.
    let near = at(41.5, -40.0, 0.0);
    assert!(sat.can_be_shared(&home, &near));
    assert!(!sat.can_be_shared(&at(41.5, -73.0, 30.0), &at(41.5, -40.0, 30.0)));
}
