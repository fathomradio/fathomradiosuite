// SPDX-License-Identifier: GPL-2.0-or-later

//! The devices the operator accepted, and how one is added.
//!
//! Times are passed in, so the rules can be tested without waiting.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::net::IpAddr;
use std::path::Path;
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::identity;
use crate::secret;
use crate::store::{utc, Device, Entry, Identity, Saved, Store};

/// How long a code works.
pub const CODE_LIFE: Duration = Duration::from_secs(10 * 60);
const CODE_TRIES: u32 = 5;
/// How long the operator has to accept a device that sent the code.
const WAIT_LIFE: Duration = Duration::from_secs(10 * 60);
const MAX_WAITING: usize = 8;
const MAX_DEVICES: usize = 64;
const MAX_NAME: usize = 40;
/// Log lines kept to show.
const RECENT: usize = 50;
/// A device's last visit is written down at most this often.
const SEEN_EVERY: Duration = Duration::from_secs(10 * 60);

/// Who holds a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Holder {
    /// Sent the right code. The operator has not answered yet.
    Waiting,
    /// A device the operator accepted.
    Device {
        /// Its id.
        id: String,
        /// Its name.
        name: String,
    },
}

/// An open code, to show the operator.
#[derive(Debug, Serialize)]
pub struct OpenCode {
    /// The code.
    pub text: String,
    /// Seconds until it ends.
    pub left_s: u64,
}

/// A device that waits for the operator's answer.
#[derive(Debug, Serialize)]
pub struct WaitingView {
    /// Random, and not a secret.
    pub id: String,
    /// What the device calls itself.
    pub name: String,
    /// Its address.
    pub from: String,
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

/// The devices, the open code and the log. `E` is what the app keeps beside
/// them in the same file.
pub struct Registry<E> {
    store: Store,
    saved: Saved<E>,
    code: Option<Code>,
    waiting: Vec<Waiting>,
    /// When each device's last visit was written down.
    seen: HashMap<String, Instant>,
    recent: VecDeque<Entry>,
    /// Why the last write failed.
    fault: Option<String>,
}

impl<E: Default + Serialize + DeserializeOwned> Registry<E> {
    /// Use `NAME.json` in `dir`. See [`Store::open`].
    ///
    /// # Errors
    ///
    /// The folder cannot be used, or the file is damaged.
    pub fn open(dir: &Path, name: &'static str) -> io::Result<Self> {
        let (store, saved) = Store::open(dir, name)?;
        Ok(Self {
            store,
            saved,
            code: None,
            waiting: Vec::new(),
            seen: HashMap::new(),
            recent: VecDeque::new(),
            fault: None,
        })
    }

    /// The accepted devices.
    #[must_use]
    pub fn devices(&self) -> &[Device] {
        &self.saved.devices
    }

    /// One of them.
    #[must_use]
    pub fn device(&self, id: &str) -> Option<&Device> {
        self.saved.devices.iter().find(|d| d.id == id)
    }

    /// What the app keeps beside the devices.
    #[must_use]
    pub fn extra(&self) -> &E {
        &self.saved.extra
    }

    /// Change it, then call [`Registry::save`].
    pub fn extra_mut(&mut self) -> &mut E {
        &mut self.saved.extra
    }

    /// Why the last write failed.
    #[must_use]
    pub fn fault(&self) -> Option<&str> {
        self.fault.as_deref()
    }

    /// The latest lines of the log, newest first.
    #[must_use]
    pub fn recent(&self) -> Vec<Entry> {
        self.recent.iter().cloned().collect()
    }

    /// The open code and how long it still works.
    #[must_use]
    pub fn open_code_view(&self, now: Instant) -> Option<OpenCode> {
        let code = self.code.as_ref().filter(|code| code.until > now)?;
        Some(OpenCode {
            text: code.text.clone(),
            left_s: (code.until - now).as_secs(),
        })
    }

    /// The devices that wait for an answer.
    #[must_use]
    pub fn waiting(&self, now: Instant) -> Vec<WaitingView> {
        self.waiting
            .iter()
            .filter(|w| w.until > now)
            .map(|w| WaitingView {
                id: w.id.clone(),
                name: w.name.clone(),
                from: w.from.to_string(),
            })
            .collect()
    }

    /// Who holds `key`.
    #[must_use]
    pub fn holder(&self, key: &str, now: Instant) -> Option<Holder> {
        let hash = secret::hash(key);
        if let Some(d) = self.saved.devices.iter().find(|d| d.key == hash) {
            return Some(Holder::Device {
                id: d.id.clone(),
                name: d.name.clone(),
            });
        }
        self.waiting
            .iter()
            .any(|w| w.key == hash && w.until > now)
            .then_some(Holder::Waiting)
    }

    /// Give a device its one permission, or take it back. False when there is
    /// no such device. The app writes the log line, which names the permission.
    pub fn grant(&mut self, id: &str, on: bool) -> bool {
        let Some(device) = self.saved.devices.iter_mut().find(|d| d.id == id) else {
            return false;
        };
        device.granted = on;
        self.save();
        true
    }

    /// A device spoke. Its last visit is written down now and then.
    pub fn seen(&mut self, id: &str, now: Instant) {
        if self.seen.get(id).is_some_and(|at| now - *at <= SEEN_EVERY) {
            return;
        }
        let Some(device) = self.saved.devices.iter_mut().find(|d| d.id == id) else {
            return;
        };
        device.seen = Some(utc());
        self.seen.insert(id.into(), now);
        self.save();
    }

    /// The key and certificate for a listener at `ip`: the saved one while it
    /// lasts, so that no device has to accept it again.
    ///
    /// # Errors
    ///
    /// A new one could not be made or saved.
    pub fn identity(&mut self, ip: IpAddr) -> Result<Identity, String> {
        if let Some(kept) = self.saved.identity.as_ref().filter(|i| identity::lasts(i)) {
            return Ok(kept.clone());
        }
        let fresh = identity::make(ip)?;
        self.saved.identity = Some(fresh.clone());
        self.store
            .save(&self.saved)
            .map_err(|e| format!("the certificate could not be saved: {e}"))?;
        self.log("new certificate", "", None);
        Ok(fresh)
    }

    /// Save what is kept. A failure is told by [`Registry::fault`].
    pub fn save(&mut self) {
        let result = self.store.save(&self.saved);
        self.note_fault(result);
    }

    fn note_fault(&mut self, result: io::Result<()>) {
        self.fault = result
            .err()
            .map(|e| format!("This could not be saved and is lost at the next start: {e}"));
    }

    /// Write down what happened to a device.
    pub fn log(&mut self, what: &'static str, name: &str, from: Option<IpAddr>) {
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
    ///
    /// # Errors
    ///
    /// The system gave no random numbers.
    pub fn open_code(&mut self, now: Instant) -> Result<(), String> {
        self.code = Some(Code {
            text: secret::code()?,
            until: now + CODE_LIFE,
            tries: 0,
        });
        Ok(())
    }

    /// Close the code.
    pub fn close_code(&mut self) {
        self.code = None;
    }

    /// The open code, for the QR.
    #[must_use]
    pub fn code(&self, now: Instant) -> Option<&str> {
        let code = self.code.as_ref().filter(|code| code.until > now)?;
        Some(&code.text)
    }

    /// Trade the code for a key that means nothing until the operator accepts
    /// the device.
    ///
    /// # Errors
    ///
    /// The text is for whoever typed the code.
    pub fn join(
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
    pub fn decide(&mut self, id: &str, accept: bool, now: Instant) -> bool {
        self.waiting.retain(|w| w.until > now);
        let Some(at) = self.waiting.iter().position(|w| w.id == id) else {
            return false;
        };
        let asked = self.waiting.remove(at);
        if accept {
            self.saved.devices.push(Device {
                id: asked.id,
                name: asked.name.clone(),
                granted: false,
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

    /// Take a device out at once. False when there is none.
    pub fn remove(&mut self, id: &str) -> bool {
        let Some(at) = self.saved.devices.iter().position(|d| d.id == id) else {
            return false;
        };
        let device = self.saved.devices.remove(at);
        self.save();
        self.log("removed", &device.name, None);
        true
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

    struct Folder(std::path::PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn folder(name: &str) -> Folder {
        let dir =
            std::env::temp_dir().join(format!("fathom-registry-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Folder(dir)
    }

    type Plain = Registry<HashMap<String, String>>;

    fn open(dir: &Folder) -> Plain {
        Plain::open(&dir.0, "devices").unwrap()
    }

    fn ip(n: u8) -> IpAddr {
        IpAddr::from([192, 168, 1, n])
    }

    fn device(access: &mut Plain, now: Instant) -> (String, String) {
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
        assert_eq!(access.holder(&key, now), Some(Holder::Waiting));

        let id = access.waiting[0].id.clone();
        assert!(access.decide(&id, false, now));
        assert_eq!(access.holder(&key, now), None);
        assert!(!access.decide(&id, true, now), "refused is final");

        // Nobody answered.
        access.open_code(now).unwrap();
        let code = access.code(now).unwrap().to_string();
        let key = access.join(&code, "Phone", ip(2), now).unwrap();
        let id = access.waiting[0].id.clone();
        let late = now + WAIT_LIFE;
        assert_eq!(access.holder(&key, late), None);
        assert!(!access.decide(&id, true, late));
    }

    #[test]
    fn a_code_ends_by_time_wrong_tries_or_the_operator() {
        let dir = folder("ends");
        let mut access = open(&dir);
        let now = Instant::now();
        let fresh = |access: &mut Plain| {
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
        let text = std::fs::read_to_string(dir.0.join("devices.json")).unwrap();
        assert!(!text.contains(&key), "only the hash is kept");
        let mut access = open(&dir);
        assert!(access.code(now).is_none());
        assert!(matches!(
            access.holder(&key, now),
            Some(Holder::Device { .. })
        ));
        assert!(access.remove(&id));
        assert_eq!(access.holder(&key, now), None);
        assert_eq!(open(&dir).holder(&key, now), None);
        #[cfg(unix)]
        for file in ["devices.json", "devices-log.jsonl"] {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.0.join(file)).unwrap().permissions();
            assert_eq!(mode.mode() & 0o777, 0o600, "{file}");
        }
        let log = std::fs::read_to_string(dir.0.join("devices-log.jsonl")).unwrap();
        assert!(log.contains("accepted") && log.contains("removed"));
        assert!(!log.contains(&key));
    }

    #[test]
    fn a_damaged_registry_is_left_as_it_is() {
        let dir = folder("damaged");
        std::fs::create_dir_all(&dir.0).unwrap();
        std::fs::write(dir.0.join("devices.json"), "{\"devices\": [").unwrap();
        let err = Plain::open(&dir.0, "devices").err().unwrap();
        assert!(err.to_string().contains("devices.json"), "{err}");
        let kept = std::fs::read_to_string(dir.0.join("devices.json")).unwrap();
        assert_eq!(kept, "{\"devices\": [");
    }

    #[test]
    fn names_are_short_plain_text() {
        assert_eq!(tidy_name("  My\u{202e} phone\n\u{7}"), "My phone");
        assert_eq!(tidy_name("\u{200b}\t"), "Unnamed device");
        assert_eq!(tidy_name(&"é".repeat(90)).chars().count(), 40);
    }
}
