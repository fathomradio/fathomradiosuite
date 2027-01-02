//! Paired pages against the real station service with a fake transmitter and
//! a sound card that plays to nowhere.

use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use axum::routing::get;
use axum::Router;
use fathom_client::{connect, Identity, StationLink, SuiteEvent, SuitePeer};
use fathom_rig::ptt::FakePtt;
use fathom_rig::Ptt;
use fathom_stationd::{start_with, Config, Running};
use fathomcw_keyer::ToneOut;
use serde_json::{json, Value};
use tower::ServiceExt;

use super::desk::{Card, Who, LOST};
use super::lan::{site_for, COOKIE};
use super::{Options, Paired, SendSetup};

const LISTEN: &str = "192.168.1.20:8788";
const LONG: &str = "CQ CQ CQ CQ CQ CQ CQ CQ CQ CQ CQ CQ CQ CQ DE N0CALL N0CALL N0CALL K";

struct Silent(Instant);

impl ToneOut for Silent {
    fn rate(&self) -> u32 {
        8_000
    }

    fn queued(&mut self) -> io::Result<usize> {
        let left = self.0.saturating_duration_since(Instant::now());
        Ok((left.as_secs_f64() * 8_000.0) as usize)
    }

    fn write(&mut self, samples: &[f32]) -> io::Result<()> {
        self.0 =
            self.0.max(Instant::now()) + Duration::from_secs_f64(samples.len() as f64 / 8_000.0);
        Ok(())
    }
}

struct Bench {
    paired: Paired,
    app: Router,
    ptt: FakePtt,
    station: Running,
    dir: PathBuf,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(8);
    while !done() {
        assert!(Instant::now() < end, "waited for {what}");
        tokio::time::sleep(Duration::from_millis(3)).await;
    }
}

impl Bench {
    fn new(name: &str) -> Self {
        Self::with(name, Arc::new(|| Ok(Box::new(Silent(Instant::now())) as _)))
    }

    fn with(name: &str, card: Card) -> Self {
        let ptt = FakePtt::new();
        let config = Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            passive_rx: false,
            max_key: Duration::from_secs(30),
            max_lease: Duration::from_secs(30),
            ..Config::default()
        };
        let station = start_with(config, Some(Box::new(ptt.clone()) as Box<dyn Ptt>)).unwrap();
        let dir = std::env::temp_dir().join(format!("fathomcw-page-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let options = Options {
            listen: LISTEN.parse().unwrap(),
            dir: dir.clone(),
            send: SendSetup {
                station: station.addr(),
                ..SendSetup::default()
            },
        };
        let paired = Paired::open_with(&options, card).unwrap();
        let app = site_for(
            &paired,
            Router::new().route("/api/health", get(|| async { "ok" })),
        );
        Self {
            paired,
            app,
            ptt,
            station,
            dir,
        }
    }

    /// The station itself unkeys once when it starts, so only keying counts.
    fn keyed(&self) -> usize {
        self.ptt.log().iter().filter(|(on, _)| *on).count()
    }

    async fn ask(&self, request: Request<Body>) -> (StatusCode, Value, Option<String>) {
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let cookie = response
            .headers()
            .get("set-cookie")
            .map(|c| c.to_str().unwrap().to_string());
        let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
        (status, body, cookie)
    }

    fn request(path: &str, key: &str, body: Option<Value>) -> axum::http::request::Builder {
        let peer: SocketAddr = "192.168.1.30:50000".parse().unwrap();
        Request::builder()
            .method(if body.is_some() { "POST" } else { "GET" })
            .uri(path)
            .header("host", LISTEN)
            .header("cookie", format!("other=1; {COOKIE}={key}"))
            .header("content-type", "application/json")
            .extension(super::lan::Peer(peer))
    }

    /// As the page asks.
    async fn post(&self, path: &str, key: &str, body: Value) -> (StatusCode, Value) {
        let request = Self::request(path, key, Some(body.clone()))
            .header("origin", format!("https://{LISTEN}"))
            .body(Body::from(body.to_string()))
            .unwrap();
        let (status, body, _) = self.ask(request).await;
        (status, body)
    }

    /// Join with a code. The device then waits for the operator.
    async fn join(&self, name: &str) -> (String, String) {
        let now = Instant::now();
        let code = {
            let mut desk = self.paired.desk.lock();
            desk.code(true, now).unwrap();
            let view = serde_json::to_value(desk.overview(now)).unwrap();
            view["code"]["text"].as_str().unwrap().to_string()
        };
        let body = json!({"code": code, "name": name});
        let request = Self::request("/join", "", Some(body.clone()))
            .header("origin", format!("https://{LISTEN}"))
            .body(Body::from(body.to_string()))
            .unwrap();
        let (status, _, cookie) = self.ask(request).await;
        assert_eq!(status, StatusCode::OK);
        let cookie = cookie.unwrap();
        assert!(
            cookie.ends_with("; Secure; HttpOnly; SameSite=Strict"),
            "{cookie}"
        );
        let key = cookie.split(['=', ';']).nth(1).unwrap().to_string();
        let view = serde_json::to_value(self.paired.desk.lock().overview(now)).unwrap();
        let waiting = view["waiting"].as_array().unwrap().last().unwrap();
        (key, waiting["id"].as_str().unwrap().to_string())
    }

    /// A device that may send.
    async fn sender(&self, name: &str) -> (String, String) {
        let (key, id) = self.join(name).await;
        let mut desk = self.paired.desk.lock();
        desk.decide(&id, true, Instant::now()).unwrap();
        desk.grant(&id, true).unwrap();
        (key, id)
    }

    async fn arm(&self, key: &str) -> String {
        let speed = json!({"charWpm": 40, "overallWpm": 40});
        let (status, body) = self.post("/api/send/arm", key, speed).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let session = body["session"].as_str().unwrap().to_string();
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            let now = self.status(key, &session).await;
            if now["keyer"]["armed"] == true && now["keyer"]["connected"] == true {
                return session;
            }
            assert!(Instant::now() < end, "{now}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    async fn status(&self, key: &str, session: &str) -> Value {
        let (status, body) = self
            .post("/api/send/status", key, json!({"session": session}))
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    async fn text(&self, key: &str, session: &str, number: u64, text: &str) -> StatusCode {
        let body = json!({"session": session, "number": number, "text": text});
        self.post("/api/send/text", key, body).await.0
    }

    /// Armed, and on the air with a long text.
    async fn on_the_air(&self, key: &str) -> String {
        let session = self.arm(key).await;
        assert_eq!(self.text(key, &session, 1, LONG).await, StatusCode::OK);
        until("keyed", || self.ptt.is_keyed()).await;
        session
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_an_armed_page_of_a_device_that_may_send_keys() {
    let bench = Bench::new("only");
    let speed = json!({"charWpm": 40, "overallWpm": 40});
    let try_all = |key: String| {
        let (bench, speed) = (&bench, speed.clone());
        async move {
            let text = json!({"session": "x", "number": 1, "text": "CQ"});
            let (arm, _) = bench.post("/api/send/arm", &key, speed).await;
            let (sent, _) = bench.post("/api/send/text", &key, text).await;
            (arm, sent)
        }
    };
    let unauthorized = (StatusCode::UNAUTHORIZED, StatusCode::UNAUTHORIZED);
    // Never joined, then waiting for the operator, then only let in to look.
    assert_eq!(try_all(String::new()).await, unauthorized);
    let (key, id) = bench.join("Tablet").await;
    assert_eq!(try_all(key.clone()).await, unauthorized);
    bench
        .paired
        .desk
        .lock()
        .decide(&id, true, Instant::now())
        .unwrap();
    let forbidden = (StatusCode::FORBIDDEN, StatusCode::FORBIDDEN);
    assert_eq!(try_all(key.clone()).await, forbidden);

    // Allowed to send, but not armed on this page.
    bench.paired.desk.lock().grant(&id, true).unwrap();
    assert_eq!(bench.text(&key, "x", 1, "CQ").await, StatusCode::CONFLICT);

    // Another site in the same browser, and a name pointed at this address.
    for (name, value, refused) in [
        ("origin", "https://192.168.1.20:1", StatusCode::FORBIDDEN),
        ("origin", "null", StatusCode::FORBIDDEN),
        ("x-none", "", StatusCode::FORBIDDEN),
        (
            "host",
            "radio.example:8788",
            StatusCode::MISDIRECTED_REQUEST,
        ),
    ] {
        let mut request = Bench::request("/api/send/arm", &key, Some(speed.clone()))
            .body(Body::from(speed.to_string()))
            .unwrap();
        let name: axum::http::HeaderName = name.parse().unwrap();
        request.headers_mut().insert(name, value.parse().unwrap());
        assert_eq!(bench.ask(request).await.0, refused, "{value}");
    }
    assert!(bench.ptt.log().iter().all(|(on, _)| !on));

    // Armed: one text keys once and unkeys. The same order again does nothing.
    let session = bench.arm(&key).await;
    assert_eq!(bench.text(&key, &session, 1, "TU").await, StatusCode::OK);
    until("keyed", || bench.keyed() == 1).await;
    until("unkeyed", || !bench.ptt.is_keyed()).await;
    assert_eq!(
        bench.text(&key, &session, 1, "TU").await,
        StatusCode::CONFLICT
    );
    // Disarmed: the page's key means nothing any more.
    let body = json!({"session": session});
    bench.post("/api/send/disarm", &key, body).await;
    assert_eq!(
        bench.text(&key, &session, 2, "TU").await,
        StatusCode::CONFLICT
    );
    assert_eq!(bench.keyed(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_goes_quiet_is_stopped_and_never_resumes() {
    let bench = Bench::new("quiet");
    let (key, _) = bench.sender("Phone").await;
    let session = bench.on_the_air(&key).await;
    let second = bench.text(&key, &session, 2, LONG).await;
    assert_eq!(second, StatusCode::OK);
    let last = Instant::now();
    until("unkeyed", || !bench.ptt.is_keyed()).await;
    let took = last.elapsed();
    assert!(took > LOST - Duration::from_millis(100), "{took:?}");
    assert!(took < LOST + Duration::from_millis(700), "{took:?}");

    // Back again: it says why, is not armed, and sends nothing by itself.
    let now = bench.status(&key, &session).await;
    assert!(
        now["ended"].as_str().unwrap().contains("lost contact"),
        "{now}"
    );
    assert_eq!(now["keyer"], Value::Null);
    assert_eq!(
        bench.text(&key, &session, 3, "TU").await,
        StatusCode::CONFLICT
    );
    bench.arm(&key).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(bench.keyed(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_operator_can_stop_a_device_in_the_middle_of_a_message() {
    let bench = Bench::new("operator");
    let (key, id) = bench.sender("Phone").await;

    // Taking sending back.
    let session = bench.on_the_air(&key).await;
    bench.paired.desk.lock().grant(&id, false).unwrap();
    assert!(!bench.ptt.is_keyed());
    let after = bench.text(&key, &session, 2, "TU").await;
    assert_eq!(after, StatusCode::FORBIDDEN);

    // Stopping it at the station.
    bench.paired.desk.lock().grant(&id, true).unwrap();
    let session = bench.on_the_air(&key).await;
    bench.paired.desk.lock().end("stopped at the station");
    assert!(!bench.ptt.is_keyed());
    let now = bench.status(&key, &session).await;
    assert_eq!(now["ended"], "stopped at the station");

    // Removing it, which also closes what it had open.
    bench.on_the_air(&key).await;
    let from = "192.168.1.30".parse().unwrap();
    let who = bench.paired.desk.lock().who(&key, from, Instant::now());
    let Who::Device(caller) = who else {
        panic!("not a device")
    };
    let gone = tokio::spawn(caller.gone());
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!gone.is_finished());
    bench.paired.desk.lock().remove(&id).unwrap();
    assert!(!bench.ptt.is_keyed());
    gone.await.unwrap();
    let after = bench.text(&key, &session, 2, "TU").await;
    assert_eq!(after, StatusCode::UNAUTHORIZED);
    assert_eq!(bench.keyed(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_page_at_a_time_and_a_late_text_is_not_sent() {
    let bench = Bench::new("one");
    let (phone, _) = bench.sender("Phone").await;
    let (tablet, _) = bench.sender("Tablet").await;
    let session = bench.on_the_air(&phone).await;

    let speed = json!({"charWpm": 40, "overallWpm": 40});
    let (status, body) = bench.post("/api/send/arm", &tablet, speed).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["reason"], "Phone may already transmit");
    // Even one that learned the key of the page.
    assert_eq!(
        bench.text(&tablet, &session, 2, "TU").await,
        StatusCode::CONFLICT
    );
    let stop = json!({"session": session, "number": 9});
    let (status, _) = bench.post("/api/send/stop", &tablet, stop.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(bench.status(&tablet, "").await["armedBy"], "Phone");
    assert!(bench.ptt.is_keyed());

    // Stop overtakes a text sent before it, which must then stay unsent.
    let (status, _) = bench.post("/api/send/stop", &phone, stop).await;
    assert_eq!(status, StatusCode::OK);
    until("unkeyed", || !bench.ptt.is_keyed()).await;
    assert_eq!(
        bench.text(&phone, &session, 8, "TU").await,
        StatusCode::CONFLICT
    );
    assert_eq!(bench.keyed(), 1);
    assert_eq!(bench.text(&phone, &session, 10, "TU").await, StatusCode::OK);
    until("keyed again", || bench.keyed() == 2).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn messages_other_apps_ask_for_are_not_sent_for_a_page() {
    let bench = Bench::new("others");
    let (key, _) = bench.sender("Phone").await;
    let session = bench.arm(&key).await;
    let who = Identity::new(SuitePeer::FathomLogger, "logger", "0.1.0");
    let StationLink::Live(mut logger) = connect(bench.station.addr(), &who).unwrap() else {
        panic!("no station")
    };
    let request = fathom_ipc::MessageRequest {
        request_id: "1".into(),
        kind: fathom_ipc::MessageKind::Cw,
        text: "CQ".into(),
        wpm: None,
        label: "F1".into(),
        mode: String::new(),
        client: String::new(),
    };
    logger
        .send(&SuiteEvent::MessageRequest { request })
        .unwrap();
    for _ in 0..10 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let now = bench.status(&key, &session).await;
        assert_eq!(now["keyer"]["armed"], true, "{now}");
    }
    assert_eq!(bench.keyed(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_sound_card_disarms_and_says_so() {
    let bench = Bench::with("card", Arc::new(|| Err("no such output".into())));
    let (key, _) = bench.sender("Phone").await;
    let speed = json!({"charWpm": 40, "overallWpm": 40});
    let (_, body) = bench.post("/api/send/arm", &key, speed).await;
    let session = body["session"].as_str().unwrap().to_string();
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let now = bench.status(&key, &session).await;
        if let Some(why) = now["ended"].as_str() {
            assert!(why.contains("no such output"), "{why}");
            break;
        }
        assert!(Instant::now() < end, "{now}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(bench.keyed(), 0);
}

/// A sound card that was pulled out after it was opened.
struct Unplugged;

impl ToneOut for Unplugged {
    fn rate(&self) -> u32 {
        8_000
    }

    fn queued(&mut self) -> io::Result<usize> {
        Err(io::Error::other("unplugged"))
    }

    fn write(&mut self, _: &[f32]) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sound_card_that_fails_later_disarms_and_keys_nothing() {
    let bench = Bench::with("unplugged", Arc::new(|| Ok(Box::new(Unplugged) as _)));
    let (key, _) = bench.sender("Phone").await;
    let session = bench.arm(&key).await;
    for number in 1..=2 {
        bench.text(&key, &session, number, "CQ").await;
    }
    until("disarmed", || {
        bench.paired.desk.lock().tick(Instant::now());
        serde_json::to_value(bench.paired.desk.lock().overview(Instant::now())).unwrap()["armed"]
            == Value::Null
    })
    .await;
    let why = bench.status(&key, &session).await["ended"].to_string();
    assert!(why.contains("unplugged"), "{why}");
    assert_eq!(bench.keyed(), 0);
}
