//! The durable record of work for an upload target or a callsign lookup.
//! The queue that moves a job between states is `fathomlogger-sync`; the
//! types live here so the logbook store can keep them.

use serde::{Deserialize, Serialize};

use crate::callsign::Callsign;
use crate::qso::QsoId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncTarget {
    Lotw,
    Qrz,
    ClubLog,
    Eqsl,
    Hrdlog,
    Pota,
    CallsignLookup,
}

impl SyncTarget {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lotw => "lotw",
            Self::Qrz => "qrz",
            Self::ClubLog => "clublog",
            Self::Eqsl => "eqsl",
            Self::Hrdlog => "hrdlog",
            Self::Pota => "pota",
            Self::CallsignLookup => "callsign_lookup",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Some(match raw {
            "lotw" => Self::Lotw,
            "qrz" => Self::Qrz,
            "clublog" => Self::ClubLog,
            "eqsl" => Self::Eqsl,
            "hrdlog" => Self::Hrdlog,
            "pota" => Self::Pota,
            "callsign_lookup" => Self::CallsignLookup,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncSubject {
    Qso(QsoId),
    Call(Callsign),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncState {
    Pending,
    InFlight,
    Succeeded,
    RetryWait,
    Conflict,
    Failed,
}

impl SyncState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::InFlight => "in_flight",
            Self::Succeeded => "succeeded",
            Self::RetryWait => "retry_wait",
            Self::Conflict => "conflict",
            Self::Failed => "failed",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Some(match raw {
            "pending" => Self::Pending,
            "in_flight" => Self::InFlight,
            "succeeded" => Self::Succeeded,
            "retry_wait" => Self::RetryWait,
            "conflict" => Self::Conflict,
            "failed" => Self::Failed,
            _ => return None,
        })
    }
}

/// Both sides of a record the remote log refused to merge automatically.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictNote {
    pub summary: String,
    pub remote: String,
    pub local: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncJob {
    pub id: i64,
    pub target: SyncTarget,
    pub subject: SyncSubject,
    pub state: SyncState,
    pub attempts: u32,
    pub max_attempts: u32,
    pub next_attempt_ms: i64,
    pub started_at_ms: Option<i64>,
    pub last_error: Option<String>,
    pub payload: String,
    pub conflict: Option<ConflictNote>,
}
