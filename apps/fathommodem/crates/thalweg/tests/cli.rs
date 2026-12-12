// SPDX-License-Identifier: GPL-2.0-or-later

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_thalweg"))
        .args(args)
        .output()
        .expect("run thalweg")
}

#[test]
fn unfinished_subcommands_print_the_stub() {
    for command in ["tx-file", "rx", "serve"] {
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

#[test]
fn sim_prints_one_csv_row_per_snr() {
    let output = run(&[
        "sim",
        "--channel",
        "poor",
        "--snr-db",
        "-3,30",
        "--offset-hz",
        "1.5",
        "--qrm",
        "2200:-10",
        "--bits",
        "512",
        "--csv",
    ]);
    assert!(output.status.success(), "exit {}", output.status);
    let text = String::from_utf8(output.stdout).expect("utf-8");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "{text}");
    assert!(lines[0].starts_with("snr_db,eb_n0_db,bits"));
    assert!(lines[1].starts_with("-3,"));
    assert!(lines[2].starts_with("30,"));
    for row in &lines[1..] {
        assert_eq!(row.split(',').count(), 9, "{row}");
    }
}

#[test]
fn sim_prints_a_table_by_default() {
    let output = run(&["sim", "--snr-db", "20", "--bits", "200"]);
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).expect("utf-8");
    assert!(text.starts_with("channel: awgn"), "{text}");
    assert!(text.contains("Eb/N0 dB"));
}

#[test]
fn sim_rejects_bad_settings() {
    for args in [
        &["sim", "--seed", "0"][..],
        &["sim", "--delay-ms", "1"][..],
        &["sim", "--channel", "good", "--spread-hz", "0"][..],
        &["sim", "--qrm", "9000:0"][..],
        &["sim", "--sample-rate", "4000"][..],
        &["sim", "--bits", "0"][..],
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(!output.stderr.is_empty());
        assert!(output.stdout.is_empty(), "{args:?}");
    }
}
