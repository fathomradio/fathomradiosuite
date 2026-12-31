// SPDX-License-Identifier: GPL-2.0-or-later

//! The panel shows the station to this computer's browser, and stops transmitting.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use fathom_client::{Identity, LeasePtt};
use fathom_ipc::{
    open, wsjtx, ConnectOptions, HealthItem, StationLink, StationReport, SuiteEvent, SuitePeer,
};
use fathom_rig::ptt::{FakePtt, Ptt};
use fathom_stationd::{start, start_with, Config, Running};

fn station() -> (Running, SocketAddr) {
    let running = start(Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        panel: Some("127.0.0.1:0".parse().unwrap()),
        ..Config::default()
    })
    .unwrap();
    let addr = running.panel_addr().unwrap();
    (running, addr)
}

fn send(addr: SocketAddr, request: &str) -> (String, String) {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    let (head, body) = reply.split_once("\r\n\r\n").unwrap();
    (head.to_string(), body.to_string())
}

fn get(addr: SocketAddr, path: &str) -> (String, String) {
    send(
        addr,
        &format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\n\r\n"),
    )
}

/// Ask until `ready` likes the body.
fn wait(addr: SocketAddr, path: &str, ready: impl Fn(&str) -> bool) -> String {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let (_, body) = get(addr, path);
        if ready(&body) {
            return body;
        }
        assert!(Instant::now() < until, "{body}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn the_page_and_the_report_are_served() {
    let (running, addr) = station();
    let (head, page) = get(addr, "/");
    assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
    assert!(head.contains("default-src 'none'") && head.contains("no-store"));
    // The page needs nothing from anywhere else.
    assert!(!page.contains("http://") && !page.contains("https://"));
    for file in ["/panel.js", "/panel.css"] {
        assert!(page.contains(&file[1..]));
        assert!(get(addr, file).0.starts_with("HTTP/1.1 200 OK"), "{file}");
    }
    assert!(get(addr, "/../Cargo.toml").0.starts_with("HTTP/1.1 404"));

    let link = open(&ConnectOptions {
        addr: running.addr(),
        peer: SuitePeer::FathomLogger,
        version: "0.1.0".into(),
        client: "shack-laptop".into(),
        timeout: Duration::from_secs(2),
    })
    .unwrap();
    assert!(matches!(link, StationLink::Live(_)));
    let status = wait(addr, "/status.json", |body| body.contains("shack-laptop"));
    let status: serde_json::Value = serde_json::from_str(&status).unwrap();
    assert!(status["age_ms"].as_u64().unwrap() < 5_000);
    let report: StationReport = serde_json::from_value(status["report"].clone()).unwrap();
    assert!(!report.armed && report.cat.stale);

    // The file for a support request leaves out the name the client chose.
    let (head, saved) = get(addr, "/report.json");
    assert!(head.contains("attachment"));
    assert!(
        saved.contains("logger") && !saved.contains("shack-laptop"),
        "{saved}"
    );
}

#[test]
fn the_setup_and_what_an_app_says_of_its_records_are_shown() {
    let running = start(Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        panel: Some("127.0.0.1:0".parse().unwrap()),
        setup: fathom_ipc::SetupReport {
            name: "Shack".into(),
            antenna: "Dipole".into(),
            amplifier: String::new(),
        },
        ..Config::default()
    })
    .unwrap();
    let addr = running.panel_addr().unwrap();
    let StationLink::Live(mut session) = open(&ConnectOptions {
        addr: running.addr(),
        peer: SuitePeer::FathomLogger,
        version: "0.1.0".into(),
        client: "shack-laptop".into(),
        timeout: Duration::from_secs(2),
    })
    .unwrap() else {
        panic!("no station");
    };
    let item = |kind: &str, problem: &str| HealthItem {
        kind: kind.into(),
        waiting: 3,
        problem: problem.into(),
        ..HealthItem::default()
    };
    let items = vec![item("uploads", ""), item("backup", "the disk is full")];
    session.send(&SuiteEvent::AppHealth { items }).unwrap();
    let status = wait(addr, "/status.json", |body| body.contains("disk is full"));
    let status: serde_json::Value = serde_json::from_str(&status).unwrap();
    let report: StationReport = serde_json::from_value(status["report"].clone()).unwrap();
    assert_eq!(report.setup.unwrap().antenna, "Dipole");
    assert_eq!(report.clients[0].health.len(), 2);
    // The support file has the counts and none of the words.
    let (_, saved) = get(addr, "/report.json");
    assert!(saved.contains("uploads"));
    assert!(
        !saved.contains("disk is full") && !saved.contains("Dipole"),
        "{saved}"
    );
    // A report with a bad item changes nothing, and an empty one clears it.
    let bad = vec![item("Two words", "")];
    session.send(&SuiteEvent::AppHealth { items: bad }).unwrap();
    session
        .send(&SuiteEvent::AppHealth { items: vec![] })
        .unwrap();
    wait(addr, "/status.json", |body| !body.contains("uploads"));
}

#[test]
fn another_name_or_a_change_is_refused() {
    let (_running, addr) = station();
    let port = addr.port();
    for request in [
        // A website whose name was pointed at this computer.
        format!("GET /status.json HTTP/1.1\r\nHost: panel.example:{port}\r\n\r\n"),
        "GET /status.json HTTP/1.1\r\n\r\n".to_string(),
        format!("GET /status.json HTTP/1.1\r\nHost: {addr}\r\nHost: panel.example\r\n\r\n"),
    ] {
        let (head, body) = send(addr, &request);
        assert!(head.starts_with("HTTP/1.1 421"), "{request}{head}");
        assert!(!body.contains("report"));
    }
    for method in ["POST", "PUT", "DELETE", "OPTIONS"] {
        let (head, _) = send(
            addr,
            &format!("{method} / HTTP/1.1\r\nHost: {addr}\r\n\r\n"),
        );
        assert!(head.starts_with("HTTP/1.1 405"), "{method}: {head}");
        assert!(!head.contains("Access-Control"));
    }
    let (head, body) = send(addr, &format!("HEAD / HTTP/1.1\r\nHost: {addr}\r\n\r\n"));
    assert!(head.starts_with("HTTP/1.1 200") && body.is_empty());
}

#[test]
fn stalled_visitors_neither_block_the_page_for_long_nor_stop_shutdown() {
    let (running, addr) = station();
    let _stalled: Vec<_> = (0..40)
        .map(|_| {
            let mut s = TcpStream::connect(addr).unwrap();
            let _ = s.write_all(b"GET / HT");
            s
        })
        .collect();
    let until = Instant::now() + Duration::from_secs(6);
    loop {
        let mut stream = TcpStream::connect(addr).unwrap();
        let _ = write!(stream, "GET / HTTP/1.1\r\nHost: {addr}\r\n\r\n");
        let mut reply = Vec::new();
        let _ = stream.read_to_end(&mut reply);
        if reply.starts_with(b"HTTP/1.1 200") {
            break;
        }
        assert!(Instant::now() < until, "the page never came back");
        std::thread::sleep(Duration::from_millis(100));
    }
    let stopping = Instant::now();
    drop(running);
    assert!(stopping.elapsed() < Duration::from_secs(3));
    assert!(TcpStream::connect(addr).is_err());
}

#[test]
fn spare_connections_of_open_pages_do_not_shut_others_out() {
    let (_running, addr) = station();
    // A browser opens connections ahead of need. This is three pages' worth.
    let _spare: Vec<_> = (0..18).map(|_| TcpStream::connect(addr).unwrap()).collect();
    assert!(get(addr, "/").0.starts_with("HTTP/1.1 200 OK"));
}

#[test]
fn the_panel_stays_on_this_computer_and_is_off_by_default() {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        ..Config::default()
    };
    assert!(start(config.clone()).unwrap().panel_addr().is_none());
    let public = Config {
        panel: Some("0.0.0.0:0".parse().unwrap()),
        ..config
    };
    assert!(start(public)
        .err()
        .unwrap()
        .to_string()
        .contains("loopback"));
}

#[test]
fn the_operator_stops_transmitting_and_nobody_keys_until_allowed() {
    let fake = FakePtt::new();
    let running = start_with(
        Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            panel: Some("127.0.0.1:0".parse().unwrap()),
            passive_rx: false,
            ..Config::default()
        },
        Some(Box::new(fake.clone())),
    )
    .unwrap();
    let addr = running.panel_addr().unwrap();
    let press = |what: &str, origin: &str| {
        let body = format!("{{\"do\":\"{what}\"}}");
        let (head, _) = send(
            addr,
            &format!("POST /transmit HTTP/1.1\r\nHost: {addr}\r\nOrigin: {origin}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()),
        );
        head.lines().next().unwrap_or_default().to_string()
    };
    let own = format!("http://{addr}");
    let who = |client: &str| Identity::new(SuitePeer::FathomModem, client, "0.1.0");
    let ask =
        |client: &str| LeasePtt::request(running.addr(), &who(client), Duration::from_secs(9));
    let keyed = |want: bool| {
        let until = Instant::now() + Duration::from_secs(2);
        while fake.is_keyed() != want {
            assert!(Instant::now() < until, "keyed is not {want}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let mut lease = ask("modem").unwrap();
    lease.set(true).unwrap();
    keyed(true);
    // Another website cannot press it.
    assert!(press("stop", "http://example.test").contains("403"));
    assert!(press("key", &own).contains("400"));
    assert!(fake.is_keyed());

    assert!(press("stop", &own).contains("204"));
    keyed(false);
    let status = wait(addr, "/status.json", |body| body.contains("tx_stopped"));
    assert!(status.contains("\"lease\":null"), "{status}");
    // The app that sent keeps trying, and so does another one.
    let error = lease.set(true).unwrap_err().to_string();
    assert!(error.contains("operator"), "{error}");
    let Err(error) = ask("other") else {
        panic!("a lease was granted")
    };
    assert!(error.to_string().contains("operator"), "{error}");
    assert!(!fake.is_keyed());

    // Allowing it keys nothing by itself.
    assert!(press("allow", &own).contains("204"));
    std::thread::sleep(Duration::from_millis(200));
    assert!(!fake.is_keyed());
    let mut lease = ask("modem").unwrap();
    lease.set(true).unwrap();
    keyed(true);
}

#[test]
fn the_page_lists_decoders_and_what_happened() {
    let running = start(Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        panel: Some("127.0.0.1:0".parse().unwrap()),
        wsjtx: Some("127.0.0.1:0".parse().unwrap()),
        ..Config::default()
    })
    .unwrap();
    let addr = running.panel_addr().unwrap();
    wait(addr, "/status.json", |body| body.contains("uptime_ms"));
    let program = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let tell = |message: wsjtx::WsjtxMessage| {
        let bytes = wsjtx::encode(&message);
        program
            .send_to(&bytes, running.wsjtx_addr().unwrap())
            .unwrap();
    };
    tell(wsjtx::WsjtxMessage::Status(wsjtx::Status::empty(
        "K1ABC shack",
        14_074_000,
        "FT8",
    )));
    let seen = wait(addr, "/status.json", |body| body.contains("decoder_found"));
    assert!(seen.contains("\"dial_hz\":14074000"), "{seen}");
    assert!(!seen.contains("decoded_ms"), "{seen}");
    let link = open(&ConnectOptions {
        addr: running.addr(),
        peer: SuitePeer::FathomCw,
        version: "0.1.0".into(),
        client: "shack-cw".into(),
        timeout: Duration::from_secs(2),
    });
    wait(addr, "/status.json", |body| body.contains("app_joined"));
    let Ok(StationLink::Live(mut session)) = link else {
        panic!("not connected")
    };
    let activity = fathom_ipc::ActivityNotice {
        event_id: "upload-1".into(),
        kind: "upload".into(),
        state: "failed".into(),
        text: "K1ABD was not taken".into(),
        utc_ms: 1,
        source: "fathomcw".into(),
        ..fathom_ipc::ActivityNotice::default()
    };
    session.send(&SuiteEvent::Activity { activity }).unwrap();
    let seen = wait(addr, "/status.json", |body| {
        body.contains("activity_failed")
    });
    assert!(seen.contains("K1ABD was not taken"), "{seen}");
    drop(session);
    let seen = wait(addr, "/status.json", |body| body.contains("app_left"));
    assert!(
        seen.find("app_left") < seen.find("app_joined"),
        "newest first: {seen}"
    );
    tell(wsjtx::WsjtxMessage::Close {
        id: "K1ABC shack".into(),
    });
    wait(addr, "/status.json", |body| body.contains("decoder_gone"));
    // A report for support has the kinds and no names.
    let (_, red) = get(addr, "/report.json");
    assert!(
        red.contains("decoder_gone") && !red.contains("K1AB"),
        "{red}"
    );
}

#[test]
fn the_page_lists_the_streams_with_a_name() {
    use fathom_stream::{name_stream, Payload, StreamOffer, StreamServer};
    let dir = std::env::temp_dir().join(format!("fathom-panel-streams-{}", std::process::id()));
    let station = start(Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        panel: Some("127.0.0.1:0".parse().unwrap()),
        open_audio: false,
        streams: Some(dir.clone()),
        ..Config::default()
    })
    .unwrap();
    let addr = station.panel_addr().unwrap();
    wait(addr, "/status.json", |body| body.contains("\"streams\":[]"));
    let offer = vec![StreamOffer::new(Payload::Audio, 48_000)];
    let server = StreamServer::bind("127.0.0.1:0".parse().unwrap(), offer).unwrap();
    let kept = name_stream(&dir, "Receiver one", "test", &server).unwrap();
    wait(addr, "/status.json", |body| {
        body.contains("\"name\":\"Receiver one\"") && body.contains("\"audio\":48000")
    });
    let (_, report) = get(addr, "/report.json");
    assert!(!report.contains("Receiver one"), "{report}");
    drop(kept);
    wait(addr, "/status.json", |body| body.contains("\"streams\":[]"));
    let _ = std::fs::remove_dir_all(dir);
}
