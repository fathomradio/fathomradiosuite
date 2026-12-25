//! What `fathomsdr pipe` hands to other decoders, read from a file and
//! from a UDP port.

use std::net::UdpSocket;
use std::process::{Command, Output};
use std::time::{Duration, Instant};

fn example() -> String {
    format!(
        "{}/../../examples/scan-net.sigmf-meta",
        env!("CARGO_MANIFEST_DIR")
    )
}

fn pipe(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .args(["pipe", &example()])
        .args(args)
        .output()
        .unwrap()
}

fn samples(bytes: &[u8]) -> Vec<f64> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| f64::from(i16::from_le_bytes([b[0], b[1]])) / 32767.0)
        .collect()
}

/// Amplitude at `hz` in interleaved I/Q.
fn level(iq: &[f64], hz: f64, rate: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    for (n, s) in iq.as_chunks::<2>().0.iter().enumerate() {
        let (sin, cos) = (-std::f64::consts::TAU * hz * n as f64 / rate).sin_cos();
        re += s[0] * cos - s[1] * sin;
        im += s[0] * sin + s[1] * cos;
    }
    re.hypot(im) / (iq.len() / 2) as f64
}

#[test]
fn filtered_iq_goes_to_a_file_with_i_on_the_left() {
    let path = std::env::temp_dir().join(format!("fathomsdr-iq-{}.raw", std::process::id()));
    // The carrier at 7106 kHz is 500 Hz above this centre from 0.5 to 1.2 s,
    // with its sidebands 1 kHz either side.
    let status = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .args(["pipe", &example(), "7105500:3000:iq"])
        .stdout(std::fs::File::create(&path).unwrap())
        .status()
        .unwrap();
    assert!(status.success());
    let iq = samples(&std::fs::read(&path).unwrap());
    std::fs::remove_file(&path).unwrap();
    assert_eq!(iq.len(), 2 * 2 * 8_000);
    let on = &iq[2 * 4_800..2 * 8_800];
    let (above, below) = (level(on, 500.0, 8_000.0), level(on, -700.0, 8_000.0));
    assert!(above > 30.0 * below, "{above} {below}");
}

#[test]
fn a_chosen_rate_keeps_length_and_pitch() {
    let native = pipe(&["7105500:3000:iq"]);
    let faster = pipe(&["7105500:3000:iq", "--rate", "48000"]);
    let err = String::from_utf8(faster.stderr).unwrap();
    assert!(
        err.starts_with("7105500 Hz I/Q 3000 Hz | raw s16le stereo, I then Q, at 48000 Hz"),
        "{err}"
    );
    assert!(err.ends_with("piped 2.00 s of I/Q | complete\n"), "{err}");
    let (a, b) = (samples(&native.stdout), samples(&faster.stdout));
    assert!(
        b.len().abs_diff(6 * a.len()) < 20,
        "{} {}",
        a.len(),
        b.len()
    );
    let a = level(&a[2 * 4_800..2 * 8_800], 500.0, 8_000.0);
    let b = &b[2 * 28_800..2 * 52_800];
    let same = level(b, 500.0, 48_000.0);
    assert!((a / same - 1.0).abs() < 0.05, "{a} {same}");
    // Nothing audible is left at the capture rate's image.
    assert!(level(b, 500.0 - 24_000.0, 48_000.0) < same / 200.0);

    let audio = pipe(&["7106000:3000:am", "--rate", "48000"]);
    // Audio starts once the filters have filled.
    assert!((190_000..=192_000).contains(&audio.stdout.len()));
}

#[test]
fn udp_carries_the_same_samples_in_real_time() {
    let sink = UdpSocket::bind("127.0.0.1:0").unwrap();
    sink.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    let to = sink.local_addr().unwrap().to_string();
    let reader = std::thread::spawn(move || {
        let (mut all, mut buf) = (Vec::new(), [0u8; 2048]);
        sink.set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        while let Ok(n) = sink.recv(&mut buf) {
            assert!(n <= 960 && n % 2 == 0);
            all.extend_from_slice(&buf[..n]);
            sink.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        }
        all
    });
    let started = Instant::now();
    let out = pipe(&["7106000:3000:am", "--udp", &to]);
    assert!(started.elapsed() >= Duration::from_millis(1_950));
    assert!(out.status.success(), "{out:?}");
    assert!(out.stdout.is_empty());
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains(&format!("at 8000 Hz to UDP {to}")), "{err}");
    assert!(reader.join().unwrap() == pipe(&["7106000:3000:am"]).stdout);
}

#[test]
fn a_reader_that_stalls_or_is_missing_never_holds_the_source() {
    // Bound but never read, so its buffer fills.
    let stalled = UdpSocket::bind("127.0.0.1:0").unwrap();
    // Bound and closed: nothing listens there.
    let missing = UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    for to in [stalled.local_addr().unwrap(), missing] {
        let started = Instant::now();
        let to = to.to_string();
        let args = ["7100000:12000:iq", "--udp", &to, "--rate", "384000"];
        let out = pipe(&[&args[..], &["--speed", "4"]].concat());
        assert!(out.status.success(), "{out:?}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}

#[test]
fn bad_output_options_are_refused() {
    for (args, why) in [
        (
            &["7106000:3000:am", "--udp", "192.0.2.1:7355"][..],
            "not loopback",
        ),
        (&["7106000:3000:am", "--udp", "here"], "invalid --udp"),
        (&["7106000:3000:am", "--rate", "5000"], "twice the width"),
        (&["7106000:3000:am", "--rate", "8000.5"], "whole number"),
        (&["7106000:3000:iq", "--squelch"], "audio, not I/Q"),
    ] {
        let out = pipe(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty());
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(err.contains(why), "{args:?}: {err}");
    }
}
