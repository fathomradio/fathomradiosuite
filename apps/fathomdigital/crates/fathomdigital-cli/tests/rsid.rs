//! RSID on the command line.

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fathomdigital-cli"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn a_message_is_named_in_a_file_and_read_back() {
    let dir = std::env::temp_dir().join(format!("fathomdigital-rsid-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("named.wav");
    let file = file.to_str().unwrap();
    let mode = ["--mode", "contestia-8-250", "--center", "1200"];
    let out = run(&[&["encode", file, "DE N0CALL", "--rsid"], &mode[..]].concat());
    assert!(out.status.success(), "{out:?}");
    let out = run(&["decode", file, "--mode", "rsid"]);
    let named = "Contestia 8/250, 1200 Hz | --mode contestia-8-250\n";
    assert_eq!(String::from_utf8(out.stdout).unwrap(), named);
    let out = run(&[&["decode", file], &mode[..]].concat());
    assert!(String::from_utf8(out.stdout).unwrap().contains("DE N0CALL"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_mode_without_a_number_is_not_named() {
    let args = [
        "encode",
        "never-written.wav",
        "K",
        "--rsid",
        "--mode",
        "hell-smt",
    ];
    let why = String::from_utf8(run(&args).stderr).unwrap();
    assert!(why.contains("hell-smt has no RSID"), "{why}");
}
