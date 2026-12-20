use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::qso::{Qso, QsoId};

/// A change to a stored contact. Contacts are never removed from the file:
/// a deletion hides the contact and keeps it, so it can be restored with its
/// original ID and a replay of the same contact cannot bring it back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QsoChange {
    /// Replace the contact's values. Fields the edit does not touch stay,
    /// including application-defined and user-defined ADIF fields.
    Update(QsoId, Box<Qso>),
    Delete(QsoId),
    Restore(QsoId),
}

impl QsoChange {
    pub fn id(&self) -> QsoId {
        match self {
            Self::Update(id, _) | Self::Delete(id) | Self::Restore(id) => *id,
        }
    }

    pub fn kind(&self) -> ChangeKind {
        match self {
            Self::Update(..) => ChangeKind::Edit,
            Self::Delete(_) => ChangeKind::Delete,
            Self::Restore(_) => ChangeKind::Restore,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKind {
    Edit,
    Delete,
    Restore,
}

impl ChangeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Edit => "edit",
            Self::Delete => "delete",
            Self::Restore => "restore",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "edit" => Some(Self::Edit),
            "delete" => Some(Self::Delete),
            "restore" => Some(Self::Restore),
            _ => None,
        }
    }
}

/// One recorded change. A contact is revision 1 when stored, and each change
/// adds one. `after` is `None` for a deletion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QsoRevision {
    pub qso: QsoId,
    pub revision: u32,
    pub kind: ChangeKind,
    pub at_ms: i64,
    pub before: Qso,
    pub after: Option<Qso>,
}

/// What a store reports after a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Changed {
    /// The change was recorded as this revision.
    Revision(u32),
    /// An edit that left every value as it was. Nothing was recorded.
    Unchanged,
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}
