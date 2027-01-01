// SPDX-License-Identifier: GPL-2.0-or-later

//! The gateway: who gets in, what they can do, and that nothing from the
//! network keys the radio. The transmitter here is a fake that is allowed to
//! key, so a mistake would show.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use fathom_gateway::Options;
use fathom_ipc::{
    open, ConnectOptions, LogAdded, LogAnswer, LogAsk, LogLine, MessageKind, MessagePhase,
    MessageState, ReleaseReason, StationLink, SuiteEvent, SuitePeer, VoiceState,
};
use fathom_rig::ptt::FakePtt;
use fathom_rig::rigctld::fake::FakeRigctld;
use fathom_rig::rotctld::fake::FakeRotctld;
use fathom_rig::{Backend, RigOptions};
use fathom_stationd::extras::sockets;
use fathom_stationd::{start, start_with, Config, RotatorConfig, RotatorLink, Running};
use fathom_stream::{Block, Payload, StreamOffer, StreamServer};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned};
use serde_json::{json, Value};

struct Bench {
    station: Option<Running>,
    rig: FakeRigctld,
    ptt: FakePtt,
    lan: SocketAddr,
    controls: SocketAddr,
    dir: PathBuf,
}

impl Drop for Bench {
    fn drop(&mut self) {
        self.station = None;
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A port for the gateway, which needs a fixed one. It is below those that
/// systems hand out by themselves, so no other test gets it in between.
fn free() -> SocketAddr {
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let first = (std::process::id() % 500) as u16 * 20;
    (0..200)
        .map(|_| 20_000 + (first + NEXT.fetch_add(1, Ordering::Relaxed)) % 10_000)
        .map(|port| SocketAddr::from(([127, 0, 0, 1], port)))
        .find(|addr| TcpListener::bind(addr).is_ok())
        .unwrap()
}

fn bench(name: &str) -> Bench {
    bench_with(name, None)
}

fn bench_with(name: &str, receive: Option<SocketAddr>) -> Bench {
    bench_of(name, receive, |_| {})
}

fn bench_of(name: &str, receive: Option<SocketAddr>, more: impl FnOnce(&mut Config)) -> Bench {
    let dir = std::env::temp_dir().join(format!("fathom-gw-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (rig, ptt, lan) = (FakeRigctld::start(), FakePtt::new(), free());
    let mut config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        passive_rx: false,
        rig: RigOptions {
            passive_rx: false,
            backend: Backend::Rigctld { addr: rig.addr() },
        },
        gateway: Some(Options {
            listen: lan,
            controls: "127.0.0.1:0".parse().unwrap(),
            announce: false,
            receive,
            dir: dir.clone(),
        }),
        ..Config::default()
    };
    more(&mut config);
    let station = start_with(config, Some(Box::new(ptt.clone()))).unwrap();
    let gateway = station.gateway().unwrap().unwrap();
    assert_eq!(gateway.listening(), Ok(lan));
    let controls = gateway.controls_addr().unwrap();
    Bench {
        station: Some(station),
        rig,
        ptt,
        lan,
        controls,
        dir,
    }
}

/// Accepts any certificate, as a person who does not compare would.
#[derive(Debug)]
struct Anyone;

impl ServerCertVerifier for Anyone {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ECDSA_NISTP256_SHA256]
    }
}

type Tls = StreamOwned<ClientConnection, TcpStream>;

fn tls(addr: SocketAddr, version: &'static rustls::SupportedProtocolVersion) -> io::Result<Tls> {
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[version])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Anyone))
        .with_no_client_auth();
    let mut sock = TcpStream::connect(addr)?;
    sock.set_read_timeout(Some(Duration::from_secs(8)))?;
    let mut conn = ClientConnection::new(Arc::new(config), ServerName::from(addr.ip()))
        .map_err(io::Error::other)?;
    while conn.is_handshaking() {
        conn.complete_io(&mut sock)?;
    }
    Ok(StreamOwned::new(conn, sock))
}

#[derive(Debug)]
struct Answer {
    status: u16,
    head: String,
    body: String,
    bytes: Vec<u8>,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }

    /// `name=value` of the cookie that was set.
    fn cookie(&self) -> String {
        let line = self.head.lines().find(|l| l.starts_with("Set-Cookie: "));
        let line = line.expect("no cookie").trim_start_matches("Set-Cookie: ");
        line.split(';').next().unwrap().to_string()
    }
}

/// One answer, leaving the connection open.
fn answer(stream: &mut impl Read) -> io::Result<Answer> {
    let mut got = Vec::new();
    let mut byte = [0; 1];
    while !got.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        got.push(byte[0]);
    }
    let head = String::from_utf8(got).unwrap();
    let length = head
        .lines()
        .find_map(|l| l.strip_prefix("Content-Length: "))
        .unwrap()
        .parse()
        .unwrap();
    let mut body = vec![0; length];
    stream.read_exact(&mut body)?;
    Ok(Answer {
        status: head[9..12].parse().unwrap(),
        head,
        body: String::from_utf8_lossy(&body).into_owned(),
        bytes: body,
    })
}

fn request(
    scheme: &str,
    addr: SocketAddr,
    path: &str,
    cookie: &str,
    body: Option<&Value>,
) -> String {
    let cookie = if cookie.is_empty() {
        String::new()
    } else {
        format!("Cookie: {cookie}\r\n")
    };
    match body {
        None => format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\n{cookie}\r\n"),
        Some(body) => {
            let body = body.to_string();
            format!(
                "POST {path} HTTP/1.1\r\nHost: {addr}\r\n{cookie}Origin: {scheme}://{addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
        }
    }
}

impl Bench {
    fn lan_raw(&self, text: &str) -> io::Result<Answer> {
        let mut stream = tls(self.lan, &rustls::version::TLS13)?;
        stream.write_all(text.as_bytes())?;
        answer(&mut stream)
    }

    fn lan(&self, path: &str, cookie: &str, body: Option<Value>) -> Answer {
        self.lan_raw(&request("https", self.lan, path, cookie, body.as_ref()))
            .unwrap()
    }

    fn controls_raw(&self, text: &str) -> Answer {
        let mut stream = TcpStream::connect(self.controls).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream.write_all(text.as_bytes()).unwrap();
        answer(&mut stream).unwrap()
    }

    fn controls(&self, path: &str, cookie: &str, body: Option<Value>) -> Answer {
        self.controls_raw(&request("http", self.controls, path, cookie, body.as_ref()))
    }

    /// Open the operator's page with the newest link.
    fn operator(&self) -> String {
        let link = fathom_gateway::controls_link(&self.dir).unwrap();
        let key = link.split("#key=").nth(1).unwrap();
        let opened = self.controls("/open", "", Some(json!({ "key": key })));
        assert_eq!(opened.status, 200, "{opened:?}");
        opened.cookie()
    }

    fn state(&self, operator: &str) -> Value {
        self.controls("/state.json", operator, None).json()
    }

    /// A device that typed the code and was accepted: its cookie and id.
    fn device(&self, operator: &str) -> (String, String) {
        self.controls("/code", operator, Some(json!({ "on": true })));
        let code = self.state(operator)["code"]["text"].clone();
        let joined = self.lan("/join", "", Some(json!({ "code": code, "name": "Phone" })));
        assert_eq!(joined.status, 200, "{joined:?}");
        let id = self.state(operator)["waiting"][0]["id"].clone();
        let yes = self.controls("/decide", operator, Some(json!({ "id": id, "yes": true })));
        assert_eq!(yes.status, 200);
        (joined.cookie(), id.as_str().unwrap().to_string())
    }

    fn status(&self, cookie: &str) -> Value {
        self.lan("/status.json", cookie, None).json()
    }

    /// Ask to tune now, with a fresh stamp.
    fn tune(&self, cookie: &str, hz: u64) -> Answer {
        let stamp = self.status(cookie)["stamp"].clone();
        self.lan("/tune", cookie, Some(json!({ "hz": hz, "stamp": stamp })))
    }

    /// Reading the transmit power, `l RFPOWER_METER_WATTS`, sets nothing.
    fn dial_was_set(&self) -> bool {
        let commands = &self.rig.state().commands;
        commands
            .iter()
            .any(|c| c.starts_with('F') || c.contains("set_freq"))
    }

    /// The network never keyed, and never asked the radio whether it was.
    fn never_keyed(&self) {
        assert!(!self.ptt.log().iter().any(|(on, _)| *on));
        assert!(!self.station.as_ref().unwrap().is_keyed());
        let state = self.rig.state();
        assert!(
            !state.commands.iter().any(|c| c.starts_with(['T', 't'])),
            "{:?}",
            state.commands
        );
    }
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < end, "{what}");
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_device_joins_is_accepted_and_tunes_when_allowed() {
    let bench = bench("joins");
    let operator = bench.operator();
    assert_eq!(bench.status("")["state"], "out");

    bench.controls("/code", &operator, Some(json!({ "on": true })));
    let state = bench.state(&operator);
    assert_eq!(state["on"], true);
    let qr = bench.controls("/qr.svg", &operator, None);
    assert!(qr.status == 200 && qr.body.contains("<svg"));
    let code = &state["code"]["text"];
    let body = json!({ "code": code, "name": "Phone <b>" });
    let joined = bench.lan("/join", "", Some(body.clone()));
    let flags = "Path=/; Secure; HttpOnly; SameSite=Strict";
    assert!(joined.head.contains(flags), "{}", joined.head);
    let phone = joined.cookie();
    assert_eq!(bench.lan("/join", "", Some(body)).status, 403, "used twice");

    // The right code alone shows nothing.
    let waiting = bench.status(&phone);
    assert_eq!(waiting["state"], "waiting");
    assert_eq!(waiting["station"], Value::Null);
    let asked = bench.state(&operator)["waiting"][0].clone();
    assert_eq!(asked["name"], "Phone <b>");
    let id = asked["id"].clone();
    bench.controls("/decide", &operator, Some(json!({ "id": id, "yes": true })));
    wait("the dial", || {
        bench.status(&phone)["station"]["dial_hz"].as_u64() > Some(0)
    });
    let status = bench.status(&phone);
    assert_eq!(
        (&status["state"], &status["may_tune"]),
        (&json!("in"), &json!(false))
    );
    assert_eq!(status["station"]["callsign"], Value::Null);
    let call = json!({ "callsign": "n0call" });
    bench.controls("/callsign", &operator, Some(call));
    assert_eq!(bench.status(&phone)["station"]["callsign"], "N0CALL");

    // Not granted, then granted but not turned on.
    let on = || {
        bench
            .lan("/tuning", &phone, Some(json!({ "on": true })))
            .status
    };
    assert_eq!(on(), 403);
    assert_eq!(bench.tune(&phone, 7_030_000).status, 403);
    bench.controls(
        "/grant",
        &operator,
        Some(json!({ "id": id, "may": "tune", "yes": true })),
    );
    assert_eq!(bench.tune(&phone, 7_030_000).status, 403);
    thread::sleep(Duration::from_millis(300));
    assert!(!bench.dial_was_set());
    assert_eq!(on(), 200);
    assert_eq!(bench.tune(&phone, 7_030_000).status, 200);
    wait("tuned", || {
        bench.status(&phone)["station"]["dial_hz"] == 7_030_000
    });

    // Held up on the way for more than two seconds, or from the future.
    let old = bench.status(&phone)["stamp"].as_u64().unwrap();
    thread::sleep(Duration::from_millis(1100));
    bench.status(&phone);
    thread::sleep(Duration::from_millis(1100));
    let late = |stamp: u64| {
        let body = json!({ "hz": 14_030_000, "stamp": stamp });
        bench.lan("/tune", &phone, Some(body)).status
    };
    assert_eq!(late(old), 409);
    assert_eq!(late(old + 1_000_000), 409);
    bench.never_keyed();
}

#[test]
fn a_removed_device_is_cut_off() {
    let bench = bench("removed");
    let operator = bench.operator();
    let (phone, id) = bench.device(&operator);
    let mut held = tls(bench.lan, &rustls::version::TLS13).unwrap();
    let ask = request("https", bench.lan, "/status.json", &phone, None);
    held.write_all(ask.as_bytes()).unwrap();
    assert_eq!(answer(&mut held).unwrap().json()["state"], "in");

    let removed = bench.controls("/remove", &operator, Some(json!({ "id": id })));
    assert_eq!(removed.status, 200);
    let start = Instant::now();
    let mut rest = Vec::new();
    let _ = held.read_to_end(&mut rest);
    assert!(rest.is_empty() && start.elapsed() < Duration::from_secs(1));
    assert_eq!(bench.status(&phone)["state"], "out");
}

#[test]
fn a_shared_password_never_tunes() {
    let bench = bench("password");
    let operator = bench.operator();
    let set = |text: Value| {
        let body = json!({ "password": text });
        bench.controls("/password", &operator, Some(body)).status
    };
    let try_it = |text: &str| bench.lan("/password", "", Some(json!({ "password": text })));
    assert_ne!(try_it("correct horse battery").status, 200, "off at first");
    assert_eq!(set(json!("short")), 400);
    assert_eq!(set(json!("correct horse battery")), 200);
    assert_eq!(try_it("wrong horse battery").status, 403);
    let guest = try_it("correct horse battery").cookie();
    assert_eq!(bench.status(&guest)["state"], "in");
    assert_eq!(bench.status(&guest)["may_tune"], false);
    for (path, body) in [
        ("/tuning", json!({ "on": true })),
        ("/tune", json!({ "hz": 7_030_000, "stamp": 0 })),
    ] {
        assert_eq!(bench.lan(path, &guest, Some(body)).status, 403, "{path}");
    }
    // Changing it ends the session.
    assert_eq!(set(json!("another good password")), 200);
    assert_eq!(bench.status(&guest)["state"], "out");
    let guest = try_it("another good password").cookie();
    assert_eq!(set(Value::Null), 200);
    assert_eq!(bench.status(&guest)["state"], "out");

    // One address runs out of tries, even with the right one.
    assert_eq!(set(json!("another good password")), 200);
    for _ in 0..5 {
        assert_eq!(try_it("wrong horse battery").status, 403);
    }
    assert_eq!(try_it("another good password").status, 429);
    assert!(!bench.dial_was_set());
    bench.never_keyed();
}

#[test]
fn only_the_operators_browser_opens_the_controls() {
    let bench = bench("controls");
    let link = fathom_gateway::controls_link(&bench.dir).unwrap();
    let key = link.split("#key=").nth(1).unwrap();
    let post =
        |path: &str, cookie: &str, body: Value| bench.controls(path, cookie, Some(body)).status;
    for path in ["/state.json", "/qr.svg"] {
        assert_eq!(bench.controls(path, "", None).status, 403, "{path}");
    }
    for path in [
        "/code",
        "/decide",
        "/grant",
        "/remove",
        "/grant",
        "/operator",
        "/operator/may",
        "/operator/remove",
        "/give",
        "/password",
        "/listen",
        "/callsign",
    ] {
        assert_eq!(post(path, "", json!({})), 403, "{path}");
        assert_eq!(post(path, "fathom-controls=0", json!({})), 403, "{path}");
    }
    assert_eq!(post("/open", "", json!({ "key": "" })), 403);
    let operator = bench.operator();
    assert_eq!(post("/open", "", json!({ "key": key })), 403, "used twice");
    assert_ne!(fathom_gateway::controls_link(&bench.dir).unwrap(), link);
    assert_eq!(bench.controls("/state.json", &operator, None).status, 200);

    // Another website, or its name pointed at this computer.
    let good = request(
        "http",
        bench.controls,
        "/code",
        &operator,
        Some(&json!({ "on": true })),
    );
    let own = format!("Origin: http://{}", bench.controls);
    let host = format!("Host: {}", bench.controls);
    for (from, to, status) in [
        (own.as_str(), "Origin: https://site.example", 403),
        (own.as_str(), "X-Origin: none", 403),
        ("application/json", "text/plain", 403),
        (host.as_str(), "Host: site.example", 421),
    ] {
        let bad = good.replace(from, to);
        assert_eq!(bench.controls_raw(&bad).status, status, "{to}");
    }
    assert_eq!(bench.state(&operator)["code"], Value::Null);
    // The controls do not exist on the network side.
    for path in ["/state.json", "/qr.svg", "/controls.js"] {
        assert_eq!(bench.lan(path, &operator, None).status, 404, "{path}");
    }
}

#[test]
fn what_is_not_on_the_list_is_refused() {
    let bench = bench("list");
    let operator = bench.operator();
    let (phone, id) = bench.device(&operator);
    let grant = json!({ "id": id, "may": "tune", "yes": true });
    bench.controls("/grant", &operator, Some(grant));
    bench.lan("/tuning", &phone, Some(json!({ "on": true })));
    // Every message a client of the station could send, by name.
    for name in [
        "ptt_request",
        "ptt_key",
        "ptt_unkey",
        "ptt_release",
        "set_split",
        "set_dial",
        "qsy",
        "hello",
        "bye",
        "claim",
        "message_request",
        "message_stop",
        "message_state",
        "message_change",
        "voice_sound",
        "log_request",
        "log_answer",
        "contest_state",
        "band_markers",
        "point_request",
        "draft_request",
        "lookup_request",
        "decoder_setup",
        "diagnostics_request",
        "spot",
        "qso",
        "map_observation",
        "code",
        "decide",
        "grant",
        "remove",
        "callsign",
        "listen",
        "listener",
        "audio/new",
        "lines/new",
    ] {
        let path = format!("/{name}");
        let post = bench.lan(&path, &phone, Some(json!({ "on": true, "type": name })));
        assert_eq!(post.status, 404, "{name}");
        assert_eq!(bench.lan(&path, &phone, None).status, 404, "{name}");
    }
    // More fields do nothing, and a mode cannot carry a command.
    let stamp = bench.status(&phone)["stamp"].clone();
    for (body, status) in [
        (
            json!({ "hz": 7_030_000, "stamp": stamp, "mode": "CW\nT 1" }),
            400,
        ),
        (json!({ "hz": -1, "stamp": stamp }), 400),
        (json!({ "hz": 0, "stamp": stamp }), 400),
        (json!([]), 400),
        (
            json!({ "hz": 7_030_000, "stamp": stamp, "ptt": true, "split": true }),
            200,
        ),
    ] {
        assert_eq!(
            bench.lan("/tune", &phone, Some(body.clone())).status,
            status,
            "{body}"
        );
    }
    let good = request(
        "https",
        bench.lan,
        "/tuning",
        &phone,
        Some(&json!({ "on": true })),
    );
    let host = format!("Host: {}", bench.lan);
    let origin = format!("Origin: https://{}", bench.lan);
    for (from, to, status) in [
        (host.as_str(), "Host: station.example", 421),
        (origin.as_str(), "Origin: https://station.example", 403),
        (origin.as_str(), "Origin: null", 403),
        ("POST", "PUT", 405),
    ] {
        let answer = bench.lan_raw(&good.replace(from, to)).unwrap();
        assert_eq!(answer.status, status, "{to}");
    }
    bench.never_keyed();
}

#[test]
fn only_a_device_that_may_listen_hears_the_receiver() {
    let offers = vec![
        StreamOffer::new(Payload::Audio, 8_000),
        StreamOffer::new(Payload::Iq, 48_000),
    ];
    let source = StreamServer::bind("127.0.0.1:0".parse().unwrap(), offers).unwrap();
    let bench = bench_with("listens", Some(source.local_addr()));
    let operator = bench.operator();
    let (phone, id) = bench.device(&operator);
    let guess = json!({ "password": "correct horse battery" });
    bench.controls("/password", &operator, Some(guess.clone()));
    let visitor = bench.lan("/password", "", Some(guess)).cookie();
    assert_eq!(bench.status(&visitor)["state"], "in");
    let get = |cookie: &str, path: &str| bench.lan(path, cookie, None);
    let allow = |yes: bool| {
        let body = json!({ "id": id, "may": "listen", "yes": yes });
        assert_eq!(bench.controls("/grant", &operator, Some(body)).status, 200);
    };
    // A page from the network cannot allow it.
    let own = json!({ "id": id, "yes": true });
    assert_eq!(bench.lan("/grant", &phone, Some(own)).status, 404);
    for cookie in ["", &visitor, &phone] {
        assert_eq!(bench.status(cookie)["may_listen"], false);
        for path in ["/audio/new", "/lines/new"] {
            assert_eq!(get(cookie, path).status, 403, "{path}");
        }
    }
    assert!(source.clients().is_empty(), "nobody may listen yet");

    allow(true);
    assert_eq!(bench.status(&phone)["may_listen"], true);
    assert_eq!(bench.state(&operator)["devices"][0]["listen"], true);
    let mut sent = 0;
    let (mut audio, mut lines) = (Vec::new(), Vec::new());
    wait("audio and lines", || {
        for (payload, values) in [(Payload::Audio, 800), (Payload::Iq, 9_600)] {
            if source.wanted(payload) {
                let block = Block {
                    epoch: 1,
                    start_sample: sent,
                    center_hz: Some(7_030_000.0),
                    utc_ns: None,
                    gain_db: None,
                    clipped: 0,
                    discontinuity: false,
                    payload,
                    values: vec![0.25; values],
                };
                source.publish(block).unwrap();
                sent += 1;
            }
        }
        audio = get(&phone, "/audio/new").bytes;
        lines = get(&phone, "/lines/new").bytes;
        audio.len() > 1_000 && lines.len() > 32 && lines[24] == 0
    });
    // A quarter of full scale, once the filter has filled.
    let last = i16::from_le_bytes([audio[audio.len() - 2], audio[audio.len() - 1]]);
    assert!((8_000..8_400).contains(&last), "{last}");
    let low = f64::from_le_bytes(lines[8..16].try_into().unwrap());
    assert!((low - 7_006_000.0).abs() < 1.0, "{low}");
    assert_eq!((lines.len() - 32) % 1_024, 0);
    assert_eq!(bench.state(&operator)["devices"][0]["listening"], true);
    for path in ["/audio/-1", "/audio/", "/audio/x", "/files/1", "/audio/1/2"] {
        assert_eq!(get(&phone, path).status, 404, "{path}");
    }
    assert_eq!(get(&visitor, "/audio/new").status, 403);

    allow(false);
    assert_eq!(get(&phone, "/audio/new").status, 403);
    assert_eq!(bench.status(&phone)["may_listen"], false);
    bench.never_keyed();
}

#[test]
fn nobody_tunes_a_transmitting_radio_from_the_network() {
    let bench = bench("transmitting");
    let operator = bench.operator();
    let (phone, id) = bench.device(&operator);
    bench.controls(
        "/grant",
        &operator,
        Some(json!({ "id": id, "may": "tune", "yes": true })),
    );
    let options = ConnectOptions {
        addr: bench.station.as_ref().unwrap().addr(),
        peer: SuitePeer::FathomCw,
        version: "0.1.0".into(),
        client: "shack-laptop".into(),
        timeout: Duration::from_secs(2),
    };
    let StationLink::Live(mut cw) = open(&options).unwrap() else {
        panic!("no station");
    };
    let client = "shack-laptop".to_string();
    cw.send(&SuiteEvent::PttRequest {
        client: client.clone(),
        hold_ms: 5_000,
    })
    .unwrap();
    let mut lease = None;
    wait("a lease", || {
        if let Ok(Some(SuiteEvent::PttGrant { lease: id, .. })) =
            cw.recv_timeout(Duration::from_millis(50))
        {
            lease = Some(id);
        }
        lease.is_some()
    });
    cw.send(&SuiteEvent::PttKey {
        client,
        lease: lease.unwrap(),
    })
    .unwrap();
    wait("transmitting", || {
        bench.status(&phone)["station"]["transmitting"] == true
    });
    let seen = bench.lan("/status.json", &phone, None).body;
    assert!(
        seen.contains("FathomCW") && !seen.contains("shack-laptop"),
        "{seen}"
    );
    bench.lan("/tuning", &phone, Some(json!({ "on": true })));
    let refused = bench.tune(&phone, 7_030_000);
    assert_eq!(refused.status, 409);
    assert!(refused.body.contains("transmitting"), "{}", refused.body);
    thread::sleep(Duration::from_millis(300));
    assert!(!bench.dial_was_set(), "{:?}", bench.rig.state().commands);

    // Someone who only watches cannot stop it. The phone can, without any
    // permission of its own, and the app is told why.
    let set = json!({ "password": "correct horse battery" });
    bench.controls("/password", &operator, Some(set.clone()));
    let guest = bench.lan("/password", "", Some(set)).cookie();
    assert_eq!(bench.status(&guest)["may_stop"], false);
    assert_eq!(bench.lan("/stop", &guest, Some(json!({}))).status, 403);
    assert_eq!(bench.lan("/stop", "", Some(json!({}))).status, 403);
    assert!(bench.station.as_ref().unwrap().is_keyed());
    bench.controls(
        "/grant",
        &operator,
        Some(json!({ "id": id, "may": "tune", "yes": false })),
    );
    assert_eq!(bench.status(&phone)["may_stop"], true);
    assert_eq!(bench.lan("/stop", &phone, Some(json!({}))).status, 200);
    wait("unkeyed", || !bench.station.as_ref().unwrap().is_keyed());
    let (mut ended, mut who) = (false, String::new());
    wait("the app is told", || {
        match cw.recv_timeout(Duration::from_millis(50)) {
            Ok(Some(SuiteEvent::PttReleased { reason, .. })) => {
                ended = reason == ReleaseReason::Shutdown;
            }
            Ok(Some(SuiteEvent::StationStop { by, .. })) => who = by,
            _ => {}
        }
        ended && !who.is_empty()
    });
    assert_eq!(who, "Phone");
    wait("the page says so", || {
        let station = &bench.status(&phone)["station"];
        station["stopped"] == true && station["transmitting"] == false
    });

    // It stays so: no app gets the transmitter, and no message brings it back.
    cw.send(&SuiteEvent::PttRequest {
        client: "shack-laptop".into(),
        hold_ms: 5_000,
    })
    .unwrap();
    let mut denied = false;
    wait("refused", || {
        denied |= matches!(
            cw.recv_timeout(Duration::from_millis(50)),
            Ok(Some(SuiteEvent::PttDeny { .. }))
        );
        denied
    });
    assert!(!bench.station.as_ref().unwrap().is_keyed());
    let log = bench.state(&operator)["log"].to_string();
    assert!(log.contains("stopped the station"), "{log}");
}

#[test]
fn a_device_sets_the_filter_only_where_the_radio_tells_it() {
    let bench = bench("filter");
    let operator = bench.operator();
    let (phone, id) = bench.device(&operator);
    bench.controls(
        "/grant",
        &operator,
        Some(json!({ "id": id, "may": "tune", "yes": true })),
    );
    wait("the filter", || {
        bench.status(&phone)["station"]["filter_hz"].as_u64() > Some(0)
    });
    bench.lan("/tuning", &phone, Some(json!({ "on": true })));
    let set = |width: Value| {
        let stamp = bench.status(&phone)["stamp"].clone();
        let body = json!({ "hz": 7_030_000, "filter_hz": width, "stamp": stamp });
        bench.lan("/tune", &phone, Some(body)).status
    };
    assert_eq!((set(json!(10)), set(json!(-1))), (400, 400));
    let mode = bench.status(&phone)["station"]["mode"].clone();
    assert_eq!(set(json!(1800)), 200);
    wait("narrower", || {
        bench.status(&phone)["station"]["filter_hz"] == 1800
    });
    assert_eq!(bench.status(&phone)["station"]["mode"], mode);
    bench.never_keyed();
}

#[test]
fn a_device_turns_and_chooses_the_antenna_only_when_both_may() {
    let rotator = FakeRotctld::start();
    let addr = rotator.addr();
    let bench = bench_of("aerial", None, |config| {
        config.rotator = Some(RotatorConfig {
            link: RotatorLink::Rotctld(addr),
            limits: fathom_ipc::RotatorLimits::default(),
        });
        config.antennas = sockets("1=Vertical,2=Beam").unwrap();
    });
    bench.rig.state().antenna = Some(1);
    let operator = bench.operator();
    let (phone, id) = bench.device(&operator);
    let ask = |body: Value| {
        let mut body = body;
        body["stamp"] = bench.status(&phone)["stamp"].clone();
        bench.lan("/aerial", &phone, Some(body))
    };
    let turn = |azimuth: f64| ask(json!({ "do": "turn", "azimuth": azimuth }));
    assert_eq!(bench.status(&phone)["aerial"], Value::Null);
    assert_eq!(turn(90.0).status, 403);
    let may = |path: &str, id: &Value| {
        let body = json!({ "id": id, "may": "aerial", "yes": true });
        assert_eq!(bench.controls(path, &operator, Some(body)).status, 200);
    };
    may("/grant", &json!(id));

    // The device belongs to somebody who may not.
    let name = json!({ "name": "Kim" });
    bench.controls("/operator", &operator, Some(name.clone()));
    assert_eq!(
        bench.controls("/operator", &operator, Some(name)).status,
        400
    );
    let kim = bench.state(&operator)["operators"][0]["id"].clone();
    let give = json!({ "id": id, "operator": kim });
    assert_eq!(bench.controls("/give", &operator, Some(give)).status, 200);
    assert_eq!(turn(90.0).status, 403);
    assert_eq!(bench.status(&phone)["operator"], "Kim");
    may("/operator/may", &kim);

    wait("both are read", || {
        let aerial = &bench.status(&phone)["aerial"];
        aerial["azimuth"].is_number() && aerial["antennas"] == json!(["Vertical", "Beam"])
    });
    assert_eq!((turn(-1.0).status, turn(360.0).status), (400, 400));
    let old = json!({ "do": "turn", "azimuth": 90, "stamp": 0 });
    thread::sleep(Duration::from_millis(2100));
    assert_eq!(bench.lan("/aerial", &phone, Some(old)).status, 409);
    assert!(!rotator.state().commands.iter().any(|c| c.starts_with('P')));

    rotator.state().stuck = true;
    assert_eq!(turn(90.0).status, 200);
    let last = |start: &str| {
        let state = rotator.state();
        state.commands.iter().any(|c| c.starts_with(start))
    };
    wait("it turns", || last("P 90"));
    wait("the page says so", || {
        bench.status(&phone)["aerial"]["turning"] == true
    });
    assert_eq!(turn(180.0).status, 409, "one at a time");
    assert_eq!(ask(json!({ "do": "stop" })).status, 200);
    wait("it stands", || last("S"));

    assert_eq!(ask(json!({ "do": "choose", "name": "Dish" })).status, 409);
    assert_eq!(ask(json!({ "do": "choose", "name": "Beam" })).status, 200);
    wait("the beam", || {
        bench.status(&phone)["aerial"]["antenna"] == "Beam"
    });
    assert!(!bench.ptt.log().iter().any(|(on, _)| *on));

    // The guest with the password sees none of it.
    let set = json!({ "password": "correct horse battery" });
    bench.controls("/password", &operator, Some(set.clone()));
    let guest = bench.lan("/password", "", Some(set)).cookie();
    assert_eq!(bench.status(&guest)["aerial"], Value::Null);
    let body = json!({ "do": "stop" });
    assert_eq!(bench.lan("/aerial", &guest, Some(body)).status, 403);
}

#[test]
fn a_device_sends_only_while_allowed_armed_and_heard() {
    let bench = bench("sends");
    let operator = bench.operator();
    let (phone, id) = bench.device(&operator);
    let app = |name: &str| {
        let options = ConnectOptions {
            addr: bench.station.as_ref().unwrap().addr(),
            peer: SuitePeer::FathomCw,
            version: "0.1.0".into(),
            client: name.into(),
            timeout: Duration::from_secs(2),
        };
        match open(&options).unwrap() {
            StationLink::Live(session) => session,
            StationLink::Standalone { reason } => panic!("{reason}"),
        }
    };
    let mut cw = app("sender");
    let send = |kind: &str, text: &str| {
        let stamp = bench.status(&phone)["stamp"].clone();
        let body = json!({ "kind": kind, "text": text, "stamp": stamp });
        bench.lan("/send", &phone, Some(body)).status
    };
    let arm = |on: bool| {
        let body = json!({ "on": on });
        bench.lan("/sending", &phone, Some(body)).status
    };
    wait("the station answers", || {
        bench.status(&phone)["station"]["radio"] == true
    });
    assert_eq!((arm(true), send("cw", "TEST")), (403, 403));
    let may = json!({ "id": id, "may": "send", "yes": true });
    bench.controls("/grant", &operator, Some(may));
    assert_eq!(send("cw", "TEST"), 403, "not armed");
    assert_eq!(arm(true), 200);
    assert_eq!((send("cw", "#"), send("cw", " ")), (409, 409));

    // The app takes it, says so, and is told to stop when the device is gone.
    let asked = |cw: &mut fathom_ipc::Session| {
        let mut got = None;
        wait("a request", || {
            if let Ok(Some(SuiteEvent::MessageRequest { request })) =
                cw.recv_timeout(Duration::from_millis(20))
            {
                got = Some(request);
            }
            got.is_some()
        });
        got.unwrap()
    };
    let tell = |cw: &mut fathom_ipc::Session, id: &str, phase: MessagePhase| {
        let state = MessageState {
            request_id: id.into(),
            phase,
            ..MessageState::default()
        };
        cw.send(&SuiteEvent::MessageState { state }).unwrap();
    };
    let phase = |want: &str| {
        wait(want, || bench.status(&phone)["message"]["phase"] == want);
    };
    assert_eq!(send("cw", "TEST DE N0CALL"), 200);
    let request = asked(&mut cw);
    assert_eq!(
        (request.text.as_str(), request.label.as_str()),
        ("TEST DE N0CALL", "Phone")
    );
    tell(&mut cw, &request.request_id, MessagePhase::Sending);
    phase("sending");
    assert_eq!(send("cw", "AGAIN"), 409, "one at a time");
    let mut stopped = String::new();
    wait("a stop", || {
        if let Ok(Some(SuiteEvent::MessageStop { stop })) =
            cw.recv_timeout(Duration::from_millis(20))
        {
            stopped = stop.request_id;
        }
        !stopped.is_empty()
    });
    assert_eq!(stopped, request.request_id);
    let status = bench.status(&phone);
    assert_eq!(status["message"]["phase"], "stopped");
    assert_eq!(status["sending"], false, "armed again by hand only");
    assert_eq!(send("cw", "TEST"), 403);

    // By the button on the page. A word that comes too late changes nothing.
    assert_eq!((arm(true), send("digital", "test")), (200, 200));
    let request = asked(&mut cw);
    assert_eq!(request.kind, MessageKind::Digital);
    tell(&mut cw, &request.request_id, MessagePhase::Sending);
    phase("sending");
    assert_eq!(bench.lan("/hush", &phone, Some(json!({}))).status, 200);
    phase("stopped");
    tell(&mut cw, &request.request_id, MessagePhase::Sent);
    assert_eq!((arm(true), send("cw", "OK")), (200, 200));
    let request = asked(&mut cw);
    tell(&mut cw, &request.request_id, MessagePhase::Sent);
    phase("sent");

    // Nobody takes it: it is called back, so it cannot go out later.
    assert_eq!(send("voice", "cq"), 200);
    let request = asked(&mut cw);
    let end = Instant::now() + Duration::from_secs(8);
    let mut back = false;
    while !back && Instant::now() < end {
        bench.status(&phone);
        back = matches!(
            cw.recv_timeout(Duration::from_millis(200)),
            Ok(Some(SuiteEvent::MessageStop { stop })) if stop.request_id == request.request_id
        );
    }
    assert!(back);
    assert_eq!(bench.status(&phone)["message"]["phase"], "refused");
    // The gateway asked and never keyed by itself.
    bench.never_keyed();

    // Someone with the password can neither arm nor send, nor read along.
    let set = json!({ "password": "correct horse battery" });
    bench.controls("/password", &operator, Some(set.clone()));
    let guest = bench.lan("/password", "", Some(set)).cookie();
    for (path, body) in [
        ("/sending", json!({ "on": true })),
        ("/send", json!({ "kind": "cw", "text": "A", "stamp": 0 })),
        ("/hush", json!({})),
    ] {
        assert_eq!(bench.lan(path, &guest, Some(body)).status, 403, "{path}");
    }
    assert_eq!(bench.status(&guest)["may_send"], false);
}

#[test]
fn slow_broken_and_old_connections_are_dropped() {
    let bench = bench("broken");
    let start = Instant::now();
    let versions = [&rustls::version::TLS13, &rustls::version::TLS12];
    assert!(tls(bench.lan, versions[0]).is_ok());
    assert!(tls(bench.lan, versions[1]).is_err(), "TLS 1.2");

    // Side by side: no TLS at all, a client that says nothing, one that stops
    // half way, and one that is far too long.
    thread::scope(|scope| {
        let lan = bench.lan;
        let plain = move |text: &'static [u8]| {
            let mut stream = TcpStream::connect(lan).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(8)))
                .unwrap();
            stream.write_all(text).unwrap();
            let _ = stream.read_to_end(&mut Vec::new());
        };
        scope.spawn(move || plain(b"GET / HTTP/1.1\r\nHost: a\r\n\r\n"));
        scope.spawn(move || plain(b""));
        scope.spawn(move || plain(&[0x16, 3, 1, 0xff, 0xff, 0, 0, 0, 0]));
        scope.spawn(move || {
            let mut stream = tls(lan, versions[0]).unwrap();
            stream.write_all(b"GET /status.json HT").unwrap();
            let _ = stream.read_to_end(&mut Vec::new());
        });
        scope.spawn(|| {
            let long = format!("GET / HTTP/1.1\r\nHost: {}\r\n\r\n", "a".repeat(20_000));
            // Refused, or cut off while it was still sending.
            assert!(bench.lan_raw(&long).map_or(true, |a| a.status == 400));
        });
    });
    assert!(
        start.elapsed() < Duration::from_secs(7),
        "{:?}",
        start.elapsed()
    );

    // One address cannot take every connection, and the station still answers.
    let held: Vec<_> = (0..12).map(|_| TcpStream::connect(bench.lan)).collect();
    thread::sleep(Duration::from_millis(200));
    assert!(tls(bench.lan, versions[0]).is_err());
    drop(held);
    wait("room again", || tls(bench.lan, versions[0]).is_ok());
    assert_eq!(bench.status("")["state"], "out");
    bench.never_keyed();
}

#[test]
fn a_bad_address_stops_the_start_and_a_missing_one_does_not() {
    let dir = std::env::temp_dir().join(format!("fathom-gw-address-{}", std::process::id()));
    let config = |listen: &str, controls: &str| Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        gateway: Some(Options {
            listen: listen.parse().unwrap(),
            controls: controls.parse().unwrap(),
            announce: false,
            receive: None,
            dir: dir.clone(),
        }),
        ..Config::default()
    };
    let near = "127.0.0.1:0";
    for (listen, controls) in [
        ("0.0.0.0:7320", near),
        ("203.0.113.5:7320", near),
        ("[2001:db8::1]:7320", near),
        ("192.168.1.20:7320", "192.168.1.20:7321"),
    ] {
        assert!(start(config(listen, controls)).is_err(), "{listen}");
    }
    assert!(!dir.exists(), "nothing was started");

    let station = start(config("10.255.255.254:7320", near)).unwrap();
    let gateway = station.gateway().unwrap().unwrap();
    let why = gateway.listening().unwrap_err();
    assert!(why.contains("10.255.255.254"), "{why}");
    assert!(TcpStream::connect(gateway.controls_addr().unwrap()).is_ok());
    assert!(TcpStream::connect(station.addr()).is_ok());
    drop(station);

    // A registry that cannot be read keeps the gateway shut, not the station.
    std::fs::write(dir.join("gateway.json"), "{").unwrap();
    let station = start(config(near, near)).unwrap();
    assert!(station.gateway().unwrap().is_err());
    assert!(TcpStream::connect(station.addr()).is_ok());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_voice_goes_to_the_program_that_sends_it_and_never_late() {
    let bench = bench("talks");
    let operator = bench.operator();
    let (phone, id) = bench.device(&operator);
    let options = ConnectOptions {
        addr: bench.station.as_ref().unwrap().addr(),
        peer: SuitePeer::FathomLogger,
        version: "0.1.0".into(),
        client: "voice".into(),
        timeout: Duration::from_secs(2),
    };
    let StationLink::Live(mut voice) = open(&options).unwrap() else {
        panic!("no station");
    };
    let talk_at = |press: &str, n: u32, last: bool, late: u64| {
        let stamp = bench.status(&phone)["stamp"].as_u64().unwrap();
        // Four samples.
        let body = json!({
            "press": press, "n": n, "sound": "AAABAAIAAwA=", "last": last,
            "at": stamp.saturating_sub(late),
        });
        bench.lan("/talk", &phone, Some(body)).status
    };
    let talk = |press: &str, n: u32, last: bool| talk_at(press, n, last, 0);
    let arm = |on: bool| {
        let body = json!({ "on": on });
        bench.lan("/sending", &phone, Some(body)).status
    };
    wait("the station answers", || {
        bench.status(&phone)["station"]["radio"] == true
    });
    let may = json!({ "id": id, "may": "send", "yes": true });
    bench.controls("/grant", &operator, Some(may));
    assert_eq!(talk("a", 0, false), 403, "not armed");
    assert_eq!((arm(true), talk("a", 0, false)), (200, 409), "no program");
    assert_eq!(bench.status(&phone)["voice"], false);
    let state = VoiceState {
        takes_sound: true,
        ..VoiceState::default()
    };
    voice.send(&SuiteEvent::VoiceState { state }).unwrap();
    wait("the page offers it", || {
        bench.status(&phone)["voice"] == true
    });

    let piece = |voice: &mut fathom_ipc::Session| {
        let mut got = None;
        wait("a piece", || {
            if let Ok(Some(SuiteEvent::VoiceSound { sound })) =
                voice.recv_timeout(Duration::from_millis(20))
            {
                got = Some(sound);
            }
            got.is_some()
        });
        got.unwrap()
    };
    assert_eq!((talk("b", 0, false), talk("b", 1, false)), (200, 200));
    let (first, second) = (piece(&mut voice), piece(&mut voice));
    assert_eq!((first.n, second.n), (0, 1));
    assert_eq!(first.request_id, second.request_id);
    assert_eq!(first.samples().unwrap(), [0, 1, 2, 3]);
    assert_eq!(
        (first.label.as_str(), first.client.as_str()),
        ("Phone", "gateway")
    );
    assert_eq!(talk("c", 0, false), 409, "one at a time");
    assert_eq!(talk("c", 9, false), 409, "not its press");
    let state = MessageState {
        request_id: first.request_id.clone(),
        phase: MessagePhase::Sending,
        ..MessageState::default()
    };
    voice.send(&SuiteEvent::MessageState { state }).unwrap();
    wait("on the air", || {
        bench.status(&phone)["message"]["phase"] == "sending"
    });
    assert_eq!(talk("b", 2, false), 200);
    assert_eq!(piece(&mut voice).n, 2);

    // A word that was held up on the way ends it, and nothing takes it up.
    assert_eq!(talk_at("b", 3, false, 2_000), 409);
    let mut stopped = String::new();
    wait("a stop", || {
        if let Ok(Some(event)) = voice.recv_timeout(Duration::from_millis(20)) {
            match event {
                SuiteEvent::MessageStop { stop } => stopped = stop.request_id,
                SuiteEvent::VoiceSound { sound } => panic!("late: {sound:?}"),
                _ => {}
            }
        }
        !stopped.is_empty()
    });
    assert_eq!(stopped, first.request_id);
    assert_eq!(talk("b", 4, false), 409);
    assert_eq!(bench.status(&phone)["message"]["phase"], "stopped");

    // Not sound, too much of it, and a guest with the password.
    let body = |sound: &str| {
        let stamp = bench.status(&phone)["stamp"].clone();
        json!({ "press": "d", "n": 0, "sound": sound, "at": stamp })
    };
    for sound in ["", "?"] {
        assert_eq!(bench.lan("/talk", &phone, Some(body(sound))).status, 409);
    }
    let long = body(&"A".repeat(9_000));
    assert_eq!(bench.lan("/talk", &phone, Some(long)).status, 400);
    let set = json!({ "password": "correct horse battery" });
    bench.controls("/password", &operator, Some(set.clone()));
    let guest = bench.lan("/password", "", Some(set)).cookie();
    assert_eq!(bench.lan("/talk", &guest, Some(body("AAAA"))).status, 403);
    bench.never_keyed();
}

#[test]
fn the_log_is_the_loggers_to_show_and_only_for_a_device_that_may() {
    let bench = bench("log");
    let operator = bench.operator();
    let (phone, id) = bench.device(&operator);
    let find = json!({ "find": { "text": "", "most": 25 } });
    let entry = json!({ "add": {
        "key": "k1", "call": "K1ABC", "freq_hz": 14_025_000, "mode": "CW", "sent": "599",
    }});
    let ask = |who: &str, body: &serde_json::Value| bench.lan("/log", who, Some(body.clone()));
    wait("the station answers", || {
        bench.status(&phone)["station"]["radio"] == true
    });
    assert_eq!(ask(&phone, &find).status, 403, "not allowed");
    assert_eq!(bench.status(&phone)["may_log"], false);
    let may = json!({ "id": id, "may": "log", "yes": true });
    bench.controls("/grant", &operator, Some(may.clone()));
    assert_eq!(bench.status(&phone)["may_log"], true);
    let none = ask(&phone, &find);
    assert_eq!(none.status, 409);
    assert!(none.body.contains("not open"), "{}", none.body);

    let client = |peer, name: &str| {
        let options = ConnectOptions {
            addr: bench.station.as_ref().unwrap().addr(),
            peer,
            version: "0.1.0".into(),
            client: name.into(),
            timeout: Duration::from_secs(2),
        };
        match open(&options).unwrap() {
            StationLink::Live(session) => session,
            _ => panic!("no station"),
        }
    };
    let mut other = client(SuitePeer::FathomCw, "cw");
    let mut logger = client(SuitePeer::FathomLogger, "logger");
    let done = Arc::new(AtomicBool::new(false));
    let over = Arc::clone(&done);
    let answers = std::thread::spawn(move || {
        let mut asked = Vec::new();
        while !over.load(Ordering::SeqCst) {
            let got = logger.recv_timeout(Duration::from_millis(20));
            let Ok(Some(SuiteEvent::LogRequest { request })) = got else {
                continue;
            };
            let mut answer = LogAnswer {
                request_id: request.request_id.clone(),
                adds: true,
                ..LogAnswer::default()
            };
            match &request.ask {
                LogAsk::Find { .. } => answer.lines.push(LogLine {
                    call: "K1ABD".into(),
                    ..LogLine::default()
                }),
                LogAsk::Add(entry) => {
                    answer.added = Some(LogAdded::Saved(entry.call.clone()));
                }
            }
            asked.push(request);
            logger.send(&SuiteEvent::LogAnswer { answer }).unwrap();
        }
        asked
    });
    let found = ask(&phone, &find);
    assert_eq!(found.status, 200, "{}", found.body);
    assert!(found.body.contains("K1ABD") && found.body.contains("\"adds\":true"));
    let added = ask(&phone, &entry);
    assert!(added.body.contains("\"saved\""), "{}", added.body);
    let log = bench.controls("/state.json", &operator, None).body;
    assert!(log.contains("logged a contact"));

    // Nobody else hears of the log.
    let mut heard = Vec::new();
    while let Ok(Some(event)) = other.recv_timeout(Duration::from_millis(200)) {
        heard.push(format!("{event:?}"));
        if heard.len() > 50 {
            break;
        }
    }
    let about = |e: &String| e.contains("LogRequest") || e.contains("LogAnswer");
    assert!(!heard.iter().any(about), "{heard:?}");

    // Not a request, a contact without a call, and a guest with the password.
    assert_eq!(ask(&phone, &json!({ "drop": 1 })).status, 400);
    let mut empty = entry.clone();
    empty["add"]["call"] = json!("");
    assert_eq!(ask(&phone, &empty).status, 409);
    let set = json!({ "password": "correct horse battery" });
    bench.controls("/password", &operator, Some(set.clone()));
    let guest = bench.lan("/password", "", Some(set)).cookie();
    assert_eq!(ask(&guest, &find).status, 403);
    let mut no = may;
    no["yes"] = json!(false);
    bench.controls("/grant", &operator, Some(no));
    assert_eq!(ask(&phone, &find).status, 403);
    done.store(true, Ordering::SeqCst);
    assert_eq!(answers.join().unwrap().len(), 2);
}
