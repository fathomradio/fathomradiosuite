//! Two stations on FathomModem's channel simulator. No radio is keyed.
//!
//! Needs a built modem, so it runs only when asked:
//! `FATHOMMODEM=/path/to/fathommodem cargo test -p fathomdigital-files -- --ignored`

use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use fathomdigital_files::{Direction, Entry, Files, State};

struct Modem {
    child: Child,
    ports: Vec<SocketAddr>,
}

impl Modem {
    fn start(dir: &std::path::Path, port: u16, speed: u32, extra: &[&str]) -> Self {
        let program = std::env::var("FATHOMMODEM").expect("FATHOMMODEM names the modem");
        let mut child = Command::new(program)
            .args([
                "serve",
                "--sim",
                "--call",
                "N0CALL",
                "--sim-station",
                "K1ABC",
            ])
            .args(["--port", &port.to_string(), "--speed", &speed.to_string()])
            .args(extra)
            .arg("--save-sessions")
            .arg(dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut ports = Vec::new();
        while ports.len() < 2 {
            let line = lines.next().expect("the modem started").unwrap();
            let port = line.rsplit("native ").next().unwrap();
            ports.push(SocketAddr::from(([127, 0, 0, 1], port.parse().unwrap())));
        }
        std::thread::spawn(move || lines.for_each(drop));
        Self { child, ports }
    }
}

impl Drop for Modem {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fathom-files-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Bytes that do not compress, the same every time.
fn noise(length: usize) -> Vec<u8> {
    let mut x = 1u32;
    let next = |_| {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (x >> 24) as u8
    };
    (0..length).map(next).collect()
}

/// Let both sides run until `done`.
fn until(a: &mut Files, b: &mut Files, what: &str, done: impl Fn(&Files, &Files) -> bool) {
    let limit = Instant::now() + Duration::from_secs(40);
    while !done(a, b) {
        assert!(
            Instant::now() < limit,
            "{what}: {:?} {:?}",
            a.entries(),
            b.entries()
        );
        a.poll(Duration::from_millis(5)).unwrap();
        b.poll(Duration::from_millis(5)).unwrap();
    }
}

fn last(files: &Files) -> &Entry {
    files.entries().last().expect("a transfer")
}

#[test]
#[ignore = "needs a FathomModem program"]
fn a_file_arrives_whole_and_the_sender_knows() {
    let dir = scratch("whole");
    let modem = Modem::start(&dir.join("modem"), 8410, 20, &["--no-listen"]);
    let mut a = Files::open(&dir.join("a")).unwrap();
    let mut b = Files::open(&dir.join("b")).unwrap();
    assert!(Files::open(&dir.join("a")).is_err());
    assert!(a.send("K1ABC", "x", b"x", false).is_err());
    a.connect(modem.ports[0]).unwrap();
    b.connect(modem.ports[1]).unwrap();
    assert_eq!((a.call(), b.call()), (Some("N0CALL"), Some("K1ABC")));

    for resumable in [false, true] {
        let data = noise(5_000);
        a.send("k1abc", "../logs/park.adi", &data, resumable)
            .unwrap();
        assert!(a.send("K1ABC", "x", b"x", false).is_err());
        until(&mut a, &mut b, "send", |a, b| {
            !last(a).state.is_active() && b.entries().last().is_some_and(|e| !e.state.is_active())
        });
        assert_eq!((&last(&a).state, last(&a).done), (&State::Verified, 5_000));
        let got = last(&b).clone();
        assert_eq!(
            (&got.state, got.name.as_str()),
            (&State::Verified, "park.adi")
        );
        assert_eq!((got.peer.as_str(), got.size), ("N0CALL", Some(5_000)));
        // It stays in the store until the operator says where it goes.
        let to = dir.join(format!("saved-{resumable}"));
        b.save_as(got.number, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), data);
        assert!(b.save_as(got.number, &to).is_err());
        // Let the session close before the next call.
        let quiet = Instant::now() + Duration::from_secs(2);
        while Instant::now() < quiet {
            a.poll(Duration::from_millis(5)).unwrap();
            b.poll(Duration::from_millis(5)).unwrap();
        }
    }

    a.broadcast("net.txt", b"QST N0CALL net at 1900").unwrap();
    until(&mut a, &mut b, "broadcast", |a, b| {
        last(a).state == State::Sent && last(b).name == "net.txt"
    });
    assert_eq!(last(&b).signature.as_deref(), Some("unsigned"));

    // This station answers nobody until it is told to take files.
    a.receive().unwrap();
    b.send("N0CALL", "back.txt", b"de K1ABC", false).unwrap();
    until(&mut a, &mut b, "back", |_, b| !last(b).state.is_active());
    assert_eq!(last(&b).state, State::Verified);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
#[ignore = "needs a FathomModem program"]
fn a_stopped_transfer_goes_on_after_both_programs_restart() {
    let dir = scratch("resume");
    let modem = Modem::start(&dir.join("modem"), 8430, 10, &["--snr-db", "8"]);
    let mut a = Files::open(&dir.join("a")).unwrap();
    let mut b = Files::open(&dir.join("b")).unwrap();
    a.connect(modem.ports[0]).unwrap();
    b.connect(modem.ports[1]).unwrap();
    let data = noise(12_000);
    let number = a.send("K1ABC", "photo.jpg", &data, true).unwrap();
    until(&mut a, &mut b, "start", |a, b| {
        last(a).done > 1_000 && b.entries().last().is_some_and(|e| e.done > 1_000)
    });
    a.pause(number).unwrap();
    until(&mut a, &mut b, "stop", |a, b| {
        !last(a).state.is_active() && !last(b).state.is_active()
    });
    let part = last(&b).done;
    assert!(part < 12_000);
    let stopped = |e: &Entry| {
        matches!(
            e.state,
            State::Stopped {
                can_resume: true,
                ..
            }
        )
    };
    assert!(stopped(last(&a)), "{:?}", last(&a));

    // The programs and the modem all stop, and start again.
    drop((a, b, modem));
    let modem = Modem::start(&dir.join("modem"), 8430, 10, &[]);
    let mut a = Files::open(&dir.join("a")).unwrap();
    let mut b = Files::open(&dir.join("b")).unwrap();
    a.connect(modem.ports[0]).unwrap();
    b.connect(modem.ports[1]).unwrap();
    assert!(stopped(last(&a)) && stopped(last(&b)), "{:?}", last(&b));
    assert_eq!(last(&b).direction, Direction::Receive);
    a.resume(number).unwrap();
    until(&mut a, &mut b, "resume", |a, b| {
        !last(a).state.is_active() && !last(b).state.is_active()
    });
    assert_eq!(
        (&last(&a).state, &last(&b).state),
        (&State::Verified, &State::Verified)
    );
    assert_eq!((a.entries().len(), b.entries().len()), (1, 1));
    b.save_as(last(&b).number, &dir.join("photo.jpg")).unwrap();
    assert_eq!(std::fs::read(dir.join("photo.jpg")).unwrap(), data);
    std::fs::remove_dir_all(&dir).unwrap();
}
