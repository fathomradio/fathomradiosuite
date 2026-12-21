use std::process::Command;

#[test]
fn documented_preview() {
    let output = Command::new(env!("CARGO_BIN_EXE_fathomsatellite"))
        .args("preview 1700000000 1700000600 1700000300 145800000 -5000".split_whitespace())
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        "Offline preview | Visible | downlink 145802432 Hz"
    );
    assert!(output.stderr.is_empty());
}

#[test]
fn invalid_input_has_no_partial_output() {
    for args in ["preview 10 9 8 145800000 0", "invalid", "help extra"] {
        let output = Command::new(env!("CARGO_BIN_EXE_fathomsatellite"))
            .args(args.split_whitespace())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }
}

fn elements() -> String {
    format!("{}/../../examples/iss-2008.tle", env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn documented_passes() {
    let output = Command::new(env!("CARGO_BIN_EXE_fathomsatellite"))
        .args(["passes", &elements()])
        .args("41.5 -73 0 1222000000 12 10 --clock-uncertainty 0.5".split_whitespace())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        "ISS (ZARYA) 25544 | 1 passes\n  AOS 2008-09-21T23:17:33Z az 216 | max 2008-09-21T23:20:24Z el 49.0 az 140 | LOS 2008-09-21T23:23:16Z az 064"
    );
    assert!(output.stderr.is_empty());
}

#[test]
fn passes_warn_about_old_elements_and_unknown_clocks() {
    // Thirty days after the element epoch.
    let output = Command::new(env!("CARGO_BIN_EXE_fathomsatellite"))
        .args(["passes", &elements()])
        .args("41.5 -73 0 1224500000 1".split_whitespace())
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("warning: elements are stale"), "{text}");
    assert!(text.contains("warning: clock accuracy unknown"), "{text}");
}

#[test]
fn invalid_pass_requests_fail_cleanly() {
    let file = elements();
    for args in [
        vec![
            "passes",
            file.as_str(),
            "95",
            "-73",
            "0",
            "1222000000",
            "12",
        ],
        vec![
            "passes",
            file.as_str(),
            "41.5",
            "-73",
            "0",
            "1222000000",
            "0",
        ],
        vec!["passes", file.as_str(), "41.5", "-73", "0", "soon", "12"],
        vec![
            "passes",
            "missing.tle",
            "41.5",
            "-73",
            "0",
            "1222000000",
            "12",
        ],
        vec!["passes", file.as_str(), "41.5"],
        vec![
            "passes",
            file.as_str(),
            "41.5",
            "-73",
            "0",
            "1222000000",
            "12",
            "--clock-uncertainty",
        ],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_fathomsatellite"))
            .args(&args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert!(!output.stderr.is_empty(), "{args:?}");
    }
}

const TRACK: &str = "ISS (ZARYA) 25544 | 7 points | 2 pieces
  2008-09-21T12:26:40Z lat 2.20 lon 56.65 alt 356 km | footprint 1240 km
  2008-09-21T12:36:40Z lat 31.89 lon 81.69 alt 355 km | footprint 1236 km
  2008-09-21T12:46:40Z lat 51.02 lon 126.35 alt 356 km | footprint 1239 km
  crosses 180° at lat 42.62
  2008-09-21T12:56:40Z lat 42.42 lon -178.68 alt 352 km | footprint 1230 km
  2008-09-21T13:06:40Z lat 15.35 lon -147.72 alt 349 km | footprint 1221 km
  2008-09-21T13:16:40Z lat -15.46 lon -125.22 alt 355 km | footprint 1236 km
  2008-09-21T13:26:40Z lat -42.43 lon -94.34 alt 368 km | footprint 1268 km";

#[test]
fn documented_track() {
    let output = Command::new(env!("CARGO_BIN_EXE_fathomsatellite"))
        .args(["track", &elements(), "1222000000", "60", "600", "10"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), TRACK);
    assert!(output.stderr.is_empty());
}

#[test]
fn invalid_track_requests_fail_cleanly() {
    for args in [
        "1222000000 0 60",
        "1222000000 60 0.5",
        "1222000000 2000 60",
        "1222000000 60 60 70",
        "soon 60 60",
        "1222000000 60",
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_fathomsatellite"))
            .args(["track", &elements()])
            .args(args.split_whitespace())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{args}");
        assert!(output.stdout.is_empty(), "{args}");
        assert!(!output.stderr.is_empty(), "{args}");
    }
}

const DOPPLER: &str =
    "ISS (ZARYA) 25544 | 2008-09-21T23:15:31Z to 2008-09-21T23:25:18Z | inverting transponder | satellite fixed
  at the satellite: down 435850000 Hz, up 145950000 Hz
  2008-09-21T23:15:31Z el 0.0 rate -6.95 km/s | down 435860106 Hz (+10106) | up 145946616 Hz (-3384)
  2008-09-21T23:16:31Z el 4.2 rate -6.89 km/s | down 435860024 Hz (+10024) | up 145946643 Hz (-3357)
  2008-09-21T23:17:31Z el 9.8 rate -6.73 km/s | down 435859786 Hz (+9786) | up 145946723 Hz (-3277)
  2008-09-21T23:18:31Z el 18.4 rate -6.26 km/s | down 435859104 Hz (+9104) | up 145946952 Hz (-3048)
  2008-09-21T23:19:31Z el 34.1 rate -4.60 km/s | down 435856689 Hz (+6689) | up 145947760 Hz (-2240)
  2008-09-21T23:20:31Z el 48.6 rate +0.77 km/s | down 435848885 Hz (-1115) | up 145950373 Hz (+373)
  2008-09-21T23:21:31Z el 29.7 rate +5.20 km/s | down 435842437 Hz (-7563) | up 145952533 Hz (+2533)
  2008-09-21T23:22:31Z el 16.1 rate +6.42 km/s | down 435840665 Hz (-9335) | up 145953126 Hz (+3126)
  2008-09-21T23:23:31Z el 8.4 rate +6.79 km/s | down 435840135 Hz (-9865) | up 145953303 Hz (+3303)
  2008-09-21T23:24:31Z el 3.2 rate +6.92 km/s | down 435839946 Hz (-10054) | up 145953367 Hz (+3367)
  2008-09-21T23:25:18Z el 0.0 rate +6.95 km/s | down 435839890 Hz (-10110) | up 145953385 Hz (+3385)
Preview only: nothing tunes or keys a radio.";

#[test]
fn documented_doppler() {
    let output = Command::new(env!("CARGO_BIN_EXE_fathomsatellite"))
        .args(["doppler", &elements()])
        .args(
            "41.5 -73 0 1222038000 1 145900000-146000000 435900000-435800000 435850000 60"
                .split_whitespace(),
        )
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), DOPPLER);
    assert!(output.stderr.is_empty());
}

const HELD: &str = "ISS (ZARYA) 25544 | 2008-09-21T23:15:31Z to 2008-09-21T23:25:18Z | inverting transponder | downlink held
  held on the ground: down 435850000 Hz
  dial offsets: down +600 Hz, up -250 Hz (frequencies below are dial readings; shifts are true Doppler)
  2008-09-21T23:15:31Z el 0.0 rate -6.95 km/s | down 435850600 Hz (+0) | up 145956472 Hz (+6722) | at satellite down 435839894 Hz
  2008-09-21T23:17:31Z el 9.8 rate -6.73 km/s | down 435850600 Hz (+0) | up 145956259 Hz (+6509) | at satellite down 435840214 Hz
  2008-09-21T23:19:31Z el 34.1 rate -4.60 km/s | down 435850600 Hz (+0) | up 145954199 Hz (+4449) | at satellite down 435843311 Hz
  2008-09-21T23:21:31Z el 29.7 rate +5.20 km/s | down 435850600 Hz (+0) | up 145944719 Hz (-5031) | at satellite down 435857563 Hz
  2008-09-21T23:23:31Z el 8.4 rate +6.79 km/s | down 435850600 Hz (+0) | up 145943188 Hz (-6562) | at satellite down 435859865 Hz
  2008-09-21T23:25:18Z el 0.0 rate +6.95 km/s | down 435850600 Hz (+0) | up 145943025 Hz (-6725) | at satellite down 435860110 Hz
Preview only: nothing tunes or keys a radio.";

#[test]
fn documented_held_downlink_with_offsets() {
    let output = Command::new(env!("CARGO_BIN_EXE_fathomsatellite"))
        .args(["doppler", &elements()])
        .args(
            "41.5 -73 0 1222038000 1 145900000-146000000 435900000-435800000 435850000 120 \
             --strategy downlink --down-offset 600 --up-offset -250"
                .split_whitespace(),
        )
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), HELD);
    assert!(output.stderr.is_empty());
}

#[test]
fn invalid_doppler_requests_fail_cleanly() {
    for args in [
        // Listening outside the downlink.
        "41.5 -73 0 1222038000 1 145900000-146000000 435900000-435800000 145950000",
        // Passbands of different widths.
        "41.5 -73 0 1222038000 1 145900000-146000000 435900000-435850000 435870000",
        // Unknown strategy, a flag without its value, a bad offset.
        "41.5 -73 0 1222038000 1 145900000-146000000 435900000-435800000 435850000 --strategy sideways",
        "41.5 -73 0 1222038000 1 145900000-146000000 435900000-435800000 435850000 --up-offset",
        "41.5 -73 0 1222038000 1 145900000-146000000 435900000-435800000 435850000 --down-offset NaN",
        "41.5 -73 0 1222038000 1 145900000-146000000 435900000-435800000 435850000 --sideways",
        // A held downlink drives a 2 kHz transponder out of its passband.
        "41.5 -73 0 1222038000 1 145950000-145952000 435851000-435849000 435850000 --strategy downlink",
        // Uplink written high to low.
        "41.5 -73 0 1222038000 1 146000000-145900000 435900000-435800000 435850000",
        "41.5 -73 0 1222038000 1 145900000 435900000-435800000 435850000",
        "41.5 -73 0 1222038000 0 145900000-146000000 435900000-435800000 435850000",
        "41.5 -73 0 1222038000 1 145900000-146000000 435900000-435800000 435850000 0.5",
        "95 -73 0 1222038000 1 145900000-146000000 435900000-435800000 435850000",
        "41.5 -73 0 1222038000 1 145900000-146000000",
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_fathomsatellite"))
            .args(["doppler", &elements()])
            .args(args.split_whitespace())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{args}");
        assert!(output.stdout.is_empty(), "{args}");
        assert!(!output.stderr.is_empty(), "{args}");
    }
}
