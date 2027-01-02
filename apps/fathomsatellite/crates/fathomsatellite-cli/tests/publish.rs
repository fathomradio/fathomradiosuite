//! `passes --publish` sends each predicted pass to a station on loopback as a
//! map observation. A fake station built from `fathom-ipc` stands in for
//! `fathom-stationd`.

use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use fathom_ipc::{ApiVersion, MapNotice, Server, SuiteEvent, SuitePeer};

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
        // Read until the client closes.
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

#[test]
fn passes_are_published_as_predicted_map_observations() {
    let (addr, rx) = fake_station();
    let out = Command::new(env!("CARGO_BIN_EXE_fathomsatellite"))
        .args([
            "passes",
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/iss-2008.tle"),
            "41.5",
            "-73",
            "0",
            "1222000000",
            "12",
            "10",
            "--clock-uncertainty",
            "0.5",
            "--publish",
            &addr.to_string(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.ends_with(&format!("published 1 passes to the station at {addr}\n")),
        "{text}"
    );

    let (peer, got) = rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(peer, SuitePeer::FathomSatellite);
    assert_eq!(got.len(), 1);
    let pass = &got[0];
    assert_eq!(pass.event_id, "pass:25544:1222039053");
    assert_eq!(pass.layer, "satellite");
    assert_eq!(pass.label, "ISS (ZARYA) max 49°");
    assert!(pass.predicted && pass.problem().is_none());
    // Peak at 2008-09-21T23:20:24Z.
    assert_eq!(pass.utc_ms.map(|ms| (ms + 500) / 1000), Some(1_222_039_224));
    // The ISS at peak is within a few hundred km of the observer in FN31.
    let (lat, lon) = (pass.lat.unwrap(), pass.lon.unwrap());
    assert!(
        (lat - 41.5).abs() < 8.0 && (lon + 73.0).abs() < 10.0,
        "{lat} {lon}"
    );
    // The ground track runs from AOS to LOS, all of it within sight of FN31.
    assert!(
        (100..=130).contains(&pass.path.len()),
        "{}",
        pass.path.len()
    );
    assert!(pass
        .path
        .iter()
        .all(|&[a, o]| (a - 41.5).abs() < 25.0 && (o + 73.0).abs() < 30.0));
    assert_ne!(pass.path.first(), pass.path.last());
    // The ISS near 350 km sees about 2,100 km to the horizon in every direction.
    let km = pass.footprint_km.unwrap();
    assert!((1_900.0..2_400.0).contains(&km), "{km}");
}

#[test]
fn a_public_station_address_is_refused() {
    let out = Command::new(env!("CARGO_BIN_EXE_fathomsatellite"))
        .args([
            "passes",
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/iss-2008.tle"),
            "41.5",
            "-73",
            "0",
            "1222000000",
            "1",
            "--publish",
            "192.0.2.1:7311",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not loopback"));
}

/// A satellite that stays over one place is up for an observer below it for
/// as long as the test runs, whatever the date.
#[test]
fn a_watch_publishes_what_is_up_now_and_nothing_for_the_far_side() {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let omm = r#"[{"OBJECT_NAME":"TEST SAT (TS-1)","OBJECT_ID":"2020-001A","EPOCH":"2026-01-01T00:00:00","MEAN_MOTION":1.0027,"ECCENTRICITY":0.0002,"INCLINATION":0.05,"RA_OF_ASC_NODE":90.0,"ARG_OF_PERICENTER":10.0,"MEAN_ANOMALY":20.0,"EPHEMERIS_TYPE":0,"CLASSIFICATION_TYPE":"U","NORAD_CAT_ID":99001,"ELEMENT_SET_NO":999,"REV_AT_EPOCH":1,"BSTAR":0,"MEAN_MOTION_DOT":0,"MEAN_MOTION_DDOT":0}]"#;
    let file = std::env::temp_dir().join(format!("fathomsatellite-up-{}.json", std::process::id()));
    std::fs::write(&file, omm).unwrap();
    let sets = fathomsatellite_core::import_omm_json(omm, "test", now as i64).sets;
    let predictor = fathomsatellite_core::Predictor::new(sets[0].clone()).unwrap();
    let below = predictor
        .ground_track(now as f64, now as f64, 1.0)
        .unwrap()
        .remove(0)
        .ground
        .longitude_deg;

    let watch = |longitude: f64| {
        let (addr, rx) = fake_station();
        let mut child = Command::new(env!("CARGO_BIN_EXE_fathomsatellite"))
            .arg("watch")
            .arg(&file)
            .args(["0", &longitude.to_string(), "0", "--publish"])
            .arg(addr.to_string())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let got = rx.recv_timeout(Duration::from_secs(4));
        child.kill().unwrap();
        child.wait().unwrap();
        got
    };
    let far = if below > 0.0 {
        below - 180.0
    } else {
        below + 180.0
    };
    let (up, down) = thread::scope(|s| {
        let up = s.spawn(|| watch(below));
        let down = s.spawn(|| watch(far));
        (up.join().unwrap(), down.join().unwrap())
    });
    std::fs::remove_file(&file).unwrap();
    assert!(down.is_err(), "nothing is up there: {down:?}");
    let (peer, got) = up.unwrap();
    assert_eq!(peer, SuitePeer::FathomSatellite);
    assert_eq!(got.len(), 1);
    let sat = &got[0];
    assert_eq!(
        (sat.event_id.as_str(), sat.label.as_str()),
        ("now:99001", "TEST SAT (TS-1)")
    );
    assert!(sat.predicted && sat.path.is_empty() && sat.problem().is_none());
    assert!((sat.utc_ms.unwrap() / 1000 - now as i64).abs() < 30);
    assert!(sat.footprint_km.unwrap() > 8_000.0);
}

#[test]
fn a_rehearsed_watch_is_not_published() {
    let out = Command::new(env!("CARGO_BIN_EXE_fathomsatellite"))
        .args([
            "watch",
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/iss-2008.tle"),
            "41.5",
            "-73",
            "0",
            "--publish",
            "--test",
            "1222038000",
            "3",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("leave out --test"));
}
