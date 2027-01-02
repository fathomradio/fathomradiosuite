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

const ROUTE_SOUTH_STOP: &str = "ISS (ZARYA) 25544 | 2008-09-21T23:15:31Z to 2008-09-21T23:25:18Z | route normal | pointing lost about 50 s
  2008-09-21T23:15:31Z sky az 221.8 el 0.0 | rotator az -138.2 el 0.0
  2008-09-21T23:16:31Z sky az 219.9 el 4.2 | rotator az -140.1 el 4.2
  2008-09-21T23:17:31Z sky az 216.6 el 9.8 | rotator az -143.4 el 9.8
  2008-09-21T23:18:31Z sky az 210.1 el 18.4 | rotator az -149.9 el 18.4
  2008-09-21T23:19:31Z sky az 192.5 el 34.1 | rotator az -167.5 el 34.1
  2008-09-21T23:20:31Z sky az 130.7 el 48.6 | rotator az 130.7 el 48.6
  2008-09-21T23:21:31Z sky az 81.8 el 29.7 | rotator az 81.8 el 29.7
  2008-09-21T23:22:31Z sky az 68.3 el 16.1 | rotator az 68.3 el 16.1
  2008-09-21T23:23:31Z sky az 62.9 el 8.4 | rotator az 62.9 el 8.4
  2008-09-21T23:24:31Z sky az 60.1 el 3.2 | rotator az 60.1 el 3.2
  2008-09-21T23:25:18Z sky az 58.7 el 0.0 | rotator az 58.7 el 0.0
  issue 2008-09-21T23:20:31Z: unwind from -168° to 131°, pointing lost 50 s
Plan only: nothing is sent to a rotator.";

const ROUTE_FLIP: &str = "ISS (ZARYA) 25544 | 2008-09-21T23:15:31Z to 2008-09-21T23:25:18Z | route flip | pointing held throughout
  2008-09-21T23:15:31Z sky az 221.8 el 0.0 | rotator az 41.8 el 180.0
  2008-09-21T23:16:31Z sky az 219.9 el 4.2 | rotator az 39.9 el 175.8
  2008-09-21T23:17:31Z sky az 216.6 el 9.8 | rotator az 36.6 el 170.2
  2008-09-21T23:18:31Z sky az 210.1 el 18.4 | rotator az 30.1 el 161.6
  2008-09-21T23:19:31Z sky az 192.5 el 34.1 | rotator az 12.5 el 145.9
  2008-09-21T23:20:31Z sky az 130.7 el 48.6 | rotator az -49.3 el 131.4
  2008-09-21T23:21:31Z sky az 81.8 el 29.7 | rotator az -98.2 el 150.3
  2008-09-21T23:22:31Z sky az 68.3 el 16.1 | rotator az -111.7 el 163.9
  2008-09-21T23:23:31Z sky az 62.9 el 8.4 | rotator az -117.1 el 171.6
  2008-09-21T23:24:31Z sky az 60.1 el 3.2 | rotator az -119.9 el 176.8
  2008-09-21T23:25:18Z sky az 58.7 el 0.0 | rotator az -121.3 el 180.0
Plan only: nothing is sent to a rotator.";

#[test]
fn documented_routes() {
    for (limits, want) in [
        ("-180 180 0 90", ROUTE_SOUTH_STOP),
        ("-180 180 0 180", ROUTE_FLIP),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_fathomsatellite"))
            .args(["route", &elements()])
            .args("41.5 -73 0 1222038000 1".split_whitespace())
            .args(limits.split_whitespace())
            .args(["--az-rate", "6"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), want);
        assert!(output.stderr.is_empty());
    }
}

#[test]
fn invalid_route_requests_fail_cleanly() {
    for args in [
        "41.5 -73 0 1222038000 1 0 0.5 0 90",
        "41.5 -73 0 1222038000 1 0 360 0 200",
        "41.5 -73 0 1222038000 1 0 360 0 90 --az-rate 0",
        "41.5 -73 0 1222038000 1 0 360 0 90 --step",
        "41.5 -73 0 1222038000 1 0 360 0 90 --sideways",
        "41.5 -73 0 1222038000 1 0 360 0",
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_fathomsatellite"))
            .args(["route", &elements()])
            .args(args.split_whitespace())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{args}");
        assert!(output.stdout.is_empty(), "{args}");
        assert!(!output.stderr.is_empty(), "{args}");
    }
}

fn next(file: &str, args: &str) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_fathomsatellite"))
        .args(["next", file])
        .args(args.split_whitespace())
        .output()
        .unwrap()
}

const NEXT: &str = "3 passes in 12 h from 2008-09-21T19:00:00-04:00
warning: clock accuracy unknown
ISS (ZARYA) 25544: in 15 min, rises 2008-09-21T19:15:31-04:00 222 SW, peaks 49 degrees at 2008-09-21T19:20:24-04:00 140 SE, sets 2008-09-21T19:25:18-04:00 059 NE, up 9 min
ISS (ZARYA) 25544: in 1 h 51 min, rises 2008-09-21T20:51:12-04:00 266 W, peaks 22 degrees at 2008-09-21T20:55:53-04:00 338 N, sets 2008-09-21T21:00:35-04:00 049 NE, up 9 min
ISS (ZARYA) 25544: in 6 h 39 min, rises 2008-09-22T01:39:01-04:00 305 NW, peaks 89 degrees at 2008-09-22T01:43:57-04:00 034 NE, sets 2008-09-22T01:48:51-04:00 126 SE, up 9 min";

#[test]
fn documented_next_passes() {
    let output = next(
        &elements(),
        "41.5 -73 0 1222038000 12 --min-peak 20 --utc-offset -04:00",
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), NEXT);
}

#[test]
fn next_merges_satellites_in_time_order_and_keeps_favourites() {
    let both =
        std::env::temp_dir().join(format!("fathomsatellite-next-{}.tle", std::process::id()));
    let text = std::fs::read_to_string(elements()).unwrap();
    std::fs::write(
        &both,
        format!("{}\n{}", text.trim_end(), include_str!("molniya.tle")),
    )
    .unwrap();
    let file = both.to_str().unwrap();
    // Starts while both are up.
    let run = |extra: &str| {
        let output = next(file, &format!("41.5 -73 0 1222039000 6 {extra}"));
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let all = run("");
    let passes: Vec<&str> = all.lines().filter(|l| l.contains(", peaks ")).collect();
    assert!(
        all.starts_with(&format!("{} passes", passes.len())),
        "{all}"
    );
    assert_eq!(
        passes.iter().filter(|l| l.contains(": up now, ")).count(),
        2
    );
    assert_eq!(all.matches("clock accuracy unknown").count(), 1, "{all}");
    let rises: Vec<&str> = passes
        .iter()
        .filter_map(|l| l.split("rises ").nth(1))
        .collect();
    assert!(rises.len() >= 3 && rises.is_sorted(), "{all}");
    let iss = run("--only 25544");
    assert!(!iss.contains("MOLNIYA"));
    assert_eq!(
        iss.matches(", peaks ").count(),
        passes.iter().filter(|l| l.starts_with("ISS")).count()
    );
    assert_eq!(run("--limit 1").matches(", peaks ").count(), 1);
    for bad in [
        "--only 99",
        "--only iss",
        "--min-peak 91",
        "--limit 0",
        "--utc-offset 4",
        "--utc-offset +15:00",
        "--sideways",
    ] {
        let output = next(file, &format!("41.5 -73 0 1222039000 6 {bad}"));
        assert_eq!(output.status.code(), Some(2), "{bad}");
        assert!(output.stdout.is_empty(), "{bad}");
    }
    std::fs::remove_file(both).unwrap();
}

fn watch(file: &str, args: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fathomsatellite"));
    command
        .args(["watch", file, "41.5", "-73", "0"])
        .args(args.split_whitespace());
    command
}

const WATCH: &str = "ISS (ZARYA) 25544 rises in 5 min, 2008-09-21T19:15:31-04:00 222 SW, peaks 49 degrees at 2008-09-21T19:20:24-04:00 140 SE, sets 2008-09-21T19:25:18-04:00
ISS (ZARYA) 25544 has set 2008-09-21T19:25:18-04:00 059 NE
ISS (ZARYA) 25544 rises in 5 min, 2008-09-21T20:51:12-04:00 266 W, peaks 22 degrees at 2008-09-21T20:55:53-04:00 338 N, sets 2008-09-21T21:00:35-04:00
ISS (ZARYA) 25544 has set 2008-09-21T21:00:35-04:00 049 NE";

#[test]
fn documented_watch() {
    let args = "--min-peak 20 --utc-offset -04:00 --test 1222038000 3";
    let output = watch(&elements(), args).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), WATCH);
    for bad in [
        "--lead 61",
        "--lead x",
        "--min-peak 91",
        "--only 7",
        "--test 1222038000",
        "--test 1222038000 0",
        "--utc-offset 4",
        "--loud",
    ] {
        let output = watch(&elements(), bad).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{bad}: {output:?}");
    }
}

#[cfg(unix)]
#[test]
fn watch_starts_a_program_with_each_line() {
    let dir = std::env::temp_dir().join(format!("fathomsatellite-run-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // mkdir names a directory after its one argument, spaces and all.
    let args = "--min-peak 20 --utc-offset -04:00 --test 1222038000 3 --run mkdir";
    let output = watch(
        &std::fs::canonicalize(elements()).unwrap().to_string_lossy(),
        args,
    )
    .current_dir(&dir)
    .output()
    .unwrap();
    assert!(output.status.success(), "{output:?}");
    let names = || -> Vec<String> {
        std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect()
    };
    // The programs run on their own, so give them a moment.
    for _ in 0..100 {
        if names().len() == 4 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let (mut names, mut lines) = (names(), WATCH.lines().collect::<Vec<_>>());
    names.sort();
    lines.sort_unstable();
    assert_eq!(names, lines);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_running_watch_follows_its_file_and_survives_a_bad_one() {
    use std::io::Read;
    let file =
        std::env::temp_dir().join(format!("fathomsatellite-live-{}.tle", std::process::id()));
    let good = std::fs::read_to_string(elements()).unwrap();
    std::fs::write(&file, &good).unwrap();
    let mut child = watch(file.to_str().unwrap(), "")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let wait = || std::thread::sleep(std::time::Duration::from_millis(1_500));
    wait();
    std::fs::write(&file, "nothing useful").unwrap();
    wait();
    std::fs::write(&file, &good).unwrap();
    wait();
    let running = child.try_wait().unwrap().is_none();
    child.kill().unwrap();
    child.wait().unwrap();
    let mut log = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut log)
        .unwrap();
    std::fs::remove_file(&file).unwrap();
    assert!(running, "{log}");
    let kept = log.find("keeping the elements read before").expect(&log);
    let again = log.find("read again").expect(&log);
    assert!(kept < again, "{log}");
}
