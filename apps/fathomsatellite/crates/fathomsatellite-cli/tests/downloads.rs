//! The download commands, as far as they go without a network.

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fathomsatellite"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn mistakes_are_named_before_anything_is_asked() {
    let dir = std::env::temp_dir().join(format!("satellite-cli-{}", std::process::id()));
    let data = dir.to_str().unwrap();
    for (args, want) in [
        (vec!["fetch", "amsta", "--data", data], "no download amsta"),
        (vec!["fetch", "--page", "x"], "unknown option --page"),
        (vec!["fetch", "--data"], "--data needs a value"),
        (vec!["app", "extra"], "Usage"),
        (vec!["app", "--port", "x"], "invalid port"),
        (
            vec!["app", "--data", data, "--page", "/nowhere/page"],
            "/nowhere/page",
        ),
    ] {
        let output = run(&args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty());
        let said = String::from_utf8(output.stderr).unwrap();
        assert!(said.contains(want), "{said}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
