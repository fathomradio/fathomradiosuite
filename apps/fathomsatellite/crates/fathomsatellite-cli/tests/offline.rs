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
