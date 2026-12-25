//! ALE on the command line.

use std::process::{Command, Output};

const GOLDEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../fathomdigital-modes/tests/vectors/ale-2g.wav"
);

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fathomdigital-cli"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn a_file_is_read_call_by_call() {
    let out = run(&["decode", GOLDEN, "--mode", "ale-2g"]);
    let text = String::from_utf8(out.stdout).unwrap();
    let written = include_str!("../../fathomdigital-modes/tests/vectors/ale-2g.txt");
    assert_eq!(text, written);
}

#[test]
fn a_call_is_never_sent() {
    for args in [
        &["send", "TEST", "--mode", "ale-2g", "--output", "none"][..],
        &["encode", "never-written.wav", "TEST", "--mode", "ale-2g"],
    ] {
        let out = run(args);
        assert!(!out.status.success(), "{args:?}");
        let why = String::from_utf8(out.stderr).unwrap();
        assert!(why.contains("cannot be used here"), "{args:?}: {why}");
    }
    assert!(!std::path::Path::new("never-written.wav").exists());
}
