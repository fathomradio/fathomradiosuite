use std::process::Command;

#[test]
fn documented_preview() {
    let output = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .args("plan 7100000 192000 6000 7074000:3000 7140000:6000".split_whitespace())
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        "RX 1 | offset -26000 Hz\nRX 2 | offset +40000 Hz"
    );
    assert!(output.stderr.is_empty());
}

#[test]
fn invalid_input_has_no_partial_output() {
    for args in [
        "plan 7100000 192000 6000 7074000:3000 7190000:6000",
        "invalid",
        "help extra",
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
            .args(args.split_whitespace())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }
}

fn example(name: &str) -> String {
    format!("{}/../../examples/{name}", env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn documented_inspect() {
    let output = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .args(["inspect", &example("two-captures.sigmf-meta")])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        "cu8 | 48000 samples/s | 2 captures | 96 samples\n\
         capture 0 | sample 0 | 7074000 Hz | gain 20.0 dB | start | 64 samples | clipped 0\n\
         capture 1 | sample 64 | 7100000 Hz | gain 20.0 dB | discontinuity | 32 samples | clipped 3"
    );
    assert!(output.stderr.is_empty());
}

#[test]
fn inspect_rejects_bad_recordings_without_partial_output() {
    let dir = std::env::temp_dir().join(format!("fathomsdr-inspect-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let meta = std::fs::read_to_string(example("two-captures.sigmf-meta")).unwrap();
    let short = dir.join("short.sigmf-meta");
    std::fs::write(&short, &meta).unwrap();
    // Data that stops before the second capture.
    std::fs::write(dir.join("short.sigmf-data"), vec![128u8; 100]).unwrap();
    let bad = dir.join("bad.sigmf-meta");
    std::fs::write(&bad, meta.replace("cu8", "ru8")).unwrap();
    let odd = dir.join("odd.meta");
    std::fs::write(&odd, &meta).unwrap();
    for args in [
        vec!["inspect".to_owned(), short.display().to_string()],
        vec!["inspect".to_owned(), bad.display().to_string()],
        vec!["inspect".to_owned(), odd.display().to_string()],
        vec!["inspect".to_owned(), "missing.sigmf-meta".to_owned()],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
            .args(&args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert!(!output.stderr.is_empty(), "{args:?}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

const SCAN: &str =
    "24000 samples/s | 3 memories | dwell 0.15 s | hang 0.5 s | open 8.0 dB, close 5.0 dB
0.000 s | tune RX 1 7094000 Hz AM 3000 Hz
0.164 s | tune RX 2 7100000 Hz AM 3000 Hz
0.329 s | tune RX 3 7106000 Hz AM 3000 Hz
0.493 s | tune RX 1 7094000 Hz AM 3000 Hz
0.658 s | tune RX 2 7100000 Hz AM 3000 Hz
0.822 s | tune RX 3 7106000 Hz AM 3000 Hz
0.847 s | open RX 3 7106000 Hz AM 3000 Hz | SNR 18.9 dB
1.227 s | close RX 3
1.727 s | tune RX 1 7094000 Hz AM 3000 Hz
1.891 s | tune RX 2 7100000 Hz AM 3000 Hz
end 2.000 s | 8 tunes | 0.38 s of audio";

#[test]
fn documented_scan() {
    let output = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .args(["scan", &example("scan-net.sigmf-meta")])
        .args(
            "7094000:3000:am 7100000:3000:am 7106000:3000:am --hang 0.5 --tunes".split_whitespace(),
        )
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), SCAN);
    assert!(output.stderr.is_empty());
}

#[test]
fn scan_reports_memories_outside_the_recording() {
    let output = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .args(["scan", &example("scan-net.sigmf-meta")])
        .args(["7106000:3000:am", "7150000:3000:usb", "--hang", "0.5"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        text.lines()
            .filter(|l| l.contains("skip RX 2 7150000 Hz USB"))
            .count(),
        1,
        "{text}"
    );
    assert!(text.contains("open RX 1 7106000 Hz AM"), "{text}");
}

#[test]
fn invalid_scans_fail_without_partial_output() {
    for args in [
        "",
        "7106000:3000",
        "7106000:3000:ssb",
        "7106000:x:am",
        "7106000:3000:am --hang",
        "7106000:3000:am --dwell 0",
        "7106000:3000:am --open 3 --close 6",
        "7106000:3000:am extra.sigmf-data",
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
            .args(["scan", &example("scan-net.sigmf-meta")])
            .args(args.split_whitespace())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{args}");
        assert!(output.stdout.is_empty(), "{args}");
        assert!(!output.stderr.is_empty(), "{args}");
    }
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("fathomsdr-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const AUDIO: &str = "7106000 Hz AM 3000 Hz | 8000 Hz audio | squelch open 8.0 dB, close 5.0 dB
0.524 s | open | SNR 18.8 dB
1.224 s | close";

#[test]
fn documented_audio() {
    let dir = scratch("audio");
    let wav = dir.join("net.wav");
    let output = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .args(["audio", &example("scan-net.sigmf-meta"), "7106000:3000:am"])
        .arg(&wav)
        .arg("--squelch")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let (events, summary) = stdout.trim().rsplit_once('\n').unwrap();
    assert_eq!(events, AUDIO);
    assert!(
        summary.starts_with("wrote 0.70 s of audio in 1 run | complete | "),
        "{summary}"
    );
    let bytes = std::fs::read(&wav).unwrap();
    assert_eq!(&bytes[0..4], b"RIFF");
    assert_eq!(bytes.len(), 44 + 2 * 5600);
    let log: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("net.json")).unwrap()).unwrap();
    assert_eq!(log["samples"], 5600);
    assert_eq!(log["spans"][0]["utc"], "2026-01-01T00:00:00.524458333Z");

    // Never overwrites, and refuses a name that is not .wav.
    for target in [wav.clone(), dir.join("net.mp3")] {
        let output = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
            .args(["audio", &example("scan-net.sigmf-meta"), "7106000:3000:am"])
            .arg(&target)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
    }
    assert_eq!(std::fs::read(&wav).unwrap(), bytes);
    std::fs::remove_dir_all(dir).unwrap();
}

const SCHEDULE: &str = "source 2026-01-01T00:00:00Z to 2026-01-01T00:00:02Z
plan beacon-1 | 2026-01-01T00:00:00Z | 0.500 s | 7100000 Hz
plan net-1 | 2026-01-01T00:00:00.400000000Z | 1.000 s | any frequency
plan beacon-2 | 2026-01-01T00:00:01Z | 0.500 s | 7100000 Hz
plan ft8-1 | 2026-01-01T00:00:01.250000000Z | 1.000 s | 14074000 Hz
conflict beacon-2 and ft8-1 | overlap from 2026-01-01T00:00:01.250000000Z on different frequencies";

const SCHEDULE_RESULT: &str = "beacon-1 | 12000 samples | 1 captures | complete
net-1 | 24000 samples | 1 captures | complete
beacon-2 | 12000 samples | 1 captures | complete
ft8-1 | 0 samples | 0 captures | missed: no samples in the window; source tuned to 7100000 Hz for part of the window";

#[test]
fn documented_schedule() {
    let dir = scratch("schedule");
    let out = dir.join("out");
    let run = |check: bool| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_fathomsdr"));
        cmd.args([
            "schedule",
            &example("scan-net.sigmf-meta"),
            &example("net.schedule"),
        ])
        .arg(&out);
        if check {
            cmd.arg("--check");
        }
        cmd.output().unwrap()
    };
    let output = run(true);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), SCHEDULE);
    assert!(!out.exists(), "--check writes nothing");

    let output = run(false);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        format!("{SCHEDULE}\n{SCHEDULE_RESULT}")
    );
    // The copy keeps the source bytes: net-1 is 0.4 s to 1.4 s of ci8.
    let source = std::fs::read(example("scan-net.sigmf-data")).unwrap();
    assert_eq!(
        std::fs::read(out.join("net-1.sigmf-data")).unwrap(),
        &source[19_200..67_200]
    );
    assert!(!out.join("ft8-1.sigmf-data").exists());
    let inspect = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .arg("inspect")
        .arg(out.join("beacon-2.sigmf-meta"))
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8(inspect.stdout).unwrap().trim(),
        "ci8 | 24000 samples/s | 1 captures | 12000 samples\n\
         capture 0 | sample 0 | 7100000 Hz | gain 20.0 dB | start | 12000 samples | clipped 0"
    );

    // A second run refuses before writing anything.
    let before = std::fs::read(out.join("net-1.sigmf-data")).unwrap();
    let output = run(false);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert_eq!(std::fs::read(out.join("net-1.sigmf-data")).unwrap(), before);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn pipe_writes_the_audio_file_samples_to_stdout() {
    let dir = scratch("pipe");
    let wav = dir.join("net.wav");
    let made = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .args(["audio", &example("scan-net.sigmf-meta"), "7106000:3000:am"])
        .arg(&wav)
        .arg("--squelch")
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    let output = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .args([
            "pipe",
            &example("scan-net.sigmf-meta"),
            "7106000:3000:am",
            "--squelch",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    // Raw PCM is the WAV file's data chunk exactly.
    let wav_bytes = std::fs::read(&wav).unwrap();
    assert_eq!(output.stdout, &wav_bytes[44..]);
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr
            .starts_with("7106000 Hz AM 3000 Hz | raw s16le mono at 8000 Hz on standard output\n"),
        "{stderr}"
    );
    assert!(stderr.contains("0.524 s | open | SNR 18.8 dB"), "{stderr}");
    assert!(
        stderr
            .trim_end()
            .ends_with("piped 0.70 s of audio | complete"),
        "{stderr}"
    );

    // Paced at 4x real time, the 2 s recording takes about 0.5 s and
    // gives the same bytes.
    let start = std::time::Instant::now();
    let paced = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .args([
            "pipe",
            &example("scan-net.sigmf-meta"),
            "7106000:3000:am",
            "--squelch",
            "--speed",
            "4",
        ])
        .output()
        .unwrap();
    let took = start.elapsed().as_secs_f64();
    assert!(paced.status.success(), "{paced:?}");
    assert_eq!(paced.stdout, output.stdout);
    assert!((0.45..2.0).contains(&took), "{took}");
    for bad in ["0", "1000", "fast"] {
        let refused = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
            .args([
                "pipe",
                &example("scan-net.sigmf-meta"),
                "7106000:3000:am",
                "--speed",
                bad,
            ])
            .output()
            .unwrap();
        assert_eq!(refused.status.code(), Some(2), "{bad}");
        assert!(refused.stdout.is_empty());
    }
    std::fs::remove_dir_all(dir).unwrap();
}

fn cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .args(args)
        .output()
        .unwrap()
}

const MEMORIES: &str = "Evening net | 7106000 Hz AM 3000 Hz | group Nets | FN31
Calling | 7098000 Hz LSB 2700 Hz | group Nets
Beacon | 7101500 Hz CW 500 Hz | group Beacons | locked out
3 memories";

const BANK_SCAN: &str =
    "24000 samples/s | 2 memories | dwell 0.15 s | hang 0.5 s | open 8.0 dB, close 5.0 dB
0.683 s | open Evening net 7106000 Hz AM 3000 Hz | SNR 18.8 dB
1.223 s | close Evening net
end 2.000 s | 7 tunes | 0.54 s of audio";

#[test]
fn documented_memory_bank() {
    let bank = example("memories.csv");
    let text = |args: &[&str]| {
        let output = cli(args);
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    assert_eq!(text(&["memories", "list", &bank]), MEMORIES);
    assert!(text(&["memories", "list", &bank, "--find", "7106500"]).ends_with("1 memory"));
    let recording = example("scan-net.sigmf-meta");
    let scan = [
        "scan", &recording, "--bank", &bank, "--group", "Nets", "--hang", "0.5",
    ];
    assert_eq!(text(&scan), BANK_SCAN);
}

#[test]
fn memories_are_added_exchanged_and_never_half_written() {
    let dir = scratch("memories");
    let path = |name: &str| dir.join(name).to_str().unwrap().to_owned();
    let (bank, chirp, back) = (path("bank.csv"), path("chirp.csv"), path("back.csv"));
    let add = |label: &str, spec: &str| {
        cli(&[
            "memories",
            "add",
            &bank,
            label,
            spec,
            "--group",
            "Home, net",
        ])
    };
    assert!(add("One", "7106000:3000:am:FN31").status.success());
    assert!(add("Two", "7030000:500:cw").status.success());
    let saved = std::fs::read(&bank).unwrap();
    for refused in [
        add("One", "7100000:3000:am"),
        add("Three", "7100000:3000:dv"),
    ] {
        assert_eq!(refused.status.code(), Some(2));
    }
    assert_eq!(std::fs::read(&bank).unwrap(), saved);
    assert!(cli(&["memories", "export", &bank, &chirp]).status.success());
    // An export never replaces a file.
    assert_eq!(
        cli(&["memories", "export", &bank, &chirp]).status.code(),
        Some(2)
    );
    assert!(cli(&["memories", "import", &chirp, &back]).status.success());
    let list = String::from_utf8(cli(&["memories", "list", &back]).stdout).unwrap();
    assert!(
        list.contains("One | 7106000 Hz AM") && list.contains("Two | 7030000 Hz CW"),
        "{list}"
    );
    std::fs::write(
        &bank,
        "label,frequency_hz,width_hz,mode\nA,1,1,am\nB,x,1,am\n",
    )
    .unwrap();
    let broken = cli(&["memories", "list", &bank]);
    assert_eq!(broken.status.code(), Some(2));
    assert!(broken.stdout.is_empty());
    assert!(String::from_utf8(broken.stderr)
        .unwrap()
        .contains("line 3: invalid frequency_hz x"));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);
    for bad in [
        &["memories", "list", &bank, "--lockout"][..],
        &["memories", "add", &bank, "One"],
        &[
            "scan",
            &example("scan-net.sigmf-meta"),
            "7100000:3000:am",
            "--group",
            "Nets",
        ],
    ] {
        assert_eq!(cli(bad).status.code(), Some(2), "{bad:?}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn noise_options_are_recorded_and_checked() {
    let dir = scratch("noise");
    let path = |name: &str| dir.join(name).to_str().unwrap().to_owned();
    let recording = example("scan-net.sigmf-meta");
    let spec = "7106000:3000:am";
    let (plain, treated) = (path("plain.wav"), path("treated.wav"));
    assert!(cli(&["audio", &recording, spec, &plain]).status.success());
    let options = ["--blanker", "--reduce", "12"];
    let mut args = vec!["audio", &recording, spec, &treated];
    args.extend(options);
    assert!(cli(&args).status.success());
    let log = std::fs::read_to_string(path("treated.json")).unwrap();
    assert!(log.contains("\"blanker\": true") && log.contains("\"noise_reduction_db\": 12.0"));
    let (a, b) = (
        std::fs::read(&plain).unwrap(),
        std::fs::read(&treated).unwrap(),
    );
    assert_eq!(a.len(), b.len());
    assert_ne!(a, b);
    // A pipe carries the same samples as the file.
    let mut args = vec!["pipe", &recording, spec];
    args.extend(options);
    assert_eq!(cli(&args).stdout, b[44..]);
    for bad in ["0", "31", "x", "nan"] {
        assert_eq!(
            cli(&["pipe", &recording, spec, "--reduce", bad])
                .status
                .code(),
            Some(2)
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}
