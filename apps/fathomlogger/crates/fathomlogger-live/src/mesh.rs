//! A laptop that exchanges with every other one, without a coordinator.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use fathom_pairing::address;
use fathom_pairing::client::{Client, Failure, HangUp};
use fathom_pairing::http::lock;

use crate::book::{Book, Entry};
use crate::host::{folder, Inner};
use crate::member::{ask_in, forget, keep_key, Broke, Round, Saved, ASK};
use crate::numbers::Numbers;
use crate::wire::{self, Meet, Welcome};
use crate::{Contacts, Host, HostSetup, Key, Log, Since, Spot, State, View, EVERY};

const FILE: &str = "direct.json";
/// How often to look for laptops that are new.
const LOOK: Duration = Duration::from_millis(500);

/// How one of the laptops takes part.
#[derive(Clone, Debug)]
pub struct MeshSetup {
    /// One private address of this laptop. See [`address::problem`].
    pub listen: SocketAddr,
    /// What the others call this laptop.
    pub name: String,
    /// The key to begin a log with. None to go on with the one that was joined.
    pub activation: Option<Key>,
    pub since: Since,
    pub dir: PathBuf,
}

/// Wakes every line when something was logged.
#[derive(Default)]
struct Bell {
    rung: Mutex<u64>,
    wake: Condvar,
}

impl Bell {
    fn ring(&self) {
        *lock(&self.rung) += 1;
        self.wake.notify_all();
    }

    /// Wait for a ring after `heard`, or for `time`.
    fn wait(&self, heard: &mut u64, time: Duration) {
        let rung = lock(&self.rung);
        let (rung, _) = self
            .wake
            .wait_timeout_while(rung, time, |rung| *rung == *heard)
            .unwrap_or_else(PoisonError::into_inner);
        *heard = *rung;
    }
}

type Line = Arc<Mutex<Option<HangUp>>>;

struct Shared {
    stop: AtomicBool,
    bell: Bell,
    /// Set once the laptop takes part.
    host: Mutex<Option<Host>>,
    /// What to show before that.
    door: Mutex<View>,
    door_line: Line,
    key_file: Mutex<Option<PathBuf>>,
}

/// A running laptop. Drop closes its listener and connections, and waits for
/// one that is storing contacts.
pub struct Mesh {
    shared: Arc<Shared>,
    dir: PathBuf,
    thread: Option<JoinHandle<()>>,
}

impl Mesh {
    /// Send the code to a laptop whose fingerprint was compared. Its
    /// operator's yes counts for all the others.
    ///
    /// # Errors
    ///
    /// The code was refused, or it could not be sent.
    pub fn join(
        dir: &Path,
        addr: SocketAddr,
        fingerprint: &str,
        code: &str,
        name: &str,
    ) -> Result<(), String> {
        ask_in(addr, fingerprint, code, name, true)?.write(dir, FILE)
    }

    /// Listen, and exchange with every other laptop of the log.
    ///
    /// # Errors
    ///
    /// The address is public or not here, or no log was joined.
    pub fn start(setup: MeshSetup, log: Arc<dyn Log>) -> Result<Self, String> {
        let saved = match setup.activation {
            Some(_) => None,
            None => Some(Saved::read(&setup.dir, FILE)?),
        };
        // Told now, not after the other operator's answer.
        if let Some(problem) = address::problem(setup.listen) {
            return Err(problem);
        }
        if !address::present(setup.listen.ip()) {
            let ip = setup.listen.ip();
            return Err(format!("this computer does not have {ip} now"));
        }
        let door = View {
            state: State::Waiting,
            problem: None,
            address: String::new(),
            fingerprint: None,
            lead: String::new(),
            invitation: None,
            asking: Vec::new(),
            computers: Vec::new(),
            shared: 0,
            only_here: 0,
            conflicts: 0,
            verified: false,
            changes: 0,
            direct: true,
            passed: Vec::new(),
        };
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            bell: Bell::default(),
            host: Mutex::default(),
            door: Mutex::new(door),
            door_line: Line::default(),
            key_file: Mutex::default(),
        });
        let known = saved.as_ref().filter(|s| s.met).and_then(key_of);
        if let Some(key) = setup.activation.or(known) {
            if saved.is_some() {
                shared.keep(&setup.dir, &key);
            }
            shared.open(&setup, &key, Arc::clone(&log))?;
        }
        let (work, dir) = (Arc::clone(&shared), setup.dir.clone());
        let thread = thread::Builder::new()
            .name("live-direct".into())
            .spawn(move || run(&work, &setup, saved, &log))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            shared,
            dir,
            thread: Some(thread),
        })
    }

    fn host<T>(&self, act: impl FnOnce(&Host) -> T) -> Option<T> {
        lock(&self.shared.host).as_ref().map(act)
    }

    /// Where it listens, once it takes part.
    #[must_use]
    pub fn addr(&self) -> Option<SocketAddr> {
        self.host(Host::addr)
    }

    /// Open a code for one laptop, or close the one that is open.
    ///
    /// # Errors
    ///
    /// This laptop does not take part yet.
    pub fn invite(&self, open: bool) -> Result<(), String> {
        self.host(|host| host.invite(open))
            .unwrap_or_else(|| Err("this computer was not accepted yet".into()))
    }

    /// Answer a laptop that asks to join, for all of them. False when it no
    /// longer does.
    #[must_use]
    pub fn decide(&self, id: &str, accept: bool) -> bool {
        self.host(|host| host.decide(id, accept)).unwrap_or(false)
    }

    /// Take a laptop out, for all of them. It keeps the contacts and the key.
    #[must_use]
    pub fn remove(&self, id: &str) -> bool {
        let gone = self.host(|host| host.remove(id)).unwrap_or(false);
        self.nudge();
        gone
    }

    /// Hand a spot to the operator of another laptop, which fetches it at its
    /// next comparison.
    ///
    /// # Errors
    ///
    /// That laptop is not here now, or the spot says too little.
    pub fn pass(&self, to: &str, spot: Spot) -> Result<(), String> {
        self.host(|host| host.pass(to, spot))
            .unwrap_or_else(|| Err("this computer was not accepted yet".into()))
    }

    /// The laptop that hands out the serial numbers of a contest now, which
    /// can be this one. Laptops that do not reach each other each have one, so
    /// a number can then repeat.
    ///
    /// # Errors
    ///
    /// This laptop does not take part yet.
    pub fn numbers(&self) -> Result<Numbers, String> {
        let inner = self.shared.inner();
        let inner = inner.ok_or("this computer was not accepted yet")?;
        Ok(match inner.giver() {
            Some(giver) => Numbers::there(client(&giver)),
            None => Numbers::here(&inner),
        })
    }

    /// The operator is done with a spot that was handed over.
    pub fn put_away(&self, id: &str) {
        self.host(|host| host.put_away(id));
    }

    /// Something was logged or changed: compare now.
    pub fn nudge(&self) {
        self.shared.bell.ring();
    }

    /// Everything the window shows.
    #[must_use]
    pub fn view(&self) -> View {
        self.host(Host::view)
            .unwrap_or_else(|| lock(&self.shared.door).clone())
    }

    /// The activation key, once another laptop sent it.
    #[must_use]
    pub fn key_file(&self) -> Option<PathBuf> {
        lock(&self.shared.key_file).clone()
    }

    fn halt(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.nudge();
        hang_up(&self.shared.door_line);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    /// Leave the log. The contacts stay. The laptops that answer are told, and
    /// they tell the rest.
    ///
    /// # Errors
    ///
    /// What was kept about the log could not be removed.
    pub fn leave(mut self) -> Result<(), String> {
        self.halt();
        let host = lock(&self.shared.host).take();
        if let Some(host) = host {
            let dir = folder(&self.dir, &host.inner().setup.activation);
            let calls = host.inner().book(|book| {
                let own = book.id().to_string();
                let others: Vec<String> = book.others().map(|(id, _)| id.clone()).collect();
                let calls: Vec<_> = others.iter().filter_map(|id| book.call(id)).collect();
                book.remove(&own);
                (calls, meeting(book))
            });
            drop(host);
            if let Some((calls, meet)) = calls {
                thread::scope(|scope| {
                    for call in &calls {
                        let meet = &meet;
                        scope.spawn(move || {
                            let _ = client(call).post::<serde_json::Value>("/meet", meet);
                        });
                    }
                });
            }
            Book::forget(&dir)?;
        }
        forget(&self.dir, FILE)
    }

    /// Forget a log that was joined, while this does not run.
    ///
    /// # Errors
    ///
    /// What was kept could not be removed.
    pub fn forget(dir: &Path) -> Result<(), String> {
        if let Some(key) = Saved::read(dir, FILE).ok().as_ref().and_then(key_of) {
            Book::forget(&folder(dir, &key))?;
        }
        forget(dir, FILE)
    }
}

impl Drop for Mesh {
    fn drop(&mut self) {
        self.halt();
        let host = lock(&self.shared.host).take();
        drop(host);
    }
}

fn hang_up(line: &Line) {
    if let Some(line) = lock(line).take() {
        line.now();
    }
}

fn key_of(saved: &Saved) -> Option<Key> {
    saved.activation.as_deref().and_then(wire::bytes)
}

fn client((entry, key): &(Entry, String)) -> Client {
    let mut client = Client::new(entry.address, &entry.fingerprint);
    client.set_key(wire::COOKIE, key);
    client
}

fn meeting(book: &Book) -> Meet {
    Meet {
        protocol: wire::PROTOCOL,
        id: book.id().into(),
        roster: book.roster().clone(),
    }
}

/// Tell another laptop whom this one knows, and learn the same.
fn meet(inner: &Inner, client: &mut Client) -> Result<(), Failure> {
    let Some(mine) = inner.book(|book| meeting(book)) else {
        return Ok(());
    };
    let theirs: Meet = client.post("/meet", &mine)?;
    inner.book(|book| book.merge(theirs.roster));
    Ok(())
}

impl Shared {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn keep(&self, dir: &Path, key: &Key) {
        let (path, kept) = keep_key(dir, key);
        lock(&self.door).problem = kept.err();
        *lock(&self.key_file) = Some(path);
    }

    fn open(&self, setup: &MeshSetup, key: &Key, log: Arc<dyn Log>) -> Result<(), String> {
        let host = Host::start_direct(
            HostSetup {
                listen: setup.listen,
                name: setup.name.clone(),
                activation: *key,
                since: setup.since,
                dir: setup.dir.clone(),
            },
            log,
        )?;
        *lock(&self.host) = Some(host);
        Ok(())
    }

    fn inner(&self) -> Option<Arc<Inner>> {
        lock(&self.host)
            .as_ref()
            .map(|host| Arc::clone(host.inner()))
    }
}

/// Get in if need be, then keep a line to every other laptop.
fn run(shared: &Arc<Shared>, setup: &MeshSetup, saved: Option<Saved>, log: &Arc<dyn Log>) {
    if let Some(saved) = saved.filter(|saved| !saved.met) {
        if !enter(shared, setup, saved, log) {
            return;
        }
    }
    let mut lines: HashMap<String, (JoinHandle<()>, Line)> = HashMap::new();
    let Some(inner) = shared.inner() else { return };
    while !shared.stopped() {
        lines.retain(|_, (thread, _)| !thread.is_finished());
        if !inner.closed() && !inner.removed() {
            for (id, _) in inner.others() {
                if lines.contains_key(&id) {
                    continue;
                }
                let line = Line::default();
                let (shared, inner) = (Arc::clone(shared), Arc::clone(&inner));
                let (other, own_line) = (id.clone(), Arc::clone(&line));
                let thread = thread::Builder::new()
                    .name("live-line".into())
                    .spawn(move || call(&shared, &inner, &other, &own_line));
                if let Ok(thread) = thread {
                    lines.insert(id, (thread, line));
                }
            }
        }
        thread::park_timeout(LOOK);
    }
    for (_, line) in lines.values() {
        hang_up(line);
    }
    for (thread, _) in lines.into_values() {
        let _ = thread.join();
    }
}

/// Wait for the other operator's yes, open this laptop's side, and be
/// introduced. False when that is over.
fn enter(shared: &Shared, setup: &MeshSetup, mut saved: Saved, log: &Arc<dyn Log>) -> bool {
    let mut heard = 0;
    let mut client = saved.client();
    *lock(&shared.door_line) = Some(client.hang_up());
    {
        let mut door = lock(&shared.door);
        door.address = saved.address.to_string();
        door.fingerprint = Some(saved.fingerprint.clone());
    }
    let failed = |state: State, text: String| {
        let mut door = lock(&shared.door);
        door.state = state;
        door.problem = Some(text);
    };
    while !shared.stopped() {
        let done = match key_of(&saved) {
            None => client
                .post::<Welcome>("/welcome", &serde_json::json!({}))
                .map(|welcome| {
                    lock(&shared.door).problem = None;
                    if welcome.activation.is_some() {
                        saved.activation = welcome.activation;
                        saved.lead = welcome.lead;
                        if let Err(text) = saved.write(&setup.dir, FILE) {
                            lock(&shared.door).problem = Some(text);
                        }
                    }
                    saved.activation.is_some()
                }),
            Some(key) => {
                if shared.inner().is_none() {
                    shared.keep(&setup.dir, &key);
                    let dir = folder(&setup.dir, &key);
                    // Taken out earlier and let in again: a new laptop.
                    let opened = Book::forget_removed(&dir)
                        .and_then(|()| shared.open(setup, &key, Arc::clone(log)));
                    if let Err(text) = opened {
                        failed(State::Closed, text);
                        return false;
                    }
                }
                let Some(inner) = shared.inner() else {
                    return false;
                };
                meet(&inner, &mut client).map(|()| {
                    saved.met = true;
                    if let Err(text) = saved.write(&setup.dir, FILE) {
                        lock(&shared.door).problem = Some(text);
                    }
                    true
                })
            }
        };
        match done {
            Ok(_) if saved.met => return true,
            Ok(true) => continue,
            Ok(false) => {}
            Err(_) if shared.stopped() => return false,
            Err(Failure::Refused {
                status: 401 | 410, ..
            }) => {
                let text = "The other computer did not accept this one";
                failed(State::Removed, text.into());
                // Already open when it was refused at the last step.
                let host = lock(&shared.host).take();
                drop(host);
                return false;
            }
            Err(other) => lock(&shared.door).problem = Some(other.to_string()),
        }
        shared.bell.wait(&mut heard, ASK);
    }
    false
}

/// Keep this laptop and `id` the same, until one of them is out.
fn call(shared: &Shared, inner: &Inner, id: &str, line: &Line) {
    let mut heard = 0;
    let mut confirmed = Contacts::new();
    let mut now: Option<((Entry, String), Client)> = None;
    let over = || shared.stopped() || inner.closed() || inner.removed();
    while !over() {
        let Some(Some(to)) = inner.book(|book| book.call(id)) else {
            return;
        };
        // It has another address since, or a new certificate.
        let same = |(old, _): &&mut ((Entry, String), Client)| {
            old.0.address == to.0.address && old.0.fingerprint == to.0.fingerprint
        };
        if now.as_mut().filter(same).is_none() {
            let client = client(&to);
            *lock(line) = Some(client.hang_up());
            now = Some((to, client));
        }
        let Some((_, client)) = now.as_mut() else {
            return;
        };
        let round = Round {
            log: &*inner.log,
            key: &inner.setup.activation,
            since: inner.setup.since,
            stopped: &over,
            stored: &|| inner.stored(),
            mail: &inner.mail,
        };
        let done = meet(inner, client)
            .map_err(Broke::from)
            .and_then(|()| round.run(client, &mut confirmed));
        if over() {
            return;
        }
        match done {
            Ok(done) => {
                let refused = done.and_then(|done| done.refused);
                inner.heard(id, Some(confirmed.clone()), refused);
            }
            Err(Broke::Line(Failure::Refused { status: 410, .. })) => {
                inner.book(|book| {
                    let own = book.id().to_string();
                    book.remove(&own)
                });
                return;
            }
            // It does not answer, or has not heard of this laptop yet. How
            // long ago it was heard from says enough.
            Err(Broke::Line(_)) => {}
            Err(Broke::Log(text)) => inner.trouble(id, Some(format!("this log: {text}"))),
        }
        shared.bell.wait(&mut heard, EVERY);
    }
}
