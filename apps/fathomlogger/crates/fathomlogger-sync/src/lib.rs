//! Durable work the logger will send to LoTW, QRZ Logbook, ClubLog, eQSL, POTA,
//! or a callsign lookup once that target is enabled.
//!
//! The queue does not open a socket. A worker asks for due jobs, reports success,
//! a transient failure, or a conflict, and the queue decides the next state.
//! Time is a millisecond clock the caller supplies, so tests do not sleep.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use thiserror::Error;

use fathomlogger_core::{Callsign, QsoId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncTarget {
    Lotw,
    Qrz,
    ClubLog,
    Eqsl,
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

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SyncError {
    #[error("unknown sync job {0}")]
    Unknown(i64),
    #[error("job {id} is {state} and cannot {action}")]
    State {
        id: i64,
        state: String,
        action: &'static str,
    },
}

#[derive(Clone, Debug)]
pub struct SyncQueue {
    jobs: Vec<SyncJob>,
    next_id: i64,
    backoff_base_ms: i64,
    default_max_attempts: u32,
    lease_ms: i64,
}

impl Default for SyncQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl SyncQueue {
    pub fn new() -> Self {
        Self {
            jobs: Vec::new(),
            next_id: 1,
            backoff_base_ms: 1_000,
            default_max_attempts: 8,
            lease_ms: 60_000,
        }
    }

    pub fn with_policy(backoff_base_ms: i64, max_attempts: u32, lease_ms: i64) -> Self {
        Self {
            jobs: Vec::new(),
            next_id: 1,
            backoff_base_ms,
            default_max_attempts: max_attempts,
            lease_ms,
        }
    }

    /// Rebuild a queue from jobs loaded out of SQLite.
    pub fn load(jobs: Vec<SyncJob>) -> Self {
        let next_id = jobs.iter().map(|job| job.id).max().unwrap_or(0) + 1;
        Self {
            jobs,
            next_id,
            backoff_base_ms: 1_000,
            default_max_attempts: 8,
            lease_ms: 60_000,
        }
    }

    pub fn jobs(&self) -> &[SyncJob] {
        &self.jobs
    }

    pub fn enqueue(
        &mut self,
        target: SyncTarget,
        subject: SyncSubject,
        payload: impl Into<String>,
        now_ms: i64,
    ) -> i64 {
        let id = self.next_id;
        self.next_id += 1;
        self.jobs.push(SyncJob {
            id,
            target,
            subject,
            state: SyncState::Pending,
            attempts: 0,
            max_attempts: self.default_max_attempts,
            next_attempt_ms: now_ms,
            started_at_ms: None,
            last_error: None,
            payload: payload.into(),
            conflict: None,
        });
        id
    }

    pub fn due(&self, now_ms: i64) -> Vec<i64> {
        self.jobs
            .iter()
            .filter(|job| {
                matches!(job.state, SyncState::Pending | SyncState::RetryWait)
                    && job.next_attempt_ms <= now_ms
            })
            .map(|job| job.id)
            .collect()
    }

    pub fn begin(&mut self, id: i64, now_ms: i64) -> Result<(), SyncError> {
        let job = self.job_mut(id)?;
        if !matches!(job.state, SyncState::Pending | SyncState::RetryWait)
            || job.next_attempt_ms > now_ms
        {
            return Err(self.bad(id, "begin"));
        }
        job.state = SyncState::InFlight;
        job.started_at_ms = Some(now_ms);
        Ok(())
    }

    pub fn succeed(&mut self, id: i64) -> Result<(), SyncError> {
        let job = self.job_mut(id)?;
        if job.state != SyncState::InFlight {
            return Err(self.bad(id, "succeed"));
        }
        job.state = SyncState::Succeeded;
        job.last_error = None;
        job.started_at_ms = None;
        Ok(())
    }

    /// A network or remote error. The job waits `base * 2^(attempt-1)`, then becomes
    /// permanently failed once `max_attempts` is reached.
    pub fn fail_transient(
        &mut self,
        id: i64,
        now_ms: i64,
        error: impl Into<String>,
    ) -> Result<(), SyncError> {
        let base = self.backoff_base_ms;
        let job = self.job_mut(id)?;
        if job.state != SyncState::InFlight {
            return Err(self.bad(id, "fail"));
        }
        job.attempts = job.attempts.saturating_add(1);
        job.last_error = Some(error.into());
        job.started_at_ms = None;
        if job.attempts >= job.max_attempts {
            job.state = SyncState::Failed;
            return Ok(());
        }
        let shift = job.attempts.saturating_sub(1).min(16);
        let delay = base.saturating_mul(1_i64 << shift);
        job.next_attempt_ms = now_ms.saturating_add(delay);
        job.state = SyncState::RetryWait;
        Ok(())
    }

    /// The remote record disagrees. The job stays put until the operator resolves it.
    pub fn conflict(&mut self, id: i64, note: ConflictNote) -> Result<(), SyncError> {
        let job = self.job_mut(id)?;
        if job.state != SyncState::InFlight {
            return Err(self.bad(id, "conflict"));
        }
        job.state = SyncState::Conflict;
        job.conflict = Some(note);
        job.started_at_ms = None;
        Ok(())
    }

    /// Return a job whose worker disappeared before it reported a result.
    /// The attempt counter is left alone: the try did not finish.
    pub fn reap(&mut self, now_ms: i64) -> Vec<i64> {
        let lease = self.lease_ms;
        let mut reaped = Vec::new();
        for job in &mut self.jobs {
            let expired = job
                .started_at_ms
                .is_some_and(|started| now_ms >= started.saturating_add(lease));
            if job.state == SyncState::InFlight && expired {
                job.state = SyncState::RetryWait;
                job.next_attempt_ms = now_ms;
                job.started_at_ms = None;
                reaped.push(job.id);
            }
        }
        reaped
    }

    fn job_mut(&mut self, id: i64) -> Result<&mut SyncJob, SyncError> {
        self.jobs
            .iter_mut()
            .find(|job| job.id == id)
            .ok_or(SyncError::Unknown(id))
    }

    fn bad(&self, id: i64, action: &'static str) -> SyncError {
        let state = self
            .jobs
            .iter()
            .find(|job| job.id == id)
            .map(|job| job.state.as_str().to_string())
            .unwrap_or_else(|| "missing".into());
        SyncError::State { id, state, action }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_backs_off_then_a_conflict_is_held() {
        let mut queue = SyncQueue::with_policy(1_000, 3, 5_000);
        let id = queue.enqueue(
            SyncTarget::Lotw,
            SyncSubject::Qso(QsoId(7)),
            "<CALL:6>N0CALL<EOR>",
            0,
        );
        assert_eq!(queue.due(0), vec![id]);
        queue.begin(id, 0).unwrap();
        queue.fail_transient(id, 100, "timeout").unwrap();
        let job = &queue.jobs()[0];
        assert_eq!(job.state, SyncState::RetryWait);
        assert_eq!(job.attempts, 1);
        assert_eq!(job.next_attempt_ms, 1_100);
        assert!(queue.due(1_099).is_empty());
        queue.begin(id, 1_100).unwrap();
        queue
            .conflict(
                id,
                ConflictNote {
                    summary: "remote RST differs".into(),
                    remote: "599".into(),
                    local: "559".into(),
                },
            )
            .unwrap();
        assert_eq!(queue.jobs()[0].state, SyncState::Conflict);
        assert!(queue.due(10_000).is_empty());
    }

    #[test]
    fn a_stalled_attempt_is_retried_without_burning_the_counter() {
        let mut queue = SyncQueue::with_policy(1_000, 3, 5_000);
        let id = queue.enqueue(
            SyncTarget::Qrz,
            SyncSubject::Call(Callsign::parse("K1ABC").unwrap()),
            "K1ABC",
            0,
        );
        queue.begin(id, 0).unwrap();
        assert!(queue.reap(4_999).is_empty());
        assert_eq!(queue.reap(5_000), vec![id]);
        assert_eq!(queue.jobs()[0].attempts, 0);
        assert_eq!(queue.jobs()[0].state, SyncState::RetryWait);
        let restored = SyncQueue::load(queue.jobs().to_vec());
        assert_eq!(restored.due(5_000), vec![id]);
    }

    #[test]
    fn attempts_run_out() {
        let mut queue = SyncQueue::with_policy(10, 1, 1_000);
        let id = queue.enqueue(SyncTarget::Eqsl, SyncSubject::Qso(QsoId(1)), "adi", 0);
        queue.begin(id, 0).unwrap();
        queue.fail_transient(id, 0, "rejected").unwrap();
        assert_eq!(queue.jobs()[0].state, SyncState::Failed);
        assert!(queue.due(10_000).is_empty());
    }
}
