//! Prediction checks. Reference vectors are the published SGP4 verification
//! cases from Vallado et al., "Revisiting Spacetrack Report #3" (AIAA
//! 2006-6753). The observer is the centre of the suite's fictional grid FN31.

use fathomsatellite_core::{
    gmst, import_omm_json, import_tle, look, Freshness, FreshnessPolicy, Observer, PassEnd,
    PassStart, Predictor, SearchOptions, Warning,
};

const VANGUARD: &str = "1 00005U 58002B   00179.78495062  .00000023  00000-0  28098-4 0  4753
2 00005  34.2682 348.7242 1859667 331.7664  19.3264 10.82419157413667";

const ISS_2008: &str = "ISS (ZARYA)
1 25544U 98067A   08264.51782528 -.00002182  00000-0 -11606-4 0  2927
2 25544  51.6416 247.4627 0006703 130.5360 325.0288 15.72125391563537";

const GEO: &str = "1 28626U 05008A   06176.46683397 -.00000205  00000-0  10000-3 0  2190
2 28626   0.0019 286.9433 0000335  13.7918  55.6504  1.00270176  4891";

fn predictor(text: &str) -> Predictor {
    let import = import_tle(text, "fixture", 0);
    assert!(import.rejected.is_empty(), "{:?}", import.rejected);
    Predictor::new(import.sets.into_iter().next().unwrap()).unwrap()
}

fn fn31(mask: f64) -> Observer {
    Observer::new(41.5, -73.0, 0.0, mask).unwrap()
}

fn assert_close(actual: f64, expected: f64, tolerance: f64, what: &str) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{what}: {actual} is not within {tolerance} of {expected}"
    );
}

#[test]
fn matches_published_sgp4_vectors() {
    let p = predictor(VANGUARD);
    assert_eq!(p.set().catalog_id(), 5);
    assert_close(p.set().epoch_unix(), 962_131_819.733_568, 1e-3, "epoch");
    let cases = [
        (
            0.0,
            [7022.46529266, -1400.08296755, 0.03995155],
            [1.893841015, 6.405893759, 4.534807250],
        ),
        (
            360.0,
            [-7154.03120202, -3783.17682504, -3536.19412294],
            [4.741887409, -4.151817765, -2.093935425],
        ),
        (
            720.0,
            [-7134.59340119, 6531.68641334, 3260.27186483],
            [-4.113793027, -2.911922039, -2.557327851],
        ),
        (
            1080.0,
            [5568.53901181, 4492.06992591, 3863.87641983],
            [-4.209106476, 5.159719888, 2.744852980],
        ),
    ];
    for (minutes, r, v) in cases {
        let state = p.state(p.set().epoch_unix() + minutes * 60.0).unwrap();
        for i in 0..3 {
            assert_close(state.teme_km[i], r[i], 1e-4, "position km");
            assert_close(state.teme_km_s[i], v[i], 1e-7, "velocity km/s");
        }
    }
}

#[test]
fn sidereal_time_matches_vallado_example() {
    // Vallado, Fundamentals of Astrodynamics, example 3-5: 1992-08-20 12:14 UT1.
    assert_close(
        gmst(714_312_840.0).to_degrees(),
        152.578_787_810,
        1e-5,
        "GMST",
    );
}

#[test]
fn rotating_frame_keeps_distance_from_the_centre() {
    let p = predictor(ISS_2008);
    let s = p.state(p.set().epoch_unix() + 1234.0).unwrap();
    let norm = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    assert_close(
        norm(s.ecef_km),
        norm(s.teme_km),
        1e-9,
        "rotation preserves radius",
    );
    // Ground-relative speed differs from inertial speed by at most ωr.
    let diff = (norm(s.ecef_km_s) - norm(s.teme_km_s)).abs();
    assert!(diff < 7.3e-5 * norm(s.teme_km) + 1e-9);
}

#[test]
fn look_angles_for_known_geometry() {
    let site = fn31(0.0);
    let up = {
        let lat = 41.5f64.to_radians();
        let lon = (-73.0f64).to_radians();
        [lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin()]
    };
    let base = site.ecef_km();
    let overhead = [
        base[0] + 500.0 * up[0],
        base[1] + 500.0 * up[1],
        base[2] + 500.0 * up[2],
    ];
    // Moving straight up at 1 km/s: receding.
    let l = look(&site, overhead, [up[0], up[1], up[2]]);
    assert_close(l.elevation_deg, 90.0, 1e-6, "zenith");
    assert_close(l.range_km, 500.0, 1e-6, "range");
    assert_close(l.range_rate_km_s, 1.0, 1e-9, "receding");
    let l = look(&site, overhead, [-up[0], -up[1], -up[2]]);
    assert_close(l.range_rate_km_s, -1.0, 1e-9, "approaching");

    // 100 km due north and due east along the local horizontal plane.
    let lat = 41.5f64.to_radians();
    let lon = (-73.0f64).to_radians();
    let north = [-lat.sin() * lon.cos(), -lat.sin() * lon.sin(), lat.cos()];
    let east = [-lon.sin(), lon.cos(), 0.0];
    let at = |dir: [f64; 3]| {
        [
            base[0] + 100.0 * dir[0],
            base[1] + 100.0 * dir[1],
            base[2] + 100.0 * dir[2],
        ]
    };
    let n = look(&site, at(north), [0.0; 3]);
    assert_close(n.azimuth_deg, 0.0, 1e-9, "north");
    assert_close(n.elevation_deg, 0.0, 1e-9, "horizon");
    assert_close(
        look(&site, at(east), [0.0; 3]).azimuth_deg,
        90.0,
        1e-9,
        "east",
    );
    let west = [-east[0], -east[1], -east[2]];
    assert_close(
        look(&site, at(west), [0.0; 3]).azimuth_deg,
        270.0,
        1e-9,
        "west",
    );
}

#[test]
fn passes_start_and_end_on_the_mask_and_peak_between() {
    let p = predictor(ISS_2008);
    let site = fn31(10.0);
    let start = p.set().epoch_unix();
    let search = p
        .passes(
            &site,
            start,
            start + 2.0 * 86_400.0,
            &SearchOptions::default(),
        )
        .unwrap();
    assert!(search.passes.len() >= 3, "{} passes", search.passes.len());
    let mut previous_end = start;
    for pass in &search.passes {
        let (PassStart::Acquired(aos), PassEnd::Lost(los)) = (pass.start, pass.end) else {
            panic!("pass clipped by a window that should contain it: {pass:?}");
        };
        assert!(aos > previous_end && los > aos);
        assert!(los - aos < 15.0 * 60.0, "ISS pass too long");
        previous_end = los;
        assert_close(pass.start_look.elevation_deg, 10.0, 0.01, "AOS on mask");
        assert_close(pass.end_look.elevation_deg, 10.0, 0.01, "LOS on mask");
        assert!(p.look(&site, aos - 1.0).unwrap().elevation_deg < 10.0);
        assert!(p.look(&site, los + 1.0).unwrap().elevation_deg < 10.0);
        assert!(pass.peak_utc > aos && pass.peak_utc < los);
        assert!(pass.peak.elevation_deg >= 10.0);
        for dt in [-5.0, 5.0] {
            let nearby = p.look(&site, pass.peak_utc + dt).unwrap().elevation_deg;
            assert!(
                nearby <= pass.peak.elevation_deg + 1e-6,
                "peak is a maximum"
            );
        }
        // Approaching at AOS, receding at LOS, both signs present.
        assert!(pass.start_look.range_rate_km_s < 0.0);
        assert!(pass.end_look.range_rate_km_s > 0.0);
        assert!(pass.peak.range_rate_km_s.abs() < pass.start_look.range_rate_km_s.abs());
    }
}

#[test]
fn windows_report_passes_in_progress() {
    let p = predictor(ISS_2008);
    let site = fn31(0.0);
    let start = p.set().epoch_unix();
    let all = p
        .passes(&site, start, start + 86_400.0, &SearchOptions::default())
        .unwrap();
    let pass = all.passes[0];
    let mid = pass.peak_utc;

    let from_mid = p
        .passes(&site, mid, mid + 3600.0, &SearchOptions::default())
        .unwrap();
    assert_eq!(from_mid.passes[0].start, PassStart::AlreadyVisible(mid));
    assert_close(
        from_mid.passes[0].end.utc(),
        pass.end.utc(),
        0.05,
        "same LOS",
    );

    let to_mid = p
        .passes(
            &site,
            pass.start.utc() - 600.0,
            mid,
            &SearchOptions::default(),
        )
        .unwrap();
    assert_eq!(
        to_mid.passes.last().unwrap().end,
        PassEnd::StillVisible(mid)
    );

    // Between two passes there is nothing to report.
    let gap_start = pass.end.utc() + 60.0;
    let gap = p
        .passes(
            &site,
            gap_start,
            gap_start + 120.0,
            &SearchOptions::default(),
        )
        .unwrap();
    assert!(gap.passes.is_empty());
    assert!(p
        .passes(&site, start, start, &SearchOptions::default())
        .unwrap()
        .passes
        .is_empty());
}

#[test]
fn grazing_passes_between_samples_are_found() {
    let p = predictor(ISS_2008);
    let start = p.set().epoch_unix();
    let low = fn31(0.0);
    let fine = SearchOptions {
        step_s: 5.0,
        ..SearchOptions::default()
    };
    let reference = p
        .passes(&low, start, start + 2.0 * 86_400.0, &fine)
        .unwrap();
    // Set the mask just under the lowest peak so that pass lasts seconds.
    let lowest = reference
        .passes
        .iter()
        .min_by(|a, b| a.peak.elevation_deg.total_cmp(&b.peak.elevation_deg))
        .unwrap();
    let mask = lowest.peak.elevation_deg - 0.05;
    let grazing = Observer::new(41.5, -73.0, 0.0, mask).unwrap();
    let coarse = SearchOptions {
        step_s: 60.0,
        ..SearchOptions::default()
    };
    let window = (lowest.peak_utc - 1800.0, lowest.peak_utc + 1800.0);
    let found = p.passes(&grazing, window.0, window.1, &coarse).unwrap();
    assert_eq!(found.passes.len(), 1, "{found:?}");
    let pass = found.passes[0];
    assert!(pass.end.utc() - pass.start.utc() < 60.0, "brief pass");
    assert_close(pass.peak_utc, lowest.peak_utc, 1.0, "same peak");
}

#[test]
fn a_geostationary_satellite_stays_visible() {
    let p = predictor(GEO);
    let start = p.set().epoch_unix();
    // Stand under the satellite.
    let s = p.state(start).unwrap();
    let lon = s.ecef_km[1].atan2(s.ecef_km[0]).to_degrees();
    let site = Observer::new(0.0, lon, 0.0, 0.0).unwrap();
    let search = p
        .passes(&site, start, start + 86_400.0, &SearchOptions::default())
        .unwrap();
    assert_eq!(search.passes.len(), 1);
    let pass = search.passes[0];
    assert_eq!(pass.start, PassStart::AlreadyVisible(start));
    assert_eq!(pass.end, PassEnd::StillVisible(start + 86_400.0));
    assert!(pass.peak.elevation_deg > 85.0);
    assert!(pass.peak.range_rate_km_s.abs() < 0.01);
}

#[test]
fn stale_elements_and_unknown_clocks_are_flagged() {
    let p = predictor(ISS_2008);
    let epoch = p.set().epoch_unix();
    let policy = FreshnessPolicy::default();
    assert!(matches!(
        p.set().freshness(epoch + 86_400.0, policy),
        Freshness::Fresh { .. }
    ));
    assert!(matches!(
        p.set().freshness(epoch + 7.0 * 86_400.0, policy),
        Freshness::Aging { .. }
    ));
    assert!(matches!(
        p.set().freshness(epoch + 30.0 * 86_400.0, policy),
        Freshness::Stale { .. }
    ));
    assert!(matches!(
        p.set().freshness(epoch - 2.0 * 86_400.0, policy),
        Freshness::Future { .. }
    ));

    let site = fn31(0.0);
    let late = epoch + 30.0 * 86_400.0;
    let search = p
        .passes(&site, late, late + 600.0, &SearchOptions::default())
        .unwrap();
    assert!(search
        .warnings
        .iter()
        .any(|w| matches!(w, Warning::Elements(Freshness::Stale { .. }))));
    assert!(search.warnings.contains(&Warning::ClockUnknown));

    let good_clock = SearchOptions {
        clock_uncertainty_s: Some(0.2),
        ..SearchOptions::default()
    };
    let search = p.passes(&site, epoch, epoch + 600.0, &good_clock).unwrap();
    assert!(search.warnings.is_empty(), "{:?}", search.warnings);
    let poor_clock = SearchOptions {
        clock_uncertainty_s: Some(30.0),
        ..SearchOptions::default()
    };
    let search = p.passes(&site, epoch, epoch + 600.0, &poor_clock).unwrap();
    assert_eq!(
        search.warnings,
        vec![Warning::ClockPoor {
            uncertainty_s: 30.0
        }]
    );
}

#[test]
fn imports_keep_good_records_and_explain_bad_ones() {
    let corrupted = VANGUARD.replace("4753", "4754");
    let text = format!("{ISS_2008}\n\n0 VANGUARD 1\n{corrupted}\n{GEO}\nnot a record\n");
    let import = import_tle(&text, "elements.txt", 1_000);
    let ids: Vec<u64> = import.sets.iter().map(|s| s.catalog_id()).collect();
    assert_eq!(ids, vec![25544, 28626]);
    assert_eq!(import.sets[0].name(), Some("ISS (ZARYA)"));
    assert_eq!(import.sets[1].name(), None);
    assert_eq!(import.sets[0].source(), "elements.txt");
    assert_eq!(import.sets[0].imported_at(), 1_000);
    assert_eq!(import.rejected.len(), 2, "{:?}", import.rejected);
    // The corrupted set starts on line 6; the stray text is line 10.
    assert_eq!(import.rejected[0].line, 6);
    assert_eq!(import.rejected[1].line, 10);
    assert!(import.rejected.iter().all(|e| !e.reason.is_empty()));

    let lonely = import_tle(VANGUARD.lines().next().unwrap(), "x", 0);
    assert!(lonely.sets.is_empty());
    assert_eq!(lonely.rejected.len(), 1);
}

#[test]
fn imports_omm_json() {
    let omm = r#"[{
        "OBJECT_NAME": "ISS (ZARYA)",
        "OBJECT_ID": "1998-067A",
        "EPOCH": "2020-07-12T01:19:07.402656",
        "MEAN_MOTION": 15.49560532,
        "ECCENTRICITY": 0.0001771,
        "INCLINATION": 51.6435,
        "RA_OF_ASC_NODE": 225.4004,
        "ARG_OF_PERICENTER": 44.9625,
        "MEAN_ANOMALY": 5.1087,
        "EPHEMERIS_TYPE": 0,
        "CLASSIFICATION_TYPE": "U",
        "NORAD_CAT_ID": 25544,
        "ELEMENT_SET_NO": 999,
        "REV_AT_EPOCH": 23587,
        "BSTAR": 0.0049645,
        "MEAN_MOTION_DOT": 0.00289036,
        "MEAN_MOTION_DDOT": 0
    }, {"OBJECT_NAME": "BROKEN"}]"#;
    let import = import_omm_json(omm, "omm.json", 0);
    assert_eq!(import.sets.len(), 1);
    assert_eq!(import.sets[0].catalog_id(), 25544);
    // 2020-07-12T01:19:07.402656Z
    assert_close(
        import.sets[0].epoch_unix(),
        1_594_516_747.402_656,
        1e-5,
        "OMM epoch",
    );
    assert_eq!(import.rejected.len(), 1);
    assert_eq!(import.rejected[0].line, 2);
    assert!(Predictor::new(import.sets[0].clone()).is_ok());

    assert_eq!(import_omm_json("42", "x", 0).rejected.len(), 1);
    assert_eq!(import_omm_json("{", "x", 0).rejected.len(), 1);
}

#[test]
fn digests_identify_records_not_labels() {
    // Pinned against `sha256sum` of "tle\n" + the two Vanguard lines.
    let vanguard = import_tle(VANGUARD, "a.txt", 1);
    assert_eq!(
        vanguard.sets[0].digest().to_string(),
        "601389738789b4ba7a2b1aef5f2221964d2fd0d5f6eb9c33aee44b6608552b6a"
    );

    // Source label, import time, trailing spaces, blank lines and a `0 `
    // name prefix do not change the digest.
    let spaced = format!("\n{}  \n\n", VANGUARD.replace('\n', "   \n"));
    let again = import_tle(&spaced, "b.txt", 2);
    assert_eq!(again.sets[0].digest(), vanguard.sets[0].digest());
    let iss = import_tle(ISS_2008, "a", 0).sets[0].digest();
    let prefixed = import_tle(&format!("0 {ISS_2008}"), "b", 9).sets[0].digest();
    assert_eq!(iss, prefixed);

    // A different name, a different set or a new epoch does.
    let renamed = import_tle(&ISS_2008.replace("ISS (ZARYA)", "ISS"), "a", 0);
    assert_ne!(renamed.sets[0].digest(), iss);
    assert_ne!(
        import_tle(GEO, "a", 0).sets[0].digest(),
        vanguard.sets[0].digest()
    );
    let unnamed: String = ISS_2008.lines().skip(1).collect::<Vec<_>>().join("\n");
    assert_ne!(import_tle(&unnamed, "a", 0).sets[0].digest(), iss);
}

#[test]
fn omm_digests_ignore_key_order_and_number_spelling() {
    let a = r#"{"OBJECT_NAME": "ISS (ZARYA)", "EPOCH": "2020-07-12T01:19:07.402656",
        "MEAN_MOTION": 15.49560532, "ECCENTRICITY": 0.0001771, "INCLINATION": 51.6435,
        "RA_OF_ASC_NODE": 225.4004, "ARG_OF_PERICENTER": 44.9625, "MEAN_ANOMALY": 5.1087,
        "EPHEMERIS_TYPE": 0, "CLASSIFICATION_TYPE": "U", "NORAD_CAT_ID": 25544,
        "ELEMENT_SET_NO": 999, "REV_AT_EPOCH": 23587, "BSTAR": 0.0049645,
        "MEAN_MOTION_DOT": 0.00289036, "MEAN_MOTION_DDOT": 0}"#;
    let b = r#"{"MEAN_MOTION_DDOT": 0, "MEAN_MOTION_DOT": 2.89036e-3, "BSTAR": 4.9645e-3,
        "REV_AT_EPOCH": 23587, "ELEMENT_SET_NO": 999, "NORAD_CAT_ID": 25544,
        "CLASSIFICATION_TYPE": "U", "EPHEMERIS_TYPE": 0, "MEAN_ANOMALY": 5.1087,
        "ARG_OF_PERICENTER": 44.9625, "RA_OF_ASC_NODE": 225.4004, "INCLINATION": 51.6435,
        "ECCENTRICITY": 0.0001771, "MEAN_MOTION": 15.49560532,
        "EPOCH": "2020-07-12T01:19:07.402656", "OBJECT_NAME": "ISS (ZARYA)"}"#;
    let first = import_omm_json(a, "one.json", 1).sets[0].digest();
    let second = import_omm_json(&format!("[{b}]"), "two.json", 2).sets[0].digest();
    assert_eq!(first, second);
    assert_eq!(first.to_string().len(), 64);

    let moved = import_omm_json(&a.replace("5.1087", "5.1088"), "one.json", 1);
    assert_ne!(moved.sets[0].digest(), first);
}

#[test]
fn observer_limits() {
    assert!(Observer::new(91.0, 0.0, 0.0, 0.0).is_err());
    assert!(Observer::new(0.0, 181.0, 0.0, 0.0).is_err());
    assert!(Observer::new(0.0, 0.0, 20_000.0, 0.0).is_err());
    assert!(Observer::new(0.0, 0.0, 0.0, 70.0).is_err());
    assert!(Observer::new(f64::NAN, 0.0, 0.0, 0.0).is_err());
}
