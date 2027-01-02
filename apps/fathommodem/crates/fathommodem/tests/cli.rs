// SPDX-License-Identifier: GPL-2.0-or-later

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fathommodem"))
        .args(args)
        .output()
        .expect("run fathommodem")
}

/// A fresh empty directory for one test.
fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("fathommodem-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch directory");
    dir
}

#[test]
fn tx_file_and_rx_round_trip_through_a_wav_file() {
    let dir = scratch("txrx");
    let file = dir.join("log.txt");
    let contents: Vec<u8> = b"N0CALL de K1AMXT, FN31. ".repeat(300);
    std::fs::write(&file, &contents).unwrap();
    let wav = dir.join("out.wav");
    let output = run(&[
        "tx-file",
        file.to_str().unwrap(),
        "--call",
        "N0CALL",
        "--out",
        wav.to_str().unwrap(),
    ]);
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("Nothing was transmitted"), "{text}");
    let saved = dir.join("rx");
    std::fs::create_dir_all(&saved).unwrap();
    let output = run(&[
        "rx",
        "--in",
        wav.to_str().unwrap(),
        "--dir",
        saved.to_str().unwrap(),
    ]);
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("log.txt from N0CALL"), "{text}");
    assert_eq!(std::fs::read(saved.join("log.txt")).unwrap(), contents);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Recorders write stereo at 48000 Hz, often with 24 bits.
#[test]
fn rx_reads_a_recording_of_another_kind_into_a_new_folder() {
    let dir = scratch("rx48k");
    let file = dir.join("log.txt");
    std::fs::write(&file, b"N0CALL de K1AMXT").unwrap();
    let wav = dir.join("out.wav");
    let path = wav.to_str().unwrap();
    let output = run(&[
        "tx-file",
        file.to_str().unwrap(),
        "--call",
        "N0CALL",
        "--out",
        path,
    ]);
    assert!(output.status.success(), "{output:?}");
    let sent: Vec<f32> = std::fs::read(&wav).unwrap()[44..]
        .chunks(2)
        .map(|c| f32::from(i16::from_le_bytes([c[0], c[1]])))
        .collect();
    let mut data = Vec::new();
    for pair in sent.windows(2) {
        for step in 0..6u8 {
            let x = pair[0] + (pair[1] - pair[0]) * f32::from(step) / 6.0;
            data.extend_from_slice(&((x * 256.0) as i32).to_le_bytes()[..3]);
            data.extend_from_slice(&[0; 3]);
        }
    }
    let mut bytes = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
    for v in [16u32, 1 | (2 << 16), 48_000, 288_000, 6 | (24 << 16)] {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&data);
    std::fs::write(&wav, bytes).unwrap();
    let saved = dir.join("new").join("folder");
    let output = run(&["rx", "--in", path, "--dir", saved.to_str().unwrap()]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        std::fs::read(saved.join("log.txt")).unwrap(),
        b"N0CALL de K1AMXT"
    );
    std::fs::write(&file, b"").unwrap();
    let args = ["--call", "N0CALL", "--out", path];
    let output = run(&[&["tx-file", file.to_str().unwrap()], &args[..]].concat());
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(text.contains("log.txt: it is empty"), "{text}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rx_reports_nothing_in_silence() {
    let dir = scratch("silence");
    let wav = dir.join("quiet.wav");
    let mut bytes = Vec::new();
    let samples = 16_000u32;
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + samples * 2).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    for v in [16u32, 1 | (1 << 16), 8000, 16_000, 2 | (16 << 16)] {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&(samples * 2).to_le_bytes());
    bytes.resize(bytes.len() + samples as usize * 2, 0);
    std::fs::write(&wav, bytes).unwrap();
    let output = run(&["rx", "--in", wav.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8(output.stdout)
        .unwrap()
        .contains("No files received"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn radio_rejects_missing_and_placeholder_calls_before_opening_audio() {
    let args = ["serve", "--audio", "missing-device", "--ptt", "vox"];
    let missing = run(&args);
    assert!(!missing.status.success());
    assert!(String::from_utf8(missing.stderr)
        .unwrap()
        .contains("requires --call"));

    let mut placeholder = args.to_vec();
    placeholder.extend(["--call", "n0call/P"]);
    let output = run(&placeholder);
    assert!(!output.status.success());
    assert!(String::from_utf8(output.stderr)
        .unwrap()
        .contains("N0CALL is for --sim"));
}

#[test]
fn serve_needs_a_radio_or_the_simulator_and_binds_to_localhost() {
    let output = run(&["serve"]);
    assert_eq!(output.status.code(), Some(2));
    let message = String::from_utf8(output.stderr).unwrap();
    assert!(
        message.contains("--sim") && message.contains("--ptt"),
        "{message}"
    );
    let output = run(&["serve", "--audio", "default", "--call", "K1AMXT"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8(output.stderr).unwrap().contains("--ptt"));
    let output = run(&["serve", "--sim", "--ptt", "vox"]);
    assert_eq!(output.status.code(), Some(2));

    let mut child = Command::new(env!("CARGO_BIN_EXE_fathommodem"))
        .args(["serve", "--sim", "--port", "0", "--sim-station", "K1AMXT"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("start fathommodem serve");
    let mut stdout = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut lines = Vec::new();
    for _ in 0..3 {
        let mut line = String::new();
        std::io::BufRead::read_line(&mut stdout, &mut line).unwrap();
        lines.push(line);
    }
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(
        lines[0].starts_with("N0CALL: command 127.0.0.1:"),
        "{lines:?}"
    );
    assert!(
        lines[1].starts_with("K1AMXT: command 127.0.0.1:"),
        "{lines:?}"
    );
    assert!(lines[2].contains("no radio is keyed"), "{lines:?}");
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
        assert_eq!(fields.len(), 17, "{row}");
        assert_eq!(fields[1], "true", "{row}");
    }
}

#[test]
fn sim_session_with_a_reply_carries_data_both_ways() {
    let output = run(&[
        "sim",
        "--modem",
        "ofdm",
        "--session-bytes",
        "1500",
        "--reply-bytes",
        "2500",
        "--snr-db",
        "15",
        "--csv",
    ]);
    assert!(output.status.success(), "exit {}", output.status);
    let text = String::from_utf8(output.stdout).expect("utf-8");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert!(lines[0].ends_with("forward_s,reply_s,turns,reply_modes"));
    let fields: Vec<&str> = lines[1].split(',').collect();
    assert_eq!(fields[1], "true", "{text}");
    let forward: f64 = fields[13].parse().unwrap();
    let reply: f64 = fields[14].parse().unwrap();
    let total: f64 = fields[2].parse().unwrap();
    assert!(forward > 0.0 && reply > forward && (total - reply).abs() < 1e-9);
    assert!(fields[15].parse::<u32>().unwrap() >= 2, "{text}");
}

#[test]
fn sim_session_needs_the_ofdm_modem() {
    let output = run(&["sim", "--session-bytes", "100"]);
    assert!(!output.status.success());
    let text = String::from_utf8(output.stderr).expect("utf-8");
    assert!(text.contains("--modem ofdm"), "{text}");
}

/// SIGTERM stops `serve` even when nothing reads its stderr any more.
#[cfg(target_os = "linux")]
#[test]
fn serve_stops_on_sigterm_with_a_closed_stderr() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let mut child = Command::new(env!("CARGO_BIN_EXE_fathommodem"))
        .args([
            "serve", "--audio", "null", "--ptt", "vox", "--port", "0", "--call", "K1AMXT",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start serve");
    drop(child.stderr.take());
    let mut banner = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut banner)
        .expect("banner");
    if !banner.contains("command 127.0.0.1:") {
        let _ = child.kill();
        let _ = child.wait();
        eprintln!("skipped: no ALSA null device ({banner:?})");
        return;
    }
    let status = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("send SIGTERM");
    assert!(status.success());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert_eq!(status.code(), Some(130));
            return;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("serve did not exit within 10 s of SIGTERM");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `serve` keeps running when nothing reads its stdout, and still stops
/// cleanly on SIGTERM. The banner goes to a pipe whose reader is already gone.
#[cfg(target_os = "linux")]
#[test]
fn serve_survives_a_closed_stdout() {
    use std::io::Read;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let mut child = Command::new(env!("CARGO_BIN_EXE_fathommodem"))
        .args([
            "serve", "--audio", "null", "--ptt", "vox", "--port", "0", "--call", "K1AMXT",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start serve");
    drop(child.stdout.take());
    let mut stderr = child.stderr.take().unwrap();
    // Long enough for the server to start and write its banner.
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait().unwrap() {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text);
            if status.code() != Some(101) {
                eprintln!("skipped: serve could not start ({status}): {text}");
                return;
            }
            panic!("serve panicked with stdout closed: {text}");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let status = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("send SIGTERM");
    assert!(status.success());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text);
            assert_eq!(status.code(), Some(130), "{text}");
            assert!(text.contains("back in receive"), "{text}");
            return;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("serve did not exit within 10 s of SIGTERM");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn serve_refuses_a_bad_key_file_and_shows_only_the_public_key() {
    use std::io::{BufRead, BufReader};
    let dir = scratch("serve-key");
    let short = dir.join("short.key");
    std::fs::write(&short, [1u8; 31]).unwrap();
    for file in [short.to_str().unwrap(), "missing.key"] {
        let out = run(&["serve", "--sim", "--port", "0", "--key", file]);
        assert!(!out.status.success(), "{out:?}");
    }
    let key = dir.join("station.key");
    std::fs::write(&key, [0x5au8; 32]).unwrap();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_fathommodem"))
        .args(["serve", "--sim", "--port", "0", "--key"])
        .arg(&key)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let line = lines
        .by_ref()
        .map(Result::unwrap)
        .find(|l| l.contains("signed"));
    child.kill().unwrap();
    child.wait().unwrap();
    let line = line.unwrap();
    assert!(line.starts_with("broadcasts are signed; public key "));
    assert!(!line.contains(&"5a".repeat(32)), "{line}");
}

#[test]
fn rx_names_the_signer_from_the_list_and_receives_without_it() {
    let dir = scratch("known-keys");
    let path = |name: &str| dir.join(name).to_str().unwrap().to_string();
    std::fs::write(path("a.txt"), "net at 1900").unwrap();
    std::fs::write(path("a.key"), [0x5au8; 32]).unwrap();
    let output = run(&[
        "tx-file",
        &path("a.txt"),
        "--call",
        "N0CALL",
        "--key",
        &path("a.key"),
        "--out",
        &path("a.wav"),
    ]);
    assert!(output.status.success(), "{output:?}");
    let rx = |extra: &[&str]| {
        let (input, out) = (path("a.wav"), path(""));
        let mut args = vec!["rx", "--in", &input, "--dir", &out];
        args.extend(extra);
        let output = run(&args);
        (
            output.status.success(),
            String::from_utf8(output.stdout).unwrap() + &String::from_utf8_lossy(&output.stderr),
        )
    };
    let (ok, text) = rx(&[]);
    let at = text.find("signature valid, key ").expect(&text) + "signature valid, key ".len();
    let key = text[at..at + 64].to_string();
    assert!(ok && text[at + 64..].starts_with(", saved"), "{text}");
    std::fs::write(path("known"), format!("{key} Net control\n")).unwrap();
    let (ok, text) = rx(&["--known-keys", &path("known")]);
    assert!(
        ok && text.contains(&format!("{key} of Net control,")),
        "{text}"
    );
    std::fs::write(path("known"), "# nobody\n").unwrap();
    let (ok, text) = rx(&["--known-keys", &path("known")]);
    assert!(
        ok && text.contains(&format!("{key} (not in your list),")),
        "{text}"
    );
    std::fs::write(path("known"), "oops\n").unwrap();
    let (ok, text) = rx(&["--known-keys", &path("known")]);
    assert!(!ok && text.contains("line 1: "), "{text}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn sim_session_can_be_interrupted_and_resumed() {
    let output = run(&[
        "sim",
        "--modem",
        "ofdm",
        "--session-bytes",
        "8000",
        "--interrupt",
        "8",
        "--snr-db",
        "20",
        "--csv",
    ]);
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    let row = text.lines().nth(1).expect("a row");
    assert!(row.starts_with("20,true,"), "{row}");
}
