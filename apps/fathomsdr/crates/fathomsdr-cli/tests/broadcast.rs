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
        // The recording is of another band.
        vec!["stations", &path("fm.sigmf-meta"), "am"],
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

#[test]
fn an_am_station_is_written_in_stereo() {
    let dir = std::env::temp_dir().join(format!("fathomsdr-am-stereo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |name: &str| dir.join(name).display().to_string();
    // 1000 Hz on the right only, at 1010 kHz in a capture around 1000.
    let rate = 48_000;
    let data: Vec<u8> = (0..4 * rate)
        .flat_map(|n| {
            let t = f64::from(n) / f64::from(rate);
            let right = 0.5 * (TAU * 1_000.0 * t).sin();
            let phase = ((0.05 * (TAU * 25.0 * t).sin() - right) / (1.0 + right)).atan();
            let (sin, cos) = (TAU * 10_000.0 * t + phase).sin_cos();
            let height = 10_000.0 * (1.0 + right);
            [cos, sin].map(|v| (height * v).round() as i16)
        })
        .flat_map(i16::to_le_bytes)
        .collect();
    std::fs::write(dir.join("am.sigmf-data"), data).unwrap();
    let meta = r#"{"global": {"core:datatype": "ci16_le", "core:sample_rate": 48000, "core:version": "1.0.0"},
        "captures": [{"core:sample_start": 0, "core:frequency": 1000000}], "annotations": []}"#;
    std::fs::write(dir.join("am.sigmf-meta"), meta).unwrap();
    let (meta, wav) = (path("am.sigmf-meta"), path("out.wav"));
    let out = run(&["broadcast", &meta, "1010000", &wav, "--width", "8000"]);
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.contains(" s | stereo pilot\nwrote 4.00 s at 16000 Hz, stereo up to 100%"),
        "{text}{:?}",
        String::from_utf8(out.stderr)
    );
    let bytes = std::fs::read(&wav).unwrap();
    let power = |side: usize| -> f64 {
        let last = bytes[44..].as_chunks::<4>().0.iter().skip(48_000);
        last.map(|c| f64::from(i16::from_le_bytes([c[2 * side], c[2 * side + 1]])).powi(2))
            .sum()
    };
    assert!(power(1) > 300.0 * power(0), "{} and {}", power(0), power(1));

    let no = path("no.wav");
    for args in [
        vec!["broadcast", &meta, "1010000", &no, "--75us"],
        vec!["broadcast", &meta, "1010000", &no, "--width", "100"],
        vec!["broadcast", &meta, "100000000", &no, "--width", "8000"],
    ] {
        assert_eq!(run(&args).status.code(), Some(2), "{args:?}");
    }
    assert!(!dir.join("no.wav").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_capture_rate_that_does_not_divide_is_heard_all_the_same() {
    let dir = std::env::temp_dir().join(format!("fathomsdr-odd-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |name: &str| dir.join(name).display().to_string();
    let rate = 196_078;
    let data: Vec<u8> = (0..rate)
        .flat_map(|n| {
            let t = f64::from(n) / f64::from(rate);
            let level = 0.5 + 0.25 * (TAU * 600.0 * t).sin();
            let (sin, cos) = (TAU * 20_000.0 * t).sin_cos();
            [cos, sin].map(|v| (127.5 + 127.0 * level * v).round() as u8)
        })
        .collect();
    std::fs::write(dir.join("am.sigmf-data"), data).unwrap();
    let meta = r#"{"global": {"core:datatype": "cu8", "core:sample_rate": 196078, "core:version": "1.0.0"},
        "captures": [{"core:sample_start": 0, "core:frequency": 4810000}], "annotations": []}"#;
    std::fs::write(dir.join("am.sigmf-meta"), meta).unwrap();
    let meta = path("am.sigmf-meta");
    let (radio, sound) = (path("radio.wav"), path("sound.wav"));
    for args in [
        &["broadcast", &meta, "4830000", &radio][..],
        &["audio", &meta, "4830000:9000:am", &sound],
        &["pipe", &meta, "4830000:9000:am"],
        &["pipe", &meta, "4830000:9000:am", "--rate", "48000"],
    ] {
        let out = run(args);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {said}");
    }
    // 196078 / 9 is 21786.44, and 196078 / 10 is 19607.8.
    for (name, rate) in [(radio, 21_786u32), (sound, 19_607)] {
        let wav = std::fs::read(name).unwrap();

        assert_eq!(wav[24..28], rate.to_le_bytes());
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_weak_station_is_loud_enough_to_hear() {
    let dir = std::env::temp_dir().join(format!("fathomsdr-weak-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |name: &str| dir.join(name).display().to_string();
    // A carrier 74 dB below full scale, half modulated.
    let data: Vec<u8> = (0..96_000)
        .flat_map(|n| {
            let t = f64::from(n) / 48_000.0;
            let level = 2e-4 * (1.0 + 0.5 * (TAU * 600.0 * t).sin());
            let (sin, cos) = (TAU * 10_000.0 * t).sin_cos();
            [cos, sin].map(|v| (level * v) as f32)
        })
        .flat_map(f32::to_le_bytes)
        .collect();
    std::fs::write(dir.join("am.sigmf-data"), data).unwrap();
    let meta = r#"{"global": {"core:datatype": "cf32_le", "core:sample_rate": 48000, "core:version": "1.0.0"},
        "captures": [{"core:sample_start": 0, "core:frequency": 4810000}], "annotations": []}"#;
    std::fs::write(dir.join("am.sigmf-meta"), meta).unwrap();
    let meta = path("am.sigmf-meta");
    let peak = |bytes: &[u8]| {
        let values = bytes.as_chunks::<2>().0.iter().skip(bytes.len() / 4);
        values.fold(0, |most, b| most.max(i16::from_le_bytes(*b).abs()))
    };
    for args in [
        &["broadcast", &meta, "4820000"][..],
        &["audio", &meta, "4820000:9000:am"],
        &["audio", &meta, "4819000:3000:usb"],
        &["audio", &meta, "4820000:500:cw"],
    ] {
        for (extra, heard) in [(None, 3_000..25_000), (Some("--fixed-level"), 1..12)] {
            let wav = path("out.wav");
            let _ = std::fs::remove_file(&wav);
            let out = run(&[args, &[&wav], extra.as_slice()].concat());
            assert!(out.status.success(), "{args:?}: {:?}", out.stderr);
            let peak = peak(&std::fs::read(&wav).unwrap()[44..]);
            assert!(heard.contains(&peak), "{args:?} {extra:?}: {peak}");
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}
