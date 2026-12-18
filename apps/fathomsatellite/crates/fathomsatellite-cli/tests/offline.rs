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
