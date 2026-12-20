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
