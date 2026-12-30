// SPDX-License-Identifier: GPL-2.0-or-later

//! A small HTTP/1.1 server with fixed limits, over TLS or on loopback.
//!
//! It reads one request at a time: a method, a path, a few headers and a body
//! with a stated length. Everything else is refused.

use std::collections::HashMap;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rustls::{ServerConfig, ServerConnection, StreamOwned};

/// A handshake, a whole request or a whole answer must finish in this long.
pub(crate) const PATIENCE: Duration = Duration::from_secs(5);
/// A long body or answer may take this much longer, on a slow field network.
const BYTES_A_SECOND: usize = 64 * 1024;
/// A connection with nothing to say is closed after this long.
const IDLE: Duration = Duration::from_secs(20);
/// How often a quiet connection is checked for a device that was removed.
const CHECK: Duration = Duration::from_millis(500);
/// A request line and headers, and the usual limit for a body.
pub const MAX_REQUEST: usize = 8 * 1024;
/// What a page may do, unless its site says otherwise: use its own files, and
/// talk to nobody else.
pub const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
const MAX_CONNECTIONS: usize = 32;
const MAX_FROM_ONE_ADDRESS: usize = 8;

/// One request, as far as it is used.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Request {
    /// `GET`, `POST` or another.
    pub method: String,
    /// The path without its query.
    pub path: String,
    /// The address the sender asked for.
    pub host: String,
    /// The page a browser sent it from.
    pub origin: Option<String>,
    /// The cookie header.
    pub cookie: Option<String>,
    /// Whether the body says it is JSON.
    pub json: bool,
    /// The body.
    pub body: Vec<u8>,
    close: bool,
}

impl Request {
    /// The value of one cookie.
    #[must_use]
    pub fn cookie(&self, name: &str) -> Option<&str> {
        self.cookie.as_deref()?.split(';').find_map(|pair| {
            let (key, value) = pair.trim().split_once('=')?;
            (key == name).then_some(value)
        })
    }
}

/// The answer to a request.
pub struct Reply {
    /// Such as `200 OK`.
    pub status: &'static str,
    /// The content type.
    pub kind: &'static str,
    /// The body.
    pub body: Vec<u8>,
    /// A cookie to set.
    pub cookie: Option<String>,
}

impl Reply {
    /// A file.
    #[must_use]
    pub fn file(kind: &'static str, body: &str) -> Self {
        Self {
            status: "200 OK",
            kind,
            body: body.into(),
            cookie: None,
        }
    }

    /// A value as JSON.
    #[must_use]
    pub fn json(value: &impl serde::Serialize) -> Self {
        match serde_json::to_vec(value) {
            Ok(body) => Self {
                status: "200 OK",
                kind: "application/json",
                body,
                cookie: None,
            },
            Err(_) => Self::say("500 Internal Server Error", "This could not be written"),
        }
    }

    /// `{"error": "..."}`, which the pages show as it is.
    #[must_use]
    pub fn say(status: &'static str, text: &str) -> Self {
        Self {
            status,
            kind: "application/json",
            body: serde_json::json!({ "error": text })
                .to_string()
                .into_bytes(),
            cookie: None,
        }
    }

    /// An empty answer that says it worked.
    #[must_use]
    pub fn done() -> Self {
        Self::json(&serde_json::json!({}))
    }

    /// The same answer with a cookie.
    #[must_use]
    pub fn with_cookie(mut self, cookie: String) -> Self {
        self.cookie = Some(cookie);
        self
    }
}

/// What a listener serves.
pub trait Site: Send + Sync + 'static {
    /// Answer one request.
    fn answer(&self, request: &Request, from: IpAddr) -> Reply;
    /// Whether the sender of `request` is still let in.
    fn known(&self, request: &Request) -> bool;
    /// The longest body to read for `request`, whose head alone has arrived.
    /// Give more than the usual only to a sender who is let in.
    fn room(&self, _request: &Request) -> usize {
        MAX_REQUEST
    }
    /// The Content-Security-Policy of every answer, on one line.
    fn policy(&self) -> &'static str {
        POLICY
    }
}

type Open = Arc<Mutex<HashMap<u64, (IpAddr, TcpStream)>>>;

/// A listener and its connections. Drop closes them all.
pub struct Listener {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
    open: Open,
    addr: SocketAddr,
}

impl Listener {
    /// Listen at `addr`, over TLS when `tls` is given.
    ///
    /// # Errors
    ///
    /// The address could not be opened.
    pub fn start(
        addr: SocketAddr,
        tls: Option<Arc<ServerConfig>>,
        site: Arc<dyn Site>,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let open = Open::default();
        let (stop_thread, open_thread) = (Arc::clone(&stop), Arc::clone(&open));
        let join = thread::Builder::new()
            .name("paired-listen".into())
            .spawn(move || accept(&listener, tls.as_ref(), &site, &stop_thread, &open_thread))?;
        Ok(Self {
            stop,
            join: Some(join),
            open,
            addr,
        })
    }

    /// Where it listens.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
        for (_, stream) in lock(&self.open).values() {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
    }
}

/// Lock, even after another thread panicked while holding it.
pub fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Takes a connection off the list when its thread ends, however it ends.
struct Slot(Open, u64);

impl Drop for Slot {
    fn drop(&mut self) {
        lock(&self.0).remove(&self.1);
    }
}

fn accept(
    listener: &TcpListener,
    tls: Option<&Arc<ServerConfig>>,
    site: &Arc<dyn Site>,
    stop: &AtomicBool,
    open: &Open,
) {
    let mut next = 0;
    while !stop.load(Ordering::SeqCst) {
        let Ok((stream, from)) = listener.accept() else {
            thread::sleep(Duration::from_millis(20));
            continue;
        };
        let from = from.ip();
        let Ok(copy) = stream.try_clone() else {
            continue;
        };
        {
            let mut open = lock(open);
            let same = open.values().filter(|(ip, _)| *ip == from).count();
            if open.len() >= MAX_CONNECTIONS || same >= MAX_FROM_ONE_ADDRESS {
                continue;
            }
            open.insert(next, (from, copy));
        }
        let slot = Slot(Arc::clone(open), next);
        next += 1;
        let (tls, site) = (tls.cloned(), Arc::clone(site));
        // A thread that will not start drops the connection and its slot.
        let _ = thread::Builder::new()
            .name("paired-page".into())
            .spawn(move || {
                let _slot = slot;
                let _ = talk(stream, from, tls, &*site);
            });
    }
}

fn talk(
    stream: TcpStream,
    from: IpAddr,
    tls: Option<Arc<ServerConfig>>,
    site: &dyn Site,
) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    let _ = stream.set_nodelay(true);
    let mut sock = Timed {
        stream,
        until: Instant::now() + PATIENCE,
    };
    let Some(tls) = tls else {
        return converse(&mut sock, from, site);
    };
    let mut conn = ServerConnection::new(tls).map_err(io::Error::other)?;
    while conn.is_handshaking() {
        conn.complete_io(&mut sock)?;
    }
    let mut stream = StreamOwned::new(conn, sock);
    let said = converse(&mut stream, from, site);
    stream.conn.send_close_notify();
    stream.set_until(Instant::now() + CHECK);
    let _ = stream.flush();
    said
}

/// A socket on which everything must be done by `until`, so a peer that sends
/// or reads one byte at a time cannot hold a connection.
pub(crate) struct Timed {
    pub(crate) stream: TcpStream,
    pub(crate) until: Instant,
}

impl Timed {
    fn left(&self) -> io::Result<Duration> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        Ok(left)
    }
}

impl Read for Timed {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stream.set_read_timeout(Some(self.left()?))?;
        self.stream.read(buf)
    }
}

impl Write for Timed {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.set_write_timeout(Some(self.left()?))?;
        self.stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

trait Conn: Read + Write {
    fn set_until(&mut self, until: Instant);
}

impl Conn for Timed {
    fn set_until(&mut self, until: Instant) {
        self.until = until;
    }
}

impl Conn for StreamOwned<ServerConnection, Timed> {
    fn set_until(&mut self, until: Instant) {
        self.sock.until = until;
    }
}

fn converse(conn: &mut impl Conn, from: IpAddr, site: &dyn Site) -> io::Result<()> {
    let mut got = Vec::new();
    // The last request, when its sender was let in.
    let mut guest: Option<Request> = None;
    loop {
        if got.is_empty() && !wait(conn, &mut got, guest.as_ref(), site)? {
            return Ok(());
        }
        conn.set_until(Instant::now() + PATIENCE);
        let request = match read(conn, &mut got, |r| site.room(r)) {
            Ok(request) => request,
            Err(err) if err.kind() == ErrorKind::InvalidData => {
                let reply = Reply::say("400 Bad Request", "This request was not understood");
                return write(conn, reply, site.policy(), false, true);
            }
            Err(err) => return Err(err),
        };
        let reply = site.answer(&request, from);
        let close = request.close;
        conn.set_until(Instant::now() + time_for(reply.body.len()));
        write(conn, reply, site.policy(), request.method == "HEAD", close)?;
        if close {
            return Ok(());
        }
        guest = site.known(&request).then_some(request);
    }
}

/// Wait for the first byte of a request. False when the connection is over.
fn wait(
    conn: &mut impl Conn,
    got: &mut Vec<u8>,
    guest: Option<&Request>,
    site: &dyn Site,
) -> io::Result<bool> {
    let end = Instant::now() + IDLE;
    let mut chunk = [0; 1024];
    while Instant::now() < end {
        conn.set_until(Instant::now() + CHECK);
        match conn.read(&mut chunk) {
            Ok(0) => return Ok(false),
            Ok(n) => {
                got.extend_from_slice(&chunk[..n]);
                return Ok(true);
            }
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if guest.is_some_and(|request| !site.known(request)) {
                    return Ok(false);
                }
            }
            Err(err) => return Err(err),
        }
    }
    Ok(false)
}

/// How long a body of `bytes` may take.
pub(crate) fn time_for(bytes: usize) -> Duration {
    PATIENCE + Duration::from_secs((bytes / BYTES_A_SECOND) as u64)
}

fn bad() -> io::Error {
    ErrorKind::InvalidData.into()
}

/// Read one request, leaving what follows it in `got`.
fn read(
    conn: &mut impl Conn,
    got: &mut Vec<u8>,
    room: impl Fn(&Request) -> usize,
) -> io::Result<Request> {
    let mut chunk = [0; 4096];
    let mut more = |conn: &mut _, got: &mut Vec<u8>| match Read::read(conn, &mut chunk)? {
        0 => Err(io::Error::from(ErrorKind::UnexpectedEof)),
        n => {
            got.extend_from_slice(&chunk[..n]);
            Ok(())
        }
    };
    let head = loop {
        if let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        if got.len() > MAX_REQUEST {
            return Err(bad());
        }
        more(conn, got)?;
    };
    if head > MAX_REQUEST {
        return Err(bad());
    }
    let (mut request, length) = parse(&got[..head])?;
    let end = head + 4 + length;
    if end > MAX_REQUEST {
        if length > room(&request) {
            return Err(bad());
        }
        conn.set_until(Instant::now() + time_for(length));
    }
    while got.len() < end {
        more(conn, got)?;
    }
    request.body = got[head + 4..end].to_vec();
    got.drain(..end);
    Ok(request)
}

/// The request line and headers, and the length of the body.
fn parse(head: &[u8]) -> io::Result<(Request, usize)> {
    let head = std::str::from_utf8(head).map_err(|_| bad())?;
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(target), Some("HTTP/1.1"), None) =
        (first.next(), first.next(), first.next(), first.next())
    else {
        return Err(bad());
    };
    let mut headers: HashMap<String, &str> = HashMap::new();
    for line in lines {
        let (name, value) = line.split_once(':').ok_or_else(bad)?;
        let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if name.is_empty() || !name.chars().all(plain) || value.contains(['\r', '\n', '\0']) {
            return Err(bad());
        }
        let name = name.to_ascii_lowercase();
        // Said twice, two readers could each believe a different one.
        let once = ["host", "origin", "content-length", "cookie", "content-type"];
        if headers.insert(name.clone(), value.trim()).is_some() && once.contains(&&*name) {
            return Err(bad());
        }
    }
    if headers.contains_key("transfer-encoding") {
        return Err(bad());
    }
    let length = match headers.get("content-length") {
        Some(text) if text.bytes().all(|b| b.is_ascii_digit()) => {
            text.parse().map_err(|_| bad())?
        }
        Some(_) => return Err(bad()),
        None => 0,
    };
    let owned = |name: &str| headers.get(name).map(ToString::to_string);
    let request = Request {
        method: method.into(),
        path: target.split('?').next().unwrap_or_default().into(),
        host: owned("host").unwrap_or_default(),
        origin: owned("origin"),
        cookie: owned("cookie"),
        json: headers
            .get("content-type")
            .is_some_and(|kind| kind.split(';').next() == Some("application/json")),
        body: Vec::new(),
        close: headers
            .get("connection")
            .is_some_and(|v| v.eq_ignore_ascii_case("close")),
    };
    Ok((request, length))
}

fn write(
    conn: &mut impl Write,
    reply: Reply,
    policy: &str,
    head_only: bool,
    close: bool,
) -> io::Result<()> {
    let cookie = reply
        .cookie
        .map(|c| format!("Set-Cookie: {c}\r\n"))
        .unwrap_or_default();
    let head = format!(
        "HTTP/1.1 {}\r\n\
         Content-Type: {}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         Content-Security-Policy: {policy}\r\n\
         Cross-Origin-Opener-Policy: same-origin\r\n\
         Cross-Origin-Resource-Policy: same-origin\r\n\
         Referrer-Policy: no-referrer\r\n\
         X-Content-Type-Options: nosniff\r\n\
         {cookie}Connection: {}\r\n\r\n",
        reply.status,
        reply.kind,
        reply.body.len(),
        if close { "close" } else { "keep-alive" },
    );
    let mut bytes = head.into_bytes();
    if !head_only {
        bytes.extend_from_slice(&reply.body);
    }
    conn.write_all(&bytes)?;
    conn.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A request that has already arrived.
    struct Bytes<'a>(&'a [u8]);

    impl Read for Bytes<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.0.read(buf)
        }
    }

    impl Write for Bytes<'_> {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Conn for Bytes<'_> {
        fn set_until(&mut self, _: Instant) {}
    }

    fn read_bytes(bytes: &[u8], got: &mut Vec<u8>) -> io::Result<Request> {
        read(&mut Bytes(bytes), got, |_| MAX_REQUEST)
    }

    fn read_all(text: &str) -> io::Result<Request> {
        read_bytes(text.as_bytes(), &mut Vec::new())
    }

    #[test]
    fn a_request_is_read_and_the_next_one_is_kept() {
        let text = "POST /tune?x=1 HTTP/1.1\r\nHost: h\r\nCookie: a=1; b=2\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}GET ";
        let mut got = Vec::new();
        let request = read_bytes(text.as_bytes(), &mut got).unwrap();
        assert_eq!((&*request.method, &*request.path), ("POST", "/tune"));
        assert_eq!(request.cookie("b"), Some("2"));
        assert_eq!(request.cookie("c"), None);
        assert!(request.json && request.body == b"{}");
        assert_eq!(got, b"GET ");
    }

    #[test]
    fn what_could_be_read_two_ways_is_refused() {
        for headers in [
            "Host: a\r\nHost: b",
            "Host: a\r\nContent-Length: 1\r\nContent-Length: 2",
            "Host: a\r\nTransfer-Encoding: chunked",
            "Host: a\r\nContent-Length: +1",
            "Host: a\r\nContent-Length: 9000",
            "Host : a",
            "no colon",
            " folded: a",
        ] {
            let text = format!("GET / HTTP/1.1\r\n{headers}\r\n\r\n");
            let err = read_all(&text).unwrap_err();
            assert_eq!(err.kind(), ErrorKind::InvalidData, "{headers}");
        }
        for first in ["GET /", "GET  / HTTP/1.1", "GET / HTTP/1.0", "", "\0"] {
            assert!(
                read_all(&format!("{first}\r\nHost: a\r\n\r\n")).is_err(),
                "{first}"
            );
        }
        let long = format!("GET / HTTP/1.1\r\nHost: {}\r\n\r\n", "a".repeat(9000));
        assert_eq!(
            read_all(&long).unwrap_err().kind(),
            ErrorKind::InvalidData,
            "too long"
        );
    }

    #[test]
    fn a_site_may_set_its_own_policy_and_the_usual_one_is_strict() {
        struct Plain;
        impl Site for Plain {
            fn answer(&self, _: &Request, _: IpAddr) -> Reply {
                Reply::done()
            }
            fn known(&self, _: &Request) -> bool {
                true
            }
        }
        struct Own;
        impl Site for Own {
            fn answer(&self, _: &Request, _: IpAddr) -> Reply {
                Reply::done()
            }
            fn known(&self, _: &Request) -> bool {
                true
            }
            fn policy(&self) -> &'static str {
                "default-src 'self'"
            }
        }
        let sites: [(Arc<dyn Site>, &str); 2] = [
            (Arc::new(Plain), POLICY),
            (Arc::new(Own), "default-src 'self'"),
        ];
        for (site, policy) in sites {
            let here = SocketAddr::from(([127, 0, 0, 1], 0));
            let listener = Listener::start(here, None, site).unwrap();
            // A request that is refused gets it too.
            for first in ["GET / HTTP/1.1", "nonsense"] {
                let mut line = TcpStream::connect(listener.addr()).unwrap();
                write!(line, "{first}\r\nHost: a\r\nConnection: close\r\n\r\n").unwrap();
                let mut text = String::new();
                line.read_to_string(&mut text).unwrap();
                let want = format!("Content-Security-Policy: {policy}\r\n");
                assert_eq!(text.matches(&want).count(), 1, "{text}");
            }
        }
    }

    #[test]
    fn bytes_of_any_kind_never_panic() {
        // A fixed generator, so a failure can be repeated.
        let mut seed = 0x9e37_79b9_u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let base =
            b"POST /join HTTP/1.1\r\nHost: a\r\nContent-Length: 5\r\nCookie: x=y\r\n\r\nhello";
        for _ in 0..20_000 {
            let mut bytes = base.to_vec();
            for _ in 0..next() % 6 {
                let at = next() as usize % bytes.len();
                match next() % 3 {
                    0 => bytes[at] = next() as u8,
                    1 => drop(bytes.remove(at)),
                    _ => bytes.insert(at, b"\r\n: \0\xff"[next() as usize % 6]),
                }
            }
            let _ = read_bytes(&bytes, &mut Vec::new());
        }
    }
}
