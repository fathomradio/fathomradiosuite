//! `fathomdigital mail` against fake KISS TNCs on loopback. No radio.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use fathomdigital_modes::packet::{kiss, Frame, Receiver};

struct Mail {
    dir: PathBuf,
}

impl Mail {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("fathomdigital-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fathomdigital-cli"));
        command
            .arg("mail")
            .args(args)
            .arg("--file")
            .arg(self.dir.join("box").join("mail.json"))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    /// Whether it worked, and what it printed.
    fn run(&self, args: &[&str]) -> (bool, String) {
        let out = self.command(args).output().unwrap();
        let text = [out.stdout, out.stderr].concat();
        (out.status.success(), String::from_utf8(text).unwrap())
    }

    fn list(&self) -> String {
        self.run(&["list"]).1
    }
}

impl Drop for Mail {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn tnc() -> (TcpListener, String) {
    let tnc = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = tnc.local_addr().unwrap().to_string();
    (tnc, addr)
}

/// Everything the app writes until it hangs up, as the text of each frame.
fn frames(mut stream: TcpStream) -> Vec<String> {
    let mut bytes = Vec::new();
    let _ = stream.read_to_end(&mut bytes);
    Receiver::new()
        .push(&bytes, 0)
        .into_iter()
        .map(|r| String::from_utf8(r.unwrap().frame.info).unwrap())
        .collect()
}

fn say(stream: &mut TcpStream, from: &str, info: &str) {
    let frame = Frame::ui(from, "APZ001", &[], info.as_bytes()).unwrap();
    let wire = kiss::encode(0, kiss::DATA, &frame.encode());
    stream.write_all(&wire).unwrap();
}

#[test]
fn a_queued_message_waits_for_the_operator_and_then_for_its_answer() {
    let mail = Mail::new("exchange");
    let (ok, text) = mail.run(&["queue", "N0CALL-7", "hello from the hill"]);
    assert!(ok, "{text}");
    assert_eq!(text, "queued message 1; nothing was sent\n");
    assert!(mail
        .list()
        .contains("1\tto N0CALL-7\thello from the hill\tqueued"));

    let (tnc, addr) = tnc();
    let radio = thread::spawn(move || {
        let (mut stream, _) = tnc.accept().unwrap();
        let mut first = [0; 256];
        let read = stream.read(&mut first).unwrap();
        // An answer for someone else, then the real one.
        say(&mut stream, "N0CALL-7", ":N0CALL-2 :ack1");
        say(&mut stream, "N0CALL-7", ":N0CALL-1 :ack1");
        let rest = frames(stream);
        (Receiver::new().push(&first[..read], 0), rest)
    });
    let (ok, text) = mail.run(&["send", "1", "--call", "n0call-1", "--kiss", &addr]);
    assert!(ok, "{text}");
    assert!(text.ends_with("message 1 acknowledged\n"), "{text}");
    let (sent, rest) = radio.join().unwrap();
    let frame = &sent[0].as_ref().unwrap().frame;
    assert_eq!(frame.to_string(), "N0CALL-1>APZ001");
    assert_eq!(frame.info, b":N0CALL-7 :hello from the hill{1");
    assert!(rest.is_empty(), "sent more than was asked: {rest:?}");
    assert!(mail.list().contains("hello from the hill\tacknowledged"));

    let (ok, text) = mail.run(&["send", "1", "--call", "N0CALL-1", "--kiss", &addr]);
    assert!(!ok, "{text}");
}

#[test]
fn listening_fills_the_inbox_and_never_writes() {
    let mail = Mail::new("listen");
    let (tnc, addr) = tnc();
    let radio = thread::spawn(move || {
        let (mut stream, _) = tnc.accept().unwrap();
        say(&mut stream, "N0CALL-7", ":N0CALL-1 :hello{42");
        say(&mut stream, "N0CALL-7", ":N0CALL-1 :hello{42");
        say(&mut stream, "N0CALL-7", ":N0CALL-2 :not for us{43");
        say(&mut stream, "N0CALL-7", ":N0CALL-1 :net at seven");
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        frames(stream)
    });
    let (ok, text) = mail.run(&["listen", "--call", "N0CALL-1", "--kiss", &addr]);
    assert!(ok, "{text}");
    assert!(
        radio.join().unwrap().is_empty(),
        "listening wrote to the TNC"
    );
    assert_eq!(
        text.lines().skip(1).collect::<Vec<_>>(),
        [
            "1 from N0CALL-7: hello",
            "2 from N0CALL-7: net at seven",
            "the TNC closed the connection"
        ]
    );
    assert!(mail.list().contains("hello\tnot acknowledged\n"));

    // The operator acknowledges one.
    let (tnc, addr) = self::tnc();
    let radio = thread::spawn(move || frames(tnc.accept().unwrap().0));
    let (ok, text) = mail.run(&["ack", "1", "--kiss", &addr]);
    assert!(ok, "{text}");
    assert_eq!(radio.join().unwrap(), [":N0CALL-7 :ack42"]);
    assert!(mail.list().contains("hello\tacknowledged\n"));
    let (ok, text) = mail.run(&["ack", "2", "--kiss", &addr]);
    assert!(
        !ok && text.contains("asks for no acknowledgement"),
        "{text}"
    );
}

#[test]
fn a_lost_tnc_keeps_the_message_and_sends_nothing_again() {
    let mail = Mail::new("lost");
    mail.run(&["queue", "N0CALL-7", "hello"]);
    // Not a port just let go: another test here could be handed it.
    let nobody = "127.0.0.1:1";
    let send = |addr: &str| mail.run(&["send", "1", "--call", "N0CALL-1", "--kiss", addr]);
    assert!(!send(nobody).0);
    assert!(mail.list().contains("hello\tqueued\n"));

    // The TNC goes away after taking the message.
    let (tnc, addr) = tnc();
    let radio = thread::spawn(move || {
        let (mut stream, _) = tnc.accept().unwrap();
        let mut first = [0; 256];
        assert!(stream.read(&mut first).unwrap() > 0);
        drop(stream);
        tnc
    });
    let (ok, text) = send(&addr);
    assert!(
        ok && text.contains("the TNC closed the connection"),
        "{text}"
    );
    let tnc = radio.join().unwrap();
    assert!(mail.list().contains("hello\tsent\n"));

    // The TNC is back. Listening and listing do not repeat the message.
    let radio = thread::spawn(move || {
        let (stream, _) = tnc.accept().unwrap();
        frames(stream)
    });
    let (ok, text) = mail.run(&[
        "listen",
        "--call",
        "N0CALL-1",
        "--kiss",
        &addr,
        "--seconds",
        "1",
    ]);
    assert!(ok, "{text}");
    assert!(radio.join().unwrap().is_empty());
}

#[test]
fn a_command_killed_while_sending_leaves_the_truth_behind() {
    let mail = Mail::new("killed");
    mail.run(&["queue", "N0CALL-7", "hello"]);
    let (tnc, addr) = tnc();
    let mut child = mail
        .command(&["send", "1", "--call", "N0CALL-1", "--kiss", &addr])
        .spawn()
        .unwrap();
    let (mut stream, _) = tnc.accept().unwrap();
    let mut first = [0; 256];
    assert!(stream.read(&mut first).unwrap() > 0);
    child.kill().unwrap();
    child.wait().unwrap();
    let list = mail.list();
    // Never "queued": the bytes had left.
    let line = list.lines().last().unwrap();
    assert!(
        line.ends_with("\tsent") || line.ends_with("may have gone out"),
        "{list}"
    );
}

#[test]
fn two_commands_at_once_lose_nothing() {
    let mail = Mail::new("both");
    thread::scope(|scope| {
        for n in 0..12 {
            let mail = &mail;
            scope.spawn(move || {
                let text = format!("message {n}");
                assert!(mail.run(&["queue", "N0CALL-7", &text]).0);
            });
        }
    });
    let list = mail.list();
    for n in 0..12 {
        assert!(list.contains(&format!("message {n}\tqueued")), "{list}");
        assert!(list.contains(&format!("\n{}\tto", n + 1)), "{list}");
    }
}

#[test]
fn incomplete_and_remote_requests_send_nothing() {
    let mail = Mail::new("bad");
    mail.run(&["queue", "N0CALL-7", "hello"]);
    for args in [
        &["send", "1", "--call", "N0CALL-1"][..],
        &["send", "1", "--kiss", "127.0.0.1:9"],
        &[
            "send",
            "1",
            "--call",
            "N0CALL-1",
            "--kiss",
            "192.0.2.1:8302",
        ],
        &["ack", "1"],
        &["queue", "N0CALL-7"],
        &["queue", "N0CALL-7", "bad | text"],
        &["listen"],
        &["resend", "1"],
    ] {
        assert!(!mail.run(args).0, "{args:?}");
    }
    assert!(mail.list().contains("hello\tqueued\n"));

    // A damaged file is reported and left as it is.
    let file = mail.dir.join("box").join("mail.json");
    thread::sleep(Duration::from_millis(1));
    std::fs::write(&file, "{ not a mailbox").unwrap();
    assert!(!mail.run(&["queue", "N0CALL-7", "hello"]).0);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ not a mailbox");
}
