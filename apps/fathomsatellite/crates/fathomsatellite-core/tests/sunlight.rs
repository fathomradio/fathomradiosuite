//! The sun and eclipses against Skyfield with the JPL DE421 ephemeris; see
//! `data/README.md`.

use fathomsatellite_core::{
    import_tle, sun_look, wrap_longitude, Observer, Predictor, SearchOptions, Sunlight,
};

const REFERENCE: &str = include_str!("data/skyfield-sunlight.txt");
const ISS: &str = include_str!("../../../examples/iss-2008.tle");
const VERIFICATION: &str = include_str!("data/sgp4-ver.tle");

fn predictor(text: &str, catalog: u64) -> Predictor {
    let sets = import_tle(text, "fixture", 0).sets;
    let set = sets.into_iter().find(|s| s.catalog_id() == catalog);
    Predictor::new(set.unwrap()).unwrap()
}

#[test]
fn the_sun_is_where_skyfield_has_it() {
    let mut checked = 0;
    for line in REFERENCE.lines().filter_map(|l| l.strip_prefix("sun ")) {
        let v: Vec<f64> = line.split(' ').map(|f| f.parse().unwrap()).collect();
        let look = sun_look(&Observer::new(v[1], v[2], 0.0, 0.0).unwrap(), v[0]);
        let east = wrap_longitude(look.azimuth_deg - v[4]) * v[3].to_radians().cos();
        let off = (look.elevation_deg - v[3]).hypot(east);
        assert!(off < 0.03, "{line}: {off}");
        checked += 1;
    }
    assert_eq!(checked, 120);
}

#[test]
fn eclipses_begin_and_end_when_skyfield_says() {
    let mut lines = REFERENCE.lines().peekable();
    let (mut cases, mut crossings) = (0, 0);
    while let Some(line) = lines.next() {
        let Some(case) = line.strip_prefix("case ") else {
            continue;
        };
        let f: Vec<&str> = case.split(' ').collect();
        let text = if f[0] == "iss-2008.tle" {
            ISS
        } else {
            VERIFICATION
        };
        let sat = predictor(text, f[1].parse().unwrap());
        let light = |utc: f64| sat.state(utc).unwrap().sunlight();
        let (mut t, end): (f64, f64) = (f[2].parse().unwrap(), f[3].parse().unwrap());
        let mut lit = f[4] == "1";
        loop {
            let next = lines.next_if(|l| l.starts_with("cross "));
            let v: Vec<f64> = next
                .map(|l| l[6..].split(' ').map(|x| x.parse().unwrap()).collect())
                .unwrap_or_default();
            let until = v.first().copied().unwrap_or(end);
            // Skyfield asks for the middle of the sun. Leave out the half
            // minute in which the edge of the sun and the Earth's shape count.
            let wanted = if lit {
                Sunlight::Full
            } else {
                Sunlight::Eclipse
            };
            t += 30.0;
            while t < until - 30.0 {
                assert_eq!(light(t), wanted, "{case} {t}");
                t += 10.0;
            }
            if v.is_empty() {
                break;
            }
            // Somewhere in that time the sun is partly hidden.
            assert!((-300..300).any(|k| light(until + f64::from(k) * 0.1) == Sunlight::Partial));
            crossings += 1;
            t = until;
            lit = v[1] == 1.0;
        }
        cases += 1;
    }
    assert_eq!(cases, 2);
    assert!(crossings > 60, "{crossings}");
}

#[test]
fn seen_by_eye_only_in_sunlight_after_dusk() {
    let sat = predictor(ISS, 25_544);
    let home = Observer::new(41.5, -73.0, 0.0, 10.0).unwrap();
    let start = 1_222_038_000.0;
    let day = sat
        .passes(
            &home,
            start,
            start + 5.0 * 86_400.0,
            &SearchOptions::default(),
        )
        .unwrap();
    let mut seen = 0.0;
    let mut darker = 0.0;
    for pass in &day.passes {
        let (a, b) = (pass.start.utc(), pass.end.utc());
        let windows = sat.eye_windows(&home, a, b, 6.0).unwrap();
        let mut t = a;
        while t < b {
            let state = sat.state(t).unwrap();
            let want = state.sunlight() == Sunlight::Full
                && sun_look(&home, t).elevation_deg < -6.0
                && sat.look(&home, t).unwrap().elevation_deg > 10.0;
            let edge = windows
                .iter()
                .flat_map(|(x, y)| [*x, *y])
                .chain([a, b])
                .any(|e| (t - e).abs() < 0.2);
            let inside = windows.iter().any(|(x, y)| t > *x && t < *y);
            assert!(edge || inside == want, "{t}");
            t += 1.0;
        }
        let long = |w: &[(f64, f64)]| w.iter().map(|(x, y)| y - x).sum::<f64>();
        seen += long(&windows);
        darker += long(&sat.eye_windows(&home, a, b, 18.0).unwrap());
    }
    assert!(seen > darker && darker >= 0.0, "{seen} {darker}");
}
