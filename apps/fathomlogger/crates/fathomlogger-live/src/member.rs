//! A computer that joined a coordinator.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use fathom_pairing::client::{self, Client, Failure, HangUp};
use fathom_pairing::http::lock;
use fathom_pairing::{address, secret, store};
use serde::{Deserialize, Serialize};

use crate::host::folder;
use crate::numbers::Numbers;
use crate::pass::{Mail, Spot};
use crate::wire::{
    self, Ask, Compare, Compared, Join, Joined, Pass, Receipt, Standing, Take, Welcome,
};
use crate::{lacking, Contacts, Key, Log, Since, State, View, EVERY};

const FILE: &str = "member.json";
/// How often to ask whether the operator has answered.
pub(crate) const ASK: Duration = Duration::from_secs(2);
/// More rounds than any log needs at once. The next comparison goes on.
const ROUNDS: usize = 500;

/// How this computer joined. Read only by its user.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Saved {
    pub address: SocketAddr,
    pub fingerprint: String,
    key: String,
    #[serde(default)]
    pub lead: String,
    /// The activation key in hexadecimal, once accepted.
    #[serde(default)]
    pub activation: Option<String>,
    /// The laptop that was joined directly knows this one. The key is spent.
    #[serde(default)]
    pub met: bool,
}

impl Saved {
    pub(crate) fn read(dir: &Path, file: &str) -> Result<Self, String> {
        let path = dir.join(file);
        let text = std::fs::read(&path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => "this computer has not joined a log".to_string(),
            _ => format!("{}: {e}", path.display()),
        })?;
        serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub(crate) fn write(&self, dir: &Path, file: &str) -> Result<(), String> {
        let path = dir.join(file);
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(dir)
            .and_then(|()| store::write_private(&path, &text))
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    pub(crate) fn client(&self) -> Client {
        let mut client = Client::new(self.address, &self.fingerprint);
        client.set_key(wire::COOKIE, &self.key);
        client
    }
}

/// The fingerprint of whoever listens at `addr`. The operator compares it with
/// the coordinator's screen before [`join`] sends the code.
///
/// # Errors
///
/// The address is not private, or nothing answers there.
pub fn look(addr: SocketAddr) -> Result<String, String> {
    if let Some(problem) = address::problem(addr) {
        return Err(problem);
    }
    client::look(addr).map_err(|e| e.to_string())
}

/// Send the code to the coordinator whose fingerprint was compared. What it
/// answers is kept in `dir`, in place of an earlier log.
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
    ask_in(addr, fingerprint, code, name, false)?.write(dir, FILE)
}

/// Send the code, and get the key to ask with.
pub(crate) fn ask_in(
    addr: SocketAddr,
    fingerprint: &str,
    code: &str,
    name: &str,
    direct: bool,
) -> Result<Saved, String> {
    if let Some(problem) = address::problem(addr) {
        return Err(problem);
    }
    let ask = Join {
        protocol: wire::PROTOCOL,
        code: code.into(),
        name: name.into(),
        direct,
    };
    let answer: Joined = Client::new(addr, fingerprint)
        .post("/join", &ask)
        .map_err(|e| e.to_string())?;
    Ok(Saved {
        address: addr,
        fingerprint: fingerprint.into(),
        key: answer.key,
        lead: String::new(),
        activation: None,
        met: false,
    })
}

/// Leave the log. The contacts stay. The coordinator is told when it answers.
///
/// # Errors
///
/// What was kept in `dir` could not be removed.
pub fn leave(dir: &Path) -> Result<(), String> {
    if let Ok(saved) = Saved::read(dir, FILE) {
        let _ = saved
            .client()
            .post::<serde_json::Value>("/leave", &serde_json::json!({}));
    }
    forget(dir, FILE)
}

pub(crate) fn forget(dir: &Path, file: &str) -> Result<(), String> {
    let path = dir.join(file);
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{}: {e}", path.display()))
        }
        _ => Ok(()),
    }
}

struct Inner {
    dir: PathBuf,
    since: Since,
    log: Arc<dyn Log>,
    stop: AtomicBool,
    /// Set when something was logged.
    nudged: Mutex<bool>,
    wake: Condvar,
    view: Mutex<View>,
    key_file: Mutex<Option<PathBuf>>,
    mail: Mutex<Mail>,
    /// Spots to hand to the coordinator, with the name of the computer.
    out: Mutex<Vec<(String, Pass)>>,
    /// Why the last one was not handed over.
    not_passed: Mutex<Option<String>>,
}

/// Keeps this computer and the coordinator the same. Drop stops it.
pub struct Member {
    inner: Arc<Inner>,
    line: HangUp,
    thread: Option<JoinHandle<()>>,
}

impl Member {
    /// Go on with the log that was joined with `dir`.
    ///
    /// # Errors
    ///
    /// This computer has not joined one.
    pub fn start(dir: &Path, since: Since, log: Arc<dyn Log>) -> Result<Self, String> {
        let saved = Saved::read(dir, FILE)?;
        let client = saved.client();
        let line = client.hang_up();
        let inner = Arc::new(Inner {
            dir: dir.into(),
            since,
            log,
            stop: AtomicBool::new(false),
            nudged: Mutex::default(),
            wake: Condvar::new(),
            key_file: Mutex::default(),
            mail: Mutex::default(),
            out: Mutex::default(),
            not_passed: Mutex::default(),
            view: Mutex::new(View {
                state: if saved.activation.is_some() {
                    State::Joining
                } else {
                    State::Waiting
                },
                problem: None,
                address: saved.address.to_string(),
                fingerprint: Some(saved.fingerprint.clone()),
                lead: saved.lead.clone(),
                invitation: None,
                asking: Vec::new(),
                computers: Vec::new(),
                shared: 0,
                only_here: 0,
                conflicts: 0,
                verified: false,
                changes: 0,
                direct: false,
                passed: Vec::new(),
            }),
        });
        let work = Arc::clone(&inner);
        let thread = thread::Builder::new()
            .name("live-member".into())
            .spawn(move || run(&work, saved, client))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            inner,
            line,
            thread: Some(thread),
        })
    }

    /// Something was logged or changed: compare now.
    pub fn nudge(&self) {
        *lock(&self.inner.nudged) = true;
        self.inner.wake.notify_all();
    }

    /// Hand a spot to the operator of another computer, by way of the
    /// coordinator. None is the coordinator.
    ///
    /// # Errors
    ///
    /// The coordinator does not answer now, so a spot would arrive too late.
    pub fn pass(&self, to: Option<&str>, spot: Spot) -> Result<(), String> {
        let name = {
            let view = lock(&self.inner.view);
            if !matches!(view.state, State::Together | State::Behind) {
                return Err("the coordinator is not reached now".into());
            }
            let other = |id: &str| view.computers.iter().find(|c| c.id == id && !c.own);
            match to {
                None => view.lead.clone(),
                Some(id) => other(id)
                    .ok_or("that computer is no longer in the log")?
                    .name
                    .clone(),
            }
        };
        let to = to.map(str::to_string);
        *lock(&self.inner.not_passed) = None;
        lock(&self.inner.out).push((name, Pass { to, spot }));
        self.nudge();
        Ok(())
    }

    /// The coordinator, to ask for the serial numbers of a contest.
    ///
    /// # Errors
    ///
    /// The coordinator does not answer now.
    pub fn numbers(&self) -> Result<Numbers, String> {
        if !matches!(
            lock(&self.inner.view).state,
            State::Together | State::Behind
        ) {
            return Err("the coordinator is not reached now".into());
        }
        Ok(Numbers::there(Saved::read(&self.inner.dir, FILE)?.client()))
    }

    /// The operator is done with a spot that was handed over.
    pub fn put_away(&self, id: &str) {
        lock(&self.inner.mail).put_away(id);
    }

    /// Everything the window shows.
    #[must_use]
    pub fn view(&self) -> View {
        let mut view = lock(&self.inner.view).clone();
        view.passed = lock(&self.inner.mail).here();
        let not_passed = lock(&self.inner.not_passed).clone();
        view.problem = view.problem.or(not_passed);
        view
    }

    /// The activation key, once the coordinator sent it.
    #[must_use]
    pub fn key_file(&self) -> Option<PathBuf> {
        lock(&self.inner.key_file).clone()
    }
}

impl Drop for Member {
    fn drop(&mut self) {
        self.inner.stop.store(true, Ordering::SeqCst);
        self.nudge();
        self.line.now();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Inner {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn pause(&self, time: Duration) {
        let nudged = lock(&self.nudged);
        let (mut nudged, _) = self
            .wake
            .wait_timeout_while(nudged, time, |nudged| !*nudged)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *nudged = false;
    }

    /// Show a failure. False when trying again is of no use.
    fn failed(&self, failure: &Failure) -> bool {
        let mut view = lock(&self.view);
        view.verified = false;
        let removed = matches!(failure, Failure::Refused { status: 401, .. });
        let waited = view.state == State::Waiting;
        view.state = match (removed, waited) {
            (true, _) => State::Removed,
            // Still waiting for the answer.
            (false, true) => State::Waiting,
            (false, false) => State::Lost,
        };
        view.problem = Some(match failure {
            Failure::Refused { status: 401, .. } if waited => {
                "The coordinator did not accept this computer".into()
            }
            Failure::Refused { status: 401, .. } => {
                "The coordinator took this computer out of the log".into()
            }
            other => other.to_string(),
        });
        !removed
    }
}

fn run(inner: &Inner, mut saved: Saved, mut client: Client) {
    let Some(key) = accepted(inner, &mut saved, &mut client) else {
        return;
    };
    // What the coordinator confirmed that it stored.
    let mut confirmed = Contacts::new();
    while !inner.stopped() {
        hand_over(inner, &mut client);
        let done = round(inner, &key, &mut client, &mut confirmed);
        if inner.stopped() {
            return;
        }
        let goes_on = match &done {
            Ok(()) => true,
            Err(failure) => inner.failed(failure),
        };
        // Count again, for contacts logged while nothing answered.
        if let Ok(holding) = inner.log.holding(&key, inner.since) {
            let mut view = lock(&inner.view);
            view.shared = holding.contacts.len();
            view.conflicts = holding.conflicts;
            view.only_here = lacking(&holding.contacts, &confirmed);
        }
        if !goes_on {
            return;
        }
        inner.pause(EVERY);
    }
}

/// Give the coordinator the spots for others. One that cannot be given now is
/// dropped and named: later it would be of no use.
fn hand_over(inner: &Inner, client: &mut Client) {
    let out = std::mem::take(&mut *lock(&inner.out));
    for (name, pass) in out {
        if let Err(failure) = client.post::<serde_json::Value>("/pass", &pass) {
            let call = &pass.spot.call;
            let text = format!("{call} was not passed to {name}: {failure}");
            *lock(&inner.not_passed) = Some(text);
        }
    }
}

/// Keep the activation key that came over, for the conflicts and the folder.
pub(crate) fn keep_key(dir: &Path, key: &Key) -> (PathBuf, Result<(), String>) {
    let dir = folder(dir, key);
    let path = dir.join("activation.key");
    let kept = std::fs::create_dir_all(&dir)
        .and_then(|()| store::write_private(&path, key))
        .map_err(|e| format!("{}: {e}", path.display()));
    (path, kept)
}

/// The activation key, after waiting for the operator's answer if need be.
fn accepted(inner: &Inner, saved: &mut Saved, client: &mut Client) -> Option<Key> {
    loop {
        if inner.stopped() {
            return None;
        }
        if let Some(key) = saved.activation.as_deref().and_then(wire::bytes) {
            let (path, kept) = keep_key(&inner.dir, &key);
            let mut view = lock(&inner.view);
            view.problem = kept.err();
            view.state = State::Joining;
            view.lead.clone_from(&saved.lead);
            *lock(&inner.key_file) = Some(path);
            return Some(key);
        }
        match client.post::<Welcome>("/welcome", &serde_json::json!({})) {
            Ok(welcome) => {
                lock(&inner.view).problem = None;
                if welcome.activation.is_some() {
                    saved.lead = welcome.lead;
                    saved.activation = welcome.activation;
                    if let Err(text) = saved.write(&inner.dir, FILE) {
                        lock(&inner.view).problem = Some(text);
                    }
                    continue;
                }
            }
            Err(failure) => {
                if !inner.stopped() && !inner.failed(&failure) {
                    return None;
                }
            }
        }
        inner.pause(ASK);
    }
}

/// Why a round ended early.
pub(crate) enum Broke {
    Line(Failure),
    /// The log on this computer failed. It is tried again.
    Log(String),
}

impl From<Failure> for Broke {
    fn from(failure: Failure) -> Self {
        Self::Line(failure)
    }
}

/// How a round ended.
pub(crate) struct Done {
    pub same: bool,
    pub standing: Standing,
    /// Why contacts are still missing on either side.
    pub refused: Option<String>,
}

/// One side of a comparison.
pub(crate) struct Round<'a> {
    pub log: &'a dyn Log,
    pub key: &'a Key,
    pub since: Since,
    pub stopped: &'a dyn Fn() -> bool,
    /// Contacts from the other side were stored here.
    pub stored: &'a dyn Fn(),
    /// Where spots from other operators go.
    pub mail: &'a Mutex<Mail>,
}

impl Round<'_> {
    /// Compare and exchange until both sides have stored the same. None when
    /// it was stopped, or goes on with the next comparison.
    pub(crate) fn run(
        &self,
        client: &mut Client,
        confirmed: &mut Contacts,
    ) -> Result<Option<Done>, Broke> {
        let mut before = None;
        let mut refused: Option<(usize, String)> = None;
        for _ in 0..ROUNDS {
            if (self.stopped)() {
                return Ok(None);
            }
            let holding = self.log.holding(self.key, self.since);
            let mine = holding.map_err(Broke::Log)?.contacts;
            let sum = wire::sum(&mine);
            let ask = Ask {
                protocol: wire::PROTOCOL,
                sum: sum.clone(),
                got: lock(self.mail).got(),
            };
            let mut standing: Standing = client.post("/state", &ask)?;
            for passed in standing.passed.drain(..) {
                lock(self.mail).receive(passed);
            }
            let same = standing.sum == sum;
            let now = (sum, standing.sum.clone());
            // Neither side took anything: a contact one of them refuses.
            let stuck = before.as_ref() == Some(&now);
            if same || stuck {
                if same {
                    *confirmed = mine;
                }
                return Ok(Some(Done {
                    same,
                    standing,
                    refused: refused.filter(|_| !same).map(|(n, why)| {
                        let contacts = if n == 1 { "contact" } else { "contacts" };
                        format!("{n} {contacts} could not be exchanged: {why}")
                    }),
                }));
            }
            before = Some(now);
            refused = self.exchange(client, mine, confirmed)?;
        }
        Ok(None)
    }

    /// Send and take what differs. Says how many contacts a side refused.
    fn exchange(
        &self,
        client: &mut Client,
        mine: Contacts,
        confirmed: &mut Contacts,
    ) -> Result<Option<(usize, String)>, Broke> {
        let held = wire::text(&mine);
        let compared: Compared = client.post("/compare", &Compare { held })?;
        let taken = self.log.take(self.key, compared.records);
        let taken = taken.map_err(Broke::Log)?;
        if taken.added + taken.updated > 0 {
            (self.stored)();
        }
        let mut no = Receipt::from(&taken).refused;
        let mut want: Vec<[u8; 16]> = compared
            .want
            .iter()
            .filter_map(|event| wire::bytes(event))
            .collect();
        // What the other side does not want, it has stored the same.
        *confirmed = mine;
        for event in &want {
            confirmed.remove(event);
        }
        while !want.is_empty() && !(self.stopped)() {
            let records = self.log.records(self.key, want.clone(), wire::BATCH);
            let records = records.map_err(Broke::Log)?;
            let receipt: Receipt = client.post("/take", &Take { records })?;
            let stored = wire::contacts(&receipt.held).unwrap_or_default();
            let left = want.len();
            want.retain(|event| {
                !stored.contains_key(event) && !receipt.refused.contains_key(&secret::hex(event))
            });
            confirmed.extend(stored);
            no.extend(receipt.refused);
            if want.len() == left {
                break;
            }
        }
        let n = no.len();
        Ok(no.into_values().next().map(|why| (n, why)))
    }
}

fn round(
    inner: &Inner,
    key: &Key,
    client: &mut Client,
    confirmed: &mut Contacts,
) -> Result<(), Failure> {
    let round = Round {
        log: &*inner.log,
        key,
        since: inner.since,
        stopped: &|| inner.stopped(),
        stored: &|| lock(&inner.view).changes += 1,
        mail: &inner.mail,
    };
    match round.run(client, confirmed) {
        Ok(Some(done)) => {
            let mut view = lock(&inner.view);
            view.computers = done.standing.computers;
            view.verified = done.same && done.standing.verified;
            view.state = if done.same {
                State::Together
            } else {
                State::Behind
            };
            view.problem = done.refused;
            Ok(())
        }
        Ok(None) => Ok(()),
        Err(Broke::Line(failure)) => Err(failure),
        // Shown like a fault of the line, and tried again.
        Err(Broke::Log(text)) => Err(Failure::Lost(format!("this log: {text}"))),
    }
}
