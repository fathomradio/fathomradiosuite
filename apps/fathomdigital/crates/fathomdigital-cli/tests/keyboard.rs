//! `fathomdigital decode` and `encode` as an operator runs them.

use std::process::{Command, Output};

const GOLDEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../fathomdigital-modes/tests/vectors/rtty-45.wav"
);

fn digital(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fathomdigital-cli"))
        .args(args)
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[test]
fn the_golden_recording_prints_its_text() {
    let out = digital(&["decode", GOLDEN]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "CQ CQ DE N0CALL N0CALL FN31 K\n");
}

#[test]
fn an_encoded_file_reads_back_and_is_never_overwritten() {
    let dir = std::env::temp_dir().join(format!("fathomdigital-rtty-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("wide.wav");
    let file = file.to_str().unwrap();
    let how = [
        "--mode",
        "rtty-75",
        "--shift",
        "850",
        "--center",
        "1700",
        "--reverse",
    ];
    let made = digital(&[&["encode", file, "ryry de n0call"][..], &how].concat());
    assert!(made.status.success(), "{}", text(&made.stderr));
    let read = digital(&[&["decode", file][..], &how].concat());
    assert_eq!(text(&read.stdout), "RYRY DE N0CALL\n");

    let before = std::fs::read(file).unwrap();
    assert_eq!(digital(&["encode", file, "K"]).status.code(), Some(1));
    assert_eq!(std::fs::read(file).unwrap(), before);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_mode_without_a_codec_says_so() {
    let out = digital(&["decode", GOLDEN, "--mode", "ft8"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("ft8 is not implemented"));
    assert_eq!(digital(&["decode"]).status.code(), Some(1));
    assert_eq!(
        digital(&["decode", GOLDEN, "--shift"]).status.code(),
        Some(1)
    );
}
