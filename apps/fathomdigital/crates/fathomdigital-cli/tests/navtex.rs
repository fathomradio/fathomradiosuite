//! NAVTEX on the command line.

use std::process::{Command, Output};

const GOLDEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../fathomdigital-modes/tests/vectors/sitor-b.wav"
);

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fathomdigital-cli"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn a_message_is_printed_and_kept_without_replacing_one() {
    let dir = std::env::temp_dir().join(format!("fathomdigital-navtex-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let folder = dir.to_str().unwrap();
    for name in ["navtex-XA07.txt", "navtex-XA07-2.txt"] {
        let out = run(&["decode", GOLDEN, "--mode", "navtex", "--messages", folder]);
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.starts_with("XA07 | station X | subject A"), "{text}");
        assert!(text.contains("complete\nTEST MESSAGE."), "{text}");
        let kept = std::fs::read_to_string(dir.join(name)).unwrap();
        assert!(
            text.starts_with(&kept) && kept.ends_with("WARNING.\n"),
            "{kept}"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();

    let out = run(&["decode", GOLDEN, "--mode", "sitor-b"]);
    assert!(String::from_utf8(out.stdout)
        .unwrap()
        .starts_with("ZCZC XA07\n"));
}

#[test]
fn a_safety_broadcast_is_never_sent() {
    for mode in ["navtex", "sitor-b"] {
        for args in [
            &["send", "TEST", "--mode", mode, "--output", "none"][..],
            &["encode", "never-written.wav", "TEST", "--mode", mode],
        ] {
            let out = run(args);
            assert!(!out.status.success(), "{args:?}");
            let why = String::from_utf8(out.stderr).unwrap();
            assert!(why.contains("cannot be used here"), "{args:?}: {why}");
        }
    }
    assert!(!std::path::Path::new("never-written.wav").exists());
}
