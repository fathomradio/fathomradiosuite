// SPDX-License-Identifier: MIT

//! Who may see the station and who may tune it.
//!
//! Times are passed in, so the rules can be tested without waiting.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::secret;
use crate::store::{utc, Device, Entry, Identity, Saved, Store};

pub(crate) const CODE_LIFE: Duration = Duration::from_secs(10 * 60);
const CODE_TRIES: u32 = 5;
/// How long the operator has to accept a device that sent the code.
const WAIT_LIFE: Duration = Duration::from_secs(10 * 60);
pub(crate) const SESSION_LIFE: Duration = Duration::from_secs(12 * 60 * 60);
/// A device not heard from for this long stops tuning until asked again.
const QUIET: Duration = Duration::from_secs(5);
const MAX_WAITING: usize = 8;
const MAX_SESSIONS: usize = 64;
const MAX_DEVICES: usize = 64;
const MAX_NAME: usize = 40;
pub(crate) const PASSWORD_LENGTH: std::ops::RangeInclusive<usize> = 12..=128;
const FREE_TRIES: u32 = 5;
const HOUR: Duration = Duration::from_secs(60 * 60);
const TRIES_AN_HOUR: usize = 60;
const TUNES_A_SECOND: usize = 10;
/// Log lines the controls page shows.
const RECENT: usize = 50;
/// A device's last visit is written down at most this often.
const SEEN_EVERY: Duration = Duration::from_secs(10 * 60);

/// Who a request comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Guest {
    /// Sent the right code. The operator has not answered yet.
    Waiting,
    /// A device the operator accepted.
    Device { id: String, name: String },
    /// Someone who knows the shared password. It can only ever view.
    Password,
}

#[derive(Clone)]
struct Code {
    text: String,
    until: Instant,
    tries: u32,
}

struct Waiting {
    id: String,
    name: String,
    key: String,
    from: IpAddr,
    until: Instant,
}

struct Heard {
    at: Instant,
    tuning: bool,
    tunes: VecDeque<Instant>,
    saved: Option<Instant>,
}

/// Wrong passwords, by address and in all.
#[derive(Default)]
struct Guesses {
    by: HashMap<IpAddr, (u32, Instant)>,
    all: VecDeque<Instant>,
}

pub(crate) struct Access {
    store: Store,
    saved: Saved,
    code: Option<Code>,
    waiting: Vec<Waiting>,
    /// Hash of a password session's key, and when it ends.
    sessions: HashMap<String, Instant>,
    heard: HashMap<String, Heard>,
    guesses: Guesses,
    recent: VecDeque<Entry>,
    /// Why the last write failed.
    fault: Option<String>,
}

/// What the controls page shows. No key, password or hash.
#[derive(Serialize)]
pub(crate) struct Overview {
    code: Option<OpenCode>,
    waiting: Vec<WaitingView>,
    devices: Vec<DeviceView>,
    password: bool,
    sessions: usize,
    callsign: Option<String>,
    log: Vec<Entry>,
    fault: Option<String>,
}

#[derive(Serialize)]
struct OpenCode {
    text: String,
    left_s: u64,
}

#[derive(Serialize)]
struct WaitingView {
    id: String,
    name: String,
    from: String,
}

#[derive(Serialize)]
struct DeviceView {
    id: String,
    name: String,
    tune: bool,
    added: String,
    seen: Option<String>,
    here: bool,
    tuning: bool,
}

impl Access {
    pub(crate) fn new(store: Store, saved: Saved) -> Self {
        Self {
            store,
            saved,
            code: None,
            waiting: Vec::new(),
            sessions: HashMap::new(),
            heard: HashMap::new(),
            guesses: Guesses::default(),
            recent: VecDeque::new(),
            fault: None,
        }
    }

    pub(crate) fn identity(&self) -> Option<&Identity> {
        self.saved.identity.as_ref()
    }

    pub(crate) fn set_identity(&mut self, identity: Identity) -> io::Result<()> {
        self.saved.identity = Some(identity);
        self.store.save(&self.saved)
    }

    pub(crate) fn callsign(&self) -> Option<String> {
        self.saved.callsign.clone()
    }

    fn save(&mut self) {
        let result = self.store.save(&self.saved);
        self.note_fault(result);
    }

    fn note_fault(&mut self, result: io::Result<()>) {
        self.fault = result
            .err()
            .map(|e| format!("This could not be saved and is lost at the next start: {e}"));
    }

    pub(crate) fn log(&mut self, what: &'static str, name: &str, from: Option<IpAddr>) {
        let entry = Entry {
            at: utc(),
            what,
            name: name.into(),
            from: from.map(|ip| ip.to_string()).unwrap_or_default(),
        };
        if let Err(err) = self.store.log(&entry) {
            self.note_fault(Err(err));
        }
        self.recent.push_front(entry);
        self.recent.truncate(RECENT);
    }

    /// Open a new code. An earlier one stops working.
    pub(crate) fn open_code(&mut self, now: Instant) -> Result<(), String> {
        self.code = Some(Code {
            text: secret::code()?,
            until: now + CODE_LIFE,
            tries: 0,
        });
        Ok(())
    }

    pub(crate) fn close_code(&mut self) {
        self.code = None;
    }

    /// The open code, for the QR.
    pub(crate) fn code(&self, now: Instant) -> Option<&str> {
        let code = self.code.as_ref().filter(|code| code.until > now)?;
        Some(&code.text)
    }

    /// Trade the code for a key that means nothing until the operator accepts
    /// the device.
    pub(crate) fn join(
        &mut self,
        typed: &str,
        name: &str,
        from: IpAddr,
        now: Instant,
    ) -> Result<String, String> {
        // The same words for every reason, so a wrong try teaches nothing.
        let refused = || "This code is wrong or no longer works".to_string();
        self.waiting.retain(|w| w.until > now);
        let Some(code) = self.code.as_mut().filter(|code| code.until > now) else {
            self.code = None;
            return Err(refused());
        };
        if secret::tidy(typed) != code.text {
            code.tries += 1;
            if code.tries >= CODE_TRIES {
                self.code = None;
                self.log("code closed after wrong tries", "", Some(from));
            }
            return Err(refused());
        }
        if self.waiting.len() >= MAX_WAITING || self.saved.devices.len() >= MAX_DEVICES {
            return Err("Too many devices. Remove one at the station first".into());
        }
        let (key, id) = (secret::key()?, secret::id()?);
        self.code = None;
        let name = tidy_name(name);
        self.log("asked to join", &name, Some(from));
        self.waiting.push(Waiting {
            id,
            name,
            key: secret::hash(&key),
            from,
            until: now + WAIT_LIFE,
        });
        Ok(key)
    }

    /// The operator's answer to a waiting device. False when it is gone.
    pub(crate) fn decide(&mut self, id: &str, accept: bool, now: Instant) -> bool {
        self.waiting.retain(|w| w.until > now);
        let Some(at) = self.waiting.iter().position(|w| w.id == id) else {
            return false;
        };
        let asked = self.waiting.remove(at);
        if accept {
            self.saved.devices.push(Device {
                id: asked.id,
                name: asked.name.clone(),
                tune: false,
                key: asked.key,
                added: utc(),
                seen: None,
            });
            self.save();
            self.log("accepted", &asked.name, Some(asked.from));
        } else {
            self.log("refused", &asked.name, Some(asked.from));
        }
        true
    }

    /// Let a device tune, or take that back.
    pub(crate) fn grant(&mut self, id: &str, tune: bool) -> bool {
        let Some(device) = self.saved.devices.iter_mut().find(|d| d.id == id) else {
            return false;
        };
        device.tune = tune;
        let name = device.name.clone();
        if !tune {
            if let Some(heard) = self.heard.get_mut(id) {
                heard.tuning = false;
            }
        }
        self.save();
        self.log(
            if tune {
                "tuning allowed"
            } else {
                "tuning taken back"
            },
            &name,
            None,
        );
        true
    }

    pub(crate) fn remove(&mut self, id: &str) -> bool {
        let Some(at) = self.saved.devices.iter().position(|d| d.id == id) else {
            return false;
        };
        let device = self.saved.devices.remove(at);
        self.heard.remove(id);
        self.save();
        self.log("removed", &device.name, None);
        true
    }

    /// Set or clear the shared password, from its hash. Ends every session
    /// that used the old one.
    pub(crate) fn set_password(&mut self, hash: Option<String>) {
        self.sessions.clear();
        let what = if hash.is_some() {
            "password set"
        } else {
            "password turned off"
        };
        self.saved.password = hash;
        self.save();
        self.log(what, "", None);
    }

    pub(crate) fn set_callsign(&mut self, callsign: Option<String>) {
        self.saved.callsign = callsign;
        self.save();
    }

    /// Count a password try before it is checked, and return the hash to check
    /// against. Counting first means tries made side by side all count.
    pub(crate) fn try_password(&mut self, from: IpAddr, now: Instant) -> Result<String, String> {
        let stored = self
            .saved
            .password
            .clone()
            .ok_or("There is no shared password")?;
        self.guesses.count(from, now)?;
        Ok(stored)
    }

    /// The password fitted `stored`: open a session.
    pub(crate) fn password_right(
        &mut self,
        stored: &str,
        from: IpAddr,
        now: Instant,
    ) -> Result<String, String> {
        // It may have been changed while it was being checked.
        if self.saved.password.as_deref() != Some(stored) {
            return Err("The password was just changed".into());
        }
        self.guesses.forgive(from);
        self.sessions.retain(|_, until| *until > now);
        if self.sessions.len() >= MAX_SESSIONS {
            return Err("Too many people are watching".into());
        }
        let key = secret::key()?;
        self.sessions.insert(secret::hash(&key), now + SESSION_LIFE);
        self.log("joined with the password", "", Some(from));
        Ok(key)
    }

    pub(crate) fn password_wrong(&mut self, from: IpAddr) {
        self.log("wrong password", "", Some(from));
    }

    /// Who holds `key`. A session is looked for only among sessions, so no
    /// entry in the file can raise one.
    pub(crate) fn who(&self, key: &str, now: Instant) -> Option<Guest> {
        let hash = secret::hash(key);
        if let Some(d) = self.saved.devices.iter().find(|d| d.key == hash) {
            return Some(Guest::Device {
                id: d.id.clone(),
                name: d.name.clone(),
            });
        }
        if self.sessions.get(&hash).is_some_and(|until| *until > now) {
            return Some(Guest::Password);
        }
        self.waiting
            .iter()
            .any(|w| w.key == hash && w.until > now)
            .then_some(Guest::Waiting)
    }

    /// A device spoke. After a silence it must ask to tune again.
    pub(crate) fn heard(&mut self, id: &str, now: Instant) {
        let heard = self.heard.entry(id.into()).or_insert(Heard {
            at: now,
            tuning: false,
            tunes: VecDeque::new(),
            saved: None,
        });
        if now.saturating_duration_since(heard.at) > QUIET {
            heard.tuning = false;
        }
        heard.at = now;
        if heard.saved.is_none_or(|at| now - at > SEEN_EVERY) {
            heard.saved = Some(now);
            if let Some(device) = self.saved.devices.iter_mut().find(|d| d.id == id) {
                device.seen = Some(utc());
            }
            self.save();
        }
    }

    /// Start or stop tuning, by the button on the device. False when the
    /// operator has not allowed it.
    pub(crate) fn set_tuning(&mut self, id: &str, on: bool) -> bool {
        let allowed = self.may_tune(id);
        if let Some(heard) = self.heard.get_mut(id) {
            heard.tuning = on && allowed;
        }
        allowed || !on
    }

    pub(crate) fn may_tune(&self, id: &str) -> bool {
        self.saved.devices.iter().any(|d| d.id == id && d.tune)
    }

    /// Allowed, turned on at the device, and heard from just now.
    pub(crate) fn is_tuning(&self, id: &str, now: Instant) -> bool {
        self.may_tune(id)
            && self
                .heard
                .get(id)
                .is_some_and(|h| h.tuning && now.saturating_duration_since(h.at) <= QUIET)
    }

    /// Count one tuning request. False when there are too many.
    pub(crate) fn count_tune(&mut self, id: &str, now: Instant) -> bool {
        let Some(heard) = self.heard.get_mut(id) else {
            return false;
        };
        let second = Duration::from_secs(1);
        while heard.tunes.front().is_some_and(|at| now - *at >= second) {
            heard.tunes.pop_front();
        }
        if heard.tunes.len() >= TUNES_A_SECOND {
            return false;
        }
        heard.tunes.push_back(now);
        true
    }

    pub(crate) fn overview(&self, now: Instant) -> Overview {
        Overview {
            code: self
                .code
                .as_ref()
                .filter(|code| code.until > now)
                .map(|code| OpenCode {
                    text: code.text.clone(),
                    left_s: (code.until - now).as_secs(),
                }),
            waiting: self
                .waiting
                .iter()
                .filter(|w| w.until > now)
                .map(|w| WaitingView {
                    id: w.id.clone(),
                    name: w.name.clone(),
                    from: w.from.to_string(),
                })
                .collect(),
            devices: self
                .saved
                .devices
                .iter()
                .map(|d| DeviceView {
                    id: d.id.clone(),
                    name: d.name.clone(),
                    tune: d.tune,
                    added: d.added.clone(),
                    seen: d.seen.clone(),
                    here: self
                        .heard
                        .get(&d.id)
                        .is_some_and(|h| now.saturating_duration_since(h.at) <= QUIET),
                    tuning: self.is_tuning(&d.id, now),
                })
                .collect(),
            password: self.saved.password.is_some(),
            sessions: self.sessions.values().filter(|until| **until > now).count(),
            callsign: self.saved.callsign.clone(),
            log: self.recent.iter().cloned().collect(),
            fault: self.fault.clone(),
        }
    }
}

impl Guesses {
    fn count(&mut self, from: IpAddr, now: Instant) -> Result<(), String> {
        while self.all.front().is_some_and(|at| now - *at >= HOUR) {
            self.all.pop_front();
        }
        self.by.retain(|_, (_, until)| now < *until + HOUR);
        let wait = |left: Duration| {
            Err(format!(
                "Too many wrong tries. Wait {} minutes",
                left.as_secs().div_ceil(60).max(1)
            ))
        };
        if let Some((_, until)) = self.by.get(&from).filter(|(_, until)| *until > now) {
            return wait(*until - now);
        }
        if self.all.len() >= TRIES_AN_HOUR {
            return wait(self.all.front().map_or(HOUR, |at| *at + HOUR - now));
        }
        self.all.push_back(now);
        let (tries, until) = self.by.entry(from).or_insert((0, now));
        *tries += 1;
        *until = match tries.checked_sub(FREE_TRIES) {
            // One minute, then twice as long each time, up to an hour.
            Some(over) => now + Duration::from_secs(60 << over.min(6)).min(HOUR),
            None => now,
        };
        Ok(())
    }

    /// The right password: the count for this address starts again, and the
    /// try does not use up the hour's share.
    fn forgive(&mut self, from: IpAddr) {
        self.by.remove(&from);
        self.all.pop_back();
    }
}

/// A name from another device: shown as text, short, on one line, and with
/// nothing that could change the direction of the text around it.
fn tidy_name(name: &str) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    let name: String = name.chars().filter(|c| !hidden(*c)).collect();
    let name: String = name.trim().chars().take(MAX_NAME).collect();
    if name.is_empty() {
        "Unnamed device".into()
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    struct Folder(std::path::PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn folder(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("fathom-access-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Folder(dir)
    }

    fn open(dir: &Folder) -> Access {
        let (store, saved) = Store::open(&dir.0).unwrap();
        Access::new(store, saved)
    }

    fn ip(n: u8) -> IpAddr {
        IpAddr::from([192, 168, 1, n])
    }

    fn device(access: &mut Access, now: Instant) -> (String, String) {
        access.open_code(now).unwrap();
        let code = access.code(now).unwrap().to_string();
        let key = access.join(&code, "Phone", ip(2), now).unwrap();
        let id = access.waiting[0].id.clone();
        assert!(access.decide(&id, true, now));
        (key, id)
    }

    #[test]
    fn a_code_works_once_and_only_with_the_operators_answer() {
        let dir = folder("once");
        let mut access = open(&dir);
        let now = Instant::now();
        assert!(access.join("", "x", ip(2), now).is_err(), "no code is open");
        access.open_code(now).unwrap();
        let code = access.code(now).unwrap().to_string();
        let typed = format!("{}-{}", code[..4].to_lowercase(), &code[4..]);
        let key = access.join(&typed, "Phone", ip(2), now).unwrap();
        assert!(access.join(&code, "Other", ip(3), now).is_err(), "twice");
        assert_eq!(access.who(&key, now), Some(Guest::Waiting));
        assert!(!access.is_tuning("", now));

        let id = access.waiting[0].id.clone();
        assert!(access.decide(&id, false, now));
        assert_eq!(access.who(&key, now), None);
        assert!(!access.decide(&id, true, now), "refused is final");

        // Nobody answered.
        access.open_code(now).unwrap();
        let code = access.code(now).unwrap().to_string();
        let key = access.join(&code, "Phone", ip(2), now).unwrap();
        let id = access.waiting[0].id.clone();
        let late = now + WAIT_LIFE;
        assert_eq!(access.who(&key, late), None);
        assert!(!access.decide(&id, true, late));
    }

    #[test]
    fn a_code_ends_by_time_wrong_tries_or_the_operator() {
        let dir = folder("ends");
        let mut access = open(&dir);
        let now = Instant::now();
        let fresh = |access: &mut Access| {
            access.open_code(now).unwrap();
            access.code(now).unwrap().to_string()
        };
        let code = fresh(&mut access);
        assert!(access.join(&code, "x", ip(2), now + CODE_LIFE).is_err());

        let code = fresh(&mut access);
        for n in 0..5 {
            // From anyone: the tries are not counted by address.
            assert!(access.join("22222222", "x", ip(n), now).is_err());
        }
        assert!(access.join(&code, "x", ip(9), now).is_err());

        let code = fresh(&mut access);
        access.close_code();
        assert!(access.join(&code, "x", ip(2), now).is_err());

        let old = fresh(&mut access);
        let new = fresh(&mut access);
        assert!(access.join(&old, "x", ip(2), now).is_err());
        assert!(access.join(&new, "x", ip(2), now).is_ok());
    }

    #[test]
    fn devices_survive_a_restart_and_the_code_does_not() {
        let dir = folder("restart");
        let now = Instant::now();
        let (key, id) = {
            let mut access = open(&dir);
            let made = device(&mut access, now);
            access.open_code(now).unwrap();
            made
        };
        let text = std::fs::read_to_string(dir.0.join("gateway.json")).unwrap();
        assert!(!text.contains(&key), "only the hash is kept");
        let mut access = open(&dir);
        assert!(access.code(now).is_none());
        assert!(matches!(access.who(&key, now), Some(Guest::Device { .. })));
        assert!(access.remove(&id));
        assert_eq!(access.who(&key, now), None);
        assert_eq!(open(&dir).who(&key, now), None);
        #[cfg(unix)]
        for file in ["gateway.json", "gateway-log.jsonl"] {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.0.join(file)).unwrap().permissions();
            assert_eq!(mode.mode() & 0o777, 0o600, "{file}");
        }
        let log = std::fs::read_to_string(dir.0.join("gateway-log.jsonl")).unwrap();
        assert!(log.contains("accepted") && log.contains("removed"));
        assert!(!log.contains(&key));
    }

    #[test]
    fn a_damaged_registry_is_left_as_it_is() {
        let dir = folder("damaged");
        std::fs::create_dir_all(&dir.0).unwrap();
        std::fs::write(dir.0.join("gateway.json"), "{\"devices\": [").unwrap();
        let err = Store::open(&dir.0).err().unwrap();
        assert!(err.to_string().contains("gateway.json"), "{err}");
        let kept = std::fs::read_to_string(dir.0.join("gateway.json")).unwrap();
        assert_eq!(kept, "{\"devices\": [");
    }

    #[test]
    fn tuning_needs_the_grant_the_button_and_a_live_device() {
        let dir = folder("tuning");
        let mut access = open(&dir);
        let now = Instant::now();
        let (_, id) = device(&mut access, now);
        access.heard(&id, now);
        assert!(!access.set_tuning(&id, true), "not granted");
        assert!(!access.is_tuning(&id, now));
        assert!(access.grant(&id, true));
        assert!(!access.is_tuning(&id, now), "the button was not pressed");
        assert!(access.set_tuning(&id, true));
        assert!(access.is_tuning(&id, now));

        // Silent for too long: a view again, also once it is back.
        assert!(!access.is_tuning(&id, now + 6 * S));
        access.heard(&id, now + 6 * S);
        assert!(!access.is_tuning(&id, now + 6 * S));
        assert!(access.set_tuning(&id, true));
        for n in 7..20 {
            access.heard(&id, now + n * S);
        }
        assert!(access.is_tuning(&id, now + 19 * S));

        assert!(access.grant(&id, false));
        assert!(!access.is_tuning(&id, now + 19 * S));
        assert!(access.grant(&id, true));
        assert!(!access.is_tuning(&id, now + 19 * S), "never by itself");
    }

    #[test]
    fn ten_tunes_a_second_and_no_more() {
        let dir = folder("rate");
        let mut access = open(&dir);
        let now = Instant::now();
        let (_, id) = device(&mut access, now);
        assert!(!access.count_tune(&id, now), "never heard from");
        access.heard(&id, now);
        assert!((0..10).all(|_| access.count_tune(&id, now)));
        assert!(!access.count_tune(&id, now + S / 2));
        assert!(access.count_tune(&id, now + S));
    }

    #[test]
    fn a_password_only_ever_views_and_ends_when_it_changes() {
        let dir = folder("password");
        let mut access = open(&dir);
        let now = Instant::now();
        assert!(access.try_password(ip(2), now).is_err(), "off at first");
        access.set_password(Some("hash-a".into()));
        let stored = access.try_password(ip(2), now).unwrap();
        let key = access.password_right(&stored, ip(2), now).unwrap();
        assert_eq!(access.who(&key, now), Some(Guest::Password));
        assert_eq!(access.who(&key, now + SESSION_LIFE), None);
        // It has no device id, so nothing in the file can let it tune.
        assert!(access.saved.devices.is_empty());

        access.set_password(Some("hash-b".into()));
        assert_eq!(access.who(&key, now), None);
        assert!(access.password_right(&stored, ip(2), now).is_err());
    }

    #[test]
    fn wrong_passwords_wait_longer_each_time() {
        let mut guesses = Guesses::default();
        let now = Instant::now();
        assert!((0..5).all(|_| guesses.count(ip(2), now).is_ok()));
        assert!(guesses.count(ip(2), now + 59 * S).is_err());
        assert!(guesses.count(ip(3), now).is_ok(), "another address");
        assert!(guesses.count(ip(2), now + 60 * S).is_ok());
        assert!(guesses.count(ip(2), now + 179 * S).is_err());
        assert!(guesses.count(ip(2), now + 180 * S).is_ok());

        let mut guesses = Guesses::default();
        assert!((0..60).all(|n| guesses.count(ip(n), now).is_ok()));
        assert!(guesses.count(ip(99), now).is_err(), "all together");
        assert!(guesses.count(ip(99), now + HOUR).is_ok());
    }

    #[test]
    fn names_are_short_plain_text() {
        assert_eq!(tidy_name("  My\u{202e} phone\n\u{7}"), "My phone");
        assert_eq!(tidy_name("\u{200b}\t"), "Unnamed device");
        assert_eq!(tidy_name(&"é".repeat(90)).chars().count(), 40);
    }
}
