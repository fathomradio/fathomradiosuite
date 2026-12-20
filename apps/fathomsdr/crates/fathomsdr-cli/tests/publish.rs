//! `scan --publish` sends each opening on a memory with a known grid to a
//! station on loopback as a map observation. Memories without a grid are
//! never published. A fake station from `fathom-ipc` stands in for
//! `fathom-stationd`.

use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use fathom_ipc::{ApiVersion, MapNotice, Server, SuiteEvent, SuitePeer};

const META: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../examples/scan-net.sigmf-meta"
);

fn fake_station() -> (
    std::net::SocketAddr,
    mpsc::Receiver<(SuitePeer, Vec<MapNotice>)>,
) {
    let server = Server::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = server.local_addr().unwrap();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut session = server.accept().unwrap();
        let Some(SuiteEvent::Hello { peer, .. }) =
            session.recv_timeout(Duration::from_secs(5)).unwrap()
        else {
            panic!("expected hello");
        };
        session
            .send(&SuiteEvent::Welcome {
                version: "test".into(),
                api: Some(ApiVersion::CURRENT),
            })
            .unwrap();
        let mut got = Vec::new();
        while let Ok(event) = session.recv_timeout(Duration::from_secs(5)) {
            match event {
                Some(SuiteEvent::MapObservation { observation }) => got.push(observation),
                Some(_) => {}
                None => break,
            }
        }
        tx.send((peer, got)).unwrap();
    });
    (addr, rx)
}

fn scan(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
        .arg("scan")
        .arg(META)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn openings_on_memories_with_a_grid_are_published() {
    let (addr, rx) = fake_station();
    let addr_text = addr.to_string();
    let out = scan(&[
        "7094000:3000:am",
        "7106000:3000:am:fn31",
        "--hang",
        "0.5",
        "--publish",
        &addr_text,
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.ends_with(&format!("published 1 openings to the station at {addr}\n")),
        "{text}"
    );

    let (peer, got) = rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(peer, SuitePeer::FathomSdr);
    assert_eq!(got.len(), 1);
    let o = &got[0];
    assert_eq!(o.layer, "sdr");
    assert_eq!(o.locator, "FN31");
    assert_eq!(o.freq_hz, Some(7_106_000));
    assert!(o.label.starts_with("RX 2 AM SNR "), "{}", o.label);
    assert!(!o.predicted && o.lat.is_none() && o.problem().is_none());
}

#[test]
fn memories_without_a_grid_publish_nothing() {
    let (addr, rx) = fake_station();
    let addr_text = addr.to_string();
    let out = scan(&["7106000:3000:am", "--publish", &addr_text]);
    assert!(out.status.success());
    assert!(String::from_utf8(out.stdout)
        .unwrap()
        .ends_with(&format!("published 0 openings to the station at {addr}\n")));
    let (_, got) = rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(got.is_empty());
}

#[test]
fn bad_grids_and_public_stations_are_refused() {
    let out = scan(&["7106000:3000:am:ZZ99"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("ZZ99 is not a grid"));
    let out = scan(&["7106000:3000:am", "--publish", "192.0.2.1:7311"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not loopback"));
}
