//! Made-up signals written, listed and heard through the program.

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn a_made_up_recording_is_written_and_heard() {
    let dir = std::env::temp_dir().join(format!("fathomsdr-simulate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |name: &str| dir.join(name).display().to_string();
    let meta = path("all.sigmf-meta");
    let out = run(&["simulate", "modes", &meta, "--seconds", "1.5"]);
    let said = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success(), "{said}");
    assert!(said.contains("7062000 Hz | CW | Morse: TEST"), "{said}");
    let out = run(&["inspect", &meta]);
    let said = String::from_utf8(out.stdout).unwrap();
    assert!(said.contains("96000 samples/s"), "{said}");
    assert!(said.contains("144000 samples | clipped 0"), "{said}");
    let out = run(&[
        "audio",
        &meta,
        "7120000:6000:am",
        &path("am.wav"),
        "--squelch",
    ]);
    let said = String::from_utf8(out.stdout).unwrap();
    assert!(said.contains("wrote"), "{said}");

    // Nothing is written over, and only known signals are made.
    for args in [
        ["simulate", "modes", &meta],
        ["simulate", "tv", &path("tv.sigmf-meta")],
        ["simulate", "fm", &path("fm.wav")],
    ] {
        assert_eq!(run(&args).status.code(), Some(2), "{args:?}");
    }
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 4);
    std::fs::remove_dir_all(&dir).unwrap();
}
