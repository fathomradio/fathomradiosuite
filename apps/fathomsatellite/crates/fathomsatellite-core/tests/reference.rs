//! Comparison with outputs that other programs produced. `data/README.md`
//! gives their sources.

use fathomsatellite_core::{import_tle, Observer, PassEnd, PassStart, Predictor, SearchOptions};

const TLE: &str = include_str!("data/sgp4-ver.tle");
const EXPECTED: &str = include_str!("data/sgp4-ver.out");
/// The published output is in the other SGP4 mode, which moves this one.
const AFSPC_23599: &str = include_str!("data/sgp4-23599-afspc.out");
const PASSES: &str = include_str!("data/skyfield-passes.txt");
const ISS: &str = include_str!("../../../examples/iss-2008.tle");

fn numbers(line: &str) -> Vec<f64> {
    line.split_whitespace()
        .filter_map(|word| word.parse().ok())
        .collect()
}

#[test]
fn every_published_sgp4_case_matches() {
    let lines: Vec<&str> = TLE.lines().collect();
    let (mut cases, mut states) = (0, 0);
    let (mut worst_km, mut worst_km_s) = (0.0f64, 0.0f64);
    let mut rejected = Vec::new();
    let blocks: Vec<Vec<&str>> = EXPECTED.lines().fold(Vec::new(), |mut all, line| {
        if line.ends_with("xx") {
            all.push(vec![line]);
        } else {
            all.last_mut().unwrap().push(line);
        }
        all
    });
    assert_eq!(blocks.len(), lines.len() / 2);
    for (tle, block) in lines.chunks(2).zip(&blocks) {
        let catalog = block[0].trim_end_matches(" xx");
        assert_eq!(tle[0][2..7].trim_start_matches(['0', ' ']), catalog);
        let import = import_tle(&tle.join("\n"), "SGP4-VER", 0);
        let Some(set) = import.sets.into_iter().next() else {
            rejected.push(catalog);
            continue;
        };
        let p = Predictor::new(set).unwrap();
        cases += 1;
        let rows: Vec<&str> = if catalog == "23599" {
            AFSPC_23599.lines().collect()
        } else {
            block[1..].to_vec()
        };
        for line in rows {
            let row = numbers(line);
            let state = p
                .state(p.set().epoch_unix() + row[0] * 60.0)
                .unwrap_or_else(|err| panic!("{catalog} at {} min: {err}", row[0]));
            states += 1;
            for i in 0..3 {
                worst_km = worst_km.max((state.teme_km[i] - row[1 + i]).abs());
                worst_km_s = worst_km_s.max((state.teme_km_s[i] - row[4 + i]).abs());
            }
        }
    }
    // 11801 leaves out fields and 33333 to 33335 carry wrong checksums. The
    // importer refuses all four.
    assert_eq!(rejected, ["11801", "33333", "33334", "33335"]);
    assert_eq!((cases, states), (29, 583));
    // The output has 8 decimals of a km. Seconds since 1970 in an f64 resolve
    // to about 0.2 microseconds, or 2 mm at orbital speed.
    assert!(worst_km < 1e-5, "{worst_km:e} km");
    assert!(worst_km_s < 1e-8, "{worst_km_s:e} km/s");
}

#[test]
fn passes_match_skyfield() {
    let mut passes = 0;
    for case in PASSES.split("\ncase ").skip(1) {
        let mut lines = case.lines();
        let head: Vec<&str> = lines.next().unwrap().split_whitespace().collect();
        let text = if head[0] == "iss-2008.tle" { ISS } else { TLE };
        let set = import_tle(text, "fixture", 0)
            .sets
            .into_iter()
            .find(|s| s.catalog_id() == head[1].parse::<u64>().unwrap())
            .unwrap();
        let [lat, lon, height, mask, start, end] = numbers(&head[2..].join(" "))[..] else {
            panic!("bad case line")
        };
        let site = Observer::new(lat, lon, height, mask).unwrap();
        let found = Predictor::new(set)
            .unwrap()
            .passes(&site, start, end, &SearchOptions::default())
            .unwrap()
            .passes;
        let whole: Vec<_> = found
            .iter()
            .filter(|p| {
                matches!(p.start, PassStart::Acquired(_)) && matches!(p.end, PassEnd::Lost(_))
            })
            .collect();
        let expected: Vec<Vec<f64>> = lines.map(numbers).collect();
        assert_eq!(whole.len(), expected.len(), "{head:?}");
        for (pass, want) in whole.iter().zip(&expected) {
            passes += 1;
            let got = [
                pass.start.utc(),
                pass.peak_utc,
                pass.peak.elevation_deg,
                pass.peak.range_km,
                pass.end.utc(),
                pass.start_look.azimuth_deg,
                pass.end_look.azimuth_deg,
            ];
            // Skyfield uses real UT1 and full nutation where FathomSatellite
            // takes UTC and mean sidereal time, which moves a site by a few
            // hundred metres. Peaks are flat, so their time is less certain.
            let limits = [
                ("AOS s", 0.2),
                ("peak s", 0.5),
                ("peak elevation deg", 0.03),
                ("peak range km", 0.4),
                ("LOS s", 0.2),
                ("AOS azimuth deg", 0.05),
                ("LOS azimuth deg", 0.05),
            ];
            for ((what, limit), (got, want)) in limits.iter().zip(got.iter().zip(want)) {
                assert!(
                    (got - want).abs() <= *limit,
                    "{head:?} {what}: {got}, Skyfield {want}"
                );
            }
        }
    }
    assert_eq!(passes, 32);
}
