//! Durable work the logger will send to LoTW, QRZ Logbook, ClubLog, eQSL, POTA,
//! or a callsign lookup once that target is enabled.
//!
//! The queue does not open a socket. A worker asks for due jobs, reports success,
//! a transient failure, or a conflict, and the queue decides the next state.
//! Time is a millisecond clock the caller supplies, so tests do not sleep.

#![forbid(unsafe_code)]

use std::collections::HashMap;

use thiserror::Error;

use fathomlogger_core::QsoId;

pub use fathomlogger_core::{ConflictNote, SyncJob, SyncState, SyncSubject, SyncTarget};

/// What [`SyncQueue::refresh`] did: the jobs to save and the ones to remove.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Refreshed {
    /// Jobs added or given a new payload.
    pub saved: Vec<i64>,
    /// Jobs taken out before they were sent.
    pub withdrawn: Vec<i64>,
    /// How many of `saved` are new.
    pub queued: usize,
    /// Contacts left behind a conflict.
    pub held: usize,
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

    /// The service could not be reached. The job waits until `until_ms`, and
    /// the try does not count, however long the network is away.
    pub fn postpone(
        &mut self,
        id: i64,
        until_ms: i64,
        why: impl Into<String>,
    ) -> Result<(), SyncError> {
        let job = self.job_mut(id)?;
        if job.state != SyncState::InFlight {
            return Err(self.bad(id, "postpone"));
        }
        job.state = SyncState::RetryWait;
        job.next_attempt_ms = until_ms;
        job.last_error = Some(why.into());
        job.started_at_ms = None;
        Ok(())
    }

    /// The service refused the contact as it is. It waits for the operator.
    pub fn refuse(&mut self, id: i64, why: impl Into<String>) -> Result<(), SyncError> {
        let job = self.job_mut(id)?;
        if job.state != SyncState::InFlight {
            return Err(self.bad(id, "refuse"));
        }
        job.state = SyncState::Failed;
        job.attempts = job.attempts.saturating_add(1);
        job.last_error = Some(why.into());
        job.started_at_ms = None;
        Ok(())
    }

    /// Start every waiting job of `target` that `take` accepts, at most
    /// `most`, whether or not its next try has come. For an operator who asks.
    pub fn begin_waiting(
        &mut self,
        target: SyncTarget,
        most: usize,
        now_ms: i64,
        take: impl Fn(&SyncJob) -> bool,
    ) -> Vec<SyncJob> {
        self.jobs
            .iter_mut()
            .filter(|j| {
                j.target == target
                    && matches!(j.state, SyncState::Pending | SyncState::RetryWait)
                    && take(j)
            })
            .take(most)
            .map(|job| {
                job.state = SyncState::InFlight;
                job.started_at_ms = Some(now_ms);
                job.clone()
            })
            .collect()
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

    /// Bring `target`'s jobs in line with contacts as they now are. Each item
    /// is a contact and what to send for it, or `None` when it is deleted or
    /// the target does not take it.
    ///
    /// - A contact with no job gets one.
    /// - A waiting job takes the new payload.
    /// - A sent, failed or in-flight job is followed by a new job when the
    ///   payload changed, so a corrected contact goes out again.
    /// - A conflict is left for the operator; nothing is stacked behind it.
    /// - `None` withdraws waiting jobs. A sent job stays: the remote log has it.
    ///
    /// Running it again with the same contacts changes nothing.
    pub fn refresh(
        &mut self,
        target: SyncTarget,
        items: &[(QsoId, Option<String>)],
        now_ms: i64,
    ) -> Refreshed {
        let mut latest: HashMap<QsoId, usize> = HashMap::new();
        for (i, job) in self.jobs.iter().enumerate() {
            if let (true, SyncSubject::Qso(id)) = (job.target == target, &job.subject) {
                latest.insert(*id, i);
            }
        }
        let mut done = Refreshed::default();
        let mut withdraw = Vec::new();
        for (qso, payload) in items {
            let found = latest.get(qso).copied();
            let Some(payload) = payload else {
                withdraw.extend(
                    self.jobs
                        .iter()
                        .filter(|j| {
                            j.target == target
                                && j.subject == SyncSubject::Qso(*qso)
                                && matches!(j.state, SyncState::Pending | SyncState::RetryWait)
                        })
                        .map(|j| j.id),
                );
                continue;
            };
            match found.map(|i| &mut self.jobs[i]) {
                Some(job) if job.payload == *payload => {}
                Some(job) if matches!(job.state, SyncState::Pending | SyncState::RetryWait) => {
                    job.payload = payload.clone();
                    done.saved.push(job.id);
                }
                Some(job) if job.state == SyncState::Conflict => done.held += 1,
                _ => {
                    let id = self.enqueue(target, SyncSubject::Qso(*qso), payload.clone(), now_ms);
                    latest.insert(*qso, self.jobs.len() - 1);
                    done.saved.push(id);
                    done.queued += 1;
                }
            }
        }
        self.jobs.retain(|j| !withdraw.contains(&j.id));
        done.withdrawn = withdraw;
        done
    }

    /// Send a failed job again from the first attempt, by the operator's choice.
    pub fn retry(&mut self, id: i64, now_ms: i64) -> Result<(), SyncError> {
        let job = self.job_mut(id)?;
        if job.state != SyncState::Failed {
            return Err(self.bad(id, "retry"));
        }
        job.state = SyncState::Pending;
        job.attempts = 0;
        job.next_attempt_ms = now_ms;
        Ok(())
    }

    pub fn job(&self, id: i64) -> Option<&SyncJob> {
        self.jobs.iter().find(|job| job.id == id)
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
    use fathomlogger_core::{Callsign, QsoId};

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
    fn a_network_that_is_away_uses_up_no_tries() {
        let mut queue = SyncQueue::with_policy(10, 1, 1_000);
        let id = queue.enqueue(SyncTarget::Lotw, SyncSubject::Qso(QsoId(1)), "adi", 0);
        let other = queue.enqueue(SyncTarget::Lotw, SyncSubject::Qso(QsoId(2)), "no", 0);
        for _ in 0..20 {
            let begun = queue.begin_waiting(SyncTarget::Lotw, 9, 5, |j| j.payload == "adi");
            assert_eq!(begun.iter().map(|j| j.id).collect::<Vec<_>>(), [id]);
            queue.postpone(id, 1_000, "no network").unwrap();
        }
        let job = queue.job(id).unwrap();
        assert_eq!((job.state, job.attempts), (SyncState::RetryWait, 0));
        assert!(!queue.due(999).contains(&id) && queue.due(1_000).contains(&id));
        assert_eq!(queue.job(other).unwrap().state, SyncState::Pending);
        queue.begin(id, 1_000).unwrap();
        queue.refuse(id, "wrong band").unwrap();
        assert_eq!(queue.job(id).unwrap().state, SyncState::Failed);
        assert!(queue.refuse(id, "again").is_err());
        queue.retry(id, 2_000).unwrap();
        assert!(queue.due(2_000).contains(&id));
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

    #[test]
    fn refresh_queues_once_follows_corrections_and_withdraws_deleted_contacts() {
        let mut queue = SyncQueue::with_policy(1_000, 1, 5_000);
        let a = QsoId(1);
        let b = QsoId(2);
        let first = queue.refresh(
            SyncTarget::Lotw,
            &[(a, Some("a1".into())), (b, Some("b1".into()))],
            0,
        );
        assert_eq!((first.queued, first.saved.len()), (2, 2));
        // The same contacts again change nothing.
        assert_eq!(
            queue.refresh(SyncTarget::Lotw, &[(a, Some("a1".into()))], 1),
            Refreshed::default()
        );
        // Another target keeps its own jobs.
        assert_eq!(
            queue
                .refresh(SyncTarget::Qrz, &[(a, Some("a1".into()))], 1)
                .queued,
            1
        );

        // A waiting job takes the corrected payload in place.
        let fixed = queue.refresh(SyncTarget::Lotw, &[(a, Some("a2".into()))], 2);
        assert_eq!((fixed.queued, fixed.saved.len()), (0, 1));
        assert_eq!(queue.job(fixed.saved[0]).unwrap().payload, "a2");

        // A sent contact corrected later goes out again as a new job.
        let sent = fixed.saved[0];
        queue.begin(sent, 2).unwrap();
        queue.succeed(sent).unwrap();
        let again = queue.refresh(SyncTarget::Lotw, &[(a, Some("a3".into()))], 3);
        assert_eq!(again.queued, 1);
        assert_ne!(again.saved[0], sent);
        assert_eq!(queue.job(sent).unwrap().payload, "a2");

        // A deleted contact's waiting job is withdrawn; the sent one stays.
        let gone = queue.refresh(SyncTarget::Lotw, &[(a, None), (b, None)], 4);
        assert_eq!(gone.withdrawn.len(), 2);
        assert!(queue.job(sent).is_some());
        assert!(queue.job(again.saved[0]).is_none());

        // A conflict holds the contact until the operator resolves it.
        let c = QsoId(3);
        let id = queue
            .refresh(SyncTarget::Lotw, &[(c, Some("c1".into()))], 5)
            .saved[0];
        queue.begin(id, 5).unwrap();
        queue
            .conflict(
                id,
                ConflictNote {
                    summary: "band differs".into(),
                    remote: "20M".into(),
                    local: "40M".into(),
                },
            )
            .unwrap();
        let held = queue.refresh(SyncTarget::Lotw, &[(c, Some("c2".into()))], 6);
        assert_eq!((held.held, held.queued), (1, 0));

        // A failed job goes again only when the operator retries it.
        let d = QsoId(4);
        let id = queue
            .refresh(SyncTarget::Eqsl, &[(d, Some("d1".into()))], 7)
            .saved[0];
        queue.begin(id, 7).unwrap();
        queue.fail_transient(id, 7, "offline").unwrap();
        assert_eq!(queue.job(id).unwrap().state, SyncState::Failed);
        assert!(queue.retry(id, 8).is_ok());
        assert!(queue.due(8).contains(&id));
        assert!(queue.retry(id, 8).is_err());
    }
}
