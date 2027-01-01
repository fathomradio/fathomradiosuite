// SPDX-License-Identifier: GPL-2.0-or-later

//! Who may see the station and who may tune it.
//!
//! Times are passed in, so the rules can be tested without waiting.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::net::IpAddr;
use std::time::{Duration, Instant};

use fathom_pairing::registry::{Holder, OpenCode, Registry, WaitingView};
use fathom_pairing::secret;
use fathom_pairing::store::Entry;
use serde::{Deserialize, Serialize};

pub(crate) const SESSION_LIFE: Duration = Duration::from_secs(12 * 60 * 60);
/// A device not heard from for this long stops tuning until asked again.
const QUIET: Duration = Duration::from_secs(5);
/// The same for sending. What it sends is stopped then, and it has to be armed
/// again.
const SEND_QUIET: Duration = Duration::from_secs(3);
/// A device that is armed and sends nothing for this long is disarmed.
const SEND_IDLE: Duration = Duration::from_secs(10 * 60);
const MAX_SESSIONS: usize = 64;
pub(crate) const PASSWORD_LENGTH: std::ops::RangeInclusive<usize> = 12..=128;
const FREE_TRIES: u32 = 5;
const HOUR: Duration = Duration::from_secs(60 * 60);
const TRIES_AN_HOUR: usize = 60;
const TUNES_A_SECOND: usize = 10;
/// Audio takes 16 kB a second for each, from the home's own line.
const MAX_LISTENING: usize = 4;
const MAX_OPERATORS: usize = 50;
const MAX_NAME: usize = 24;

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

/// What an operator can allow, for a device and for a person. Seeing the dial
/// and stopping the station need none of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum May {
    Tune,
    Listen,
    /// Turn the antenna and choose which one is used.
    Aerial,
    /// Ask the station's own apps to send a text, while its page is armed.
    Send,
    /// Look at the log and add contacts, as far as the logger lets it.
    Log,
}

impl May {
    fn words(self, on: bool) -> &'static str {
        match (self, on) {
            (Self::Tune, true) => "tuning allowed",
            (Self::Tune, false) => "tuning taken back",
            (Self::Listen, true) => "listening allowed",
            (Self::Listen, false) => "listening taken back",
            (Self::Aerial, true) => "antenna allowed",
            (Self::Aerial, false) => "antenna taken back",
            (Self::Send, true) => "sending allowed",
            (Self::Send, false) => "sending taken back",
            (Self::Log, true) => "the log allowed",
            (Self::Log, false) => "the log taken back",
        }
    }
}

/// A person who uses one or more of the devices. A device that belongs to one
/// can do only what both may.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Operator {
    id: String,
    name: String,
    #[serde(default)]
    may: BTreeSet<May>,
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
    /// Devices that may use the antenna.
    #[serde(default)]
    aerial: BTreeSet<String>,
    /// Devices that may send.
    #[serde(default)]
    send: BTreeSet<String>,
    /// Devices that may use the log.
    #[serde(default)]
    log: BTreeSet<String>,
    #[serde(default)]
    operators: Vec<Operator>,
    /// Which operator a device belongs to.
    #[serde(default)]
    whose: BTreeMap<String, String>,
}

pub(crate) struct Access {
    /// The devices, the join code and the log.
    pub(crate) devices: Registry<Extra>,
    /// Hash of a password session's key, and when it ends.
    sessions: HashMap<String, Instant>,
    heard: HashMap<String, Heard>,
    /// The one device that is armed to send, and when it last sent something
    /// or was armed.
    armed: Option<(String, Instant)>,
    guesses: Guesses,
}

/// What the controls page shows. No key, password or hash.
#[derive(Serialize)]
pub(crate) struct Overview {
    code: Option<OpenCode>,
    waiting: Vec<WaitingView>,
    devices: Vec<DeviceView>,
    operators: Vec<Operator>,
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
    aerial: bool,
    send: bool,
    log: bool,
    /// It is armed now.
    sending: bool,
    /// The id of its operator.
    whose: Option<String>,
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
            armed: None,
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

    /// The device with its operator, for the log and the station.
    pub(crate) fn who_uses(&self, id: &str) -> String {
        let name = self.name(id);
        match self.operator_of(id) {
            Some(person) => format!("{name} ({})", person.name),
            None => name,
        }
    }

    fn operator_of(&self, id: &str) -> Option<&Operator> {
        let extra = self.devices.extra();
        let whose = extra.whose.get(id)?;
        extra.operators.iter().find(|o| &o.id == whose)
    }

    pub(crate) fn operator_name(&self, id: &str) -> Option<String> {
        self.operator_of(id).map(|o| o.name.clone())
    }

    /// What the operator ticked for the device, whoever uses it.
    fn ticked(&self, id: &str, what: May) -> bool {
        let extra = self.devices.extra();
        self.devices.device(id).is_some_and(|d| match what {
            May::Tune => d.granted,
            May::Listen => extra.listen.contains(id),
            May::Aerial => extra.aerial.contains(id),
            May::Send => extra.send.contains(id),
            May::Log => extra.log.contains(id),
        })
    }

    /// Whether the device and the person who uses it are both allowed to.
    pub(crate) fn may(&self, id: &str, what: May) -> bool {
        let whose = self.devices.extra().whose.contains_key(id);
        self.ticked(id, what)
            && match self.operator_of(id) {
                Some(person) => person.may.contains(&what),
                // An entry that names nobody known allows nothing.
                None => !whose,
            }
    }

    /// Let a device do something, or take that back.
    pub(crate) fn grant(&mut self, id: &str, what: May, on: bool) -> bool {
        if self.devices.device(id).is_none() {
            return false;
        }
        let extra = self.devices.extra_mut();
        let set = match what {
            May::Tune => None,
            May::Listen => Some(&mut extra.listen),
            May::Aerial => Some(&mut extra.aerial),
            May::Send => Some(&mut extra.send),
            May::Log => Some(&mut extra.log),
        };
        match set {
            None => {
                self.devices.grant(id, on);
            }
            Some(set) if on => {
                set.insert(id.into());
            }
            Some(set) => {
                set.remove(id);
            }
        }
        let name = self.name(id);
        self.changed(what, on, &name);
        true
    }

    fn changed(&mut self, what: May, on: bool, name: &str) {
        self.settle();
        self.devices.log(what.words(on), name, None);
    }

    /// Write it down, and turn tuning off wherever it is not allowed any more.
    /// It does not come back by itself when it is allowed again.
    fn settle(&mut self) {
        self.devices.save();
        let gone: Vec<String> = self
            .heard
            .keys()
            .filter(|id| !self.may(id, May::Tune))
            .cloned()
            .collect();
        for id in gone {
            if let Some(heard) = self.heard.get_mut(&id) {
                heard.tuning = false;
            }
        }
        if let Some((id, _)) = &self.armed {
            if !self.may(id, May::Send) {
                self.armed = None;
            }
        }
    }

    /// Add a person, who can only view until told otherwise.
    pub(crate) fn add_operator(&mut self, name: &str) -> Result<(), String> {
        let name: String = name
            .chars()
            .filter(|c| c.is_alphanumeric() || " -/.'".contains(*c))
            .take(MAX_NAME)
            .collect();
        let name = name.trim().to_string();
        let operators = &self.devices.extra().operators;
        if name.is_empty() {
            return Err("Type a name or a callsign".into());
        }
        if operators.iter().any(|o| o.name == name) {
            return Err("This operator is there already".into());
        }
        if operators.len() >= MAX_OPERATORS {
            return Err("There are too many operators".into());
        }
        let id = secret::key()?.chars().take(12).collect();
        self.devices.extra_mut().operators.push(Operator {
            id,
            name: name.clone(),
            may: BTreeSet::new(),
        });
        self.devices.save();
        self.devices.log("added as an operator", &name, None);
        Ok(())
    }

    /// Let a person do something with their devices, or take that back.
    pub(crate) fn allow_operator(&mut self, id: &str, what: May, on: bool) -> bool {
        let operators = &mut self.devices.extra_mut().operators;
        let Some(person) = operators.iter_mut().find(|o| o.id == id) else {
            return false;
        };
        if on {
            person.may.insert(what);
        } else {
            person.may.remove(&what);
        }
        let name = person.name.clone();
        self.changed(what, on, &name);
        true
    }

    /// Remove a person. Their devices stay and can only view: they still point
    /// at the one who is gone until they are given to somebody else.
    pub(crate) fn remove_operator(&mut self, id: &str) -> bool {
        let operators = &mut self.devices.extra_mut().operators;
        let Some(at) = operators.iter().position(|o| o.id == id) else {
            return false;
        };
        let name = operators.remove(at).name;
        self.settle();
        self.devices.log("removed as an operator", &name, None);
        true
    }

    /// Say who uses a device, or nobody in particular.
    pub(crate) fn give(&mut self, id: &str, operator: Option<&str>) -> bool {
        let extra = self.devices.extra();
        let known = operator.is_none_or(|o| extra.operators.iter().any(|x| x.id == o));
        if !known || self.devices.device(id).is_none() {
            return false;
        }
        let whose = &mut self.devices.extra_mut().whose;
        match operator {
            Some(operator) => whose.insert(id.into(), operator.into()),
            None => whose.remove(id),
        };
        self.settle();
        let name = self.who_uses(id);
        self.devices.log("changed hands", &name, None);
        true
    }

    pub(crate) fn may_listen(&self, id: &str) -> bool {
        self.may(id, May::Listen)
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
        let extra = self.devices.extra_mut();
        extra.listen.remove(id);
        extra.aerial.remove(id);
        extra.send.remove(id);
        extra.whose.remove(id);
        self.disarm(id);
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
        let silent = now.saturating_duration_since(heard.at) > SEND_QUIET;
        heard.at = now;
        if silent {
            self.disarm(id);
        }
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

    /// Arm a device to send, by the button on it. Only one is armed at a time.
    pub(crate) fn arm(&mut self, id: &str, now: Instant) -> Result<(), &'static str> {
        if !self.may(id, May::Send) {
            return Err("This device may not send");
        }
        if let Some((other, _)) = &self.armed {
            if other != id && self.is_armed(other, now) {
                return Err("Another device may already transmit");
            }
        }
        self.armed = Some((id.into(), now));
        let name = self.who_uses(id);
        self.devices.log("was allowed to transmit", &name, None);
        Ok(())
    }

    pub(crate) fn disarm(&mut self, id: &str) {
        if self.armed.as_ref().is_some_and(|(armed, _)| armed == id) {
            self.armed = None;
        }
    }

    /// Allowed, armed on the device, heard from just now, and used lately.
    pub(crate) fn is_armed(&self, id: &str, now: Instant) -> bool {
        self.may(id, May::Send)
            && self.armed.as_ref().is_some_and(|(armed, used)| {
                armed == id && now.saturating_duration_since(*used) <= SEND_IDLE
            })
            && self
                .heard
                .get(id)
                .is_some_and(|h| now.saturating_duration_since(h.at) <= SEND_QUIET)
    }

    /// The armed device sends something, so somebody is there.
    pub(crate) fn sends(&mut self, id: &str, now: Instant) {
        if let Some((armed, used)) = &mut self.armed {
            if armed == id {
                *used = now;
            }
        }
    }

    pub(crate) fn may_tune(&self, id: &str) -> bool {
        self.may(id, May::Tune)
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
                    listen: self.ticked(&d.id, May::Listen),
                    aerial: self.ticked(&d.id, May::Aerial),
                    send: self.ticked(&d.id, May::Send),
                    log: self.ticked(&d.id, May::Log),
                    sending: self.is_armed(&d.id, now),
                    whose: self.devices.extra().whose.get(&d.id).cloned(),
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
            operators: self.devices.extra().operators.clone(),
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
        assert!(access.grant(&id, May::Tune, true));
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

        assert!(access.grant(&id, May::Tune, false));
        assert!(!access.is_tuning(&id, now + 19 * S));
        assert!(access.grant(&id, May::Tune, true));
        assert!(!access.is_tuning(&id, now + 19 * S), "never by itself");
    }

    #[test]
    fn a_device_can_do_only_what_its_operator_may() {
        let dir = folder("operators");
        let mut access = open(&dir);
        let now = Instant::now();
        let (_, id) = device(&mut access, now);
        access.heard(&id, now);
        for what in [May::Tune, May::Listen, May::Aerial] {
            assert!(access.grant(&id, what, true));
            assert!(access.may(&id, what), "no operator, so the device counts");
        }
        access.add_operator(" Kim <b> ").unwrap();
        assert!(access.add_operator("Kim b").is_err(), "twice");
        assert!(access.add_operator("<>").is_err());
        let kim = access.devices.extra().operators[0].id.clone();
        assert!(!access.give(&id, Some("nobody")));
        assert!(access.set_tuning(&id, true));
        assert!(access.give(&id, Some(&kim)));
        assert!(!access.may(&id, May::Tune) && !access.may(&id, May::Aerial));
        assert_eq!(access.who_uses(&id), "Phone (Kim b)");

        assert!(access.allow_operator(&kim, May::Tune, true));
        assert!(access.may(&id, May::Tune) && !access.may(&id, May::Listen));
        assert!(!access.is_tuning(&id, now), "never by itself");
        assert!(access.set_tuning(&id, true) && access.is_tuning(&id, now));
        // Both have to allow it.
        access.grant(&id, May::Tune, false);
        assert!(!access.may(&id, May::Tune));
        access.grant(&id, May::Tune, true);

        // It is the same after a restart, and nobody inherits the device.
        drop(access);
        let mut access = open(&dir);
        assert!(access.may(&id, May::Tune) && !access.may(&id, May::Listen));
        assert!(access.remove_operator(&kim));
        assert!(!access.may(&id, May::Tune) && !access.may(&id, May::Listen));
        assert!(access.give(&id, None));
        assert!(access.may(&id, May::Tune) && access.may(&id, May::Listen));
        assert!(access.remove(&id));
        assert!(!access.may(&id, May::Tune));
    }

    #[test]
    fn sending_is_armed_on_one_device_and_ends_with_its_silence() {
        let dir = folder("arming");
        let mut access = open(&dir);
        let now = Instant::now();
        let (_, id) = device(&mut access, now);
        let (_, other) = device(&mut access, now);
        access.heard(&id, now);
        access.heard(&other, now);
        assert!(access.arm(&id, now).is_err(), "not allowed");
        for id in [&id, &other] {
            assert!(access.grant(id, May::Send, true));
        }
        assert!(!access.is_armed(&id, now), "never by itself");
        access.arm(&id, now).unwrap();
        assert!(access.is_armed(&id, now) && access.arm(&other, now).is_err());

        // Silent for more than three seconds: it stays off when it is back.
        assert!(!access.is_armed(&id, now + 4 * S));
        access.heard(&id, now + 4 * S);
        assert!(!access.is_armed(&id, now + 4 * S));

        // Ten minutes without sending, while its page stays open.
        let now = now + 4 * S;
        access.arm(&id, now).unwrap();
        for n in 1..=601 {
            access.heard(&id, now + n * S);
        }
        assert!(!access.is_armed(&id, now + 601 * S));
        let now = now + 601 * S;
        access.arm(&id, now).unwrap();
        access.grant(&id, May::Send, false);
        access.grant(&id, May::Send, true);
        assert!(!access.is_armed(&id, now));
        access.heard(&other, now);
        access.arm(&other, now).unwrap();
        access.disarm(&id);
        assert!(access.is_armed(&other, now));
        access.disarm(&other);
        assert!(!access.is_armed(&other, now));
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
