//! The window over the made-up receiver, asked as its page asks.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

struct Window {
    program: Child,
    address: String,
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}

impl Window {
    fn open() -> Self {
        let name = format!("fathomsdr-window-{}", std::process::id());
        let page = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&page).unwrap();
        std::fs::write(page.join("index.html"), "the page").unwrap();
        let mut program = Command::new(env!("CARGO_BIN_EXE_fathomsdr"))
            .args(["window", "live:test", "--center", "7100000"])
            .args(["--rate-in", "96000", "--listen", "127.0.0.1:0", "--page"])
            .arg(&page)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut said = BufReader::new(program.stdout.take().unwrap()).lines();
        let address = said
            .find_map(|line| {
                let line = line.unwrap();
                let rest = line.strip_prefix("open http://")?;
                Some(rest.split(' ').next()?.to_owned())
            })
            .unwrap();
        // Keep the pipe open and empty.
        std::thread::spawn(move || said.for_each(drop));
        Self { program, address }
    }

    fn ask(&self, method: &str, path: &str, headers: &str, body: &str) -> (u16, Vec<u8>) {
        let mut stream = TcpStream::connect(&self.address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let length = body.len();
        let request = format!(
            "{method} {path} HTTP/1.1\r\n{headers}Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
        );
        stream.write_all(request.as_bytes()).unwrap();
        let mut all = Vec::new();
        stream.read_to_end(&mut all).unwrap();
        let split = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&all[..split]).into_owned();
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        (status, all[split + 4..].to_vec())
    }

    fn get(&self, path: &str) -> (u16, Vec<u8>) {
        self.ask("GET", path, &format!("Host: {}\r\n", self.address), "")
    }

    fn change(&self, to: &Value) -> (u16, Vec<u8>) {
        let own = format!("Host: {0}\r\nOrigin: http://{0}\r\n", self.address);
        self.ask("POST", "/change", &own, &to.to_string())
    }

    /// The state, once `fits` is true.
    fn state(&self, fits: impl Fn(&Value) -> bool) -> Value {
        let begun = Instant::now();
        loop {
            let (status, body) = self.get("/live");
            if status == 200 {
                let state = serde_json::from_slice(&body).unwrap();
                if fits(&state) {
                    return state;
                }
            }
            assert!(begun.elapsed() < Duration::from_secs(20), "never came");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn end(state: &Value) -> u64 {
    state["end"].as_u64().unwrap()
}

fn captures(state: &Value) -> Vec<Value> {
    let meta: Value = serde_json::from_str(state["meta"].as_str().unwrap()).unwrap();
    meta["captures"].as_array().unwrap().clone()
}

#[test]
fn a_page_reads_and_changes_the_receiver() {
    let window = Window::open();
    assert_eq!(window.get("/"), (200, b"the page".to_vec()));
    assert_eq!(window.get("/../Cargo.toml").0, 404);

    let state = window.state(|s| end(s) > 4_000);
    assert_eq!(state["name"], "test");
    assert_eq!(state["ended"], Value::Null);
    let id = state["id"].as_u64().unwrap();
    let (status, piece) = window.get(&format!("/samples?id={id}&from=1000&to=3000"));
    assert_eq!(status, 200);
    // The same samples again, from another start.
    let (_, part) = window.get(&format!("/samples?id={id}&from=2000&to=3000"));
    assert_eq!(piece[piece.len() / 2..], part);
    let far = end(&state) + 1_000_000_000;
    let late = format!("/samples?id={id}&from={far}&to={}", far + 10);
    assert_eq!(window.get(&late).0, 410);

    // Another frequency begins another capture.
    let (status, said) = window.change(&json!({ "centerHz": 7_200_000 }));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&said));
    let state = window.state(|s| captures(s).len() > 1);
    let last = captures(&state).pop().unwrap();
    assert_eq!(last["core:frequency"].as_f64(), Some(7_200_000.0));

    // Another rate opens the receiver again, where it was.
    assert_eq!(window.change(&json!({ "rate": 192_000 })).0, 200);
    let state = window.state(|s| s["id"] != id);
    assert!(state["meta"].as_str().unwrap().contains("192000"));
    let first = &captures(&state)[0];
    assert_eq!(first["core:frequency"].as_f64(), Some(7_200_000.0));
    let old = format!("/samples?id={id}&from=1000&to=3000");
    assert_eq!(window.get(&old).0, 410);

    let (status, why) = window.change(&json!({ "rate": -1 }));
    assert_eq!(status, 409);
    assert!(!why.is_empty());
    window.state(|s| s["meta"].as_str().unwrap().contains("192000"));
}

#[test]
fn a_website_cannot_reach_the_receiver() {
    let window = Window::open();
    window.state(|_| true);
    let host = format!("Host: {}\r\n", window.address);
    let tune = r#"{"centerHz":7200000}"#;
    for headers in [
        format!("{host}Origin: http://example.com\r\n"),
        host.clone(),
        "Host: example.com\r\nOrigin: http://example.com\r\n".into(),
    ] {
        assert_eq!(window.ask("POST", "/change", &headers, tune).0, 403);
    }
    let elsewhere = "Host: example.com\r\n";
    assert_eq!(window.ask("GET", "/live", elsewhere, "").0, 403);
    assert_eq!(captures(&window.state(|_| true)).len(), 1);
}
