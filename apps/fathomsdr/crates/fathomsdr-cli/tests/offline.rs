use std::process::Command;

#[test]
fn documented_preview() {
    let output = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .args("plan 7100000 192000 6000 7074000:3000 7140000:6000".split_whitespace())
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        "RX 1 | offset -26000 Hz\nRX 2 | offset +40000 Hz"
    );
    assert!(output.stderr.is_empty());
}

#[test]
fn invalid_input_has_no_partial_output() {
    for args in [
        "plan 7100000 192000 6000 7074000:3000 7190000:6000",
        "invalid",
        "help extra",
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
            .args(args.split_whitespace())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }
}
