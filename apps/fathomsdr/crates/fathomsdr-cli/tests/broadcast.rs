//! A made-up FM band as a recording, searched and heard through the program.

use std::f64::consts::TAU;
use std::process::{Command, Output};

const RATE: usize = 480_000;

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn a_station_is_found_and_written_in_stereo() {
    let dir = std::env::temp_dir().join(format!("fathomsdr-broadcast-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |name: &str| dir.join(name).display().to_string();
    // 1000 Hz on the left only, at 100.1 MHz in a capture around 100.06.
    let mut phase = 0.0f64;
    let data: Vec<u8> = (0..RATE)
        .flat_map(|n| {
            let t = n as f64 / RATE as f64;
            let (left, theta) = (0.6 * (TAU * 1_000.0 * t).sin(), TAU * 19_000.0 * t);
            let sent = left / 2.0 * (1.0 + (2.0 * theta).sin()) + 0.09 * theta.sin();
            phase = (phase + (40_000.0 + 75_000.0 * sent) / RATE as f64).fract();
            let (sin, cos) = (TAU * phase).sin_cos();
            [cos, sin].map(|v| (127.5 + 100.0 * v).round() as u8)
        })
        .collect();
    std::fs::write(dir.join("fm.sigmf-data"), data).unwrap();
    let meta = r#"{"global": {"core:datatype": "cu8", "core:sample_rate": 480000, "core:version": "1.0.0"},
        "captures": [{"core:sample_start": 0, "core:frequency": 100060000}], "annotations": []}"#;
    std::fs::write(dir.join("fm.sigmf-meta"), meta).unwrap();

    let out = run(&[
        "stations",
        &path("fm.sigmf-meta"),
        "fm",
        "--bank",
        &path("found.csv"),
    ]);
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success(), "{text}{:?}", out.stderr);
    assert!(
        text.starts_with("100.1 MHz | ") && text.contains(" | stereo\n1 found\nkept in "),
        "{text}"
    );
    let out = run(&["memories", "list", &path("found.csv")]);
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.contains("100.1 MHz | 100100000 Hz FM 200000 Hz | group Broadcast"),
        "{text}"
    );
    // The list is never replaced.
    let out = run(&[
        "stations",
        &path("fm.sigmf-meta"),
        "fm",
        "--bank",
        &path("found.csv"),
    ]);
    assert_eq!(out.status.code(), Some(2));

    let wav = path("out.wav");
    let out = run(&[
        "broadcast",
        &path("fm.sigmf-meta"),
        "100100000",
        &wav,
        "--75us",
    ]);
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        out.status.success(),
        "{text}{:?}",
        String::from_utf8(out.stderr)
    );
    assert!(
        text.contains(" s | stereo pilot\nwrote 1.00 s at 48000 Hz, stereo up to 100%"),
        "{text}"
    );
    let bytes = std::fs::read(&wav).unwrap();
    assert_eq!(bytes[22], 2);
    let power = |side: usize| -> f64 {
        bytes[44..]
            .as_chunks::<4>()
            .0
            .iter()
            .skip(36_000)
            .map(|c| f64::from(i16::from_le_bytes([c[2 * side], c[2 * side + 1]])).powi(2))
            .sum()
    };
    assert!(power(0) > 300.0 * power(1), "{} and {}", power(0), power(1));

    for args in [
        vec!["stations", &path("fm.sigmf-meta"), "dab"],
        vec![
            "broadcast",
            &path("fm.sigmf-meta"),
            "101500000",
            &path("no.wav"),
        ],
        vec!["broadcast", &path("fm.sigmf-meta"), "x", &path("no.wav")],
    ] {
        let out = run(&args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty());
    }
    assert!(!dir.join("no.wav").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}
