//! `record --station` adds a line to the station's list of what happened.

use std::process::Command;
use std::time::Duration;

use fathom_ipc::{ApiVersion, Server, SuiteEvent};

fn record(dir: &std::path::Path, name: &str, station: &str) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .args(["record", "live:test"])
        .arg(dir.join(name))
        .args("--center 7100000 --rate-in 96000 --seconds 1".split(' '))
        .args(["--station", station])
        .env("HOME", dir)
        .env("XDG_DATA_HOME", dir)
        .env("LOCALAPPDATA", dir)
        .output()
        .unwrap()
}

#[test]
fn the_station_hears_of_a_recording_that_ended() {
    let dir = std::env::temp_dir().join(format!("fathomsdr-tell-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let server = Server::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = server.local_addr().unwrap().to_string();
    let heard = std::thread::spawn(move || {
        let mut session = server.accept().unwrap();
        let version = "test".into();
        let api = Some(ApiVersion::CURRENT);
        session.recv_timeout(Duration::from_secs(5)).unwrap();
        session.send(&SuiteEvent::Welcome { version, api }).unwrap();
        while let Ok(Some(event)) = session.recv_timeout(Duration::from_secs(5)) {
            if let SuiteEvent::Activity { activity } = event {
                return Some(activity);
            }
        }
        None
    });
    let out = record(&dir, "a.sigmf-meta", &addr);
    assert!(out.status.success());
    let line = heard.join().unwrap().unwrap();
    assert_eq!((&*line.kind, &*line.state), ("recording", "stopped"));
    assert!(line.text.starts_with("Recorded 1 s to "), "{}", line.text);
    assert_eq!(line.freq_hz, Some(7_100_000));

    // Without a station the recording is made all the same.
    let out = record(&dir, "b.sigmf-meta", "127.0.0.1:1");
    assert!(out.status.success() && dir.join("b.sigmf-meta").exists());
    assert!(String::from_utf8_lossy(&out.stderr).contains("was not told"));
    let far = record(&dir, "c.sigmf-meta", "192.0.2.1:7311");
    assert!(!far.status.success() && !dir.join("c.sigmf-meta").exists());
    std::fs::remove_dir_all(dir).unwrap();
}
