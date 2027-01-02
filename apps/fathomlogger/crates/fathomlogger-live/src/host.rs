//! The listening side: one private address, and the computers that belong to
//! the log. The coordinator is one. Each laptop of a [`crate::Mesh`] has one.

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

use crate::book::{Book, Entry};
use crate::numbers::{Ask as AskNumber, Counters, Given, Numbers};
use crate::pass::{Mail, Passed, Spot};
use crate::wire::{
    self, Ask, Compare, Compared, Join, Joined, Meet, Pass, Receipt, Standing, Take, Welcome,
};
use crate::{
    differing, lacking, Asking, Computer, Contacts, Invitation, Key, Log, Since, State, View, QUIET,
};

const BAD: &str = "400 Bad Request";
const UNKNOWN: &str = "401 Unauthorized";
const FORBIDDEN: &str = "403 Forbidden";
const GONE: &str = "410 Gone";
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

/// What only laptops that exchange directly need.
struct Direct {
    book: Mutex<Book>,
    /// By the id of a device that was let in with a code: the laptop it is.
    /// Its key brings in that one alone, until the laptop shows its own.
    bound: Mutex<HashMap<String, String>>,
    /// By laptop: why contacts are still missing.
    trouble: Mutex<HashMap<String, String>>,
}

/// Who sent a request.
enum Sender {
    /// Belongs to the log.
    Computer(String),
    /// Let in with a code, and not yet known to the laptops by its own key.
    Fresh(String),
    Waiting,
    Out,
    Stranger,
}

pub(crate) struct Inner {
    pub setup: HostSetup,
    pub log: Arc<dyn Log>,
    /// The computers of a coordinator. Exchanging directly, only those on
    /// their way in.
    registry: Mutex<Registry<Nothing>>,
    direct: Option<Direct>,
    seen: Mutex<HashMap<String, Seen>>,
    fingerprint: String,
    /// Why it no longer listens.
    problem: Mutex<Option<String>>,
    changes: AtomicU64,
    pub mail: Mutex<Mail>,
    counters: Mutex<Counters>,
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
        Self::start_where(setup, log, address::present, false)
    }

    /// The same for one of the laptops that exchange directly.
    pub(crate) fn start_direct(setup: HostSetup, log: Arc<dyn Log>) -> Result<Self, String> {
        Self::start_where(setup, log, address::present, true)
    }

    pub(crate) fn inner(&self) -> &Arc<Inner> {
        &self.inner
    }

    fn start_where(
        setup: HostSetup,
        log: Arc<dyn Log>,
        present: fn(IpAddr) -> bool,
        direct: bool,
    ) -> Result<Self, String> {
        let listen = setup.listen;
        if let Some(problem) = address::problem(listen) {
            return Err(problem);
        }
        let dir = folder(&setup.dir, &setup.activation);
        let name = if direct { "direct" } else { "coordinator" };
        let mut registry: Registry<Nothing> =
            Registry::open(&dir, name).map_err(|e| format!("{}: {e}", dir.display()))?;
        let identity = registry.identity(listen.ip())?;
        let (tls, certificate) = identity::tls(&identity)?;
        let fingerprint = secret::fingerprint(&certificate);
        let direct = if direct {
            // Whoever was on the way in at the last stop needs a new code.
            // Nothing tells any more which laptop its key was for.
            let left: Vec<String> = registry.devices().iter().map(|d| d.id.clone()).collect();
            for id in left {
                registry.remove(&id);
            }
            Some(Direct {
                book: Mutex::new(Book::open(&dir, &setup.name, listen, &fingerprint)?),
                bound: Mutex::default(),
                trouble: Mutex::default(),
            })
        } else {
            None
        };
        let inner = Arc::new(Inner {
            setup,
            log,
            registry: Mutex::new(registry),
            seen: Mutex::default(),
            fingerprint,
            direct,
            problem: Mutex::default(),
            changes: AtomicU64::new(0),
            mail: Mutex::default(),
            counters: Mutex::default(),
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
        if let Some(direct) = inner.direct.as_ref().filter(|_| addr != listen) {
            let print = &inner.fingerprint;
            *lock(&direct.book) = Book::open(&dir, &inner.setup.name, addr, print)?;
        }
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
        self.inner.remove(id)
    }

    /// Hand a spot to the operator of another computer, which fetches it at its
    /// next comparison.
    ///
    /// # Errors
    ///
    /// That computer is not here now, or the spot says too little.
    pub fn pass(&self, to: &str, spot: Spot) -> Result<(), String> {
        self.inner.pass(to, &self.inner.setup.name, spot)
    }

    /// The coordinator hands out the serial numbers of a contest itself.
    #[must_use]
    pub fn numbers(&self) -> Numbers {
        Numbers::here(&self.inner)
    }

    /// The operator is done with a spot that was handed over.
    pub fn put_away(&self, id: &str) {
        lock(&self.inner.mail).put_away(id);
    }

    /// Everything the window shows.
    #[must_use]
    pub fn view(&self) -> View {
        let inner = &self.inner;
        let now = Instant::now();
        let mut problem = lock(&inner.problem).clone();
        let state = if inner.removed() {
            problem = None;
            State::Removed
        } else if problem.is_some() {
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
        if let Some(direct) = &inner.direct {
            let fault = lock(&direct.book).fault().map(str::to_string);
            let trouble = fault.or_else(|| lock(&direct.trouble).values().next().cloned());
            problem = problem.or(trouble);
        }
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
            direct: inner.direct.is_some(),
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
            passed: lock(&inner.mail).here(),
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

fn turned_away(sender: &Sender) -> Reply {
    match sender {
        Sender::Waiting => Reply::say(FORBIDDEN, "Not accepted yet"),
        Sender::Out => Reply::say(GONE, "This computer was taken out of the log"),
        _ => Reply::say(UNKNOWN, "This computer is not known here"),
    }
}

fn same_protocol(theirs: u32) -> Result<(), Reply> {
    if theirs == wire::PROTOCOL {
        return Ok(());
    }
    Err(Reply::say(
        BAD,
        "The other computer runs another release. Put the same one on every computer",
    ))
}

impl Inner {
    fn holding(&self) -> Result<fathomlogger_core::FieldHolding, String> {
        self.log.holding(&self.setup.activation, self.setup.since)
    }

    fn sender(&self, request: &Request) -> Sender {
        let Some(key) = request.cookie(wire::COOKIE) else {
            return Sender::Stranger;
        };
        if let Some(direct) = &self.direct {
            let book = lock(&direct.book);
            if let Some(id) = book.who(key) {
                return if book.removed() {
                    // Not "out": that would be said of the one who asks.
                    Sender::Stranger
                } else if book.is_out(id) {
                    Sender::Out
                } else {
                    Sender::Computer(id.into())
                };
            }
        }
        match lock(&self.registry).holder(key, Instant::now()) {
            Some(Holder::Device { id, .. }) if self.direct.is_some() => Sender::Fresh(id),
            Some(Holder::Device { id, .. }) => Sender::Computer(id),
            Some(Holder::Waiting) => Sender::Waiting,
            None => Sender::Stranger,
        }
    }

    /// The computers that belong to the log, by id and name.
    pub(crate) fn others(&self) -> Vec<(String, String)> {
        if let Some(direct) = &self.direct {
            let book = lock(&direct.book);
            let others = book.others();
            return others.map(|(id, e)| (id.clone(), e.name.clone())).collect();
        }
        let registry = lock(&self.registry);
        let devices = registry.devices().iter();
        devices.map(|d| (d.id.clone(), d.name.clone())).collect()
    }

    pub(crate) fn give(&self, ask: &AskNumber) -> Option<u32> {
        lock(&self.counters).give(ask)
    }

    /// The laptop that hands out serial numbers when this one shall not: of
    /// those that are here now, the one with the lowest id does.
    pub(crate) fn giver(&self) -> Option<(Entry, String)> {
        let here: HashSet<String> = lock(&self.seen)
            .iter()
            .filter(|(_, seen)| seen.at.elapsed() <= QUIET)
            .map(|(id, _)| id.clone())
            .collect();
        self.book(|book| {
            let others = book.others().map(|(id, _)| id);
            let first = others.filter(|id| here.contains(*id)).min()?;
            (first.as_str() < book.id()).then(|| book.call(first))?
        })?
    }

    fn pass(&self, to: &str, from: &str, spot: Spot) -> Result<(), String> {
        let others = self.others();
        let (_, name) = others
            .iter()
            .find(|(id, _)| id == to)
            .ok_or("that computer is no longer in the log")?;
        let heard = lock(&self.seen).get(to).map(|seen| seen.at.elapsed());
        if heard.is_none_or(|ago| ago > QUIET) {
            return Err(format!("{name} is not here now"));
        }
        lock(&self.mail).hold(to, Passed::new(from, spot)?);
        Ok(())
    }

    fn remove(&self, id: &str) -> bool {
        lock(&self.mail).forget(id);
        lock(&self.seen).remove(id);
        let Some(direct) = &self.direct else {
            return lock(&self.registry).remove(id);
        };
        lock(&direct.trouble).remove(id);
        let gone = lock(&direct.book).remove(id);
        self.unbind(direct, id);
        gone
    }

    /// The code's key of this laptop is of no more use.
    fn unbind(&self, direct: &Direct, laptop: &str) {
        let mut bound = lock(&direct.bound);
        let spent: Vec<String> = bound
            .iter()
            .filter(|(_, id)| *id == laptop)
            .map(|(device, _)| device.clone())
            .collect();
        for device in spent {
            bound.remove(&device);
            lock(&self.registry).remove(&device);
        }
    }

    /// Run `act` with the book of the laptops. None without one.
    pub(crate) fn book<T>(&self, act: impl FnOnce(&mut Book) -> T) -> Option<T> {
        self.direct.as_ref().map(|d| act(&mut lock(&d.book)))
    }

    /// The others took this laptop out.
    pub(crate) fn removed(&self) -> bool {
        self.book(|book| book.removed()).unwrap_or(false)
    }

    /// It lost its address, and exchanges nothing until it is opened again.
    pub(crate) fn closed(&self) -> bool {
        lock(&self.problem).is_some()
    }

    pub(crate) fn stored(&self) {
        self.changes.fetch_add(1, Ordering::SeqCst);
    }

    /// Another laptop answered, and has `held` of what this one shares.
    pub(crate) fn heard(&self, id: &str, held: Option<Contacts>, trouble: Option<String>) {
        // One that was taken out meanwhile does not come back.
        if !self.others().iter().any(|(other, _)| other == id) {
            return;
        }
        self.saw(id);
        if let Some(held) = held {
            self.showed(id, held);
        }
        self.trouble(id, trouble);
    }

    pub(crate) fn trouble(&self, id: &str, text: Option<String>) {
        if let Some(direct) = &self.direct {
            let mut trouble = lock(&direct.trouble);
            match text {
                Some(text) => trouble.insert(id.into(), text),
                None => trouble.remove(id),
            };
        }
    }

    fn saw(&self, id: &str) {
        let now = Instant::now();
        let mut seen = lock(&self.seen);
        let seen = seen.entry(id.into()).or_insert(Seen {
            at: now,
            held: None,
        });
        seen.at = now;
    }

    /// The accepted computer that sent `request`.
    fn member(&self, request: &Request) -> Result<String, Reply> {
        match self.sender(request) {
            Sender::Computer(id) => {
                if let Some(direct) = &self.direct {
                    self.unbind(direct, &id);
                } else {
                    lock(&self.registry).seen(&id, Instant::now());
                }
                self.saw(&id);
                Ok(id)
            }
            other => Err(turned_away(&other)),
        }
    }

    fn showed(&self, id: &str, held: Contacts) {
        // A computer removed meanwhile does not come back.
        if let Some(seen) = lock(&self.seen).get_mut(id) {
            seen.held = Some(Arc::new(held));
        }
    }

    fn computers(&self, mine: &Contacts, asks: Option<&str>, now: Instant) -> Vec<Computer> {
        let others = self.others();
        let seen = lock(&self.seen);
        others
            .into_iter()
            .map(|(id, name)| {
                let seen = seen.get(&id);
                Computer {
                    name,
                    behind: seen
                        .and_then(|s| s.held.as_ref())
                        .map(|held| lacking(mine, held)),
                    heard: seen.map(|s| now.saturating_duration_since(s.at).as_secs()),
                    own: asks == Some(&id),
                    id,
                }
            })
            .collect()
    }

    /// Every accepted computer has exactly `mine` and was heard from just now.
    fn verified(&self, mine: &Contacts, now: Instant) -> bool {
        let others = self.others();
        let seen = lock(&self.seen);
        !others.is_empty()
            && others.iter().all(|(id, _)| {
                seen.get(id).is_some_and(|s| {
                    now.saturating_duration_since(s.at) <= QUIET && s.held.as_deref() == Some(mine)
                })
            })
    }

    fn join(&self, request: &Request, from: IpAddr) -> Result<Reply, Reply> {
        let join: Join = body(request)?;
        same_protocol(join.protocol)?;
        // Said before the code is looked at, so it is not used up.
        match (self.direct.is_some(), join.direct) {
            (true, false) => {
                let text = "This log has no coordinator. Choose to share with every laptop";
                return Err(Reply::say(FORBIDDEN, text));
            }
            (false, true) => {
                let text = "This log has a coordinator. Choose to join a coordinator";
                return Err(Reply::say(FORBIDDEN, text));
            }
            _ => {}
        }
        let key = lock(&self.registry)
            .join(&join.code, &join.name, from, Instant::now())
            .map_err(|text| Reply::say(FORBIDDEN, &text))?;
        Ok(Reply::json(&Joined { key }))
    }

    fn welcome(&self, request: &Request) -> Result<Reply, Reply> {
        let activation = match self.sender(request) {
            Sender::Waiting => None,
            Sender::Fresh(_) => Some(secret::hex(&self.setup.activation)),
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

    /// Learn whom another laptop knows, and tell it the same.
    fn meet(&self, request: &Request) -> Result<Reply, Reply> {
        let not_here = || Reply::say("404 Not Found", "Not found");
        let direct = self.direct.as_ref().ok_or_else(not_here)?;
        let sender = self.sender(request);
        if !matches!(sender, Sender::Computer(_) | Sender::Fresh(_)) {
            return Err(turned_away(&sender));
        }
        let meet: Meet = body(request)?;
        same_protocol(meet.protocol)?;
        if let Sender::Fresh(device) = sender {
            let mut bound = lock(&direct.bound);
            let laptop = bound.entry(device).or_insert_with(|| meet.id.clone());
            let out = lock(&direct.book).is_out(laptop);
            if *laptop != meet.id || out {
                return Err(turned_away(&Sender::Out));
            }
        } else {
            self.member(request)?;
        }
        let mut book = lock(&direct.book);
        book.merge(meet.roster);
        Ok(Reply::json(&Meet {
            protocol: wire::PROTOCOL,
            id: book.id().into(),
            roster: book.roster().clone(),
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
            passed: lock(&self.mail).fetch(&id, &ask.got),
        }))
    }

    /// Hand a spot on. The coordinator does this for the others, who do not
    /// reach each other.
    fn hand_on(&self, request: &Request) -> Result<Reply, Reply> {
        let id = self.member(request)?;
        let Pass { to, spot } = body(request)?;
        let others = self.others();
        let from = others.iter().find(|(other, _)| *other == id);
        let from = from.map_or("", |(_, name)| name);
        let done = match to {
            Some(to) => self.pass(&to, from, spot),
            None => Passed::new(from, spot).map(|passed| lock(&self.mail).receive(passed)),
        };
        done.map_err(|text| Reply::say(FORBIDDEN, &text))?;
        Ok(Reply::done())
    }

    fn serial(&self, request: &Request) -> Result<Reply, Reply> {
        self.member(request)?;
        let number = self
            .give(&body(request)?)
            .ok_or_else(|| Reply::say(BAD, "This request was not understood"))?;
        Ok(Reply::json(&Given { number }))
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
            self.stored();
        }
        Ok(Reply::json(&Receipt::from(&taken)))
    }

    fn leave(&self, request: &Request) -> Result<Reply, Reply> {
        let id = self.member(request)?;
        self.remove(&id);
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
            "/meet" => self.meet(request),
            "/state" => self.state(request),
            "/compare" => self.compare(request),
            "/take" => self.take(request),
            "/pass" => self.hand_on(request),
            "/serial" => self.serial(request),
            "/leave" => self.leave(request),
            _ => Err(Reply::say("404 Not Found", "Not found")),
        };
        done.unwrap_or_else(|reply| reply)
    }

    fn known(&self, request: &Request) -> bool {
        !matches!(self.sender(request), Sender::Stranger)
    }

    fn room(&self, request: &Request) -> usize {
        match self.sender(request) {
            Sender::Computer(_) | Sender::Fresh(_) => wire::ROOM,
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
        let host = Host::start_where(setup, Arc::new(Empty), here, false).unwrap();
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
