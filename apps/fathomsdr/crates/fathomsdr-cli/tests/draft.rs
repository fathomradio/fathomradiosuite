//! `draft` offers the logger one contact with the frequency listened on. A
//! fake station from `fathom-ipc` stands in for `fathom-stationd`.

use std::process::{Command, Output};
use std::time::Duration;

use fathom_ipc::{ApiVersion, Server, SuiteEvent};

const META: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../examples/scan-net.sigmf-meta"
);

fn draft(args: &[&str]) -> (bool, String) {
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .arg("draft")
        .arg(META)
        .args(args)
        .output()
        .unwrap();
    let text = String::from_utf8([stdout, stderr].concat()).unwrap();
    (status.success(), text)
}

/// A station with a logger that speaks `api`. Gives what it was sent.
fn station(api: ApiVersion) -> (String, std::thread::JoinHandle<Vec<SuiteEvent>>) {
    let server = Server::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = server.local_addr().unwrap().to_string();
    let report = serde_json::from_value(serde_json::json!({
        "api": ApiVersion::CURRENT, "version": "test", "uptime_ms": 1, "armed": false,
        "max_key_ms": 1, "watchdog_trips": 0, "radio_reason": "none",
        "cat": {"radio": "none", "answering": false, "last_answer_ms": null, "stale": false},
        "rig": fathom_ipc::RigSnapshot::default(), "lease": null, "audio": [], "audio_fault": null,
        "clients": [{"client": "log", "peer": "fathom_logger", "version": "test", "api": api}],
    }))
    .unwrap();
    let heard = std::thread::spawn(move || {
        let mut session = server.accept().unwrap();
        let mut got = Vec::new();
        while let Ok(Some(event)) = session.recv_timeout(Duration::from_secs(5)) {
            match event {
                SuiteEvent::Hello { .. } => session
                    .send(&SuiteEvent::Welcome {
                        version: "test".into(),
                        api: Some(ApiVersion::CURRENT),
                    })
                    .unwrap(),
                SuiteEvent::DiagnosticsRequest { .. } => session
                    .send(&SuiteEvent::Diagnostics {
                        report: Clone::clone(&report),
                    })
                    .unwrap(),
                SuiteEvent::Bye { .. } => {}
                other => got.push(other),
            }
        }
        got
    });
    (addr, heard)
}

#[test]
fn a_draft_has_the_frequency_listened_on_and_the_time() {
    let (addr, heard) = station(ApiVersion::CURRENT);
    let (ok, text) = draft(&[
        "7106000:lsb",
        "n0call",
        "--at",
        "2.5",
        "--note",
        "Heard well",
        "--station",
        &addr,
    ]);
    assert!(ok, "{text}");
    let got = heard.join().unwrap();
    let [SuiteEvent::DraftRequest { request }] = &got[..] else {
        panic!("{got:?}");
    };
    // The recording is centred on 7100 kHz.
    assert_eq!((request.freq_hz, request.mode.as_str()), (7_106_000, "SSB"));
    assert_eq!(
        (request.call.as_str(), request.note.as_str()),
        ("N0CALL", "Heard well")
    );
    assert_eq!(request.utc_ms, Some(1_767_225_602_500));
}

#[test]
fn nothing_is_sent_without_a_logger_that_takes_drafts() {
    let (addr, heard) = station(ApiVersion::MESSAGES);
    let (ok, text) = draft(&["7106000:am", "N0CALL", "--station", &addr]);
    assert!(
        !ok && text.contains("FathomLogger is not connected"),
        "{text}"
    );
    assert!(heard.join().unwrap().is_empty());
}

#[test]
fn what_cannot_be_heard_or_reviewed_is_not_offered() {
    let (ok, text) = draft(&["7300000:am", "N0CALL"]);
    assert!(!ok && text.contains("outside the recording"), "{text}");
    let (ok, text) = draft(&["7106000:wfm", "N0CALL"]);
    assert!(!ok && text.contains("am, fm, usb, lsb or cw"), "{text}");
    let (ok, text) = draft(&["7106000:am", "not a call", "--station", "127.0.0.1:9"]);
    assert!(!ok && text.contains("letters, digits"), "{text}");
    let (ok, text) = draft(&["7106000:am", "N0CALL", "--station", "192.0.2.1:7311"]);
    assert!(!ok && text.contains("not loopback"), "{text}");
}
