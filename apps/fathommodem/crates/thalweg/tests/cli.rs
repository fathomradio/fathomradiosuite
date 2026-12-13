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

#[test]
fn single_thread_results_match_threaded_results() {
    let args = [
        "sim",
        "--channel",
        "moderate",
        "--snr-db",
        "0,8",
        "--bits",
        "2000",
        "--csv",
    ];
    let threaded = run(&args);
    let mut single_args = vec!["--single-thread"];
    single_args.extend(args);
    let single = run(&single_args);
    assert!(threaded.status.success() && single.status.success());
    assert_eq!(threaded.stdout, single.stdout);
}

#[test]
fn sim_reports_cpu_per_thread() {
    let output = run(&["sim", "--snr-db", "5", "--bits", "500", "--cpu", "--csv"]);
    assert!(output.status.success(), "exit {}", output.status);
    let report = String::from_utf8(output.stderr).expect("utf-8");
    for name in [
        "capture",
        "demod",
        "decode",
        "link",
        "capture overruns: none",
    ] {
        assert!(report.contains(name), "{report}");
    }
    let csv = String::from_utf8(output.stdout).expect("utf-8");
    assert_eq!(csv.lines().count(), 2, "{csv}");
}

#[test]
fn sim_rejects_a_bad_pace() {
    let output = run(&["sim", "--pace", "0", "--bits", "100"]);
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn sim_runs_the_ldpc_code() {
    let args = [
        "sim",
        "--fec",
        "3/4",
        "--fec-size",
        "short",
        "--interleave",
        "2",
        "--snr-db",
        "-2",
        "--bits",
        "1152",
        "--csv",
    ];
    let output = run(&args);
    assert!(output.status.success(), "exit {}", output.status);
    let text = String::from_utf8(output.stdout).expect("utf-8");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert!(lines[0].ends_with(",codewords,codeword_failures,mean_iterations"));
    let fields: Vec<&str> = lines[1].split(',').collect();
    assert_eq!(fields.len(), 12, "{}", lines[1]);
    // 1152 bits are two codewords of 576, one interleaver frame; at this
    // SNR both decode.
    assert_eq!(fields[3], "0", "{}", lines[1]);
    assert_eq!(fields[9], "2");
    assert_eq!(fields[10], "0");

    let mut single = vec!["--single-thread"];
    single.extend_from_slice(&args);
    let output = run(&single);
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stdout).expect("utf-8"), text);
}

#[test]
fn sim_rejects_bad_fec_settings() {
    for args in [
        &["sim", "--fec", "7/8"][..],
        &["sim", "--fec", "1/2", "--interleave", "0"][..],
        &["sim", "--fec-size", "huge"][..],
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(!output.stderr.is_empty());
    }
}

#[test]
fn sim_runs_the_ofdm_modem() {
    let output = run(&[
        "sim",
        "--modem",
        "ofdm",
        "--modulation",
        "16qam",
        "--fec",
        "1/2",
        "--interleave",
        "2",
        "--channel",
        "moderate",
        "--snr-db",
        "25",
        "--bits",
        "4608",
        "--csv",
    ]);
    assert!(output.status.success(), "exit {}", output.status);
    let text = String::from_utf8(output.stdout).expect("utf-8");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    let fields: Vec<&str> = lines[1].split(',').collect();
    assert_eq!(fields.len(), 12, "{}", lines[1]);
    // No bit errors at 25 dB.
    assert_eq!(fields[3], "0", "{}", lines[1]);
}

#[test]
fn sim_rejects_bad_ofdm_settings() {
    for args in [
        &["sim", "--modem", "ofdm", "--sample-rate", "48000"][..],
        &["sim", "--modem", "ofdm", "--interleave", "32"][..],
        &["sim", "--modem", "ofdm", "--papr-clip-db", "-1"][..],
    ] {
        let output = run(args);
        assert!(!output.status.success(), "{args:?}");
    }
}

fn broadcast_file(name: &str, contents: &[u8]) -> String {
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, contents).expect("write test file");
    path.to_str().expect("utf-8 path").to_string()
}

#[test]
fn sim_broadcasts_a_file_over_ofdm() {
    let text = b"N0CALL test bulletin for grid FN31.\n".repeat(60);
    let path = broadcast_file("bulletin.txt", &text);
    let args = [
        "sim",
        "--modem",
        "ofdm",
        "--fec",
        "1/2",
        "--channel",
        "moderate",
        "--snr-db",
        "-10,20",
        "--broadcast",
        path.as_str(),
        "--sign",
        "--repair",
        "40",
        "--csv",
    ];
    let output = run(&args);
    assert!(output.status.success(), "exit {}", output.status);
    let text = String::from_utf8(output.stdout).expect("utf-8");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "{text}");
    assert!(lines[0].starts_with("snr_db,packets_sent,packets_received"));
    // Nothing gets through at -10 dB; at 20 dB the file comes back whole
    // with a valid signature.
    assert!(lines[1].contains(",not recovered,"), "{}", lines[1]);
    let fields: Vec<&str> = lines[2].split(',').collect();
    assert_eq!(fields.len(), 10, "{}", lines[2]);
    assert_eq!(fields[5], "ok", "{}", lines[2]);
    assert_eq!(fields[9], "valid", "{}", lines[2]);

    let mut single = vec!["--single-thread"];
    single.extend_from_slice(&args);
    let output = run(&single);
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stdout).expect("utf-8"), text);
}

#[test]
fn sim_rejects_bad_broadcast_settings() {
    let path = broadcast_file("small.bin", b"abc");
    let missing = broadcast_file("gone.bin", b"");
    std::fs::remove_file(&missing).expect("remove");
    for args in [
        &["sim", "--broadcast", path.as_str()][..],
        &["sim", "--fec", "1/2", "--broadcast", missing.as_str()][..],
        &[
            "sim",
            "--fec",
            "1/2",
            "--broadcast",
            path.as_str(),
            "--packet-codewords",
            "0",
        ][..],
        &[
            "sim",
            "--fec",
            "1/2",
            "--broadcast",
            path.as_str(),
            "--station",
            "N0 CALL",
        ][..],
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(!output.stderr.is_empty());
    }
}

#[test]
fn sim_session_delivers_and_prints_one_csv_row_per_snr() {
    let output = run(&[
        "sim",
        "--modem",
        "ofdm",
        "--session-bytes",
        "3000",
        "--channel",
        "moderate",
        "--snr-db",
        "12,25",
        "--csv",
    ]);
    assert!(output.status.success(), "exit {}", output.status);
    let text = String::from_utf8(output.stdout).expect("utf-8");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "{text}");
    assert!(lines[0].starts_with("snr_db,delivered,transfer_s,goodput_bps"));
    for row in &lines[1..] {
        let fields: Vec<&str> = row.split(',').collect();
        assert_eq!(fields.len(), 13, "{row}");
        assert_eq!(fields[1], "true", "{row}");
    }
}

#[test]
fn sim_session_needs_the_ofdm_modem() {
    let output = run(&["sim", "--session-bytes", "100"]);
    assert!(!output.status.success());
    let text = String::from_utf8(output.stderr).expect("utf-8");
    assert!(text.contains("--modem ofdm"), "{text}");
}
