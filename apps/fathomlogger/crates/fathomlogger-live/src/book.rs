//! Who belongs to a log that every laptop exchanges with every other.
//!
//! A laptop joins any one of the others with a code, and that operator's yes
//! counts for all: its entry travels from laptop to laptop, and so does a
//! removal, which is final. Each laptop signs its own entry, so none can write
//! another's.
//!
//! Every laptop has a different key for each other one, and the entries carry
//! only hashes. A laptop that was taken out knows the activation key and all
//! the entries, and still cannot pass for another.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use fathom_pairing::{address, secret, store};
use ring::signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey, ED25519};
use serde::{Deserialize, Serialize};

/// More laptops than this is not a club log, and entries are never deleted.
const MAX: usize = 256;
const FILE: &str = "laptops.json";

/// One laptop, as it describes itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub name: String,
    pub address: SocketAddr,
    /// Of its certificate.
    pub fingerprint: String,
    /// Raised with every change.
    rev: u64,
    /// By the id of another laptop: the hash of the key this one shows it.
    keys: BTreeMap<String, String>,
    /// What the signature is checked with. The id is its hash.
    public: String,
    signature: String,
}

/// What the laptops tell each other.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Roster {
    laptops: BTreeMap<String, Entry>,
    /// Ids that were taken out. One of these never comes back.
    out: BTreeSet<String>,
}

/// Read only by its user.
#[derive(Serialize, Deserialize)]
struct Saved {
    /// Signs this laptop's entry.
    sign: String,
    /// The keys for the others are made from this.
    secret: String,
    roster: Roster,
}

pub(crate) struct Book {
    path: PathBuf,
    id: String,
    pair: Ed25519KeyPair,
    saved: Saved,
    /// Why the last write failed.
    fault: Option<String>,
}

fn id_of(public: &[u8]) -> String {
    secret::hash(&secret::hex(public))[..32].into()
}

fn is_id(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl Entry {
    /// What is signed: everything but the signature.
    fn text(&self) -> Vec<u8> {
        let bare = Self {
            signature: String::new(),
            ..self.clone()
        };
        serde_json::to_vec(&bare).unwrap_or_default()
    }

    /// The laptop with this id wrote it, and it can be used.
    fn sound(&self, id: &str) -> bool {
        let (Some(public), Some(signature)) = (
            secret::from_hex(&self.public),
            secret::from_hex(&self.signature),
        ) else {
            return false;
        };
        named(&self.name)
            && address::problem(self.address).is_none()
            && self.keys.len() <= MAX
            && id_of(&public) == id
            && UnparsedPublicKey::new(&ED25519, public)
                .verify(&self.text(), &signature)
                .is_ok()
    }
}

/// Short, on one line, and nothing that turns the text around it.
fn named(name: &str) -> bool {
    let odd = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    !name.trim().is_empty() && name.chars().count() <= 40 && !name.contains(odd)
}

impl Book {
    /// Open the book of one activation, with this laptop's entry as it is now.
    pub(crate) fn open(
        dir: &Path,
        name: &str,
        address: SocketAddr,
        fingerprint: &str,
    ) -> Result<Self, String> {
        if !named(name) {
            return Err("name this computer, with up to 40 characters".into());
        }
        let path = dir.join(FILE);
        let told = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
        let saved = match std::fs::read(&path) {
            Ok(text) => serde_json::from_slice(&text).map_err(|e| told(&e))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let random = ring::rand::SystemRandom::new();
                let sign = Ed25519KeyPair::generate_pkcs8(&random).map_err(|e| told(&e))?;
                Saved {
                    sign: secret::hex(sign.as_ref()),
                    secret: secret::key()?,
                    roster: Roster::default(),
                }
            }
            Err(e) => return Err(told(&e)),
        };
        let pair = secret::from_hex(&saved.sign)
            .and_then(|key| Ed25519KeyPair::from_pkcs8(&key).ok())
            .ok_or_else(|| told(&"damaged"))?;
        let mut book = Self {
            path: path.clone(),
            id: id_of(pair.public_key().as_ref()),
            pair,
            saved,
            fault: None,
        };
        let own = book.saved.roster.laptops.remove(&book.id);
        let mut entry = own.clone().unwrap_or_else(|| Entry {
            name: String::new(),
            address,
            fingerprint: String::new(),
            rev: 0,
            keys: BTreeMap::new(),
            public: secret::hex(book.pair.public_key().as_ref()),
            signature: String::new(),
        });
        entry.name = name.trim().into();
        entry.address = address;
        entry.fingerprint = fingerprint.into();
        let changed = own.as_ref() != Some(&entry);
        book.saved.roster.laptops.insert(book.id.clone(), entry);
        if changed {
            book.sign();
        }
        book.save();
        book.fault.clone().map_or(Ok(book), Err)
    }

    /// Forget who this laptop was in the log.
    pub(crate) fn forget(dir: &Path) -> Result<(), String> {
        let path = dir.join(FILE);
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("{}: {e}", path.display()))
            }
            _ => Ok(()),
        }
    }

    /// Forget it only if the others took this laptop out.
    pub(crate) fn forget_removed(dir: &Path) -> Result<(), String> {
        let saved: Option<Saved> = std::fs::read(dir.join(FILE))
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok());
        let own = saved.as_ref().and_then(|saved| {
            let key = secret::from_hex(&saved.sign)?;
            let pair = Ed25519KeyPair::from_pkcs8(&key).ok()?;
            Some(id_of(pair.public_key().as_ref()))
        });
        match (saved, own) {
            (Some(saved), Some(own)) if saved.roster.out.contains(&own) => Self::forget(dir),
            _ => Ok(()),
        }
    }

    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    pub(crate) fn roster(&self) -> &Roster {
        &self.saved.roster
    }

    pub(crate) fn fault(&self) -> Option<&str> {
        self.fault.as_deref()
    }

    /// This laptop was taken out.
    pub(crate) fn removed(&self) -> bool {
        self.is_out(&self.id)
    }

    pub(crate) fn is_out(&self, id: &str) -> bool {
        self.saved.roster.out.contains(id)
    }

    /// The others that belong to the log.
    pub(crate) fn others(&self) -> impl Iterator<Item = (&String, &Entry)> {
        let laptops = self.saved.roster.laptops.iter();
        laptops.filter(|(other, _)| **other != self.id && !self.is_out(other))
    }

    /// Another laptop, and the key this one shows it.
    pub(crate) fn call(&self, other: &str) -> Option<(Entry, String)> {
        let (_, entry) = self.others().find(|(id, _)| *id == other)?;
        Some((entry.clone(), self.key_for(other)))
    }

    fn key_for(&self, other: &str) -> String {
        secret::hash(&format!("{}{other}", self.saved.secret))
    }

    /// The laptop that shows `key` here, also one that was taken out.
    pub(crate) fn who(&self, key: &str) -> Option<&str> {
        let hash = secret::hash(key);
        let mut laptops = self.saved.roster.laptops.iter();
        laptops
            .find(|(_, entry)| entry.keys.get(&self.id) == Some(&hash))
            .map(|(id, _)| id.as_str())
    }

    /// Take a laptop out, for all of them.
    pub(crate) fn remove(&mut self, id: &str) -> bool {
        let known = !self.is_out(id) && self.saved.roster.laptops.contains_key(id);
        if known {
            self.saved.roster.out.insert(id.into());
            self.save();
        }
        known
    }

    /// Take in what another laptop knows. True when anything was new.
    pub(crate) fn merge(&mut self, theirs: Roster) -> bool {
        let mut changed = false;
        let roster = &mut self.saved.roster;
        for id in theirs.out {
            if is_id(&id) && roster.out.len() < MAX {
                changed |= roster.out.insert(id);
            }
        }
        let mut ahead = None;
        for (id, entry) in theirs.laptops {
            let mine = roster.laptops.get(&id).map(|e| e.rev);
            let room = roster.laptops.len() < MAX;
            // Older or known is the usual case, and needs no check.
            if mine.map_or(!room, |rev| entry.rev <= rev) || !entry.sound(&id) {
                continue;
            }
            if id == self.id {
                // This laptop came back from a backup.
                ahead = Some(entry.rev);
            } else {
                roster.laptops.insert(id, entry);
                changed = true;
            }
        }
        if let (Some(rev), Some(own)) = (ahead, roster.laptops.get_mut(&self.id)) {
            own.rev = rev;
        }
        let keyed = self.keyed();
        if ahead.is_some() || !keyed {
            self.sign();
            changed = true;
        }
        if changed {
            self.save();
        }
        changed
    }

    /// Every other laptop can already tell this one by its key.
    fn keyed(&self) -> bool {
        let own = &self.saved.roster.laptops[&self.id];
        self.others().all(|(id, _)| own.keys.contains_key(id))
    }

    /// Write this laptop's entry again, with a key for every other.
    fn sign(&mut self) {
        let keys: BTreeMap<_, _> = self
            .others()
            .map(|(id, _)| (id.clone(), secret::hash(&self.key_for(id))))
            .collect();
        if let Some(own) = self.saved.roster.laptops.get_mut(&self.id) {
            own.keys = keys;
            own.rev += 1;
            own.signature = secret::hex(self.pair.sign(&own.text()).as_ref());
        }
    }

    fn save(&mut self) {
        self.fault = serde_json::to_vec_pretty(&self.saved)
            .map_err(std::io::Error::other)
            .and_then(|text| store::write_private(&self.path, &text))
            .err()
            .map(|e| format!("{}: {e}", self.path.display()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn dir(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("live-book-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn book(dir: &Dir, n: u8) -> Book {
        let own = dir.0.join(n.to_string());
        std::fs::create_dir_all(&own).unwrap();
        let address = SocketAddr::from(([192, 168, 1, n], 7330));
        let print = secret::fingerprint(&[n]);
        Book::open(&own, &format!("Tent {n}"), address, &print).unwrap()
    }

    fn meet(a: &mut Book, b: &mut Book) {
        for _ in 0..3 {
            b.merge(a.roster().clone());
            a.merge(b.roster().clone());
        }
    }

    #[test]
    fn everyone_knows_everyone_by_a_different_key() {
        let dir = dir("keys");
        let (mut a, mut b, mut c) = (book(&dir, 1), book(&dir, 2), book(&dir, 3));
        meet(&mut a, &mut b);
        meet(&mut b, &mut c);
        meet(&mut a, &mut b);
        meet(&mut b, &mut c);
        for (me, others) in [(&a, [&b, &c]), (&b, [&a, &c]), (&c, [&a, &b])] {
            for other in others {
                let key = me.key_for(other.id());
                assert_eq!(other.who(&key), Some(me.id()));
                assert_ne!(me.who(&key), Some(me.id()));
                assert!(others.iter().filter(|o| o.who(&key).is_some()).count() == 1);
            }
        }
        // It all survives a restart, and nothing changes any more.
        let again = book(&dir, 1);
        assert_eq!(again.id(), a.id());
        assert_eq!(again.key_for(b.id()), a.key_for(b.id()));
        assert!(!b.merge(c.roster().clone()));
        assert!(!b.merge(again.roster().clone()));
    }

    #[test]
    fn a_removal_is_final_and_an_old_entry_or_a_forged_one_changes_nothing() {
        let dir = dir("out");
        let (mut a, mut b, mut c) = (book(&dir, 1), book(&dir, 2), book(&dir, 3));
        meet(&mut a, &mut b);
        meet(&mut b, &mut c);
        meet(&mut a, &mut b);
        let old = b.roster().clone();
        let key = c.key_for(b.id());
        assert!(a.remove(c.id()) && !a.remove(c.id()) && !a.remove("nobody"));
        assert!(!b.is_out(c.id()), "not told yet");
        meet(&mut a, &mut b);
        // Known by its key still, to be told, and out.
        assert_eq!(b.who(&key), Some(c.id()));
        assert!(b.is_out(c.id()) && b.call(c.id()).is_none());
        a.merge(old);
        assert_eq!(a.others().count(), 1);
        c.merge(a.roster().clone());
        assert!(c.removed());

        // Nobody can write another's entry, whatever is changed in it.
        let print = secret::fingerprint(b"other");
        for change in 0..5 {
            let mut forged = a.roster().clone();
            let entry = forged.laptops.get_mut(b.id()).unwrap();
            entry.rev += 9;
            match change {
                0 => entry.fingerprint.clone_from(&print),
                1 => entry.address = "10.9.9.9:7330".parse().unwrap(),
                2 => entry.name = "Tent 9".into(),
                3 => {
                    entry.keys.insert(a.id().into(), secret::hash("k"));
                }
                _ => {
                    // Signed, but by another.
                    entry.public = secret::hex(c.pair.public_key().as_ref());
                    entry.signature = secret::hex(c.pair.sign(&entry.text()).as_ref());
                }
            }
            assert!(!a.merge(forged), "{change}");
        }
        // Nor does a signed address on the internet count, or noise.
        let far = "8.8.8.8:7330".parse().unwrap();
        let own = dir.0.join("4");
        std::fs::create_dir_all(&own).unwrap();
        let mut noise = Book::open(&own, "Far", far, &print).unwrap().saved.roster;
        noise.out.insert("x".into());
        assert!(!a.merge(noise));

        // Let in again after forgetting, it is a new laptop.
        let before = c.id().to_string();
        Book::forget(&dir.0.join("3")).unwrap();
        let mut c = book(&dir, 3);
        meet(&mut a, &mut c);
        assert!(c.id() != before && !c.removed() && c.is_out(&before));
        assert_eq!(a.others().count(), 2);
    }

    #[test]
    fn a_new_address_reaches_the_others_also_from_a_restored_backup() {
        let dir = dir("moved");
        let (mut a, mut b) = (book(&dir, 1), book(&dir, 2));
        let backup = std::fs::read(dir.0.join("1/laptops.json")).unwrap();
        meet(&mut a, &mut b);
        std::fs::write(dir.0.join("1/laptops.json"), backup).unwrap();
        let print = secret::fingerprint(&[1]);
        let moved = "10.0.0.5:7331".parse().unwrap();
        let mut a = Book::open(&dir.0.join("1"), "Tent 1", moved, &print).unwrap();
        meet(&mut a, &mut b);
        assert_eq!(b.roster().laptops[a.id()].address, moved);
        assert_eq!(b.who(&a.key_for(b.id())), Some(a.id()));
    }
}
