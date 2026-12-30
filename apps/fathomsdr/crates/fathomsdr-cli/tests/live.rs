//! Live receiving as a program, with the made-up receiver.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use fathom_stream::{Event, Payload, StreamClient, StreamRequest};

const HOW: [&str; 4] = ["--center", "7100000", "--rate-in", "96000"];

/// The list of recordings of these tests, not the user's own.
fn home() -> PathBuf {
    std::env::temp_dir().join(format!("fathomsdr-home-{}", std::process::id()))
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .args(args)
        .env("HOME", home())
        .env("XDG_DATA_HOME", home())
        .env("LOCALAPPDATA", home())
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fathomsdr-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_live_recording_is_read_back_like_any_other() {
    let dir = scratch("record");
    let meta = dir.join("night.sigmf-meta");
    let meta = meta.to_str().unwrap();
    let args = [
        &[
            "record",
            "live:test",
            meta,
            "--gain",
            "28",
            "--seconds",
            "1",
        ][..],
        &HOW,
    ]
    .concat();
    let begun = Instant::now();
    let out = run(&args);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(begun.elapsed() >= Duration::from_secs(1));
    assert!(
        text(&out.stdout).contains("0 gaps"),
        "{}",
        text(&out.stdout)
    );

    let seen = text(&run(&["inspect", meta]).stdout);
    assert!(
        seen.contains("ci16_le | 96000 samples/s | 1 captures"),
        "{seen}"
    );
    assert!(seen.contains("7100000 Hz | gain 28.0 dB"), "{seen}");
    // The steady tone, 10 kHz up.
    let wav = dir.join("tone.wav");
    let out = run(&["audio", meta, "7110000:500:cw", wav.to_str().unwrap()]);
    assert!(
        text(&out.stdout).contains("| complete |"),
        "{}",
        text(&out.stdout)
    );

    // The other apps see it too.
    let listed = text(&run(&["recordings"]).stdout);
    assert!(
        listed.contains("FathomSDR | 7100000 Hz | 1 s | "),
        "{listed}"
    );
    assert!(listed.contains("night.sigmf-meta"), "{listed}");

    // Nothing is replaced.
    let again = run(&args);
    assert_eq!(again.status.code(), Some(2));
    assert!(text(&again.stderr).contains("exists"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_live_receiver_feeds_other_programs() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .args([
            "serve",
            "live:test",
            "--listen",
            "127.0.0.1:0",
            "--seconds",
            "1",
        ])
        .args(HOW)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut first = String::new();
    // Kept, because the program prints a last line.
    let mut out = BufReader::new(child.stdout.take().unwrap());
    out.read_line(&mut first).unwrap();
    let addr = first.split(' ').nth(2).unwrap().parse().unwrap();
    let request = StreamRequest::new("test", Payload::Iq);
    let mut client = StreamClient::connect(addr, &request, Duration::from_secs(5)).unwrap();
    let mut samples = 0;
    loop {
        match client.next_event().unwrap() {
            Some(Event::Block(block)) => {
                assert_eq!(block.center_hz, Some(7_100_000.0));
                assert!(block.utc_ns.is_some());
                samples += block.values.len() / 2;
            }
            Some(Event::Ended(why)) => {
                assert!(why.contains("stopped"), "{why}");
                break;
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(child.wait().unwrap().success());
    assert!((96_000..98_000).contains(&samples), "{samples}");

    let args = ["pipe", "live:test", "7110000:500:cw", "--seconds", "1"];
    let out = run(&[&args[..], &HOW].concat());
    assert!(
        text(&out.stderr).contains("complete"),
        "{}",
        text(&out.stderr)
    );
    assert!(out.stdout.len() > 15_000, "{}", out.stdout.len());
}

#[test]
fn what_cannot_be_received_is_refused() {
    for (args, why) in [
        (&["serve", "live:test"][..], "needs --center"),
        (&["pipe", "live:test", "7110000:500:cw"], "needs --rate-in"),
        (
            &[
                "pipe",
                "live:other",
                "7110000:500:cw",
                "--center",
                "1",
                "--rate-in",
                "96000",
            ],
            "no receiver other",
        ),
        (
            &[
                "pipe",
                "live:test",
                "7110000:500:cw",
                "--center",
                "1",
                "--rate-in",
                "1",
            ],
            "from 8000",
        ),
        (
            &[
                "pipe",
                "live:test",
                "7110000:500:cw",
                "--speed",
                "2",
                "--center",
                "1",
                "--rate-in",
                "96000",
            ],
            "own speed",
        ),
        (
            &["record", "some.sigmf-meta", "x.sigmf-meta", "--gain", "1"],
            "for a live receiver",
        ),
        (
            &[
                "record",
                "live:test",
                "x.wav",
                "--center",
                "1",
                "--rate-in",
                "96000",
            ],
            "must end in",
        ),
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(
            text(&out.stderr).contains(why),
            "{args:?}: {}",
            text(&out.stderr)
        );
    }
}
