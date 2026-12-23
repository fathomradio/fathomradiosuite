//! Competing edits of a contact that several field computers share.

use std::collections::BTreeMap;

use std::collections::BTreeSet;

use crate::qso::{Qso, QsoId};

/// One side of a conflict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldChoice {
    pub version: [u8; 32],
    /// This log shows this version now.
    pub shown: bool,
    pub deleted: bool,
    /// The contact, or what it was when deleted.
    pub qso: Qso,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldConflict {
    pub event: [u8; 16],
    pub id: QsoId,
    pub choices: Vec<FieldChoice>,
}

/// A shared contact as this log shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldContact {
    /// Names it on every computer.
    pub event: [u8; 16],
    pub version: [u8; 32],
    pub deleted: bool,
    pub qso: Qso,
}

/// The shared contacts of one activation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldReview {
    /// Contacts this log shares under the key. None means that the key is for
    /// another activation, or that nothing was exchanged yet.
    pub shared: usize,
    pub contacts: Vec<FieldContact>,
    pub conflicts: Vec<FieldConflict>,
}

/// What one computer offers in an exchange, as an encrypted bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldBundle {
    /// This computer's own bundle from an earlier pass, or a loose snapshot,
    /// does not show that another computer has a contact.
    pub other_computer: bool,
    /// The bundle this computer left there, which a new one would replace.
    pub own: bool,
    pub data: Vec<u8>,
}

/// How the log compares with a bundle after the exchange.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldStanding {
    /// Contacts here that the bundle lacks, or has in an older version.
    Behind(usize),
    /// The bundle could not be read or taken in, and changed nothing.
    Refused(String),
}

/// One exchange with the bundles of an activation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldPass {
    /// Contacts of this log that joined the activation in this pass.
    pub joined: usize,
    pub added: usize,
    pub updated: usize,
    pub shared: usize,
    pub conflicts: usize,
    /// Contacts whose shown version is in no other computer's bundle.
    pub only_here: usize,
    /// In the order of the bundles.
    pub standing: Vec<FieldStanding>,
    /// A new bundle to leave, when the own one is missing or out of date.
    pub publish: Option<Vec<u8>>,
}

/// What a log has stored of an activation. Two logs that hold the same are
/// equal here, whatever their row IDs, counts, order or clocks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldHolding {
    /// For each shared contact, a digest of all its versions, deletions and
    /// open conflicts included.
    pub contacts: BTreeMap<[u8; 16], [u8; 32]>,
    /// Contacts with competing edits waiting for a choice.
    pub conflicts: usize,
}

/// What a log did with contacts sent to it. Told after they were committed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldTaken {
    pub added: usize,
    pub updated: usize,
    /// What the log now has stored of each contact it was sent. Sending one
    /// again gives the same receipt and stores nothing twice.
    pub held: Vec<([u8; 16], [u8; 32])>,
    /// Contacts it would not take, and why. The others still count.
    pub refused: Vec<([u8; 16], String)>,
}

/// An ADIF field whose value is not the same on every side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldDifference {
    /// The ADIF name, in capitals.
    pub name: String,
    /// One value for each side, in the order of [`FieldConflict::choices`].
    pub values: Vec<Option<String>>,
}

impl FieldConflict {
    /// What the sides disagree on, in the order of the first side's record.
    /// Empty when they differ only in being deleted.
    pub fn differences(&self) -> Vec<FieldDifference> {
        let sides: Vec<Vec<(String, String)>> = self
            .choices
            .iter()
            .map(|c| {
                c.qso
                    .to_fields()
                    .into_iter()
                    .map(|f| (f.name.to_ascii_uppercase(), f.value))
                    .collect()
            })
            .collect();
        let mut seen = BTreeSet::new();
        sides
            .iter()
            .flatten()
            .filter(|(name, _)| seen.insert(name.as_str()))
            .map(|(name, _)| FieldDifference {
                name: name.clone(),
                values: sides
                    .iter()
                    .map(|side| side.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone()))
                    .collect(),
            })
            .filter(|d| d.values.iter().any(|v| *v != d.values[0]))
            .collect()
    }
}
