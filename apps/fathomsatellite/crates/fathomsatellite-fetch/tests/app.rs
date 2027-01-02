//! What the local page server answers, and to whom.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;

use fathomsatellite_fetch::{Answer, App, Failure, Get, Keeper, Push, Records, Store, Want};
use fathomsatellite_station::{chosen_radio, Follower, RadioChoices};

const TLE: &str = include_str!("../../../examples/iss-2008.tle");

/// A station that is not there.
fn records(dir: &std::path::Path) -> Records {
    Records {
        folder: dir.join("recordings"),
        stream: "127.0.0.1:1".parse().unwrap(),
        library: Some(dir.join("list")),
    }
}

fn nobody() -> Follower {
    Follower::at(SocketAddr::from(([127, 0, 0, 1], 1)))
}

struct Good;

impl Get for Good {
    fn get(&self, _: &Want) -> Result<Answer, Failure> {
        Ok(Answer {
            status: 200,
            body: TLE.into(),
            ..Answer::default()
        })
    }
    fn post(&self, _: &Push, _: &str) -> Result<u16, Failure> {
        Ok(200)
    }
}

fn send(at: SocketAddr, first: &str, headers: &str, body: &str) -> String {
    let mut line = TcpStream::connect(at).unwrap();
    let length = body.len();
    write!(
        line,
        "{first} HTTP/1.1\r\n{headers}Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
    )
    .unwrap();
    let mut text = String::new();
    line.read_to_string(&mut text).unwrap();
    text
}

#[test]
fn only_the_page_of_this_app_gets_answers() {
    let dir = std::env::temp_dir().join(format!("satellite-app-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let page = dir.join("page");
    std::fs::create_dir_all(page.join("assets")).unwrap();
    std::fs::write(page.join("index.html"), "<p>the page</p>").unwrap();
    std::fs::write(page.join("assets/a-1.js"), "1").unwrap();
    std::fs::write(page.join("notes.md"), "private").unwrap();
    std::fs::write(dir.join("secret.html"), "secret").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.join("secret.html"), page.join("link.html")).unwrap();
    let keeper = |name: &str| {
        let store = Store::open(&dir.join(name)).unwrap();
        Keeper::start(store, vec![], Good, None).unwrap()
    };
    assert!(App::start(
        keeper("none"),
        nobody(),
        records(&dir),
        &dir.join("nowhere"),
        0
    )
    .is_err());
    let app = App::start(keeper("data"), nobody(), records(&dir), &page, 0).unwrap();
    let at = app.addr();
    assert!(at.ip().is_loopback());
    let host = format!("Host: {at}\r\n");
    let get = |path: &str| send(at, &format!("GET {path}"), &host, "");

    let index = get("/");
    assert!(index.ends_with("the page</p>") && index.contains("wasm-unsafe-eval"));
    assert!(get("/assets/a-1.js").contains("text/javascript"));
    for path in [
        "/../secret.html",
        "/%2e%2e/secret.html",
        "/assets/../../secret.html",
        "/link.html",
        "//secret.html",
        "/notes.md",
        "/assets",
        "/data/file/celestrak",
        "/data/file/../downloads.json",
    ] {
        let said = get(path);
        assert!(said.starts_with("HTTP/1.1 404"), "{path}: {said}");
    }

    // Another name for this computer, or another page, gets nothing.
    let json = "Content-Type: application/json\r\n";
    let daily = r#"{"do":"daily","on":true}"#;
    let origin = format!("Origin: http://{at}\r\n");
    let evil = "Origin: https://example.org\r\n";
    for (first, headers, want) in [
        ("GET /data/status", "Host: example.org\r\n".into(), 403),
        ("GET /data/status", format!("{host}{evil}"), 403),
        ("POST /data/do", format!("{host}{evil}{json}"), 403),
        ("POST /data/do", format!("{host}{json}"), 405),
        ("POST /data/do", format!("{host}{origin}"), 405),
        ("PUT /data/do", format!("{host}{origin}{json}"), 405),
    ] {
        let said = send(at, first, &headers, daily);
        assert!(said.starts_with(&format!("HTTP/1.1 {want}")), "{said}");
    }
    assert!(get("/data/status").contains(r#""daily":false"#));
    assert!(get("/data/status").contains(r#""folder":"#));
    let other = r#"{"do":"showFolder","folder":"/"}"#;
    let said = send(at, "POST /data/do", &format!("{host}{origin}{json}"), other);
    assert!(said.starts_with("HTTP/1.1 400"), "{said}");
    let inputs = get("/data/inputs");
    assert!(inputs.contains(r#""stream":"127.0.0.1:1""#), "{inputs}");

    let ours = format!("{host}{origin}{json}");
    let ask = |body: &str| send(at, "POST /data/do", &ours, body);
    assert!(ask(daily).contains(r#""daily":true"#));
    assert!(ask(r#"{"do":"daily","on":false}"#).starts_with("HTTP/1.1 200"));
    assert!(ask(r#"{"do":"tune"}"#).starts_with("HTTP/1.1 400"));
    // A recording that another app put on the shared list.
    let wav = dir.join("made-up.wav");
    std::fs::write(&wav, "x").unwrap();
    let made = fathom_recordings::Recording::new(&wav, fathom_recordings::Kind::Audio);
    fathom_recordings::add(&dir.join("list"), &made).unwrap();
    let id = fathom_recordings::list(&dir.join("list"))
        .unwrap()
        .remove(0)
        .id;
    let listed = || send(at, "GET /data/recordings", &host, "");
    assert!(listed().contains("made-up.wav"));
    assert!(ask(&format!(r#"{{"do":"forgetRecording","id":"{id}"}}"#)).starts_with("HTTP/1.1 200"));
    assert!(!listed().contains("made-up.wav") && wav.exists());
    assert!(ask(r#"{"do":"switch","id":"x","on":true}"#).starts_with("HTTP/1.1 409"));

    // Newer versions are asked for only when the operator says so.
    let versions = |body: &str| send(at, "POST /data/versions", &ours, body);
    assert!(get("/data/versions").contains(r#""on":false"#));
    let bare = send(at, "POST /data/versions", &host, r#"{"do":"check"}"#);
    assert!(bare.starts_with("HTTP/1.1 405"), "{bare}");
    let said = versions(r#"{"do":"check"}"#);
    assert!(said.contains("could not be read"), "{said}");
    assert!(ask(r#"{"do":"offline","on":true}"#).starts_with("HTTP/1.1 200"));
    let said = versions(r#"{"do":"check"}"#);
    assert!(said.starts_with("HTTP/1.1 409"), "{said}");
    let said = versions(r#"{"do":"set","on":true,"test":false}"#);
    assert!(said.contains(r#""on":true"#), "{said}");
    assert!(versions(r#"{"do":"set","on":false,"test":false}"#).contains(r#""on":false"#));
    assert!(ask(r#"{"do":"offline","on":false}"#).starts_with("HTTP/1.1 200"));

    // Announcements go nowhere until an address is set up, and the page is
    // shown only the site, not the topic or the login.
    let say = r#"{"do":"say","text":"up","again":false}"#;
    assert!(ask(say).starts_with("HTTP/1.1 409"));
    let to = r#"{"do":"push","to":{"url":"https://push.example.org/topic","login":{"token":{"token":"s3cret"}}}}"#;
    let set = ask(to);
    assert!(set.contains("push.example.org"), "{set}");
    assert!(!set.contains("topic") && !set.contains("s3cret"), "{set}");
    assert!(ask(say).starts_with("HTTP/1.1 200"));
    assert!(ask(r#"{"do":"push","to":null}"#).contains(r#""site":null"#));

    // Nothing is followed or logged without a station, and the page is told.
    assert!(get("/data/status").contains(r#""phase":"idle""#));
    let contact = |call: &str| {
        format!(
            r#"{{"do":"log","contact":{{"utc":1222038300,"satellite":"TEST-1","catalogId":1,"mode":"SSB","uplinkHz":145950000,"downlinkHz":435850000,"station":"N0CALL","stationGrid":"FN31","partner":"{call}","partnerGrid":"FN31"}}}}"#
        )
    };
    let bad = ask(&contact("nobody"));
    assert!(bad.contains("partner is not a callsign"), "{bad}");
    assert!(ask(&contact("K1ABC")).contains("The station does not answer"));
    let follow = |elements: &str| {
        format!(
            r#"{{"do":"follow","pass":{{"elements":{elements},"home":[41.5,-73,0,0],"start":0,"end":1e11,"downlinkHz":435850000,"passband":null,"mode":"USB","listenOffsetHz":0,"uplink":null,"rotator":true,"clockS":0.5,"decoder":null,"record":{{"input":null,"muteKeyed":true,"decoder":"CW"}}}}}}"#
        )
    };
    assert!(ask(&follow("\"[]\"")).contains("could not be read"));
    let set = fathomsatellite_core::import_tle(TLE, "test", 0)
        .sets
        .remove(0);
    let good = follow(&serde_json::to_string(&set.to_omm_json()).unwrap());
    assert!(ask(&good).starts_with("HTTP/1.1 200"));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !get("/data/status").contains("The station does not answer") {
        assert!(std::time::Instant::now() < end);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !get("/data/file/celestrak").ends_with(TLE) {
        assert!(std::time::Instant::now() < end);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    drop(app);
    assert!(TcpStream::connect(at).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_named_station_leaves_no_radio_to_choose() {
    let follower = nobody();
    assert_eq!(follower.radios(), RadioChoices::default());
    let why = follower.choose_radio(Some("Home HF")).unwrap_err();
    assert!(why.contains("--station"), "{why}");
}

#[test]
fn a_chosen_radio_that_is_off_is_not_replaced() {
    let dir = std::env::temp_dir().join(format!("fathomsatellite-radio-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("radio.json");
    std::fs::write(&file, r#"{"name":"Home HF","station":"127.0.0.1:1"}"#).unwrap();
    let follower = Follower::at(Arc::new(chosen_radio(Some(file))));
    assert_eq!(follower.radios().chosen.as_deref(), Some("Home HF"));
    assert!(follower.station().now().is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}
