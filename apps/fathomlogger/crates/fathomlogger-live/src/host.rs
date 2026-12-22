//! The coordinator: one private address, and the computers it accepted.

use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathom_pairing::http::{lock, Listener, Reply, Request, Site, MAX_REQUEST};
use fathom_pairing::registry::{Holder, Registry};
use fathom_pairing::{address, identity, secret};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::wire::{self, Ask, Compare, Compared, Join, Joined, Receipt, Standing, Take, Welcome};
use crate::{
    differing, lacking, Asking, Computer, Contacts, Invitation, Key, Log, Since, State, View, QUIET,
};

const BAD: &str = "400 Bad Request";
const UNKNOWN: &str = "401 Unauthorized";
const FORBIDDEN: &str = "403 Forbidden";
const FAILED: &str = "500 Internal Server Error";
/// How often the network address is looked at.
const LOOK: Duration = Duration::from_secs(1);
/// The longest wait for connections that are being closed.
const DRAIN: Duration = Duration::from_secs(3);

/// How to run the coordinator.
#[derive(Clone, Debug)]
pub struct HostSetup {
    /// One private address of this computer. See [`address::problem`].
    pub listen: SocketAddr,
    /// What the others call this computer.
    pub name: String,
    pub activation: Key,
    pub since: Since,
    /// Holds a folder for each activation, so an accepted computer is accepted
    /// for that one alone.
    pub dir: PathBuf,
}

/// Nothing is kept beside the computers.
#[derive(Default, Serialize, Deserialize)]
struct Nothing {}

/// What a member last showed that it has stored.
struct Seen {
    at: Instant,
    held: Option<Arc<Contacts>>,
}

struct Inner {
    setup: HostSetup,
    log: Arc<dyn Log>,
    registry: Mutex<Registry<Nothing>>,
    seen: Mutex<HashMap<String, Seen>>,
    fingerprint: String,
    /// Why it no longer listens.
    problem: Mutex<Option<String>>,
    changes: AtomicU64,
}

/// A running coordinator. Drop closes its listener and connections, and waits
/// for one that is storing contacts.
pub struct Host {
    inner: Arc<Inner>,
    stop: Arc<AtomicBool>,
    watch: Option<JoinHandle<()>>,
    addr: SocketAddr,
}

/// The folder for one activation, named after its key without telling it.
pub(crate) fn folder(dir: &Path, activation: &Key) -> PathBuf {
    let name = secret::hash(&secret::hex(activation));
    dir.join(&name[..16])
}

impl Host {
    /// Listen for the computers of one activation.
    ///
    /// # Errors
    ///
    /// The text says why it cannot: the address is public or not here, or the
    /// folder cannot be used.
    pub fn start(setup: HostSetup, log: Arc<dyn Log>) -> Result<Self, String> {
        Self::start_where(setup, log, address::present)
    }

    fn start_where(
        setup: HostSetup,
        log: Arc<dyn Log>,
        present: fn(IpAddr) -> bool,
    ) -> Result<Self, String> {
        let listen = setup.listen;
        if let Some(problem) = address::problem(listen) {
            return Err(problem);
        }
        let dir = folder(&setup.dir, &setup.activation);
        let mut registry =
            Registry::open(&dir, "coordinator").map_err(|e| format!("{}: {e}", dir.display()))?;
        let identity = registry.identity(listen.ip())?;
        let (tls, certificate) = identity::tls(&identity)?;
        let inner = Arc::new(Inner {
            setup,
            log,
            registry: Mutex::new(registry),
            seen: Mutex::default(),
            fingerprint: secret::fingerprint(&certificate),
            problem: Mutex::default(),
            changes: AtomicU64::new(0),
        });
        let listener =
            Listener::start(listen, Some(tls), Arc::clone(&inner) as _).map_err(|e| {
                match e.kind() {
                    ErrorKind::AddrNotAvailable => {
                        format!("this computer does not have {} now", listen.ip())
                    }
                    ErrorKind::AddrInUse => format!("another program uses {listen}"),
                    _ => format!("{listen}: {e}"),
                }
            })?;
        let addr = listener.addr();
        let stop = Arc::new(AtomicBool::new(false));
        let (stop_thread, inner_thread) = (Arc::clone(&stop), Arc::clone(&inner));
        let watch = thread::Builder::new()
            .name("live-watch".into())
            .spawn(move || watch(&inner_thread, listener, &stop_thread, present))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            inner,
            stop,
            watch: Some(watch),
            addr,
        })
    }

    /// Where it listens, or did.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Open a code for one computer, or close the one that is open.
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

    /// Answer a computer that asks to join. False when it no longer does.
    #[must_use]
    pub fn decide(&self, id: &str, accept: bool) -> bool {
        lock(&self.inner.registry).decide(id, accept, Instant::now())
    }

    /// Take a computer out. It keeps the contacts and the key it has.
    #[must_use]
    pub fn remove(&self, id: &str) -> bool {
        lock(&self.inner.seen).remove(id);
        lock(&self.inner.registry).remove(id)
    }

    /// Everything the window shows.
    #[must_use]
    pub fn view(&self) -> View {
        let inner = &self.inner;
        let now = Instant::now();
        let mut problem = lock(&inner.problem).clone();
        let state = if problem.is_some() {
            State::Closed
        } else {
            State::Open
        };
        let holding = inner.holding().unwrap_or_else(|e| {
            problem.get_or_insert(e);
            fathomlogger_core::FieldHolding::default()
        });
        let computers = inner.computers(&holding.contacts, None, now);
        let verified = state == State::Open
            && holding.conflicts == 0
            && problem.is_none()
            && inner.verified(&holding.contacts, now);
        let elsewhere: HashSet<[u8; 16]> = lock(&inner.seen)
            .values()
            .filter_map(|seen| seen.held.clone())
            .flat_map(|held| {
                let same = holding
                    .contacts
                    .iter()
                    .filter(|(e, s)| held.get(*e) == Some(s));
                same.map(|(event, _)| *event).collect::<Vec<_>>()
            })
            .collect();
        let registry = lock(&inner.registry);
        if let Some(fault) = registry.fault() {
            problem.get_or_insert_with(|| fault.to_string());
        }
        View {
            state,
            problem,
            address: self.addr.to_string(),
            fingerprint: Some(inner.fingerprint.clone()),
            lead: inner.setup.name.clone(),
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
            computers,
            shared: holding.contacts.len(),
            only_here: holding.contacts.len() - elsewhere.len(),
            conflicts: holding.conflicts,
            verified,
            changes: inner.changes.load(Ordering::SeqCst),
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(watch) = self.watch.take() {
            watch.thread().unpark();
            let _ = watch.join();
        }
        // A connection may be storing contacts at this moment. Once this
        // returns, nothing more arrives in the log.
        let end = Instant::now() + DRAIN;
        while Arc::strong_count(&self.inner) > 1 && Instant::now() < end {
            thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Holds the listener. When the address goes away it is closed, and stays
/// closed: the same address on another network may belong to strangers.
fn watch(inner: &Inner, listener: Listener, stop: &AtomicBool, present: fn(IpAddr) -> bool) {
    let mut listener = Some(listener);
    while !stop.load(Ordering::SeqCst) {
        if listener.is_some() && !present(inner.setup.listen.ip()) {
            listener = None;
            let text = "This computer lost its network address, so sharing was closed";
            *lock(&inner.problem) = Some(text.into());
            lock(&inner.registry).log("closed: the address went away", "", None);
        }
        thread::park_timeout(LOOK);
    }
}

fn body<T: DeserializeOwned>(request: &Request) -> Result<T, Reply> {
    serde_json::from_slice(&request.body)
        .map_err(|_| Reply::say(BAD, "This request was not understood"))
}

fn same_protocol(theirs: u32) -> Result<(), Reply> {
    if theirs == wire::PROTOCOL {
        return Ok(());
    }
    Err(Reply::say(
        BAD,
        "The coordinator runs another release. Put the same one on every computer",
    ))
}

impl Inner {
    fn holding(&self) -> Result<fathomlogger_core::FieldHolding, String> {
        self.log.holding(&self.setup.activation, self.setup.since)
    }

    fn holder(&self, request: &Request) -> Option<Holder> {
        let key = request.cookie(wire::COOKIE)?;
        lock(&self.registry).holder(key, Instant::now())
    }

    /// The accepted computer that sent `request`.
    fn member(&self, request: &Request) -> Result<String, Reply> {
        match self.holder(request) {
            Some(Holder::Device { id, .. }) => {
                let now = Instant::now();
                lock(&self.registry).seen(&id, now);
                lock(&self.seen)
                    .entry(id.clone())
                    .and_modify(|seen| seen.at = now)
                    .or_insert(Seen {
                        at: now,
                        held: None,
                    });
                Ok(id)
            }
            Some(Holder::Waiting) => Err(Reply::say(FORBIDDEN, "Not accepted yet")),
            None => Err(Reply::say(
                UNKNOWN,
                "The coordinator does not know this computer",
            )),
        }
    }

    fn showed(&self, id: &str, held: Contacts) {
        // A computer removed meanwhile does not come back.
        if let Some(seen) = lock(&self.seen).get_mut(id) {
            seen.held = Some(Arc::new(held));
        }
    }

    fn computers(&self, mine: &Contacts, asks: Option<&str>, now: Instant) -> Vec<Computer> {
        let registry = lock(&self.registry);
        let seen = lock(&self.seen);
        registry
            .devices()
            .iter()
            .map(|device| {
                let seen = seen.get(&device.id);
                Computer {
                    id: device.id.clone(),
                    name: device.name.clone(),
                    behind: seen
                        .and_then(|s| s.held.as_ref())
                        .map(|held| lacking(mine, held)),
                    heard: seen.map(|s| now.saturating_duration_since(s.at).as_secs()),
                    own: asks == Some(&device.id),
                }
            })
            .collect()
    }

    /// Every accepted computer has exactly `mine` and was heard from just now.
    fn verified(&self, mine: &Contacts, now: Instant) -> bool {
        let registry = lock(&self.registry);
        let seen = lock(&self.seen);
        let devices = registry.devices();
        !devices.is_empty()
            && devices.iter().all(|device| {
                seen.get(&device.id).is_some_and(|s| {
                    now.saturating_duration_since(s.at) <= QUIET && s.held.as_deref() == Some(mine)
                })
            })
    }

    fn join(&self, request: &Request, from: IpAddr) -> Result<Reply, Reply> {
        let join: Join = body(request)?;
        same_protocol(join.protocol)?;
        let key = lock(&self.registry)
            .join(&join.code, &join.name, from, Instant::now())
            .map_err(|text| Reply::say(FORBIDDEN, &text))?;
        Ok(Reply::json(&Joined { key }))
    }

    fn welcome(&self, request: &Request) -> Result<Reply, Reply> {
        let activation = match self.holder(request) {
            Some(Holder::Waiting) => None,
            _ => {
                self.member(request)?;
                Some(secret::hex(&self.setup.activation))
            }
        };
        Ok(Reply::json(&Welcome {
            activation,
            lead: self.setup.name.clone(),
        }))
    }

    fn state(&self, request: &Request) -> Result<Reply, Reply> {
        let id = self.member(request)?;
        let ask: Ask = body(request)?;
        same_protocol(ask.protocol)?;
        let holding = self.holding().map_err(|e| Reply::say(FAILED, &e))?;
        let sum = wire::sum(&holding.contacts);
        if sum == ask.sum {
            self.showed(&id, holding.contacts.clone());
        }
        let now = Instant::now();
        Ok(Reply::json(&Standing {
            sum,
            computers: self.computers(&holding.contacts, Some(&id), now),
            verified: holding.conflicts == 0 && self.verified(&holding.contacts, now),
        }))
    }

    fn compare(&self, request: &Request) -> Result<Reply, Reply> {
        let id = self.member(request)?;
        let compare: Compare = body(request)?;
        let theirs = wire::contacts(&compare.held)
            .ok_or_else(|| Reply::say(BAD, "This request was not understood"))?;
        let mine = self.holding().map_err(|e| Reply::say(FAILED, &e))?.contacts;
        let send: Vec<[u8; 16]> = differing(&mine, &theirs).copied().collect();
        let records = self
            .log
            .records(&self.setup.activation, send, wire::BATCH)
            .map_err(|e| Reply::say(FAILED, &e))?;
        let want = differing(&theirs, &mine).map(|e| secret::hex(e)).collect();
        self.showed(&id, theirs);
        Ok(Reply::json(&Compared { want, records }))
    }

    fn take(&self, request: &Request) -> Result<Reply, Reply> {
        self.member(request)?;
        let take: Take = body(request)?;
        let taken = self
            .log
            .take(&self.setup.activation, take.records)
            .map_err(|e| Reply::say(FAILED, &e))?;
        if taken.added + taken.updated > 0 {
            self.changes.fetch_add(1, Ordering::SeqCst);
        }
        Ok(Reply::json(&Receipt::from(&taken)))
    }

    fn leave(&self, request: &Request) -> Result<Reply, Reply> {
        let id = self.member(request)?;
        lock(&self.seen).remove(&id);
        lock(&self.registry).remove(&id);
        Ok(Reply::done())
    }
}

impl Site for Inner {
    fn answer(&self, request: &Request, from: IpAddr) -> Reply {
        // No page belongs here, so nothing a browser sends is meant.
        if request.method != "POST" || !request.json || request.origin.is_some() {
            return Reply::say("404 Not Found", "Not found");
        }
        let done = match request.path.as_str() {
            "/join" => self.join(request, from),
            "/welcome" => self.welcome(request),
            "/state" => self.state(request),
            "/compare" => self.compare(request),
            "/take" => self.take(request),
            "/leave" => self.leave(request),
            _ => Err(Reply::say("404 Not Found", "Not found")),
        };
        done.unwrap_or_else(|reply| reply)
    }

    fn known(&self, request: &Request) -> bool {
        self.holder(request).is_some()
    }

    fn room(&self, request: &Request) -> usize {
        match self.holder(request) {
            Some(Holder::Device { .. }) => wire::ROOM,
            _ => MAX_REQUEST,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathomlogger_core::{FieldHolding, FieldTaken, UtcDate, UtcTime};

    struct Empty;

    impl Log for Empty {
        fn holding(&self, _: &Key, _: Since) -> Result<FieldHolding, String> {
            Ok(FieldHolding::default())
        }
        fn records(&self, _: &Key, _: Vec<[u8; 16]>, _: usize) -> Result<String, String> {
            Err("empty".into())
        }
        fn take(&self, _: &Key, _: String) -> Result<FieldTaken, String> {
            Err("empty".into())
        }
    }

    fn setup(listen: &str, dir: &str) -> HostSetup {
        HostSetup {
            listen: listen.parse().unwrap(),
            name: "Lead".into(),
            activation: [7; 32],
            since: (
                UtcDate::parse_adif("20261222").unwrap(),
                UtcTime::parse_adif("0000").unwrap(),
            ),
            dir: std::env::temp_dir().join(format!("live-{dir}-{}", std::process::id())),
        }
    }

    #[test]
    fn only_one_private_address_is_opened() {
        for listen in ["0.0.0.0:7330", "8.8.8.8:7330", "[::]:7330"] {
            let refused = Host::start(setup(listen, "refused"), Arc::new(Empty));
            assert!(refused.is_err(), "{listen}");
        }
    }

    #[test]
    fn losing_the_address_closes_sharing_and_it_stays_closed() {
        static HERE: AtomicBool = AtomicBool::new(true);
        let setup = setup("127.0.0.1:0", "gone");
        let dir = setup.dir.clone();
        let here = |_: IpAddr| HERE.load(Ordering::SeqCst);
        let host = Host::start_where(setup, Arc::new(Empty), here).unwrap();
        assert_eq!(host.view().state, State::Open);
        HERE.store(false, Ordering::SeqCst);
        let end = Instant::now() + Duration::from_secs(5);
        while host.view().state == State::Open {
            assert!(Instant::now() < end, "still open");
            thread::sleep(Duration::from_millis(20));
        }
        assert!(std::net::TcpStream::connect(host.addr()).is_err());
        HERE.store(true, Ordering::SeqCst);
        thread::sleep(LOOK + Duration::from_millis(300));
        let view = host.view();
        assert_eq!(view.state, State::Closed);
        assert!(view.problem.unwrap().contains("network address"));
        drop(host);
        let _ = std::fs::remove_dir_all(dir);
    }
}
