//! `fathomsdr window`: a live receiver in the app view.
//!
//! The app view reads a recording a piece at a time. This keeps the last
//! part of what a receiver gives as if it were one, and hands out pieces of
//! it to the page over HTTP, together with the page itself. Nothing but this
//! computer can connect, and a page from elsewhere can neither read nor
//! change anything: see [`trusted`].

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};

use fathomsdr_core::{encode, Block, Control, Datatype, Recording, Segment};
use serde_json::{json, Value};
use tiny_http::{Header, Method, Request, Response, Server};

use crate::live::{Input, OPTIONS};
use crate::{split_flags, Flag, USAGE};

/// The app view's own port, so that what a browser keeps for it stays.
const USUAL: &str = "127.0.0.1:43122";
/// What is kept to go back to: no more than either.
const KEPT_BYTES: usize = 256 << 20;
const KEPT_S: f64 = 600.0;
/// Requests answered at once. The page asks from several threads.
const HANDS: usize = 12;
/// Samples given in one answer at most.
const PIECE: u64 = 1 << 22;
/// Receivers whose rate can be changed here. The others have their own.
const ANY_RATE: [&str; 3] = ["test", "rtl", "soapy"];

/// The last part of what a receiver gave.
struct Kept {
    recording: Recording,
    bytes: VecDeque<u8>,
    most: usize,
    /// Sample number of the first one kept.
    first: u64,
    epoch: Option<usize>,
}

impl Kept {
    fn new(datatype: Datatype, sample_rate: f64) -> Self {
        let size = datatype.sample_bytes();
        let most = (KEPT_BYTES / size).min((sample_rate * KEPT_S) as usize) * size;
        Self {
            recording: Recording {
                datatype,
                sample_rate,
                segments: Vec::new(),
            },
            bytes: VecDeque::new(),
            most,
            first: 0,
            epoch: None,
        }
    }

    fn size(&self) -> usize {
        self.recording.datatype.sample_bytes()
    }

    fn end(&self) -> u64 {
        self.first + (self.bytes.len() / self.size()) as u64
    }

    fn push(&mut self, block: &Block) {
        if self.epoch != Some(block.epoch) {
            self.epoch = Some(block.epoch);
            self.recording.segments.push(Segment {
                sample_start: self.end(),
                frequency_hz: block.center_hz,
                utc_ns: block.utc_ns,
                gain_db: block.gain_db,
                marked_discontinuity: block.discontinuity,
            });
        }
        let mut bytes = Vec::new();
        encode(self.recording.datatype, &block.samples, &mut bytes);
        self.bytes.extend(bytes);
        let over = self.bytes.len().saturating_sub(self.most);
        if over > 0 {
            let gone = over.div_ceil(self.size());
            self.bytes.drain(..gone * self.size());
            self.first += gone as u64;
            let segments = &mut self.recording.segments;
            let past = segments.partition_point(|s| s.sample_start <= self.first);
            segments.drain(..past.saturating_sub(1));
        }
    }

    /// As SigMF, whose first capture has to start at 0. So the first one
    /// here does too, with the time it would have had then.
    fn meta(&self) -> Result<String, String> {
        let mut recording = self.recording.clone();
        if let Some(first) = recording.segments.first_mut() {
            let before = first.sample_start as f64 / recording.sample_rate * 1e9;
            first.utc_ns = first.utc_ns.map(|utc| utc - before.round() as i128);
            first.sample_start = 0;
        }
        recording.to_sigmf_meta().map_err(|err| err.to_string())
    }

    fn piece(&self, from: u64, to: u64) -> Option<Vec<u8>> {
        if from < self.first || to > self.end() || from > to || to - from > PIECE {
            return None;
        }
        let at = |sample: u64| (sample - self.first) as usize * self.size();
        Some(self.bytes.range(at(from)..at(to)).copied().collect())
    }
}

/// A receiver that runs, and what it gave.
struct Running {
    /// Another one for each time it was opened.
    id: u64,
    kept: Arc<Mutex<Kept>>,
    ended: Arc<Mutex<Option<String>>>,
    control: Option<Control>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Running {
    fn start(input: Input, id: u64) -> Self {
        let kept = Arc::new(Mutex::new(Kept::new(input.datatype(), input.sample_rate())));
        let ended = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let (blocks, control) = input.shown_blocks();
        let (to, why, stopped) = (kept.clone(), ended.clone(), stop.clone());
        let thread = thread::spawn(move || {
            let mut blocks = blocks;
            let reason = loop {
                if stopped.load(Ordering::SeqCst) {
                    return;
                }
                match blocks.next() {
                    Some(Ok(block)) => locked(&to).push(&block),
                    Some(Err(why)) => break why,
                    None => break "the time it was asked for is over".into(),
                }
            };
            eprintln!("the receiver ended: {reason}");
            *locked(&why) = Some(reason);
        });
        Self {
            id,
            kept,
            ended,
            control,
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for Running {
    /// The receiver is free again after this.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn locked<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Window {
    /// `live:NAME` and its options, as they are now.
    from: String,
    options: Mutex<Vec<(String, String)>>,
    /// None only while it is opened again.
    running: Mutex<Option<Running>>,
    page: PathBuf,
}

impl Window {
    fn kind(&self) -> &str {
        let name = self.from.strip_prefix("live:").unwrap_or(&self.from);
        name.split('=').next().unwrap_or_default()
    }

    fn open(&self, options: &[(String, String)], id: u64) -> Result<Running, String> {
        let mut flags: Vec<Flag<'_>> = options
            .iter()
            .map(|(flag, value)| (flag.as_str(), Some(value.as_str())))
            .collect();
        Ok(Running::start(
            Input::open(&self.from, None, &mut flags)?,
            id,
        ))
    }

    fn state(&self) -> Result<Value, String> {
        let running = locked(&self.running);
        let running = running.as_ref().ok_or("the receiver is being opened")?;
        let ended = locked(&running.ended).clone();
        let kept = locked(&running.kept);
        if kept.recording.segments.is_empty() {
            return Err(ended.unwrap_or("nothing has arrived yet".into()));
        }
        Ok(json!({
            "id": running.id,
            "name": self.from.strip_prefix("live:"),
            "first": kept.first,
            "end": kept.end(),
            "meta": kept.meta()?,
            "ended": ended,
            // A sound input is tuned at the radio before it.
            "tunes": running.control.is_some() && self.kind() != "sound",
            "anyRate": ANY_RATE.contains(&self.kind()),
        }))
    }

    /// `id`, `from` and `to` of a query.
    fn samples(&self, query: &str) -> Option<Vec<u8>> {
        let number = |name: &str| -> Option<u64> {
            let mut pairs = query.split('&').filter_map(|pair| pair.split_once('='));
            pairs.find(|(n, _)| *n == name)?.1.parse().ok()
        };
        let (id, from, to) = (number("id")?, number("from")?, number("to")?);
        let kept = {
            let running = locked(&self.running);
            running.as_ref().filter(|r| r.id == id)?.kept.clone()
        };
        let piece = locked(&kept).piece(from, to);
        piece
    }

    /// Do one change and say what is so now.
    fn change(&self, asked: &Value) -> Result<Value, String> {
        if let Some(rate) = asked.get("rate") {
            return self.change_rate(rate.as_f64().ok_or("the rate is not a number")?);
        }
        let control = {
            let running = locked(&self.running);
            running.as_ref().and_then(|r| r.control.clone())
        };
        let control = control.ok_or("the receiver is being opened")?;
        if let Some(hz) = asked.get("centerHz") {
            let hz = hz.as_f64().ok_or("the frequency is not a number")?;
            return Ok(json!({ "centerHz": control.try_tune(hz)? }));
        }
        match asked.get("gainDb") {
            Some(Value::Null) => Ok(json!({ "gainDb": control.try_gain(None)? })),
            Some(db) => {
                let db = db.as_f64().ok_or("the gain is not a number")?;
                Ok(json!({ "gainDb": control.try_gain(Some(db))? }))
            }
            None => Err("nothing was asked for".into()),
        }
    }

    /// A receiver changes its rate by being opened again. When it refuses,
    /// it goes on as it was.
    fn change_rate(&self, rate: f64) -> Result<Value, String> {
        if !ANY_RATE.contains(&self.kind()) {
            return Err("this receiver has one rate".into());
        }
        let mut options = locked(&self.options);
        let mut running = locked(&self.running);
        let old = running.take().ok_or("the receiver is being opened")?;
        let id = old.id + 1;
        let now = {
            let kept = locked(&old.kept);
            kept.recording.segments.last().cloned()
        };
        drop(old);
        // Where it is now, and not where it began.
        if let Some(now) = now {
            options.retain(|(flag, _)| flag != "--center" && flag != "--gain");
            let center = now.frequency_hz.unwrap_or_default();
            options.push(("--center".into(), center.to_string()));
            if let Some(db) = now.gain_db {
                options.push(("--gain".into(), db.to_string()));
            }
        }
        let mut wanted = options.clone();
        wanted.retain(|(flag, _)| flag != "--rate-in");
        wanted.push(("--rate-in".into(), rate.to_string()));
        match self.open(&wanted, id) {
            Ok(new) => {
                *running = Some(new);
                *options = wanted;
                Ok(json!({ "rate": rate }))
            }
            Err(why) => {
                *running = Some(self.open(&options, id)?);
                Err(why)
            }
        }
    }

    /// A file of the page, and what it is.
    fn file(&self, path: &str) -> Option<(Vec<u8>, &'static str)> {
        let path = match path {
            "/" => "index.html",
            _ => path.strip_prefix('/')?,
        };
        let plain = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
        let fits = |part: &str| !part.starts_with('.') && part.chars().all(plain);
        if !path.split('/').all(|part| !part.is_empty() && fits(part)) {
            return None;
        }
        let kind = match path.rsplit('.').next()? {
            "html" => "text/html; charset=utf-8",
            "js" => "text/javascript",
            "css" => "text/css",
            "wasm" => "application/wasm",
            "svg" => "image/svg+xml",
            "png" => "image/png",
            "woff2" => "font/woff2",
            _ => "application/octet-stream",
        };
        Some((std::fs::read(self.page.join(path)).ok()?, kind))
    }
}

/// Whether a request comes from this page. A page from elsewhere can reach
/// this port in the same browser. Its requests name its own site, either as
/// the host, when its name was made to point here, or as the origin.
fn trusted(port: u16, host: Option<&str>, origin: Option<&str>, changes: bool) -> bool {
    let own = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    let Some(host) = host.filter(|host| own.iter().any(|o| o == host)) else {
        return false;
    };
    match origin {
        Some(origin) => origin.strip_prefix("http://") == Some(host),
        None => !changes,
    }
}

fn answer(window: &Window, port: u16, mut request: Request) {
    let value = |name: &'static str| {
        let mut all = request.headers().iter();
        let found = all.find(|h| h.field.equiv(name));
        found.map(|h| h.value.as_str().to_owned())
    };
    let changes = *request.method() != Method::Get;
    let (host, origin) = (value("Host"), value("Origin"));
    let url = request.url().to_owned();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    const JSON: &str = "application/json";
    const TEXT: &str = "text/plain; charset=utf-8";
    let told = |said: Result<Value, String>| match said {
        Ok(said) => (200, said.to_string().into_bytes(), JSON),
        Err(why) => (409, why.into_bytes(), TEXT),
    };
    let (status, body, kind) = if !trusted(port, host.as_deref(), origin.as_deref(), changes) {
        (403, b"only for the page of this program".to_vec(), TEXT)
    } else if changes && !(*request.method() == Method::Post && path == "/change") {
        (405, Vec::new(), TEXT)
    } else {
        match path {
            "/change" if changes => {
                let mut text = String::new();
                let read = std::io::Read::take(request.as_reader(), 4_096);
                let read = std::io::Read::read_to_string(&mut { read }, &mut text);
                let asked = read.ok().and_then(|_| serde_json::from_str(&text).ok());
                told(
                    asked
                        .ok_or("not understood".into())
                        .and_then(|a| window.change(&a)),
                )
            }
            "/live" => told(window.state()),
            "/samples" => match window.samples(query) {
                Some(bytes) => (200, bytes, "application/octet-stream"),
                None => (410, b"no longer kept".to_vec(), TEXT),
            },
            _ => match window.file(path) {
                Some((bytes, kind)) => (200, bytes, kind),
                None => (404, Vec::new(), TEXT),
            },
        }
    };
    let mut response = Response::from_data(body).with_status_code(status);
    for (name, value) in [
        ("Content-Type", kind),
        ("Cache-Control", "no-store"),
        ("X-Content-Type-Options", "nosniff"),
        ("X-Frame-Options", "DENY"),
    ] {
        if let Ok(header) = Header::from_bytes(name, value) {
            response.add_header(header);
        }
    }
    let _ = request.respond(response);
}

/// Where the built page is: where the operator says, beside the program, or
/// where `npm run build` puts it.
fn page(said: Option<&str>) -> Result<PathBuf, String> {
    let whole = |dir: &Path| dir.join("index.html").is_file();
    if let Some(dir) = said {
        return Some(PathBuf::from(dir))
            .filter(|dir| whole(dir))
            .ok_or_else(|| format!("{dir} does not have the built page"));
    }
    let beside = std::env::current_exe().ok();
    let beside = beside.and_then(|exe| Some(exe.parent()?.join("page")));
    let mut places = beside.into_iter().chain([PathBuf::from("dist")]);
    places
        .find(|dir| whole(dir))
        .ok_or_else(|| "the page is not built. Run npm run build, or name it with --page".into())
}

/// `fathomsdr window live:NAME [--listen ADDRESS] [--page DIR]`.
pub fn window(from: &str, args: &[String]) -> Result<(), String> {
    let known = [&OPTIONS[..], &["--listen", "--page"]].concat();
    let (positional, flags) = split_flags(args, &known, &[])?;
    if !positional.is_empty() {
        return Err(USAGE.into());
    }
    if !from.starts_with("live:") {
        return Err("window takes a live receiver. Open a recording in the window itself".into());
    }
    if flags.iter().any(|(flag, _)| *flag == "--control") {
        return Err("--control does not apply here".into());
    }
    let own = |name: &str| {
        let found = flags.iter().rev().find(|(flag, _)| *flag == name);
        found.and_then(|(_, value)| *value)
    };
    let addr: SocketAddr = own("--listen")
        .unwrap_or(USUAL)
        .parse()
        .ok()
        .filter(|addr: &SocketAddr| addr.ip() == std::net::Ipv4Addr::LOCALHOST)
        .ok_or("--listen takes an address such as 127.0.0.1:43122")?;
    let page = page(own("--page"))?;
    let options: Vec<(String, String)> = flags
        .iter()
        .filter(|(flag, _)| OPTIONS.contains(flag))
        .map(|(flag, value)| ((*flag).into(), value.unwrap_or_default().into()))
        .collect();
    // Before the receiver is opened, which another window may have.
    let server = Server::http(addr).map_err(|err| format!("{addr}: {err}"))?;
    let port = server.server_addr().to_ip().map_or(0, |addr| addr.port());
    let window = Window {
        from: from.into(),
        options: Mutex::new(Vec::new()),
        running: Mutex::new(None),
        page,
    };
    let running = window.open(&options, 1)?;
    *locked(&window.options) = options;
    *locked(&window.running) = Some(running);
    println!("open http://127.0.0.1:{port} in a browser on this computer. Ctrl+C ends it");
    thread::scope(|scope| {
        for _ in 0..HANDS {
            scope.spawn(|| {
                while let Ok(request) = server.recv() {
                    answer(&window, port, request);
                }
            });
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(epoch: usize, center_hz: f64, value: f32, samples: usize) -> Block {
        Block {
            epoch,
            start_sample: 0,
            center_hz: Some(center_hz),
            sample_rate: 8_000.0,
            utc_ns: Some(1_000_000_000_000),
            gain_db: None,
            discontinuity: true,
            clipped: 0,
            samples: vec![[value; 2]; samples],
        }
    }

    #[test]
    fn the_oldest_goes_and_the_rest_keeps_its_place_and_time() {
        let mut kept = Kept::new(Datatype::Ci8, 8_000.0);
        kept.most = 2 * 1_000;
        kept.push(&block(0, 1e6, 0.0, 600));
        kept.push(&block(1, 2e6, 0.5, 600));
        assert_eq!((kept.first, kept.end()), (200, 1_200));
        assert!(kept.piece(199, 300).is_none() && kept.piece(300, 1_201).is_none());
        assert!(kept.piece(300, 250).is_none());
        assert_eq!(kept.piece(599, 601).unwrap(), [0, 0, 64, 64]);
        let read = |kept: &Kept| Recording::from_sigmf_meta(&kept.meta().unwrap()).unwrap();
        assert_eq!(read(&kept).segments[1].sample_start, 600);
        kept.push(&block(1, 2e6, 0.5, 600));
        // Only the second tuning is left. Sample 600 was the first of it.
        let left = read(&kept).segments;
        assert_eq!((left.len(), left[0].frequency_hz), (1, Some(2e6)));
        assert_eq!(left[0].utc_ns, Some(1_000_000_000_000 - 75_000_000));
    }

    #[test]
    fn only_its_own_page_is_answered() {
        let own = Some("127.0.0.1:43122");
        assert!(trusted(43122, own, None, false));
        assert!(trusted(43122, own, Some("http://127.0.0.1:43122"), true));
        for (host, origin, changes) in [
            (None, None, false),
            (Some("evil.example:43122"), None, false),
            (own, Some("http://evil.example"), false),
            (own, Some("null"), true),
            (own, Some("http://localhost:43122"), true),
            (own, None, true),
        ] {
            assert!(
                !trusted(43122, host, origin, changes),
                "{host:?} {origin:?}"
            );
        }
    }
}
