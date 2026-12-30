// SPDX-License-Identifier: GPL-2.0-or-later

//! The operator writes a callsign on the panel, and the apps hear of it.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use fathom_ipc::{
    encode_frame, identity_of, ApiVersion, Decoder, StationIdentity, SuiteEvent, SuitePeer,
};
use fathom_stationd::{start, Config, Running};

fn station(file: &std::path::Path) -> Running {
    start(Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        panel: Some("127.0.0.1:0".parse().unwrap()),
        open_audio: false,
        identity: Some(file.into()),
        ..Config::default()
    })
    .unwrap()
}

struct App(TcpStream, Decoder);

fn app(addr: SocketAddr, minor: u16) -> App {
    let mut stream = TcpStream::connect(addr).unwrap();
    let hello = SuiteEvent::Hello {
        peer: SuitePeer::FathomLogger,
        version: "0.1.0".into(),
        client: format!("logger-{minor}"),
        api: Some(ApiVersion::new(1, minor)),
    };
    stream.write_all(&encode_frame(&hello).unwrap()).unwrap();
    let wait = Some(Duration::from_millis(20));
    stream.set_read_timeout(wait).unwrap();
    App(stream, Decoder::new())
}

impl App {
    /// The first identity told within `wait`.
    fn hears(&mut self, wait: Duration) -> Option<StationIdentity> {
        let until = Instant::now() + wait;
        let mut buffer = [0; 4096];
        while Instant::now() < until {
            let Ok(n) = self.0.read(&mut buffer) else {
                continue;
            };
            for event in self.1.push(&buffer[..n]).unwrap() {
                if let SuiteEvent::StationIdentity { identity } = event {
                    return Some(identity);
                }
            }
        }
        None
    }
}

fn ask(addr: SocketAddr, origin: &str, body: &str) -> String {
    let mut stream = TcpStream::connect(addr).unwrap();
    let length = body.len();
    write!(
        stream,
        "POST /identity HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{origin}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\n\r\n{body}"
    )
    .unwrap();
    let mut said = String::new();
    stream.read_to_string(&mut said).unwrap();
    said
}

#[test]
fn what_the_operator_writes_reaches_the_apps_of_every_station() {
    let dir = std::env::temp_dir().join(format!("fathom-identity-{}", std::process::id()));
    let file = dir.join("station.json");
    let (one, two) = (station(&file), station(&file));
    let page = one.panel_addr().unwrap();
    let own = page.to_string();
    let (short, long) = (Duration::from_millis(300), Duration::from_secs(5));
    let mut old = app(one.addr(), 27);
    let mut here = app(one.addr(), 28);
    let mut there = app(two.addr(), 28);
    assert_eq!(here.hears(short), None, "nothing is kept yet");
    assert_eq!(identity_of(one.addr(), SuitePeer::FathomCw).unwrap(), None);

    let mine = r#"{"keep":{"call":"n0call","grid":"FN31PR","height_m":120,"units":"imperial","theme":"night"}}"#;
    assert!(ask(page, "example.org", mine).starts_with("HTTP/1.1 403"));
    assert!(ask(page, &own, r#"{"keep":{"call":"nobody"}}"#).starts_with("HTTP/1.1 409"));
    let said = ask(page, &own, mine);
    assert!(said.starts_with("HTTP/1.1 200"), "{said}");
    let want = StationIdentity {
        call: "N0CALL".into(),
        grid: "FN31pr".into(),
        height_m: Some(120.0),
        units: "imperial".into(),
        theme: "night".into(),
    };
    assert_eq!(here.hears(long).as_ref(), Some(&want));
    // The other station looks at the file now and then.
    assert_eq!(there.hears(long).as_ref(), Some(&want));
    let asked = identity_of(two.addr(), SuitePeer::FathomCw).unwrap();
    assert_eq!(asked.as_ref(), Some(&want), "an app that only asks");
    assert_eq!(app(two.addr(), 28).hears(long).as_ref(), Some(&want));
    assert_eq!(old.hears(short), None, "an app of 1.27 knows no such event");
    assert!(ask(page, &own, r#"{"keep":null}"#).contains("N0CALL"));

    // The report for support has none of it.
    let mut stream = TcpStream::connect(page).unwrap();
    write!(stream, "GET /status.json HTTP/1.1\r\nHost: {page}\r\n\r\n").unwrap();
    let mut report = String::new();
    stream.read_to_string(&mut report).unwrap();
    assert!(report.starts_with("HTTP/1.1 200"), "{report}");
    assert!(!report.contains("N0CALL") && !report.contains("FN31"));

    assert!(ask(page, &own, r#"{"keep":{}}"#).starts_with("HTTP/1.1 200"));
    assert!(here.hears(long).unwrap().is_empty());
    assert!(!file.exists());
    drop((one, two));
    std::fs::remove_dir_all(&dir).unwrap();
}
