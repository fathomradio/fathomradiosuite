// SPDX-License-Identifier: MIT

//! Who may see the station and who may tune it.
//!
//! Times are passed in, so the rules can be tested without waiting.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::net::IpAddr;
use std::time::{Duration, Instant};

use fathom_pairing::registry::{Holder, OpenCode, Registry, WaitingView};
use fathom_pairing::secret;
use fathom_pairing::store::Entry;
use serde::{Deserialize, Serialize};

pub(crate) const SESSION_LIFE: Duration = Duration::from_secs(12 * 60 * 60);
/// A device not heard from for this long stops tuning until asked again.
const QUIET: Duration = Duration::from_secs(5);
const MAX_SESSIONS: usize = 64;
pub(crate) const PASSWORD_LENGTH: std::ops::RangeInclusive<usize> = 12..=128;
const FREE_TRIES: u32 = 5;
const HOUR: Duration = Duration::from_secs(60 * 60);
const TRIES_AN_HOUR: usize = 60;
const TUNES_A_SECOND: usize = 10;
/// Audio takes 16 kB a second for each, from the home's own line.
const MAX_LISTENING: usize = 4;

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

struct Heard {
    at: Instant,
    tuning: bool,
    tunes: VecDeque<Instant>,
    /// When it last asked for audio or the waterfall.
    listened: Option<Instant>,
}

/// Wrong passwords, by address and in all.
#[derive(Default)]
struct Guesses {
    by: HashMap<IpAddr, (u32, Instant)>,
    all: VecDeque<Instant>,
}

/// What the gateway keeps beside its devices.
#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Extra {
    /// Argon2id. None while the shared password is off.
    #[serde(default)]
    password: Option<String>,
    /// Shown to viewers when set.
    #[serde(default)]
    callsign: Option<String>,
    /// Devices that may hear the receiver and see its waterfall.
    #[serde(default)]
    listen: BTreeSet<String>,
}

pub(crate) struct Access {
    /// The devices, the join code and the log.
    pub(crate) devices: Registry<Extra>,
    /// Hash of a password session's key, and when it ends.
    sessions: HashMap<String, Instant>,
    heard: HashMap<String, Heard>,
    guesses: Guesses,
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
struct DeviceView {
    id: String,
    name: String,
    tune: bool,
    listen: bool,
    added: String,
    seen: Option<String>,
    here: bool,
    tuning: bool,
    listening: bool,
}

impl Access {
    pub(crate) fn new(devices: Registry<Extra>) -> Self {
        Self {
            devices,
            sessions: HashMap::new(),
            heard: HashMap::new(),
            guesses: Guesses::default(),
        }
    }

    pub(crate) fn callsign(&self) -> Option<String> {
        self.devices.extra().callsign.clone()
    }

    fn name(&self, id: &str) -> String {
        self.devices
            .device(id)
            .map(|d| d.name.clone())
            .unwrap_or_default()
    }

    /// Let a device tune, or take that back.
    pub(crate) fn grant(&mut self, id: &str, tune: bool) -> bool {
        if !self.devices.grant(id, tune) {
            return false;
        }
        let name = self.name(id);
        if !tune {
            if let Some(heard) = self.heard.get_mut(id) {
                heard.tuning = false;
            }
        }
        self.devices.log(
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

    /// Let a device hear the receiver and see its waterfall, or take that back.
    pub(crate) fn grant_listen(&mut self, id: &str, on: bool) -> bool {
        if self.devices.device(id).is_none() {
            return false;
        }
        let listen = &mut self.devices.extra_mut().listen;
        if on {
            listen.insert(id.into());
        } else {
            listen.remove(id);
        }
        self.devices.save();
        let name = self.name(id);
        let what = if on {
            "listening allowed"
        } else {
            "listening taken back"
        };
        self.devices.log(what, &name, None);
        true
    }

    pub(crate) fn may_listen(&self, id: &str) -> bool {
        self.devices.device(id).is_some() && self.devices.extra().listen.contains(id)
    }

    /// Note that a device asks for audio or the waterfall.
    pub(crate) fn listens(&mut self, id: &str, now: Instant) -> Result<(), &'static str> {
        if !self.may_listen(id) {
            return Err("This device may not listen");
        }
        let lately = |h: &Heard| {
            h.listened
                .is_some_and(|at| now.saturating_duration_since(at) <= QUIET)
        };
        let others = self
            .heard
            .iter()
            .filter(|(other, h)| *other != id && lately(h));
        if others.count() >= MAX_LISTENING {
            return Err("Too many devices are listening");
        }
        self.heard(id, now);
        if let Some(heard) = self.heard.get_mut(id) {
            heard.listened = Some(now);
        }
        Ok(())
    }

    pub(crate) fn remove(&mut self, id: &str) -> bool {
        self.heard.remove(id);
        self.devices.extra_mut().listen.remove(id);
        self.devices.remove(id)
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
        self.devices.extra_mut().password = hash;
        self.devices.save();
        self.devices.log(what, "", None);
    }

    pub(crate) fn set_callsign(&mut self, callsign: Option<String>) {
        self.devices.extra_mut().callsign = callsign;
        self.devices.save();
    }

    /// Count a password try before it is checked, and return the hash to check
    /// against. Counting first means tries made side by side all count.
    pub(crate) fn try_password(&mut self, from: IpAddr, now: Instant) -> Result<String, String> {
        let stored = self
            .devices
            .extra()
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
        if self.devices.extra().password.as_deref() != Some(stored) {
            return Err("The password was just changed".into());
        }
        self.guesses.forgive(from);
        self.sessions.retain(|_, until| *until > now);
        if self.sessions.len() >= MAX_SESSIONS {
            return Err("Too many people are watching".into());
        }
        let key = secret::key()?;
        self.sessions.insert(secret::hash(&key), now + SESSION_LIFE);
        self.devices.log("joined with the password", "", Some(from));
        Ok(key)
    }

    pub(crate) fn password_wrong(&mut self, from: IpAddr) {
        self.devices.log("wrong password", "", Some(from));
    }

    /// Who holds `key`. A session is looked for only among sessions, so no
    /// entry in the file can raise one.
    pub(crate) fn who(&self, key: &str, now: Instant) -> Option<Guest> {
        match self.devices.holder(key, now) {
            Some(Holder::Device { id, name }) => return Some(Guest::Device { id, name }),
            Some(Holder::Waiting) => return Some(Guest::Waiting),
            None => {}
        }
        if self
            .sessions
            .get(&secret::hash(key))
            .is_some_and(|until| *until > now)
        {
            return Some(Guest::Password);
        }
        None
    }

    /// A device spoke. After a silence it must ask to tune again.
    pub(crate) fn heard(&mut self, id: &str, now: Instant) {
        let heard = self.heard.entry(id.into()).or_insert(Heard {
            at: now,
            tuning: false,
            tunes: VecDeque::new(),
            listened: None,
        });
        if now.saturating_duration_since(heard.at) > QUIET {
            heard.tuning = false;
        }
        heard.at = now;
        self.devices.seen(id, now);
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
        self.devices.device(id).is_some_and(|d| d.granted)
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
            code: self.devices.open_code_view(now),
            waiting: self.devices.waiting(now),
            devices: self
                .devices
                .devices()
                .iter()
                .map(|d| DeviceView {
                    id: d.id.clone(),
                    name: d.name.clone(),
                    tune: d.granted,
                    listen: self.may_listen(&d.id),
                    added: d.added.clone(),
                    seen: d.seen.clone(),
                    here: self
                        .heard
                        .get(&d.id)
                        .is_some_and(|h| now.saturating_duration_since(h.at) <= QUIET),
                    tuning: self.is_tuning(&d.id, now),
                    listening: self
                        .heard
                        .get(&d.id)
                        .and_then(|h| h.listened)
                        .is_some_and(|at| now.saturating_duration_since(at) <= QUIET),
                })
                .collect(),
            password: self.devices.extra().password.is_some(),
            sessions: self.sessions.values().filter(|until| **until > now).count(),
            callsign: self.callsign(),
            log: self.devices.recent(),
            fault: self.devices.fault().map(Into::into),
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
        Access::new(Registry::open(&dir.0, "gateway").unwrap())
    }

    fn ip(n: u8) -> IpAddr {
        IpAddr::from([192, 168, 1, n])
    }

    fn device(access: &mut Access, now: Instant) -> (String, String) {
        let devices = &mut access.devices;
        devices.open_code(now).unwrap();
        let code = devices.code(now).unwrap().to_string();
        let key = devices.join(&code, "Phone", ip(2), now).unwrap();
        let id = devices.waiting(now)[0].id.clone();
        assert!(devices.decide(&id, true, now));
        (key, id)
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
        assert!(access.devices.devices().is_empty());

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
}
