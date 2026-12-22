//! Competing edits of a contact that several field computers share.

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

/// The shared contacts of one activation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldReview {
    /// Contacts this log shares under the key. None means that the key is for
    /// another activation, or that nothing was exchanged yet.
    pub shared: usize,
    pub conflicts: Vec<FieldConflict>,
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
