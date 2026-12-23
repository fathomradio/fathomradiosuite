//! POCSAG on the command line.

use std::process::{Command, Output};

const GOLDEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../fathomdigital-modes/tests/vectors/pocsag.wav"
);

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fathomdigital-cli"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn a_file_that_ends_with_the_transmission_is_read_whole() {
    let out = run(&["decode", GOLDEN, "--mode", "pocsag"]);
    let text = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 4, "{text}");
    assert!(
        lines[0].starts_with("1234567 | function 3 | 1200 baud | TEST ONLY."),
        "{text}"
    );
    assert_eq!(lines[1], "1000 | function 0 | 1200 baud | 0123456789-U[5]");
    assert_eq!(lines[2], "2097142 | function 1 | 1200 baud | no message");
    let out = run(&["decode", GOLDEN, "--mode", "pocsag", "--as", "numeric"]);
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("0123456789-U[5]") && !text.contains("TEST ONLY"));
}

#[test]
fn a_page_is_never_sent() {
    for args in [
        &["send", "TEST", "--mode", "pocsag", "--output", "none"][..],
        &["encode", "never-written.wav", "TEST", "--mode", "pocsag"],
    ] {
        let out = run(args);
        assert!(!out.status.success(), "{args:?}");
        let why = String::from_utf8(out.stderr).unwrap();
        assert!(why.contains("cannot be used here"), "{args:?}: {why}");
    }
    assert!(!std::path::Path::new("never-written.wav").exists());
}
