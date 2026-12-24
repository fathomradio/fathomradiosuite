//! `fathomsdr serve` run as a program, read over loopback.

use std::io::{BufRead, BufReader, Read};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::Duration;

use fathom_stream::{Continuity, Event, Payload, Step, StreamClient, StreamRequest};

fn example() -> String {
    format!(
        "{}/../../examples/scan-net.sigmf-meta",
        env!("CARGO_MANIFEST_DIR")
    )
}

struct Serve {
    child: Child,
    out: BufReader<ChildStdout>,
    addr: std::net::SocketAddr,
    first: String,
}

impl Drop for Serve {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn serve(args: &[&str]) -> Serve {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .args(["serve", &example(), "--listen", "127.0.0.1:0"])
        .args(args)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut first = String::new();
    out.read_line(&mut first).unwrap();
    let addr = first.split(' ').nth(2).unwrap().parse().unwrap();
    Serve {
        child,
        out,
        addr,
        first,
    }
}

fn read_all(mut client: StreamClient) -> (Vec<Step>, Vec<f32>, String) {
    let mut check = Continuity::new();
    let (mut steps, mut values) = (Vec::new(), Vec::new());
    loop {
        match client.next_event().unwrap() {
            Some(Event::Block(b)) => {
                steps.push(check.observe(&b));
                values.extend(b.values);
            }
            Some(Event::Gap { .. }) => panic!("lost blocks"),
            Some(Event::Ended(reason)) => return (steps, values, reason),
            None => panic!("cut off"),
        }
    }
}

#[test]
fn two_programs_read_a_recording() {
    let mut serve = serve(&["7106000:3000:am", "--clients", "2", "--speed", "10"]);
    assert!(
        serve
            .first
            .ends_with("| I/Q at 24000 S/s | audio at 8000 Hz from 7106000 Hz AM 3000 Hz\n"),
        "{}",
        serve.first
    );
    let open = |name: &str, payload| {
        let request = StreamRequest::new(name, payload);
        StreamClient::connect(serve.addr, &request, Duration::from_secs(5)).unwrap()
    };
    let iq = open("fathomcw", Payload::Iq);
    let audio = open("fathomdigital", Payload::Audio);
    let iq = std::thread::spawn(move || read_all(iq));
    let (steps, values, reason) = read_all(audio);
    assert_eq!(reason, "the recording ended");
    assert_eq!(steps[0], Step::First);
    assert!(steps[1..].iter().all(|s| *s == Step::Continues));

    // The same samples `pipe` writes.
    let piped = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .args(["pipe", &example(), "7106000:3000:am"])
        .output()
        .unwrap();
    assert_eq!(piped.stdout.len(), 2 * values.len());

    let (steps, values, _) = iq.join().unwrap();
    assert_eq!(values.len(), 2 * 48_000);
    assert_eq!(steps[0], Step::First);
    let mut rest = String::new();
    serve.out.read_to_string(&mut rest).unwrap();
    assert!(rest.contains("fathomcw | I/Q | lost 0 blocks"), "{rest}");
    assert!(rest.contains("fathomdigital | audio | lost 0 blocks"));
    assert!(rest.ends_with("served 2.00 s\n"), "{rest}");
    assert!(serve.child.wait().unwrap().success());
}

#[cfg(target_os = "linux")]
#[test]
fn a_named_stream_is_listed_while_it_runs() {
    let data = std::env::temp_dir().join(format!("fathomsdr-named-{}", std::process::id()));
    let start = || {
        Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
            .args(["serve", &example(), "--as", "40 m"])
            .env("XDG_DATA_HOME", &data)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let mut one = start();
    let mut first = String::new();
    // Kept open: a program that cannot print ends.
    let mut out = BufReader::new(one.stdout.take().unwrap());
    out.read_line(&mut first).unwrap();
    let dir = data.join("fathom/streams");
    let found = fathom_stream::find_stream(&dir, "40 M").unwrap();
    assert!(first.contains(&found.addr.to_string()), "{first}");
    assert_eq!((found.from.as_str(), found.audio), ("FathomSDR", None));
    assert!(found.iq.is_some());
    let second = start().wait_with_output().unwrap();
    let why = String::from_utf8(second.stderr).unwrap();
    assert!(why.contains("runs already"), "{why}");
    one.kill().unwrap();
    one.wait().unwrap();
    drop(out);
    assert!(fathom_stream::find_stream(&dir, "40 m").is_err());
    let _ = std::fs::remove_dir_all(data);
}

#[test]
fn audio_is_refused_without_a_receiver() {
    let serve = serve(&[]);
    let request = StreamRequest::new("fathomdigital", Payload::Audio);
    let refused = StreamClient::connect(serve.addr, &request, Duration::from_secs(5));
    assert!(refused
        .unwrap_err()
        .to_string()
        .contains("audio is not offered"));
}

#[test]
fn bad_options_fail_before_listening() {
    for (args, why) in [
        (&["--listen", "0.0.0.0:0"][..], "not loopback"),
        (&["--clients", "0"], "invalid --clients"),
        (&["--speed", "0"], "--speed must be"),
        (&["--squelch"], "needs a receiver"),
        (&["7106000:3000:am:FN31"], "without a grid"),
        (&["7106000:90000:am"], "too narrow"),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
            .args(["serve", &example()])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(err.contains(why), "{args:?}: {err}");
        assert!(out.stdout.is_empty());
    }
}
