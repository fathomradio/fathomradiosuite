//! Ground track, footprint and alert checks, all offline. Times are fixed
//! Unix seconds; the observer is the centre of the suite's fictional grid
//! FN31. The polar orbits are synthetic OMM records.

use fathomsatellite_core::{
    geodetic, ground_distance_km, import_omm_json, import_tle, split_at_antimeridian,
    wrap_longitude, AlertBook, AlertKind, Footprint, GroundPoint, Look, Observer, PassEnd,
    PassStart, PredictedPass, Predictor, SearchOptions, SubPoint, TrackError, MEAN_EARTH_RADIUS_KM,
};

const ISS_2008: &str = "ISS (ZARYA)
1 25544U 98067A   08264.51782528 -.00002182  00000-0 -11606-4 0  2927
2 25544  51.6416 247.4627 0006703 130.5360 325.0288 15.72125391563537";

const VANGUARD: &str = "1 00005U 58002B   00179.78495062  .00000023  00000-0  28098-4 0  4753
2 00005  34.2682 348.7242 1859667 331.7664  19.3264 10.82419157413667";

/// 2008-09-20T12:25:40Z, the ISS set's epoch, rounded.
const T0: f64 = 1_221_913_540.0;

fn predictor(text: &str) -> Predictor {
    Predictor::new(import_tle(text, "fixture", 0).sets.remove(0)).unwrap()
}

/// A synthetic circular orbit at `inclination` degrees, about 800 km up.
fn polar(inclination: f64) -> Predictor {
    let omm = format!(
        r#"{{"OBJECT_NAME": "POLAR TEST", "OBJECT_ID": "2000-000A",
        "EPOCH": "2008-09-20T12:00:00", "MEAN_MOTION": 14.2, "ECCENTRICITY": 0.0001,
        "INCLINATION": {inclination}, "RA_OF_ASC_NODE": 10.0, "ARG_OF_PERICENTER": 0.0,
        "MEAN_ANOMALY": 0.0, "EPHEMERIS_TYPE": 0, "CLASSIFICATION_TYPE": "U",
        "NORAD_CAT_ID": 99999, "ELEMENT_SET_NO": 1, "REV_AT_EPOCH": 1, "BSTAR": 0.0,
        "MEAN_MOTION_DOT": 0.0, "MEAN_MOTION_DDOT": 0.0}}"#
    );
    let import = import_omm_json(&omm, "synthetic", 0);
    assert!(import.rejected.is_empty(), "{:?}", import.rejected);
    Predictor::new(import.sets.into_iter().next().unwrap()).unwrap()
}

fn point(latitude_deg: f64, longitude_deg: f64) -> GroundPoint {
    GroundPoint {
        latitude_deg,
        longitude_deg,
    }
}

/// Great-circle angle between two points, degrees.
fn central_angle(a: GroundPoint, b: GroundPoint) -> f64 {
    let (la, lb) = (a.latitude_deg.to_radians(), b.latitude_deg.to_radians());
    let dl = (b.longitude_deg - a.longitude_deg).to_radians();
    let h = ((lb - la) / 2.0).sin().powi(2) + la.cos() * lb.cos() * (dl / 2.0).sin().powi(2);
    (2.0 * h.sqrt().min(1.0).asin()).to_degrees()
}

#[test]
fn geodetic_inverts_the_observer_position() {
    for (lat, lon, h) in [
        (41.5, -73.0, 0.0),
        (-33.9, 151.2, 1200.0),
        (0.0, 179.999, -400.0),
        (89.999_9, 10.0, 5.0),
        (-90.0, 0.0, 0.0),
    ] {
        let site = Observer::new(lat, lon, h, 0.0).unwrap();
        let (ground, height_km) = geodetic(site.ecef_km());
        assert!(
            (ground.latitude_deg - lat).abs() < 1e-9,
            "{lat}: {ground:?}"
        );
        if lat.abs() < 89.99 {
            assert!(
                (ground.longitude_deg - lon).abs() < 1e-9,
                "{lon}: {ground:?}"
            );
        }
        assert!((height_km * 1000.0 - h).abs() < 1e-3, "{h}: {height_km}");
    }
    assert_eq!(wrap_longitude(180.0), -180.0);
    assert_eq!(wrap_longitude(-190.0), 170.0);
    assert_eq!(wrap_longitude(540.0), -180.0);
}

#[test]
fn lines_are_split_where_they_cross_the_antimeridian() {
    let east = split_at_antimeridian(&[point(0.0, 170.0), point(10.0, -170.0)]);
    assert_eq!(east.len(), 2);
    assert_eq!(east[0], vec![point(0.0, 170.0), point(5.0, 180.0)]);
    assert_eq!(east[1], vec![point(5.0, -180.0), point(10.0, -170.0)]);

    let west = split_at_antimeridian(&[point(-20.0, -175.0), point(-10.0, 165.0)]);
    assert_eq!(west.len(), 2);
    assert!((west[0][1].latitude_deg - -17.5).abs() < 1e-9);
    assert_eq!(west[0][1].longitude_deg, -180.0);
    assert_eq!(west[1][0].longitude_deg, 180.0);

    let plain = [point(0.0, -10.0), point(5.0, 10.0), point(10.0, 30.0)];
    assert_eq!(split_at_antimeridian(&plain), vec![plain.to_vec()]);
    assert!(split_at_antimeridian(&[]).is_empty());
}

#[test]
fn the_iss_track_stays_within_its_inclination_and_below_itself() {
    let p = predictor(ISS_2008);
    let track = p.ground_track(T0, T0 + 86_400.0, 30.0).unwrap();
    assert_eq!(track.len(), 2881);
    assert_eq!(track.last().unwrap().utc, T0 + 86_400.0);
    let top = track
        .iter()
        .map(|s| s.ground.latitude_deg.abs())
        .fold(0.0, f64::max);
    // Geodetic latitude peaks a little above the 51.64° inclination.
    assert!((51.6..52.0).contains(&top), "{top}");
    assert!(track
        .iter()
        .all(|s| (300.0..450.0).contains(&s.altitude_km)));

    // About 15.7 revolutions a day: each crosses the antimeridian once.
    let pieces = split_at_antimeridian(&track.iter().map(|s| s.ground).collect::<Vec<_>>());
    assert!((15..=17).contains(&pieces.len()), "{}", pieces.len());
    for piece in &pieces {
        assert!(piece
            .windows(2)
            .all(|w| (w[1].longitude_deg - w[0].longitude_deg).abs() < 180.0));
    }

    // From the point below it, the satellite is overhead.
    for s in track.iter().step_by(97) {
        let below = Observer::new(s.ground.latitude_deg, s.ground.longitude_deg, 0.0, 0.0).unwrap();
        let look = p.look(&below, s.utc).unwrap();
        assert!(look.elevation_deg > 89.99, "{look:?}");
        assert!(
            (look.range_km - s.altitude_km).abs() < 1e-6,
            "{look:?} {s:?}"
        );
    }
}

#[test]
fn polar_orbits_pass_over_the_pole() {
    let track = polar(90.0).ground_track(T0, T0 + 6_100.0, 5.0).unwrap();
    let north = track
        .iter()
        .map(|s| s.ground.latitude_deg)
        .fold(-90.0, f64::max);
    let south = track
        .iter()
        .map(|s| s.ground.latitude_deg)
        .fold(90.0, f64::min);
    assert!(north > 89.5 && south < -89.5, "{north} {south}");

    // A sun-synchronous inclination tops out near 180° − 98° = 82°, and its
    // footprint there covers the pole.
    let track = polar(98.0).ground_track(T0, T0 + 6_100.0, 5.0).unwrap();
    let top = track
        .iter()
        .max_by(|a, b| a.ground.latitude_deg.total_cmp(&b.ground.latitude_deg))
        .unwrap();
    assert!((81.5..82.6).contains(&top.ground.latitude_deg), "{top:?}");
    let footprint = Footprint::new(top, 0.0, 72);
    assert!(footprint.covers_north_pole && !footprint.covers_south_pole);
}

#[test]
fn track_requests_are_checked() {
    let p = predictor(ISS_2008);
    assert_eq!(p.ground_track(T0, T0 + 60.0, 0.5), Err(TrackError::Step));
    assert_eq!(
        p.ground_track(T0, T0 + 60.0, f64::NAN),
        Err(TrackError::Step)
    );
    assert_eq!(p.ground_track(T0 + 60.0, T0, 10.0), Ok(Vec::new()));
    assert!(matches!(
        p.ground_track(T0, T0 + 1e9, 1.0),
        Err(TrackError::TooLong { .. })
    ));
    let one = p.ground_track(T0, T0, 10.0).unwrap();
    assert_eq!(one.len(), 1);
}

fn sub(latitude_deg: f64, longitude_deg: f64, altitude_km: f64) -> SubPoint {
    SubPoint {
        utc: T0,
        ground: point(latitude_deg, longitude_deg),
        altitude_km,
    }
}

#[test]
fn footprints_have_the_horizon_radius() {
    // At 420 km the horizon is acos(R / (R + h)) from the point below.
    let expected = (MEAN_EARTH_RADIUS_KM / (MEAN_EARTH_RADIUS_KM + 420.0))
        .acos()
        .to_degrees();
    let f = Footprint::new(&sub(41.5, -73.0, 420.0), 0.0, 90);
    assert!((f.radius_deg - expected).abs() < 1e-12);
    assert!((f.radius_deg - 20.26).abs() < 0.01, "{}", f.radius_deg);
    assert!((f.radius_km - 2252.0).abs() < 2.0, "{}", f.radius_km);
    assert_eq!(f.edge.len(), 90);
    for edge in &f.edge {
        assert!((central_angle(f.center, *edge) - f.radius_deg).abs() < 1e-9);
    }
    assert!(
        f.edge[0].latitude_deg > f.center.latitude_deg,
        "starts north"
    );
    assert!(!f.covers_north_pole && !f.covers_south_pole);

    // A mask shrinks it.
    let masked = Footprint::new(&sub(41.5, -73.0, 420.0), 10.0, 90);
    assert!(masked.radius_deg < f.radius_deg - 5.0);
    // A footprint at the antimeridian comes back as closed pieces.
    let wrapped = Footprint::new(&sub(0.0, 179.0, 420.0), 0.0, 90);
    let pieces = wrapped.edge_pieces();
    assert_eq!(pieces.len(), 3, "out, across, and back to the start");
    assert_eq!(pieces[0][0], pieces[2][pieces[2].len() - 1], "closed");
    // A low point near the south pole covers it.
    let south = Footprint::new(&sub(-80.0, 0.0, 800.0), 0.0, 36);
    assert!(south.covers_south_pole && !south.covers_north_pole);
}

fn pass(start: PassStart, end: PassEnd) -> PredictedPass {
    let look = Look {
        azimuth_deg: 0.0,
        elevation_deg: 0.0,
        range_km: 2000.0,
        range_rate_km_s: 0.0,
    };
    PredictedPass {
        catalog_id: 25544,
        start,
        end,
        peak_utc: (start.utc() + end.utc()) / 2.0,
        peak: look,
        start_look: look,
        end_look: look,
    }
}

#[test]
fn alerts_are_not_repeated_and_follow_new_elements() {
    let old = import_tle(ISS_2008, "a", 0).sets[0].digest();
    let new = import_tle(VANGUARD, "b", 0).sets[0].digest();
    let (start, end) = (T0, T0 + 86_400.0);
    let first = [
        pass(
            PassStart::Acquired(T0 + 1_000.0),
            PassEnd::Lost(T0 + 1_600.0),
        ),
        pass(
            PassStart::Acquired(T0 + 7_000.0),
            PassEnd::Lost(T0 + 7_500.0),
        ),
    ];
    let mut book = AlertBook::new();
    let plan = book.plan("home", 25544, old, start, end, &first);
    assert_eq!(plan.added.len(), 4);
    assert!(plan.moved.is_empty() && plan.withdrawn.is_empty());
    assert!(plan.added.iter().all(|a| a.observer == "home"));

    // The same search again alerts nothing new.
    let again = book.plan("home", 25544, old, start, end, &first);
    assert_eq!(again, Default::default());
    // Another observer gets its own alerts.
    assert_eq!(
        book.plan("field", 25544, old, start, end, &first)
            .added
            .len(),
        4
    );

    // New elements: the first pass shifts by 12 s, the second is gone, a
    // third appears.
    let second = [
        pass(
            PassStart::Acquired(T0 + 1_012.0),
            PassEnd::Lost(T0 + 1_612.0),
        ),
        pass(
            PassStart::Acquired(T0 + 20_000.0),
            PassEnd::Lost(T0 + 20_400.0),
        ),
    ];
    let plan = book.plan("home", 25544, new, start, end, &second);
    let utc = |alerts: &[fathomsatellite_core::Alert]| {
        alerts
            .iter()
            .map(|a| (a.kind, a.utc - T0))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        utc(&plan.moved),
        vec![(AlertKind::Aos, 1_012.0), (AlertKind::Los, 1_612.0)]
    );
    assert_eq!(
        utc(&plan.added),
        vec![(AlertKind::Aos, 20_000.0), (AlertKind::Los, 20_400.0)]
    );
    assert_eq!(
        utc(&plan.withdrawn),
        vec![(AlertKind::Aos, 7_000.0), (AlertKind::Los, 7_500.0)]
    );
    assert!(plan.moved.iter().all(|a| a.digest == new));
    // The other observer's alerts are untouched.
    assert_eq!(
        book.pending()
            .iter()
            .filter(|a| a.observer == "field")
            .count(),
        4
    );

    // Passes cut by the window edges alert only what happens inside it.
    let mut edges = AlertBook::new();
    let cut = [pass(
        PassStart::AlreadyVisible(T0),
        PassEnd::StillVisible(T0 + 60.0),
    )];
    assert!(edges
        .plan("home", 25544, old, T0, T0 + 60.0, &cut)
        .added
        .is_empty());

    // Due alerts come out in time order, once.
    let due = book.take_due(T0 + 1_700.0);
    assert_eq!(
        due.len(),
        4,
        "AOS and LOS of the first pass, for both observers"
    );
    assert!(due.windows(2).all(|w| w[0].utc <= w[1].utc));
    assert!(book.take_due(T0 + 1_700.0).is_empty());
}

#[test]
fn alerts_come_from_a_real_search() {
    let p = predictor(ISS_2008);
    let site = Observer::new(41.5, -73.0, 0.0, 10.0).unwrap();
    let search = p
        .passes(&site, T0, T0 + 86_400.0, &SearchOptions::default())
        .unwrap();
    let mut book = AlertBook::new();
    let digest = p.set().digest();
    let plan = book.plan("home", 25544, digest, T0, T0 + 86_400.0, &search.passes);
    let rising = search
        .passes
        .iter()
        .filter(|s| matches!(s.start, PassStart::Acquired(_)))
        .count();
    assert!(rising > 0);
    assert_eq!(
        plan.added
            .iter()
            .filter(|a| a.kind == AlertKind::Aos)
            .count(),
        rising
    );
    assert!(book
        .plan("home", 25544, digest, T0, T0 + 86_400.0, &search.passes)
        .added
        .is_empty());
}

#[test]
fn heading_and_speed_agree_with_the_track_itself() {
    let quarter = ground_distance_km(
        GroundPoint {
            latitude_deg: 90.0,
            longitude_deg: 0.0,
        },
        GroundPoint {
            latitude_deg: 0.0,
            longitude_deg: 123.0,
        },
    );
    assert!((quarter - MEAN_EARTH_RADIUS_KM * std::f64::consts::FRAC_PI_2).abs() < 1e-6);
    for sat in [predictor(ISS_2008), predictor(VANGUARD), polar(98.0)] {
        let start = sat.set().epoch_unix();
        for minute in 0..100 {
            let utc = start + f64::from(minute) * 60.0;
            let state = sat.state(utc).unwrap();
            let track = sat.ground_track(utc - 1.0, utc + 1.0, 2.0).unwrap();
            let (a, b) = (track[0].ground, track[1].ground);
            // Course over the ground from the two points around it.
            let north = (b.latitude_deg - a.latitude_deg).to_radians();
            let east = wrap_longitude(b.longitude_deg - a.longitude_deg).to_radians()
                * geodetic(state.ecef_km).0.latitude_deg.to_radians().cos();
            let course = east.atan2(north).to_degrees();
            let off = wrap_longitude(state.heading_deg() - course).abs();
            assert!(off < 0.5, "{utc}: {} and {course}", state.heading_deg());
            // The speed is the change of the inertial position.
            let (p, q) = (
                sat.state(utc - 0.5).unwrap().teme_km,
                sat.state(utc + 0.5).unwrap().teme_km,
            );
            let moved = (p[0] - q[0]).hypot(p[1] - q[1]).hypot(p[2] - q[2]);
            assert!((moved - state.speed_km_s()).abs() < 0.01, "{utc}");
        }
    }
}
