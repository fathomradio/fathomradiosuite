//! What the program says when something is wrong.

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fathom"))
        .args(args)
        .output()
        .expect("run fathom")
}

#[test]
fn a_recording_that_cannot_be_read_is_named_in_plain_words() {
    let output = run(&["decode", "no-such-recording.wav"]);
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(
        text.starts_with("fathom: cannot read no-such-recording.wav: "),
        "{text}"
    );
    assert!(!text.contains("Os {"), "{text}");
}
