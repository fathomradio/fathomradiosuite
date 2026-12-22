//! `fathomdigital send` against fake radios. No sound device, no real radio.

use std::net::{SocketAddr, TcpListener};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use fathom_rig::ptt::FakePtt;
use fathom_rig::rigctld::fake::FakeRigctld;
use fathom_stationd::{Config, Running};

fn start(args: &[&str]) -> Child {
    Command::new(env!("CARGO_BIN_EXE_fathomdigital-cli"))
        .args(["send", "--output", "none", "--mode", "rtty-75"])
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

fn send(args: &[&str]) -> Output {
    start(args).wait_with_output().unwrap()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn nobody() -> SocketAddr {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
}

fn station(passive_rx: bool, max_key: Duration) -> (Running, FakePtt) {
    let fake = FakePtt::new();
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        passive_rx,
        max_key,
        max_lease: max_key,
        ..Config::default()
    };
    let ptt = (!passive_rx).then(|| Box::new(fake.clone()) as Box<dyn fathom_rig::Ptt>);
    (fathom_stationd::start_with(config, ptt).unwrap(), fake)
}

fn wait_until(what: &str, mut pred: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !pred() {
        assert!(Instant::now() < deadline, "{what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn keys(fake: &FakePtt) -> usize {
    fake.log().iter().filter(|(on, _)| *on).count()
}

#[test]
fn the_station_keys_for_the_length_of_the_message() {
    let (running, fake) = station(false, Duration::from_secs(60));
    let radio = FakeRigctld::start();
    // The station runs, so the named rigctld is not used.
    let out = send(&[
        "CQ DE N0CALL",
        "--station",
        &running.addr().to_string(),
        "--rigctld",
        &radio.addr().to_string(),
    ]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(String::from_utf8_lossy(&out.stdout).ends_with("sent\n"));
    wait_until("unkeyed", || !fake.is_keyed());
    let log = fake.log();
    let on = log.iter().position(|(on, _)| *on).unwrap();
    let held = log[on + 1].1 - log[on].1;
    // 18 characters of 100 ms and the waits around them.
    assert!((2.0..3.5).contains(&held.as_secs_f64()), "{held:?}");
    assert_eq!(keys(&fake), 1);
    assert!(radio.state().commands.iter().all(|c| !c.starts_with('T')));
}

#[test]
fn a_refusal_never_falls_back_to_the_local_radio() {
    let (running, _) = station(true, Duration::from_secs(60));
    let radio = FakeRigctld::start();
    let (addr, rigctld) = (running.addr().to_string(), radio.addr().to_string());
    let out = send(&["K", "--station", &addr, "--rigctld", &rigctld]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("did not grant"), "{}", stderr(&out));
    assert!(radio.state().commands.iter().all(|c| !c.starts_with('T')));

    // A station that would cut the message short is not keyed at all.
    let (running, fake) = station(false, Duration::from_secs(2));
    let out = send(&["CQ DE N0CALL", "--station", &running.addr().to_string()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("allows 2 s"), "{}", stderr(&out));
    assert_eq!(keys(&fake), 0);
}

#[test]
fn without_a_station_only_a_named_rigctld_is_keyed() {
    let none = nobody().to_string();
    let out = send(&["K", "--station", &none]);
    assert!(stderr(&out).contains("no transmitter"), "{}", stderr(&out));

    let radio = FakeRigctld::start();
    let out = send(&[
        "K",
        "--station",
        &none,
        "--rigctld",
        &radio.addr().to_string(),
    ]);
    assert!(out.status.success(), "{}", stderr(&out));
    let state = radio.state();
    assert!(!state.ptt);
    assert!(state
        .commands
        .iter()
        .any(|c| c.starts_with("T ") && c != "T 0"));
}

#[test]
fn a_macro_is_filled_in_and_sent_once() {
    let file =
        std::env::temp_dir().join(format!("fathomdigital-macros-{}.json", std::process::id()));
    let file = file.to_str().unwrap();
    let edit = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_fathomdigital-cli"))
            .arg("macro")
            .args(args)
            .args(["--macros", file])
            .output()
            .unwrap();
        let text = [out.stdout.clone(), out.stderr.clone()].concat();
        (out.status.success(), String::from_utf8(text).unwrap())
    };
    assert!(edit(&["set", "mycall", "N0CALL"]).0);
    assert!(edit(&["save", "reply", "{call} DE {mycall} {report} K"]).0);
    assert!(!edit(&["save", "bad", "{rst}"]).0);
    let shown = edit(&[
        "show",
        "reply",
        "--with",
        "call=N0CALL",
        "--with",
        "report=599",
    ]);
    assert_eq!(shown, (true, "N0CALL DE N0CALL 599 K\n".into()));
    assert_eq!(
        edit(&["list"]).1,
        "mycall\tN0CALL\nreply\t{call} DE {mycall} {report} K\n"
    );

    let (running, fake) = station(false, Duration::from_secs(60));
    let addr = running.addr().to_string();
    let usual = ["--macro", "reply", "--macros", file, "--station", &addr];
    // A field without a value stops it before the station is asked.
    let out = send(&[&usual[..], &["--with", "call=N0CALL"]].concat());
    assert!(
        stderr(&out).contains("{report} has no value"),
        "{}",
        stderr(&out)
    );
    assert!(!send(&[&usual[..], &["and text"]].concat()).status.success());
    assert!(!send(&["K", "--with", "call=N0CALL", "--station", &addr])
        .status
        .success());
    assert_eq!(keys(&fake), 0);

    let full = ["--with", "call=N0CALL", "--with", "report=599"];
    let out = send(&[&usual[..], &full].concat());
    assert!(out.status.success(), "{}", stderr(&out));
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        said.starts_with("sending \"N0CALL DE N0CALL 599 K\""),
        "{said}"
    );
    assert_eq!(keys(&fake), 1);

    assert!(edit(&["remove", "reply"]).0);
    assert!(!edit(&["remove", "reply"]).0);
    for name in [file.to_string(), format!("{file}.lock")] {
        std::fs::remove_file(name).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn an_interrupt_unkeys_and_a_kill_is_ended_by_the_station() {
    let (running, fake) = station(false, Duration::from_secs(60));
    let addr = running.addr().to_string();
    let long = "RYRY ".repeat(40);
    for signal in ["-INT", "-TERM", "-KILL"] {
        let child = start(&[&long, "--station", &addr]);
        wait_until("keyed", || fake.is_keyed());
        thread::sleep(Duration::from_millis(200));
        let pid = child.id().to_string();
        let sent = Command::new("kill").args([signal, &pid]).status().unwrap();
        assert!(sent.success());
        wait_until("unkeyed", || !fake.is_keyed());
        let out = child.wait_with_output().unwrap();
        assert!(!out.status.success());
        if signal != "-KILL" {
            assert!(
                stderr(&out).contains("stopped before the end"),
                "{}",
                stderr(&out)
            );
        }
    }
    assert_eq!(keys(&fake), 3);
}

#[test]
fn a_key_the_station_ends_is_not_called_sent() {
    let fake = FakePtt::new();
    // The lease allows the message and the station's own watchdog does not.
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        passive_rx: false,
        max_key: Duration::from_millis(500),
        ..Config::default()
    };
    let running = fathom_stationd::start_with(config, Some(Box::new(fake.clone()))).unwrap();
    let out = send(&["CQ DE N0CALL", "--station", &running.addr().to_string()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("the station ended"),
        "{}",
        stderr(&out)
    );
    assert!(!fake.is_keyed());
}

#[test]
fn a_bad_request_never_reaches_the_station() {
    let (running, fake) = station(false, Duration::from_secs(120));
    let addr = running.addr().to_string();
    let long = "RYRY ".repeat(200);
    for (args, why) in [
        (vec!["50%"], "alphabet"),
        (vec![long.as_str()], "--max-tx-s"),
        (vec![" "], "usage"),
        (vec!["K", "K"], "usage"),
        (vec!["K", "--max-tx-s", "0"], "1 to 600"),
        (vec!["K", "--mode", "ft8"], "not implemented"),
        (vec!["K", "--station", "192.0.2.1:7311"], "loopback"),
    ] {
        let out = send(&[&["--station", &addr], &args[..]].concat());
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(stderr(&out).contains(why), "{args:?}: {}", stderr(&out));
    }
    assert_eq!(keys(&fake), 0);
}
