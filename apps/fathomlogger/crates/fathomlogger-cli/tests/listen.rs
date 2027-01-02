//! `fathomlogger listen` against a fake station that drops the connection
//! and replays its contacts after the reconnect.

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use fathom_ipc::{ApiVersion, QsoNotice, Server, Session, SuiteEvent};

fn notice(call: &str, rst_rcvd: &str, event_id: &str) -> SuiteEvent {
    SuiteEvent::QsoLogged {
        qso: QsoNotice {
            call: call.into(),
            freq_hz: 14_074_000,
            mode: "FT8".into(),
            grid: "FN31".into(),
            time_on: "20261217 194415".into(),
            rst_sent: "-10".into(),
            rst_rcvd: rst_rcvd.into(),
            adif: String::new(),
            event_id: event_id.into(),
            utc_ms: Some(1_797_536_655_000),
        },
    }
}

fn welcome(server: &Server) -> Session {
    let mut session = server.accept().unwrap();
    let hello = session.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(hello, Some(SuiteEvent::Hello { .. })), "{hello:?}");
    session
        .send(&SuiteEvent::Welcome {
            version: fathom_ipc::VERSION.into(),
            api: Some(ApiVersion::CURRENT),
        })
        .unwrap();
    session
}

/// Read anything the listener sends until it hangs up. It must send nothing.
fn nothing_but_bye(session: &mut Session) {
    while let Ok(event) = session.recv_timeout(Duration::from_millis(200)) {
        match event {
            None => return,
            Some(SuiteEvent::Bye { .. }) => {}
            Some(other) => panic!("the listener sent {other:?}"),
        }
    }
}

struct TempDb(PathBuf);

impl Drop for TempDb {
    fn drop(&mut self) {
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", self.0.display()));
        }
    }
}

fn logger(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_fathomlogger"))
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn a_replay_after_a_reconnect_leaves_one_contact_and_a_change_is_held() {
    let db = TempDb(
        std::env::temp_dir().join(format!("fathomlogger-listen-{}.sqlite", std::process::id())),
    );
    let path = db.0.to_str().unwrap().to_string();
    let server = Server::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = server.local_addr().unwrap().to_string();
    let station = std::thread::spawn(move || {
        let mut first = welcome(&server);
        first.send(&notice("K1ABC", "-12", "wsjtx-qso-a")).unwrap();
        first.send(&notice("K1ABC", "-12", "wsjtx-qso-a")).unwrap();
        first.send(&notice("W1AMXY", "-05", "")).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        drop(first);
        // The listener comes back and the station replays everything.
        let mut second = welcome(&server);
        second.send(&notice("K1ABC", "-12", "wsjtx-qso-a")).unwrap();
        second.send(&notice("W1AMXY", "-05", "")).unwrap();
        second.send(&notice("K1ABC", "-03", "wsjtx-qso-a")).unwrap();
        nothing_but_bye(&mut second);
    });
    let out = logger(&["listen", &path, "--seconds", "5", "--station", &addr]);
    station.join().unwrap();
    assert_eq!(out.matches("connected to the station").count(), 2, "{out}");
    assert!(
        out.ends_with("stored 2, completed 0, replays 3, held for review 1, rejected 0\n"),
        "{out}"
    );

    let review = logger(&["review", &path]);
    assert!(
        review.starts_with("review 1 (event:wsjtx-qso-a)"),
        "{review}"
    );
    assert!(review.contains("rcvd -12"), "{review}");
    assert!(review.contains("rcvd -03"), "{review}");
    assert!(logger(&["review", &path, "--dismiss", "1"]).contains("unchanged"));
    assert_eq!(logger(&["review", &path]), "nothing held for review\n");
}

#[test]
fn a_listener_with_no_station_says_so_and_stores_nothing() {
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = free.local_addr().unwrap().to_string();
    drop(free);
    let db = TempDb(std::env::temp_dir().join(format!(
        "fathomlogger-listen-none-{}.sqlite",
        std::process::id()
    )));
    let path = db.0.to_str().unwrap().to_string();
    let out = logger(&["listen", &path, "--seconds", "1", "--station", &addr]);
    assert!(out.starts_with("standalone: "), "{out}");
    assert_eq!(out.matches("standalone").count(), 1, "{out}");
    assert!(out.ends_with("stored 0, completed 0, replays 0, held for review 0, rejected 0\n"));
}

#[test]
fn a_station_off_loopback_is_refused_before_the_log_is_touched() {
    let path = std::env::temp_dir().join(format!(
        "fathomlogger-listen-remote-{}.sqlite",
        std::process::id()
    ));
    let out = Command::new(env!("CARGO_BIN_EXE_fathomlogger"))
        .args([
            "listen",
            path.to_str().unwrap(),
            "--station",
            "192.0.2.1:7311",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("must be on loopback"));
    assert!(!path.exists());
}
