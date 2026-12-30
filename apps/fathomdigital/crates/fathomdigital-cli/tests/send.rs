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
        .args(["send", "--output", "none"])
        .args(if args.contains(&"--mode") {
            &[][..]
        } else {
            &["--mode", "rtty-75"]
        })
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
        (vec!["K", "--mode", "q65"], "not implemented"),
        (vec!["K", "--mode", "wspr"], "a call, a square"),
        (vec!["K1ABC FN31 37", "--mode", "wspr"], "the limit is 60 s"),
        (
            vec!["THIS IS TOO LONG TO SEND", "--mode", "jt65-a"],
            "13 characters",
        ),
        (
            vec!["K1ABC K1ABD 73", "--mode", "ft8", "--turn", "x"],
            "next, even or odd",
        ),
        (
            vec!["THIS IS TOO LONG TO SEND", "--mode", "ft8"],
            "13 characters",
        ),
        (vec!["K", "--station", "192.0.2.1:7311"], "loopback"),
    ] {
        let out = send(&[&["--station", &addr], &args[..]].concat());
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(stderr(&out).contains(why), "{args:?}: {}", stderr(&out));
    }
    assert_eq!(keys(&fake), 0);
}

#[test]
fn an_ft4_message_takes_one_period() {
    let (running, fake) = station(false, Duration::from_secs(120));
    let addr = running.addr().to_string();
    let args = ["K1ABC K1ABD RR73", "--mode", "ft4", "--station", &addr];
    let out = send(&args);
    assert!(out.status.success(), "{}", stderr(&out));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.contains("goes out at") && text.ends_with("sent\n"),
        "{text}"
    );
    assert_eq!(keys(&fake), 1);
    assert!(!fake.is_keyed());
}

#[test]
fn a_form_is_sent_whole_and_saved() {
    let dir = std::env::temp_dir().join(format!("fathomdigital-form-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |name: &str| dir.join(name).display().to_string();
    let (file, log) = (path("form.txt"), path("log.txt"));
    let form = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_fathomdigital-cli"))
            .arg("form")
            .args(args)
            .output()
            .unwrap()
    };
    let new = [
        "new",
        "--to",
        "A",
        "--from",
        "B",
        "--subject",
        "C",
        "--message",
        "D E",
        "--out",
        &file,
    ];
    let out = form(&new);
    assert!(out.status.success(), "{}", stderr(&out));
    // The file is there now and is left alone.
    assert!(!form(&new).status.success());
    assert!(!form(&new[..7]).status.success());

    let radio = FakeRigctld::start();
    let (none, rigctld) = (nobody().to_string(), radio.addr().to_string());
    let to = ["--station", &none, "--rigctld", &rigctld, "--save", &log];
    let sent = send(&[&["--form", &file][..], &to].concat());
    assert!(sent.status.success(), "{}", stderr(&sent));
    let saved = std::fs::read_to_string(&log).unwrap();
    assert!(saved.lines().all(|line| line.contains(" UTC\ttx\t")));
    assert!(saved.ends_with("tx\tWORDS: 2\n"), "{saved}");

    // What another station saves reads back as the form.
    let heard = path("heard.txt");
    std::fs::write(&heard, saved.replace("\ttx\t", "\trx\t")).unwrap();
    let read = String::from_utf8(form(&["read", &heard]).stdout).unwrap();
    assert!(
        read.starts_with("to\tA\nfrom\tB\nsubject\tC\ndate\t"),
        "{read}"
    );
    assert!(read.ends_with("message\tD E\n"), "{read}");

    // Neither a form that lost a word nor two messages at once are sent.
    let keyed = radio.state().commands.len();
    let whole = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, whole.replace("D E", "D")).unwrap();
    let read = String::from_utf8(form(&["read", &file]).stdout).unwrap();
    assert!(read.contains("warning\tthe message has 1 words and was sent with 2"));
    assert!(!send(&[&["--form", &file][..], &to].concat())
        .status
        .success());
    std::fs::write(&file, whole).unwrap();
    assert!(!send(&[&["K", "--form", &file][..], &to].concat())
        .status
        .success());
    assert_eq!(radio.state().commands.len(), keyed);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A pretend radio that answers for its frequency and refuses the rest, as
/// `rigctld` does for what a radio does not have.
fn radio_without_split() -> SocketAddr {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            std::thread::spawn(move || {
                let mut out = stream.try_clone().unwrap();
                for line in BufReader::new(stream).lines().map_while(Result::ok) {
                    let answer: &[u8] = match line.trim() {
                        "f" => b"14074000\n",
                        "m" => b"USB\n2400\n",
                        "t" => b"0\n",
                        _ => b"RPRT -11\n",
                    };
                    if out.write_all(answer).is_err() {
                        break;
                    }
                }
            });
        }
    });
    addr
}

#[test]
fn split_is_set_by_the_station_and_never_keys() {
    let split = |addr: SocketAddr, word: &str| {
        Command::new(env!("CARGO_BIN_EXE_fathomdigital-cli"))
            .args(["split", word, "--station", &addr.to_string()])
            .output()
            .unwrap()
    };
    let (running, fake) = station(false, Duration::from_secs(5));
    for (word, want) in [
        ("show", "split is off, "),
        ("14.085", "transmit 14.085000 MHz\n"),
        ("show", "transmit 14.085000 MHz\n"),
        ("14.085", "transmit 14.085000 MHz\n"),
        ("off", "split is off, "),
    ] {
        let out = split(running.addr(), word);
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains(want), "{word}: {text} {}", stderr(&out));
    }
    assert_eq!(keys(&fake), 0);
    assert!(stderr(&split(running.addr(), "up")).contains("not a frequency"));
    assert!(stderr(&split(nobody(), "off")).contains("needs the station"));

    // A radio that cannot do it says so.
    let addr = radio_without_split();
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        rig: fathom_rig::RigOptions {
            backend: fathom_rig::Backend::Rigctld { addr },
            ..fathom_rig::RigOptions::default()
        },
        ..Config::default()
    };
    let running = fathom_stationd::start_with(config, None).unwrap();
    let out = split(running.addr(), "14.085");
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
}
