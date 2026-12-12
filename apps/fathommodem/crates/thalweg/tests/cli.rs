// SPDX-License-Identifier: GPL-2.0-or-later

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_thalweg"))
        .args(args)
        .output()
        .expect("run thalweg")
}

#[test]
fn subcommands_print_the_stub() {
    for command in ["sim", "tx-file", "rx", "serve"] {
        let output = run(&[command]);
        assert!(
            output.status.success(),
            "{command} exited with {}",
            output.status
        );
        assert_eq!(output.stdout, b"not implemented yet\n");
    }
}

#[test]
fn a_missing_subcommand_fails() {
    let output = run(&[]);
    assert!(!output.status.success());
}
