//! What a member and the coordinator say to each other, as JSON over TLS.

use std::collections::BTreeMap;

use fathom_pairing::secret::{from_hex, hex};
use fathomlogger_core::FieldTaken;
use serde::{Deserialize, Serialize};

use crate::book::Roster;
use crate::{Computer, Contacts, Passed, Spot};

/// Both ends must speak the same. A later release that changes the meaning of
/// a message raises this.
pub(crate) const PROTOCOL: u32 = 1;
pub(crate) const COOKIE: &str = "fathom-log";
/// Contacts sent at once, in bytes. More follow in the next message.
pub(crate) const BATCH: usize = 512 * 1024;
/// The longest message a member may send.
pub(crate) const ROOM: usize = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
pub(crate) struct Join {
    pub protocol: u32,
    pub code: String,
    pub name: String,
    /// To exchange with every laptop, not through a coordinator.
    #[serde(default)]
    pub direct: bool,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Joined {
    pub key: String,
}

/// The answer to a computer that asks whether it was accepted.
#[derive(Serialize, Deserialize)]
pub(crate) struct Welcome {
    /// The activation key in hexadecimal, once accepted.
    pub activation: Option<String>,
    pub lead: String,
}

/// Two laptops tell each other whom they know. Sent and answered alike.
#[derive(Serialize, Deserialize)]
pub(crate) struct Meet {
    pub protocol: u32,
    /// The laptop that says it.
    pub id: String,
    pub roster: Roster,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Ask {
    pub protocol: u32,
    pub sum: String,
    /// Spots that arrived, by id.
    #[serde(default)]
    pub got: Vec<String>,
}

/// Hand a spot to the computer `to`. None is the coordinator.
#[derive(Serialize, Deserialize)]
pub(crate) struct Pass {
    pub to: Option<String>,
    pub spot: Spot,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Standing {
    pub sum: String,
    pub computers: Vec<Computer>,
    pub verified: bool,
    /// Spots for the one that asks, until it says that it has them.
    #[serde(default)]
    pub passed: Vec<Passed>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Compare {
    /// Every contact the member has stored, and the digest of its versions.
    pub held: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Compared {
    /// Contacts the coordinator lacks or has otherwise.
    pub want: Vec<String>,
    /// Some of those the member lacks or has otherwise.
    pub records: String,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Take {
    pub records: String,
}

/// Told after the contacts were committed.
#[derive(Serialize, Deserialize)]
pub(crate) struct Receipt {
    pub held: BTreeMap<String, String>,
    pub refused: BTreeMap<String, String>,
}

impl From<&FieldTaken> for Receipt {
    fn from(taken: &FieldTaken) -> Self {
        Self {
            held: taken.held.iter().map(|(e, s)| (hex(e), hex(s))).collect(),
            refused: taken
                .refused
                .iter()
                .map(|(e, why)| (hex(e), why.clone()))
                .collect(),
        }
    }
}

pub(crate) fn text(contacts: &Contacts) -> BTreeMap<String, String> {
    contacts.iter().map(|(e, s)| (hex(e), hex(s))).collect()
}

pub(crate) fn bytes<const N: usize>(text: &str) -> Option<[u8; N]> {
    from_hex(text)?.try_into().ok()
}

pub(crate) fn contacts(text: &BTreeMap<String, String>) -> Option<Contacts> {
    text.iter()
        .map(|(event, sum)| Some((bytes(event)?, bytes(sum)?)))
        .collect()
}

/// One value for everything a log holds. Two logs with the same have stored
/// the same versions of the same contacts.
pub(crate) fn sum(contacts: &Contacts) -> String {
    let mut all = String::with_capacity(contacts.len() * 96);
    for (event, sum) in contacts {
        all.push_str(&hex(event));
        all.push_str(&hex(sum));
    }
    fathom_pairing::secret::hash(&all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sum_changes_with_any_contact_and_survives_the_way() {
        let mut held = Contacts::from([([1; 16], [2; 32]), ([3; 16], [4; 32])]);
        let before = sum(&held);
        assert_eq!(contacts(&text(&held)).as_ref(), Some(&held));
        held.insert([3; 16], [5; 32]);
        assert_ne!(sum(&held), before);
        held.remove(&[3; 16]);
        assert_ne!(sum(&held), before);
        for bad in ["", "00", "zz", &"0".repeat(31), &"é".repeat(16)] {
            assert_eq!(bytes::<16>(bad), None, "{bad}");
        }
    }
}
