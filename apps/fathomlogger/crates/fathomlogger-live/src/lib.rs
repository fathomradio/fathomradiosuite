//! Live exchange of a club log on a private network.
//!
//! There are two ways. Through a coordinator, one computer runs a [`Host`] that
//! listens at one private address, and the others join it with a one-time code,
//! each as a [`Member`]. Or each runs a [`Mesh`], which listens and calls every
//! other one, and no computer is needed by the rest.
//!
//! Every contact is saved in the log of the computer that made it first. This
//! only passes copies on, so logging never waits for it.
//!
//! The two sides compare what they have stored, by content, and send whole
//! contacts with their history where they differ. Nothing is taken from a
//! count, a clock or a queue, so a lost message, a repeat or a restored backup
//! ends the same way: the next round finds the difference and repairs it.
//!
//! A computer that joined can exchange contacts of one activation, and hand a
//! [`Spot`] to another operator, who decides about it. In a contest one of them
//! hands out the serial [`Numbers`]. There is no request here
//! for a radio, a file or a setting.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::net::{IpAddr, UdpSocket};
use std::time::Duration;

use fathomlogger_core::{FieldHolding, FieldTaken, UtcDate, UtcTime};
use serde::Serialize;

mod book;
mod host;
mod member;
mod mesh;
mod numbers;
mod pass;
mod wire;

pub use fathom_pairing::address;
pub use host::{Host, HostSetup};
pub use member::{join, leave, look, Member};
pub use mesh::{Mesh, MeshSetup};
pub use numbers::Numbers;
pub use pass::{Passed, Place, Spot};

/// The port to offer for a coordinator.
pub const DEFAULT_PORT: u16 = 7330;
/// How often a member compares, when nothing was logged meanwhile.
const EVERY: Duration = Duration::from_secs(5);
/// A computer not heard from for this long no longer counts as verified.
const QUIET: Duration = Duration::from_secs(15);

/// UTC from which this computer's own contacts are shared.
pub type Since = (UtcDate, UtcTime);
type Key = [u8; 32];
type Contacts = BTreeMap<[u8; 16], [u8; 32]>;

/// The log on this computer. Every answer describes what is committed.
pub trait Log: Send + Sync + 'static {
    /// See `LogbookStore::field_holding`.
    ///
    /// # Errors
    ///
    /// The log cannot be read.
    fn holding(&self, key: &Key, since: Since) -> Result<FieldHolding, String>;

    /// See `LogbookStore::field_records`.
    ///
    /// # Errors
    ///
    /// The log cannot be read.
    fn records(&self, key: &Key, events: Vec<[u8; 16]>, limit: usize) -> Result<String, String>;

    /// See `LogbookStore::take_field`.
    ///
    /// # Errors
    ///
    /// Nothing was stored.
    fn take(&self, key: &Key, records: String) -> Result<FieldTaken, String>;
}

/// Where things stand, for the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    /// The coordinator listens, or a laptop that exchanges directly.
    Open,
    /// The coordinator stopped listening. The operator can open it again.
    Closed,
    /// The code was right. The coordinator's operator has yet to answer.
    Waiting,
    /// The first comparison is still to come.
    Joining,
    /// This computer and the coordinator had the same at the last comparison.
    Together,
    /// They still differ.
    Behind,
    /// The coordinator does not answer. Tried again by itself.
    Lost,
    /// The coordinator no longer accepts this computer.
    Removed,
}

/// One of the other computers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Computer {
    pub id: String,
    pub name: String,
    /// Contacts it does not have as the coordinator has them. None when it has
    /// not compared since the coordinator started.
    pub behind: Option<usize>,
    /// Seconds since it was heard from.
    pub heard: Option<u64>,
    /// This is the computer that asks.
    #[serde(default)]
    pub own: bool,
}

/// A code that lets one computer ask to join.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Invitation {
    pub code: String,
    pub seconds: u64,
}

/// A computer that sent the code and waits for an answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Asking {
    pub id: String,
    pub name: String,
    pub from: String,
}

/// Everything the window shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub state: State,
    pub problem: Option<String>,
    /// Where the coordinator listens.
    pub address: String,
    pub fingerprint: Option<String>,
    /// The coordinator's name.
    pub lead: String,
    pub invitation: Option<Invitation>,
    pub asking: Vec<Asking>,
    /// Computers that joined, as the coordinator knows them.
    pub computers: Vec<Computer>,
    /// Contacts this computer shares.
    pub shared: usize,
    /// Of those, the ones no other computer has confirmed that it stored,
    /// since this program started.
    pub only_here: usize,
    pub conflicts: usize,
    /// Every computer that joined holds the same, was heard from just now, and
    /// nothing waits for a choice.
    pub verified: bool,
    /// Goes up when contacts from elsewhere were stored here.
    pub changes: u64,
    /// Every computer exchanges with every other. There is no coordinator.
    pub direct: bool,
    /// Spots that other operators handed to this one.
    pub passed: Vec<Passed>,
}

/// Private addresses of this computer to offer for a coordinator. Nothing is
/// sent: the system only says which of its own it would use.
#[must_use]
pub fn own_addresses() -> Vec<IpAddr> {
    let mut found = Vec::new();
    for target in ["192.168.0.1", "10.0.0.1", "172.16.0.1", "100.64.0.1"] {
        let own = UdpSocket::bind("0.0.0.0:0").and_then(|socket| {
            socket.connect((target, 9))?;
            socket.local_addr()
        });
        let Ok(own) = own else {
            continue;
        };
        if !own.ip().is_loopback() && address::problem(own).is_none() && !found.contains(&own.ip())
        {
            found.push(own.ip());
        }
    }
    found
}

/// How many of `mine` are not stored the same in `theirs`.
fn lacking(mine: &Contacts, theirs: &Contacts) -> usize {
    differing(mine, theirs).count()
}

fn differing<'a>(
    mine: &'a Contacts,
    theirs: &'a Contacts,
) -> impl Iterator<Item = &'a [u8; 16]> + 'a {
    mine.iter()
        .filter(|(event, sum)| theirs.get(*event) != Some(sum))
        .map(|(event, _)| event)
}
