// SPDX-License-Identifier: GPL-2.0-or-later

//! The map, the spot list or the log on a TV, a phone or another screen.
//!
//! The window hands over what is to be seen: a picture of the map and the lines
//! of the list. A screen opens one page in its browser, shows a code to the
//! operator once, and then only looks. A screen that shows the log reads it a
//! page at a time and can search it. A screen that the operator chose for it
//! can also add a contact to the log. Nothing here corrects or deletes one, or
//! changes the filters or the radio.
//!
//! It listens at one address the operator chose: a private one, over TLS and
//! only while this computer has it, or loopback for another screen of the same
//! computer. Each screen is accepted by the operator and shown the map, the
//! list, both, the log or nothing.

use std::collections::{HashMap, VecDeque};
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathom_pairing::http::{lock, Listener, Reply, Request, Site};
use fathom_pairing::registry::{Holder, Registry};
use fathom_pairing::{address, identity, secret};
use serde::{Deserialize, Serialize};

/// The port, unless the operator chooses another.
pub const DEFAULT_PORT: u16 = 7340;
/// The largest picture of the map.
pub const MAX_MAP: usize = 8 * 1024 * 1024;
/// The most lines of the list.
pub const MAX_SPOTS: usize = 60;
/// Longest text in one place of a line.
const MAX_TEXT: usize = 80;
/// The most contacts that one screen is sent at once.
pub const MAX_CONTACTS: usize = 500;
/// How many it is sent when it asks for no more.
const CONTACTS: usize = 50;
/// The keys of added contacts that are remembered.
const KEYS: usize = 200;
/// A screen asks every two seconds. One this quiet is gone.
const GONE: Duration = Duration::from_secs(15);
/// How often the network address is looked at.
const LOOK: Duration = Duration::from_secs(1);
/// A browser keeps a cookie at most 400 days.
const COOKIE_S: u64 = 400 * 24 * 60 * 60;

/// What a screen shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Show {
    /// The map beside the list.
    #[default]
    Both,
    /// The map alone.
    Map,
    /// The list alone.
    Spots,
    /// The contacts in the log, and nothing else.
    Log,
    /// The contacts in the log, and a form that adds one.
    Write,
    /// Nothing for now.
    Nothing,
}

/// One line of the list, as text.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub call: String,
    /// In MHz.
    pub mhz: String,
    pub mode: String,
    /// The entity, park or summit.
    pub place: String,
    /// Why it matters to the operator.
    pub why: String,
    /// UTC milliseconds.
    pub heard_ms: i64,
}

/// One contact of the log, as text. Names, notes and the operator's own place
/// stay out of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Contact {
    /// `2026-12-17`
    pub date: String,
    /// `1944`
    pub time: String,
    pub call: String,
    pub band: String,
    pub mode: String,
    pub sent: String,
    pub received: String,
    /// The park, summit or other reference of the other station.
    pub place: String,
}

/// Finds the newest contacts that match a text, at most so many. An empty text
/// matches all.
pub type Log = Box<dyn Fn(&str, usize) -> Result<Vec<Contact>, String> + Send + Sync>;

/// A contact that a screen wants to add, as typed there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// Made by the page for each contact. The same one is never added twice.
    pub key: String,
    pub call: String,
    pub mhz: String,
    pub mode: String,
    pub sent: String,
    pub received: String,
    /// The park or summit of the other station.
    pub place: String,
    pub note: String,
    /// Add it although the log has this station on the band and in the mode.
    pub again: bool,
}

/// What became of an [`Entry`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "text")]
pub enum Written {
    Saved(String),
    /// The log has it. The operator has to say that it is another contact.
    Dupe(String),
    Refused(String),
}

/// The radio as it stands, for a screen that adds contacts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Dial {
    pub mhz: String,
    pub mode: String,
}

/// The logbook behind the page.
pub struct Book {
    pub log: Log,
    pub write: Box<dyn Fn(&Entry) -> Written + Send + Sync>,
    /// None while the radio is not known.
    pub dial: Box<dyn Fn() -> Option<Dial> + Send + Sync>,
}

/// A screen that was accepted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Screen {
    pub id: String,
    pub name: String,
    pub show: Show,
    /// It asked within the last seconds.
    pub here: bool,
}

/// A screen that waits for the operator.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Asking {
    pub id: String,
    pub name: String,
    pub from: String,
}

/// The open code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Invitation {
    pub code: String,
    pub seconds: u64,
}

/// Everything the window shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct View {
    /// What to open on the screen.
    pub address: String,
    /// Of the certificate. None on this computer, where there is none.
    pub fingerprint: Option<String>,
    /// Why it no longer listens, or could not save.
    pub problem: Option<String>,
    pub invitation: Option<Invitation>,
    pub asking: Vec<Asking>,
    pub screens: Vec<Screen>,
}

/// What is kept beside the screens: what each one shows.
#[derive(Default, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    shows: HashMap<String, Show>,
}

/// What the window handed over last.
#[derive(Default)]
struct Shown {
    map: Arc<Vec<u8>>,
    /// Counts the pictures, so a screen fetches each one once.
    version: u64,
    spots: Vec<Line>,
    at: Option<Instant>,
}

struct Inner {
    listen: SocketAddr,
    /// Where it really listens, once it does.
    addr: Mutex<SocketAddr>,
    fingerprint: Option<String>,
    registry: Mutex<Registry<Kept>>,
    seen: Mutex<HashMap<String, Instant>>,
    shown: Mutex<Shown>,
    problem: Mutex<Option<String>>,
    book: Book,
    /// The keys of the newest contacts that were added, and what was said.
    written: Mutex<VecDeque<(String, Written)>>,
}

/// The running page. Drop closes it on every screen.
pub struct Screens {
    inner: Arc<Inner>,
    stop: Arc<AtomicBool>,
    watch: Option<JoinHandle<()>>,
}

impl Screens {
    /// Listen at `listen` and keep the accepted screens in `dir`. `book` is asked
    /// only for a screen that shows the log.
    ///
    /// # Errors
    ///
    /// The text says why it cannot: the address is public or not here, or the
    /// folder cannot be used.
    pub fn start(listen: SocketAddr, dir: &Path, book: Book) -> Result<Self, String> {
        let own = listen.ip().is_loopback();
        if let Some(problem) = address::problem(listen).filter(|_| !own) {
            return Err(problem);
        }
        Self::start_where(listen, dir, book, own, address::present)
    }

    fn start_where(
        listen: SocketAddr,
        dir: &Path,
        book: Book,
        // Another screen of this computer: no certificate, and always here.
        own: bool,
        present: fn(IpAddr) -> bool,
    ) -> Result<Self, String> {
        let mut registry: Registry<Kept> =
            Registry::open(dir, "screens").map_err(|e| format!("{}: {e}", dir.display()))?;
        let (tls, fingerprint) = if own {
            (None, None)
        } else {
            let (tls, certificate) = identity::tls(&registry.identity(listen.ip())?)?;
            (Some(tls), Some(secret::fingerprint(&certificate)))
        };
        let inner = Arc::new(Inner {
            listen,
            addr: Mutex::new(listen),
            fingerprint,
            registry: Mutex::new(registry),
            seen: Mutex::default(),
            shown: Mutex::default(),
            problem: Mutex::default(),
            book,
            written: Mutex::default(),
        });
        let listener =
            Listener::start(listen, tls, Arc::clone(&inner) as _).map_err(|e| match e.kind() {
                ErrorKind::AddrNotAvailable => {
                    format!("this computer does not have {} now", listen.ip())
                }
                ErrorKind::AddrInUse => format!("another program uses {listen}"),
                _ => format!("{listen}: {e}"),
            })?;
        *lock(&inner.addr) = listener.addr();
        let stop = Arc::new(AtomicBool::new(false));
        let (stopped, of) = (Arc::clone(&stop), Arc::clone(&inner));
        let watch = thread::Builder::new()
            .name("screens-watch".into())
            .spawn(move || watch(&of, listener, &stopped, present))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            inner,
            stop,
            watch: Some(watch),
        })
    }

    /// Where it listens.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        *lock(&self.inner.addr)
    }

    /// Show this from now on. Without a `map` the last picture stays.
    ///
    /// # Errors
    ///
    /// The picture is no SVG, or too large.
    pub fn show(&self, map: Option<String>, mut spots: Vec<Line>) -> Result<(), String> {
        if let Some(map) = &map {
            if !map.starts_with("<svg ") || map.len() > MAX_MAP {
                return Err("this is no picture of the map".into());
            }
        }
        spots.truncate(MAX_SPOTS);
        for line in &mut spots {
            for text in [
                &mut line.call,
                &mut line.mhz,
                &mut line.mode,
                &mut line.place,
                &mut line.why,
            ] {
                if text.chars().count() > MAX_TEXT {
                    *text = text.chars().take(MAX_TEXT).collect();
                }
            }
        }
        let mut shown = lock(&self.inner.shown);
        if let Some(map) = map {
            shown.map = Arc::new(map.into_bytes());
            shown.version += 1;
        }
        shown.spots = spots;
        shown.at = Some(Instant::now());
        Ok(())
    }

    /// Open a code for one screen, or close the one that is open.
    ///
    /// # Errors
    ///
    /// The system gave no random numbers.
    pub fn invite(&self, open: bool) -> Result<(), String> {
        let mut registry = lock(&self.inner.registry);
        if open {
            return registry.open_code(Instant::now());
        }
        registry.close_code();
        Ok(())
    }

    /// Answer a screen that asks. False when it no longer does.
    #[must_use]
    pub fn decide(&self, id: &str, accept: bool) -> bool {
        lock(&self.inner.registry).decide(id, accept, Instant::now())
    }

    /// Choose what one screen shows. False when there is none.
    #[must_use]
    pub fn choose(&self, id: &str, show: Show) -> bool {
        let mut registry = lock(&self.inner.registry);
        if registry.device(id).is_none() {
            return false;
        }
        registry.extra_mut().shows.insert(id.into(), show);
        registry.save();
        true
    }

    /// Take a screen out at once. It needs a new code to come back.
    #[must_use]
    pub fn remove(&self, id: &str) -> bool {
        let mut registry = lock(&self.inner.registry);
        registry.extra_mut().shows.remove(id);
        lock(&self.inner.seen).remove(id);
        registry.remove(id)
    }

    /// Everything the window shows.
    #[must_use]
    pub fn view(&self) -> View {
        let now = Instant::now();
        let registry = lock(&self.inner.registry);
        let seen = lock(&self.inner.seen);
        let problem = lock(&self.inner.problem).clone();
        View {
            address: format!("{}://{}/", self.inner.scheme(), self.addr()),
            fingerprint: self.inner.fingerprint.clone(),
            problem: problem.or_else(|| registry.fault().map(str::to_string)),
            invitation: registry.open_code_view(now).map(|code| Invitation {
                code: code.text,
                seconds: code.left_s,
            }),
            asking: registry
                .waiting(now)
                .into_iter()
                .map(|w| Asking {
                    id: w.id,
                    name: w.name,
                    from: w.from,
                })
                .collect(),
            screens: registry
                .devices()
                .iter()
                .map(|d| Screen {
                    id: d.id.clone(),
                    name: d.name.clone(),
                    show: registry
                        .extra()
                        .shows
                        .get(&d.id)
                        .copied()
                        .unwrap_or_default(),
                    here: seen.get(&d.id).is_some_and(|at| now - *at < GONE),
                })
                .collect(),
        }
    }
}

impl Drop for Screens {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(watch) = self.watch.take() {
            watch.thread().unpark();
            let _ = watch.join();
        }
    }
}

/// Holds the listener. When the address goes away it is closed, and stays
/// closed: the same address on another network may belong to strangers.
fn watch(inner: &Inner, listener: Listener, stop: &AtomicBool, present: fn(IpAddr) -> bool) {
    let mut listener = Some(listener);
    let own = inner.fingerprint.is_none();
    while !stop.load(Ordering::SeqCst) {
        if listener.is_some() && !own && !present(inner.listen.ip()) {
            listener = None;
            let text = "This computer lost its network address, so the screens were closed";
            *lock(&inner.problem) = Some(text.into());
        }
        thread::park_timeout(LOOK);
    }
}

#[derive(Deserialize)]
struct Join {
    code: String,
    #[serde(default)]
    name: String,
}

/// Which contacts a screen wants to see.
#[derive(Default, Deserialize)]
struct Find {
    #[serde(default)]
    text: String,
    #[serde(default)]
    most: usize,
}

#[derive(Serialize)]
struct Found {
    contacts: Vec<Contact>,
    /// There are older ones.
    more: bool,
}

/// What the page asks for every two seconds.
#[derive(Default, Serialize)]
struct Status {
    state: &'static str,
    show: Option<Show>,
    /// The number of the newest picture. Zero without one.
    map: u64,
    /// Since the window handed over something.
    age_ms: Option<u64>,
    /// How long ago each line was heard goes by the clock of this computer.
    now_ms: i64,
    spots: Vec<Line>,
    /// For a screen that adds contacts.
    dial: Option<Dial>,
}

fn utc_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

impl Inner {
    fn scheme(&self) -> &'static str {
        if self.fingerprint.is_some() {
            "https"
        } else {
            "http"
        }
    }

    /// A browser takes the prefix only over TLS.
    fn cookie(&self) -> &'static str {
        if self.fingerprint.is_some() {
            "__Host-fathom-screen"
        } else {
            "fathom-screen"
        }
    }

    fn holder(&self, request: &Request) -> Option<Holder> {
        let key = request.cookie(self.cookie())?;
        lock(&self.registry).holder(key, Instant::now())
    }

    /// The screen that asks, and what it may show.
    fn screen(&self, request: &Request) -> Option<(String, Show)> {
        let Some(Holder::Device { id, .. }) = self.holder(request) else {
            return None;
        };
        let show = lock(&self.registry).extra().shows.get(&id).copied();
        Some((id, show.unwrap_or_default()))
    }

    fn status(&self, request: &Request) -> Reply {
        let mut status = Status {
            state: "out",
            now_ms: utc_ms(),
            ..Status::default()
        };
        match self.screen(request) {
            Some((id, show)) => {
                let now = Instant::now();
                lock(&self.registry).seen(&id, now);
                lock(&self.seen).insert(id, now);
                let shown = lock(&self.shown);
                status.state = "in";
                status.show = Some(show);
                status.age_ms = shown
                    .at
                    .map(|at| u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX));
                if matches!(show, Show::Both | Show::Map) {
                    status.map = shown.version;
                }
                if matches!(show, Show::Both | Show::Spots) {
                    status.spots.clone_from(&shown.spots);
                }
                drop(shown);
                if show == Show::Write {
                    status.dial = (self.book.dial)();
                }
            }
            None if self.holder(request) == Some(Holder::Waiting) => status.state = "waiting",
            None => {}
        }
        Reply::json(&status)
    }

    fn map(&self, request: &Request) -> Reply {
        match self.screen(request) {
            Some((_, Show::Both | Show::Map)) => {
                let map = Arc::clone(&lock(&self.shown).map);
                if map.is_empty() {
                    return Reply::say("404 Not Found", "No map yet");
                }
                Reply {
                    status: "200 OK",
                    kind: "image/svg+xml",
                    body: map.to_vec(),
                    cookie: None,
                }
            }
            _ => Reply::say("403 Forbidden", "This screen does not show the map"),
        }
    }

    fn contacts(&self, request: &Request) -> Reply {
        if !matches!(self.screen(request), Some((_, Show::Log | Show::Write))) {
            return Reply::say("403 Forbidden", "This screen does not show the log");
        }
        let Ok(find) = serde_json::from_slice::<Find>(&request.body) else {
            return Reply::say("400 Bad Request", "This request was not understood");
        };
        let text: String = find.text.chars().take(MAX_TEXT).collect();
        let most = find.most.clamp(CONTACTS, MAX_CONTACTS);
        match (self.book.log)(text.trim(), most + 1) {
            Ok(mut contacts) => {
                let more = contacts.len() > most;
                contacts.truncate(most);
                Reply::json(&Found { contacts, more })
            }
            Err(_) => Reply::say("500 Internal Server Error", "The log could not be read"),
        }
    }

    /// Add one contact. A page that did not hear the answer asks again with the
    /// same key, and gets the same answer.
    fn write(&self, request: &Request) -> Reply {
        if !matches!(self.screen(request), Some((_, Show::Write))) {
            return Reply::say("403 Forbidden", "This screen does not add contacts");
        }
        let Ok(entry) = serde_json::from_slice::<Entry>(&request.body) else {
            return Reply::say("400 Bad Request", "This request was not understood");
        };
        let long = |t: &String| t.chars().count() > MAX_TEXT || t.chars().any(char::is_control);
        let texts = [
            &entry.key,
            &entry.call,
            &entry.mhz,
            &entry.mode,
            &entry.sent,
            &entry.received,
            &entry.place,
            &entry.note,
        ];
        if entry.key.is_empty() || texts.into_iter().any(long) {
            return Reply::say("400 Bad Request", "A field is too long");
        }
        // Held while it is added, so two requests with one key add one.
        let mut written = lock(&self.written);
        if let Some((_, said)) = written.iter().find(|(key, _)| *key == entry.key) {
            return Reply::json(said);
        }
        let said = (self.book.write)(&entry);
        if matches!(said, Written::Saved(_)) {
            written.truncate(KEYS - 1);
            written.push_front((entry.key, said.clone()));
        }
        Reply::json(&said)
    }

    fn join(&self, request: &Request, from: IpAddr) -> Reply {
        let Ok(join) = serde_json::from_slice::<Join>(&request.body) else {
            return Reply::say("400 Bad Request", "This request was not understood");
        };
        let key = lock(&self.registry).join(&join.code, &join.name, from, Instant::now());
        match key {
            Ok(key) => {
                let secure = if self.fingerprint.is_some() {
                    " Secure;"
                } else {
                    ""
                };
                Reply::done().with_cookie(format!(
                    "{}={key}; Path=/;{secure} HttpOnly; SameSite=Strict; Max-Age={COOKIE_S}",
                    self.cookie()
                ))
            }
            Err(text) => Reply::say("403 Forbidden", &text),
        }
    }
}

impl Site for Inner {
    fn answer(&self, request: &Request, from: IpAddr) -> Reply {
        let addr = *lock(&self.addr);
        // The Host stops a website that points its own name here. The Origin
        // stops one that sends a form.
        let here = request.host == addr.to_string()
            || (addr.ip().is_loopback() && request.host == format!("localhost:{}", addr.port()));
        if !here {
            return Reply::say(
                "421 Misdirected Request",
                "Open this page at the address that FathomLogger shows",
            );
        }
        match (request.method.as_str(), request.path.as_str()) {
            ("GET" | "HEAD", "/") => {
                Reply::file("text/html; charset=utf-8", include_str!("web/index.html"))
            }
            ("GET" | "HEAD", "/screen.js") => Reply::file(
                "text/javascript; charset=utf-8",
                include_str!("web/screen.js"),
            ),
            ("GET" | "HEAD", "/screen.css") => {
                Reply::file("text/css; charset=utf-8", include_str!("web/screen.css"))
            }
            ("GET", "/status.json") => self.status(request),
            ("GET", "/map.svg") => self.map(request),
            ("POST", "/write") => {
                let own = format!("{}://{}", self.scheme(), request.host);
                if request.origin.as_deref() == Some(&own) && request.json {
                    self.write(request)
                } else {
                    Reply::say("403 Forbidden", "This did not come from this page")
                }
            }
            // Changes nothing. A search stays out of the address this way.
            ("POST", "/log.json") => {
                let own = format!("{}://{}", self.scheme(), request.host);
                if request.origin.as_deref() == Some(&own) && request.json {
                    self.contacts(request)
                } else {
                    Reply::say("403 Forbidden", "This did not come from this page")
                }
            }
            ("POST", "/join") => {
                let own = format!("{}://{}", self.scheme(), request.host);
                if request.origin.as_deref() == Some(&own) && request.json {
                    self.join(request, from)
                } else {
                    Reply::say("403 Forbidden", "This did not come from this page")
                }
            }
            _ => Reply::say("404 Not Found", "Not found"),
        }
    }

    fn known(&self, request: &Request) -> bool {
        self.holder(request).is_some()
    }
}

#[cfg(test)]
mod tests;
