// SPDX-License-Identifier: MIT

//! The station panel: a page the station serves to a browser on this computer.
//!
//! It shows the station's own diagnostics report and changes nothing. No
//! request here reaches the radio, the lease or the audio devices: the only
//! input this module has is a copy of the report. It binds to loopback and
//! answers only a request addressed to loopback, so a website that points its
//! own name at this computer gets nothing.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathom_ipc::StationReport;

/// How often the station hands over a new report.
pub(crate) const REFRESH: Duration = Duration::from_millis(500);
/// A whole request must arrive within this long.
const PATIENCE: Duration = Duration::from_secs(2);
const MAX_REQUEST: usize = 8 * 1024;
const MAX_CONNECTIONS: usize = 8;

const PAGE: &str = include_str!("panel/index.html");
const SCRIPT: &str = include_str!("panel/panel.js");
const STYLE: &str = include_str!("panel/panel.css");

/// The newest report and when it was made.
pub(crate) type Shared = Arc<Mutex<Option<(Instant, StationReport)>>>;

/// The listener. Drop stops it.
pub(crate) struct Panel {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
    addr: SocketAddr,
    shared: Shared,
}

impl Panel {
    pub(crate) fn start(addr: SocketAddr) -> io::Result<Self> {
        if !addr.ip().is_loopback() {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                format!("the panel listens on loopback only, not {addr}"),
            ));
        }
        let listener = TcpListener::bind(addr)
            .map_err(|e| io::Error::new(e.kind(), format!("panel at {addr}: {e}")))?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let shared = Shared::default();
        let (stop_thread, shared_thread) = (Arc::clone(&stop), Arc::clone(&shared));
        let join = thread::Builder::new()
            .name("station-panel".into())
            .spawn(move || serve(&listener, addr, &stop_thread, &shared_thread))?;
        Ok(Self {
            stop,
            join: Some(join),
            addr,
            shared,
        })
    }

    pub(crate) fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub(crate) fn shared(&self) -> Shared {
        Arc::clone(&self.shared)
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn serve(listener: &TcpListener, addr: SocketAddr, stop: &AtomicBool, shared: &Shared) {
    let open = Arc::new(AtomicUsize::new(0));
    while !stop.load(Ordering::SeqCst) {
        let Ok((stream, _)) = listener.accept() else {
            thread::sleep(Duration::from_millis(20));
            continue;
        };
        if open.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            open.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let slot = Slot(Arc::clone(&open));
        let shared = Arc::clone(shared);
        // A thread that will not start drops the connection and its slot.
        let _ = thread::Builder::new()
            .name("station-panel-page".into())
            .spawn(move || {
                let _slot = slot;
                let _ = answer(stream, addr, &shared);
            });
    }
}

struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn answer(mut stream: TcpStream, addr: SocketAddr, shared: &Shared) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let request = read_request(&mut stream)?;
    let reply = respond(&request, addr, shared);
    stream.write_all(&reply)?;
    stream.flush()
}

/// Read up to the blank line that ends the headers. A body is not read:
/// nothing here takes one.
fn read_request(stream: &mut TcpStream) -> io::Result<String> {
    let until = Instant::now() + PATIENCE;
    let mut got = Vec::new();
    let mut chunk = [0; 1024];
    while !got.windows(4).any(|w| w == b"\r\n\r\n") {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || got.len() > MAX_REQUEST {
            return Err(ErrorKind::TimedOut.into());
        }
        stream.set_read_timeout(Some(left))?;
        match stream.read(&mut chunk)? {
            0 => return Err(ErrorKind::UnexpectedEof.into()),
            n => got.extend_from_slice(&chunk[..n]),
        }
    }
    String::from_utf8(got).map_err(|_| ErrorKind::InvalidData.into())
}

fn respond(request: &str, addr: SocketAddr, shared: &Shared) -> Vec<u8> {
    let mut lines = request.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (method, path) = (
        first.next().unwrap_or_default(),
        first.next().unwrap_or_default(),
    );
    let hosts: Vec<&str> = lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.eq_ignore_ascii_case("host"))
        .map(|(_, value)| value.trim())
        .collect();
    let head_only = method == "HEAD";
    let text = "text/plain; charset=utf-8";
    let (status, kind, body, extra) = if !matches!(hosts[..], [host] if here(host, addr)) {
        (
            "421 Misdirected Request",
            text,
            "Open the panel at its own address on this computer.\n".to_string(),
            "",
        )
    } else if method != "GET" && !head_only {
        (
            "405 Method Not Allowed",
            text,
            "The panel only shows the station.\n".to_string(),
            "Allow: GET, HEAD\r\n",
        )
    } else {
        match path.split('?').next().unwrap_or_default() {
            "/" => ("200 OK", "text/html; charset=utf-8", PAGE.into(), ""),
            "/panel.js" => (
                "200 OK",
                "text/javascript; charset=utf-8",
                SCRIPT.into(),
                "",
            ),
            "/panel.css" => ("200 OK", "text/css; charset=utf-8", STYLE.into(), ""),
            "/status.json" => json(status(shared), ""),
            // For a support request: no device names, addresses or client ids.
            "/report.json" => json(
                newest(shared).map(|(_, report)| report.redacted()),
                "Content-Disposition: attachment; filename=\"fathom-station-report.json\"\r\n",
            ),
            _ => ("404 Not Found", text, "Not found\n".to_string(), ""),
        }
    };
    let head = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: {kind}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n\
         Cross-Origin-Resource-Policy: same-origin\r\n\
         Referrer-Policy: no-referrer\r\n\
         X-Content-Type-Options: nosniff\r\n\
         {extra}Connection: close\r\n\r\n",
        body.len()
    );
    let mut reply = head.into_bytes();
    if !head_only {
        reply.extend_from_slice(body.as_bytes());
    }
    reply
}

/// Whether a Host header names this listener. A page elsewhere can resolve
/// its own name to loopback, but the browser still sends that name.
fn here(host: &str, addr: SocketAddr) -> bool {
    host.eq_ignore_ascii_case(&format!("localhost:{}", addr.port())) || host == addr.to_string()
}

type Reply = (&'static str, &'static str, String, &'static str);

fn json(value: Option<impl serde::Serialize>, extra: &'static str) -> Reply {
    match value.and_then(|v| serde_json::to_string(&v).ok()) {
        Some(body) => ("200 OK", "application/json", body, extra),
        None => (
            "503 Service Unavailable",
            "text/plain; charset=utf-8",
            "The station has not reported yet.\n".into(),
            "",
        ),
    }
}

/// The report, and how old it is. A station whose loop has stopped keeps its
/// last report, so the page must be able to tell.
#[derive(serde::Serialize)]
struct Status {
    age_ms: u64,
    report: StationReport,
}

fn status(shared: &Shared) -> Option<Status> {
    newest(shared).map(|(at, report)| Status {
        age_ms: u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX),
        report,
    })
}

fn newest(shared: &Shared) -> Option<(Instant, StationReport)> {
    shared
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_listeners_own_address_is_answered() {
        let v4: SocketAddr = "127.0.0.1:7312".parse().unwrap();
        let v6: SocketAddr = "[::1]:7312".parse().unwrap();
        assert!(here("127.0.0.1:7312", v4) && here("LocalHost:7312", v4));
        assert!(here("[::1]:7312", v6));
        for other in [
            "",
            "localhost",
            "127.0.0.1",
            "127.0.0.1:7313",
            "panel.example:7312",
            "127.0.0.1:7312.example",
            "localhost:73120",
        ] {
            assert!(!here(other, v4), "{other}");
        }
    }

    #[test]
    fn a_public_address_is_refused() {
        let err = Panel::start("0.0.0.0:0".parse().unwrap()).err().unwrap();
        assert!(err.to_string().contains("loopback only"), "{err}");
    }
}
