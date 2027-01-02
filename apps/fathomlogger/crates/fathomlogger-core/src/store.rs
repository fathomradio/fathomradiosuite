use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use std::collections::HashMap;

use crate::adif_field::UserDef;
use crate::antenna::{AntennaStay, Signal};
use crate::error::{DomainError, StoreError};
use crate::field::{FieldBundle, FieldHolding, FieldPass, FieldReview, FieldTaken};
use crate::handoff::{reconcile, Reconcile, Saved, SourceKey};
use crate::heard::{Happened, Heard};
use crate::qso::{Qso, QsoId};
use crate::qtc::QtcSeries;
use crate::revision::{now_ms, Changed, QsoChange, QsoRevision};
use crate::search::HistoryQuery;
use crate::shift::Shift;
use crate::station::StationProfile;
use crate::sync_job::{SyncJob, SyncTarget};
use crate::time::{UtcDate, UtcTime};

/// Persistence for the log. The UI never calls this on its own thread.
/// [`spawn_logbook`] owns the implementation and answers over a channel.
pub trait LogbookStore: Send {
    fn insert_qso(&mut self, qso: &Qso) -> Result<QsoId, StoreError>;
    /// Store `qso` unless a contact with `key` is already stored. A replayed
    /// or relayed event therefore leaves one record, and the stored one is
    /// never overwritten. An offer that agrees with the stored contact but has
    /// fields it lacks fills them ([`Saved::Filled`]). When a value
    /// disagrees, a store that persists reviews keeps the offer for the
    /// operator.
    fn insert_qso_once(&mut self, key: &SourceKey, qso: &Qso) -> Result<Saved, StoreError>;
    /// [`insert_qso_once`](Self::insert_qso_once) for each, all or none. The
    /// answers are in the order of `qsos`. For a large import, in parts short
    /// enough not to hold up a contact logged meanwhile.
    fn insert_qsos_once(&mut self, qsos: &[(SourceKey, Qso)]) -> Result<Vec<Saved>, StoreError> {
        qsos.iter()
            .map(|(key, qso)| self.insert_qso_once(key, qso))
            .collect()
    }
    /// A contact that is in the log. A deleted contact reads as `None`.
    fn get_qso(&self, id: QsoId) -> Result<Option<Qso>, StoreError>;
    /// Edit, delete or restore a contact, recording the change as a new
    /// revision with the values before and after. Editing or deleting a
    /// deleted contact, or restoring one that is not deleted, is refused.
    fn change_qso(&mut self, change: &QsoChange) -> Result<Changed, StoreError> {
        let mut done = self.change_qsos(std::slice::from_ref(change))?;
        Ok(done.pop().unwrap_or(Changed::Unchanged))
    }
    /// Several changes, all or none: when one is refused nothing is stored.
    /// The answers are in the order of `changes`.
    fn change_qsos(&mut self, changes: &[QsoChange]) -> Result<Vec<Changed>, StoreError>;
    /// Every recorded change to a contact, oldest first.
    fn revisions(&self, id: QsoId) -> Result<Vec<QsoRevision>, StoreError>;
    /// Deleted contacts, most recently deleted first, for undo.
    fn deleted(&self, limit: usize) -> Result<Vec<Qso>, StoreError>;
    fn search(&self, query: &str, limit: usize) -> Result<Vec<Qso>, StoreError>;
    /// Every stored contact, oldest first, for export.
    fn contacts(&self) -> Result<Vec<Qso>, StoreError>;
    /// The name of a park or summit in the operator's own lists.
    fn place_name(&self, _reference: &str) -> Result<Option<String>, StoreError> {
        Ok(None)
    }
    fn save_profile(&mut self, profile: &StationProfile) -> Result<i64, StoreError>;
    fn default_profile(&self) -> Result<Option<StationProfile>, StoreError>;
    /// The newest shifts first, at most `limit`.
    fn shifts(&self, limit: usize) -> Result<Vec<Shift>, StoreError>;
    /// Who was in the seat at `at_ms`.
    fn shift_at(&self, at_ms: i64) -> Result<Option<Shift>, StoreError>;
    /// Begin a shift, which ends the open one at the same moment.
    fn start_shift(&mut self, shift: &Shift) -> Result<(), StoreError>;
    /// User-defined field declarations from imported files, in the order first seen.
    fn user_defs(&self) -> Result<Vec<UserDef>, StoreError>;
    /// Keep each declaration whose name is new. A name already stored keeps its
    /// first declaration; the names whose offered declaration differs are returned.
    fn add_user_defs(&mut self, defs: &[UserDef]) -> Result<Vec<String>, StoreError>;
    /// Upload targets the operator switched on, each with when, in ms.
    fn sync_targets(&self) -> Result<Vec<(SyncTarget, i64)>, StoreError>;
    /// Switch `target` on from `since_ms`, or off with `None`. Its jobs stay.
    fn set_sync_target(
        &mut self,
        target: SyncTarget,
        since_ms: Option<i64>,
    ) -> Result<(), StoreError>;
    fn sync_jobs(&self) -> Result<Vec<SyncJob>, StoreError>;
    /// Save `save` and delete the jobs `remove` names, all or none.
    fn save_sync_jobs(&mut self, save: &[SyncJob], remove: &[i64]) -> Result<(), StoreError>;
    /// Competing edits of the contacts shared under an activation `key`.
    fn field_review(&mut self, _key: &[u8; 32]) -> Result<FieldReview, StoreError> {
        Err(StoreError::Storage("this log cannot share contacts".into()))
    }
    /// Put contacts made at `since` or later into the activation, take in
    /// `bundles`, and compare. The caller reads and writes the files, so a
    /// slow disk never holds up the log.
    fn exchange_field(
        &mut self,
        _key: &[u8; 32],
        _since: (UtcDate, UtcTime),
        _bundles: &[FieldBundle],
    ) -> Result<FieldPass, StoreError> {
        Err(StoreError::Storage("this log cannot share contacts".into()))
    }
    /// What is stored of the activation, after contacts made at `since` or
    /// later join it.
    fn field_holding(
        &mut self,
        _key: &[u8; 32],
        _since: (UtcDate, UtcTime),
    ) -> Result<FieldHolding, StoreError> {
        Err(StoreError::Storage("this log cannot share contacts".into()))
    }
    /// The named contacts with their whole history, for
    /// [`LogbookStore::take_field`] of another log. Stops after about `limit`
    /// bytes, but not before the first.
    fn field_records(
        &mut self,
        _key: &[u8; 32],
        _events: &[[u8; 16]],
        _limit: usize,
    ) -> Result<String, StoreError> {
        Err(StoreError::Storage("this log cannot share contacts".into()))
    }
    /// Take in contacts from another log, and say what is stored of them.
    fn take_field(&mut self, _key: &[u8; 32], _records: &str) -> Result<FieldTaken, StoreError> {
        Err(StoreError::Storage("this log cannot share contacts".into()))
    }
    /// Settle a conflict with one of its versions, which this log then shows.
    fn resolve_field(
        &mut self,
        _key: &[u8; 32],
        _event: &[u8; 16],
        _version: &[u8; 32],
    ) -> Result<QsoId, StoreError> {
        Err(StoreError::Storage("this log cannot share contacts".into()))
    }
    /// Keep heard stations, merging reports of one stay. Ones older than
    /// [`crate::HEARD_KEEP_MS`] before `now_ms` go.
    fn keep_heard(&mut self, _heard: &[Heard], _now_ms: i64) -> Result<(), StoreError> {
        Err(StoreError::Storage(
            "this log keeps no heard stations".into(),
        ))
    }
    /// Heard stations for a log search, newest first.
    fn heard(&self, _query: &str, _limit: usize) -> Result<Vec<Heard>, StoreError> {
        Ok(Vec::new())
    }
    /// The heard stations with a part of their stay from `from_ms` up to
    /// `to_ms`, by when they came. The last ones go when there are too many.
    fn heard_between(
        &self,
        _from_ms: i64,
        _to_ms: i64,
        _limit: usize,
    ) -> Result<Vec<Heard>, StoreError> {
        Ok(Vec::new())
    }
    /// Keep which antenna is in use and how strongly the operator was received
    /// on it. A stay with the same beginning is brought up to date.
    fn keep_antenna(
        &mut self,
        _stay: Option<&AntennaStay>,
        _signals: &[Signal],
        _now_ms: i64,
    ) -> Result<(), StoreError> {
        Err(StoreError::Storage("this log keeps no reports".into()))
    }
    /// The antennas in use since then, the newest first.
    fn antenna_stays(&self, _since_ms: i64) -> Result<Vec<AntennaStay>, StoreError> {
        Ok(Vec::new())
    }
    /// The signals since then, the oldest first.
    fn signals(&self, _since_ms: i64) -> Result<Vec<Signal>, StoreError> {
        Ok(Vec::new())
    }
    /// Delete every antenna and signal.
    fn forget_antennas(&mut self) -> Result<(), StoreError> {
        Ok(())
    }
    /// Store a QTC series, or change the one with its id. The id it has now.
    fn save_qtc(&mut self, _series: &QtcSeries) -> Result<i64, StoreError> {
        Err(StoreError::Storage("this log keeps no QTCs".into()))
    }
    /// Every QTC series of a contest, the oldest first.
    fn qtcs(&self, _contest_id: &str) -> Result<Vec<QtcSeries>, StoreError> {
        Ok(Vec::new())
    }
    /// Delete one QTC series.
    fn delete_qtc(&mut self, _id: i64) -> Result<(), StoreError> {
        Ok(())
    }
    /// Keep what other apps say has happened, for as long as heard stations.
    fn keep_happened(&mut self, _happened: &[Happened], _now_ms: i64) -> Result<(), StoreError> {
        Err(StoreError::Storage("this log keeps no reports".into()))
    }
    /// What happened, for a log search, newest first. `kind` is a kind of
    /// report, or empty for all.
    fn happened(
        &self,
        _query: &str,
        _kind: &str,
        _limit: usize,
    ) -> Result<Vec<Happened>, StoreError> {
        Ok(Vec::new())
    }
    /// The contact stored under `key`, also when it was deleted since.
    fn find_source(&self, key: &SourceKey) -> Result<Option<QsoId>, StoreError>;
    /// Delete the heard stations and reports a search finds. Contacts stay.
    /// `kind` is `heard`, a kind of report, or empty for all of them.
    fn forget_heard(&mut self, _query: &str, _kind: &str) -> Result<usize, StoreError> {
        Ok(0)
    }
}

/// Why a store refuses `change`: the contact is unknown, already deleted, or
/// (for a restore) not deleted.
pub fn refused(change: &QsoChange) -> StoreError {
    let id = change.id().0;
    StoreError::Invalid(match change {
        QsoChange::Restore(_) => format!("contact {id} is not deleted"),
        _ => format!("contact {id} is not in the log"),
    })
}

/// Add `defs` to `stored` the way [`LogbookStore::add_user_defs`] does.
fn merge_user_defs(stored: &mut Vec<UserDef>, defs: &[UserDef]) -> Vec<String> {
    let mut differ = Vec::new();
    for def in defs {
        match stored.iter().find(|have| have.name == def.name) {
            Some(have) if have != def => differ.push(def.name.clone()),
            Some(_) => {}
            None => stored.push(def.clone()),
        }
    }
    differ
}

/// In-memory store used by tests and by anything that does not need FTS5.
/// Substring match on the same tokens the SQLite index uses. The database crate
/// is the production index.
#[derive(Default)]
pub struct MemoryLogbook {
    qsos: Vec<Qso>,
    /// Deleted contacts, in the order deleted.
    hidden: Vec<Qso>,
    revisions: Vec<QsoRevision>,
    profiles: Vec<StationProfile>,
    sources: HashMap<SourceKey, QsoId>,
    user_defs: Vec<UserDef>,
    shifts: Vec<Shift>,
    next_qso: i64,
    next_profile: i64,
    sync_targets: Vec<(SyncTarget, i64)>,
    sync_jobs: Vec<SyncJob>,
}

impl MemoryLogbook {
    fn change_one(&mut self, change: &QsoChange) -> Result<Changed, StoreError> {
        let id = change.id();
        let revision = self.revisions.iter().filter(|r| r.qso == id).count() as u32 + 2;
        let live = self.qsos.iter().position(|q| q.id == Some(id));
        let hidden = self.hidden.iter().position(|q| q.id == Some(id));
        let (before, after) = match (change, live, hidden) {
            (QsoChange::Update(_, qso), Some(at), _) => {
                qso.validate()
                    .map_err(|err: DomainError| StoreError::Invalid(err.to_string()))?;
                let mut next = (**qso).clone();
                next.id = Some(id);
                if next == self.qsos[at] {
                    return Ok(Changed::Unchanged);
                }
                let before = std::mem::replace(&mut self.qsos[at], next.clone());
                (before, Some(next))
            }
            (QsoChange::Delete(_), Some(at), _) => {
                let gone = self.qsos.remove(at);
                self.hidden.push(gone.clone());
                (gone, None)
            }
            (QsoChange::Restore(_), None, Some(at)) => {
                let back = self.hidden.remove(at);
                self.qsos.push(back.clone());
                (back.clone(), Some(back))
            }
            _ => return Err(refused(change)),
        };
        self.revisions.push(QsoRevision {
            qso: id,
            revision,
            kind: change.kind(),
            at_ms: now_ms(),
            before,
            after,
        });
        Ok(Changed::Revision(revision))
    }

    pub fn new() -> Self {
        Self::default()
    }

    fn haystack(qso: &Qso) -> String {
        [
            Some(qso.call.as_str().to_string()),
            qso.comment.clone(),
            qso.sig.clone(),
            qso.sig_info.clone(),
            qso.my_sig.clone(),
            qso.my_sig_info.clone(),
            qso.grid.as_ref().map(|g| g.as_str().to_string()),
            qso.state.clone(),
            qso.name.clone(),
            qso.contest_id.clone(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_uppercase()
    }
}

impl LogbookStore for MemoryLogbook {
    fn find_source(&self, key: &SourceKey) -> Result<Option<QsoId>, StoreError> {
        Ok(self.sources.get(key).copied())
    }

    fn insert_qso(&mut self, qso: &Qso) -> Result<QsoId, StoreError> {
        qso.validate()
            .map_err(|err: DomainError| StoreError::Invalid(err.to_string()))?;
        self.next_qso += 1;
        let id = QsoId(self.next_qso);
        let mut stored = qso.clone();
        stored.id = Some(id);
        self.qsos.push(stored);
        Ok(id)
    }

    fn insert_qso_once(&mut self, key: &SourceKey, qso: &Qso) -> Result<Saved, StoreError> {
        if let Some(&id) = self.sources.get(key) {
            let hidden = self.hidden.iter().find(|q| q.id == Some(id)).cloned();
            let Some(stored) = self.get_qso(id)?.or(hidden) else {
                return Ok(Saved::AlreadyStored { id, differs: true });
            };
            return Ok(match reconcile(&stored, qso) {
                Reconcile::Same => Saved::AlreadyStored { id, differs: false },
                Reconcile::Conflict => Saved::AlreadyStored { id, differs: true },
                Reconcile::Fills(mut merged) => {
                    merged.id = Some(id);
                    if let Some(slot) = self.qsos.iter_mut().find(|q| q.id == Some(id)) {
                        *slot = *merged;
                    }
                    Saved::Filled(id)
                }
            });
        }
        let id = self.insert_qso(qso)?;
        self.sources.insert(key.clone(), id);
        Ok(Saved::Inserted(id))
    }

    fn get_qso(&self, id: QsoId) -> Result<Option<Qso>, StoreError> {
        Ok(self.qsos.iter().find(|qso| qso.id == Some(id)).cloned())
    }

    fn change_qsos(&mut self, changes: &[QsoChange]) -> Result<Vec<Changed>, StoreError> {
        let saved = (self.qsos.clone(), self.hidden.clone(), self.revisions.len());
        let mut done = Vec::with_capacity(changes.len());
        for change in changes {
            match self.change_one(change) {
                Ok(changed) => done.push(changed),
                Err(e) => {
                    (self.qsos, self.hidden) = (saved.0, saved.1);
                    self.revisions.truncate(saved.2);
                    return Err(e);
                }
            }
        }
        Ok(done)
    }

    fn revisions(&self, id: QsoId) -> Result<Vec<QsoRevision>, StoreError> {
        Ok(self
            .revisions
            .iter()
            .filter(|r| r.qso == id)
            .cloned()
            .collect())
    }

    fn deleted(&self, limit: usize) -> Result<Vec<Qso>, StoreError> {
        Ok(self.hidden.iter().rev().take(limit).cloned().collect())
    }

    fn search(&self, query: &str, limit: usize) -> Result<Vec<Qso>, StoreError> {
        let Some(q) = HistoryQuery::parse(query) else {
            return Ok(Vec::new());
        };
        let mut hits: Vec<Qso> = self
            .qsos
            .iter()
            .filter(|qso| {
                if !q.matches(qso) {
                    return false;
                }
                if q.words.is_empty() {
                    return true;
                }
                let haystack = Self::haystack(qso);
                q.words.iter().all(|token| haystack.contains(token))
            })
            .cloned()
            .collect();
        hits.sort_by(|a, b| {
            b.qso_date
                .cmp(&a.qso_date)
                .then(b.time_on.cmp(&a.time_on))
                .then(b.id.cmp(&a.id))
        });
        hits.truncate(limit);
        Ok(hits)
    }

    fn contacts(&self) -> Result<Vec<Qso>, StoreError> {
        let mut all = self.qsos.clone();
        all.sort_by(|a, b| {
            a.qso_date
                .cmp(&b.qso_date)
                .then(a.time_on.cmp(&b.time_on))
                .then(a.id.cmp(&b.id))
        });
        Ok(all)
    }

    fn save_profile(&mut self, profile: &StationProfile) -> Result<i64, StoreError> {
        if profile.is_default {
            for existing in &mut self.profiles {
                existing.is_default = false;
            }
        }
        if let Some(id) = profile.id {
            let Some(slot) = self.profiles.iter_mut().find(|item| item.id == Some(id)) else {
                return Err(StoreError::Storage(format!("unknown profile {id}")));
            };
            *slot = profile.clone();
            return Ok(id);
        }
        self.next_profile += 1;
        let mut stored = profile.clone();
        stored.id = Some(self.next_profile);
        self.profiles.push(stored);
        Ok(self.next_profile)
    }

    fn default_profile(&self) -> Result<Option<StationProfile>, StoreError> {
        Ok(self
            .profiles
            .iter()
            .find(|profile| profile.is_default)
            .cloned()
            .or_else(|| {
                if self.profiles.len() == 1 {
                    self.profiles.first().cloned()
                } else {
                    None
                }
            }))
    }

    fn shifts(&self, limit: usize) -> Result<Vec<Shift>, StoreError> {
        Ok(self.shifts.iter().rev().take(limit).cloned().collect())
    }

    fn shift_at(&self, at_ms: i64) -> Result<Option<Shift>, StoreError> {
        Ok(self.shifts.iter().rev().find(|s| s.covers(at_ms)).cloned())
    }

    fn start_shift(&mut self, shift: &Shift) -> Result<(), StoreError> {
        if let Some(open) = self.shifts.iter_mut().find(|s| s.end_ms.is_none()) {
            open.end_ms = Some(shift.start_ms.max(open.start_ms));
        }
        self.shifts.push(shift.clone());
        Ok(())
    }

    fn user_defs(&self) -> Result<Vec<UserDef>, StoreError> {
        Ok(self.user_defs.clone())
    }

    fn add_user_defs(&mut self, defs: &[UserDef]) -> Result<Vec<String>, StoreError> {
        Ok(merge_user_defs(&mut self.user_defs, defs))
    }

    fn sync_targets(&self) -> Result<Vec<(SyncTarget, i64)>, StoreError> {
        Ok(self.sync_targets.clone())
    }

    fn set_sync_target(
        &mut self,
        target: SyncTarget,
        since_ms: Option<i64>,
    ) -> Result<(), StoreError> {
        self.sync_targets.retain(|(t, _)| *t != target);
        if let Some(since) = since_ms {
            self.sync_targets.push((target, since));
        }
        Ok(())
    }

    fn sync_jobs(&self) -> Result<Vec<SyncJob>, StoreError> {
        Ok(self.sync_jobs.clone())
    }

    fn save_sync_jobs(&mut self, save: &[SyncJob], remove: &[i64]) -> Result<(), StoreError> {
        self.sync_jobs.retain(|j| !remove.contains(&j.id));
        for job in save {
            match self.sync_jobs.iter_mut().find(|j| j.id == job.id) {
                Some(stored) => *stored = job.clone(),
                None => self.sync_jobs.push(job.clone()),
            }
        }
        self.sync_jobs.sort_by_key(|j| j.id);
        Ok(())
    }
}

enum Job {
    Insert {
        qso: Box<Qso>,
        ack: Sender<Result<QsoId, StoreError>>,
    },
    InsertOnce {
        key: SourceKey,
        qso: Box<Qso>,
        ack: Sender<Result<Saved, StoreError>>,
    },
    InsertAllOnce {
        qsos: Vec<(SourceKey, Qso)>,
        ack: Sender<Result<Vec<Saved>, StoreError>>,
    },
    Get {
        id: QsoId,
        ack: Sender<Result<Option<Qso>, StoreError>>,
    },
    Change {
        changes: Vec<QsoChange>,
        ack: Sender<Result<Vec<Changed>, StoreError>>,
    },
    Revisions {
        id: QsoId,
        ack: Sender<Result<Vec<QsoRevision>, StoreError>>,
    },
    PlaceName {
        reference: String,
        ack: Sender<Result<Option<String>, StoreError>>,
    },
    Deleted {
        limit: usize,
        ack: Sender<Result<Vec<Qso>, StoreError>>,
    },
    Search {
        query: String,
        limit: usize,
        ack: Sender<Result<Vec<Qso>, StoreError>>,
    },
    Contacts {
        ack: Sender<Result<Vec<Qso>, StoreError>>,
    },
    DefaultProfile {
        ack: Sender<Result<Option<StationProfile>, StoreError>>,
    },
    SaveProfile {
        profile: Box<StationProfile>,
        ack: Sender<Result<i64, StoreError>>,
    },
    Shifts {
        limit: usize,
        ack: Sender<Result<Vec<Shift>, StoreError>>,
    },
    ShiftAt {
        at_ms: i64,
        ack: Sender<Result<Option<Shift>, StoreError>>,
    },
    StartShift {
        shift: Box<Shift>,
        ack: Sender<Result<(), StoreError>>,
    },
    UserDefs {
        ack: Sender<Result<Vec<UserDef>, StoreError>>,
    },
    AddUserDefs {
        defs: Vec<UserDef>,
        ack: Sender<Result<Vec<String>, StoreError>>,
    },
    SyncTargets {
        ack: Sender<Result<Vec<(SyncTarget, i64)>, StoreError>>,
    },
    SetSyncTarget {
        target: SyncTarget,
        since_ms: Option<i64>,
        ack: Sender<Result<(), StoreError>>,
    },
    SyncJobs {
        ack: Sender<Result<Vec<SyncJob>, StoreError>>,
    },
    SaveSyncJobs {
        save: Vec<SyncJob>,
        remove: Vec<i64>,
        ack: Sender<Result<(), StoreError>>,
    },
    FieldReview {
        key: [u8; 32],
        ack: Sender<Result<FieldReview, StoreError>>,
    },
    ExchangeField {
        key: [u8; 32],
        since: (UtcDate, UtcTime),
        bundles: Vec<FieldBundle>,
        ack: Sender<Result<FieldPass, StoreError>>,
    },
    FieldHolding {
        key: [u8; 32],
        since: (UtcDate, UtcTime),
        ack: Sender<Result<FieldHolding, StoreError>>,
    },
    FieldRecords {
        key: [u8; 32],
        events: Vec<[u8; 16]>,
        limit: usize,
        ack: Sender<Result<String, StoreError>>,
    },
    TakeField {
        key: [u8; 32],
        records: String,
        ack: Sender<Result<FieldTaken, StoreError>>,
    },
    ResolveField {
        key: [u8; 32],
        event: [u8; 16],
        version: [u8; 32],
        ack: Sender<Result<QsoId, StoreError>>,
    },
    KeepHeard {
        heard: Vec<Heard>,
        now_ms: i64,
        ack: Sender<Result<(), StoreError>>,
    },
    KeepAntenna {
        stay: Option<AntennaStay>,
        signals: Vec<Signal>,
        now_ms: i64,
        ack: Sender<Result<(), StoreError>>,
    },
    AntennaStays {
        since_ms: i64,
        ack: Sender<Result<Vec<AntennaStay>, StoreError>>,
    },
    Signals {
        since_ms: i64,
        ack: Sender<Result<Vec<Signal>, StoreError>>,
    },
    ForgetAntennas {
        ack: Sender<Result<(), StoreError>>,
    },
    SaveQtc {
        series: QtcSeries,
        ack: Sender<Result<i64, StoreError>>,
    },
    Qtcs {
        contest_id: String,
        ack: Sender<Result<Vec<QtcSeries>, StoreError>>,
    },
    DeleteQtc {
        id: i64,
        ack: Sender<Result<(), StoreError>>,
    },
    KeepHappened {
        happened: Vec<Happened>,
        now_ms: i64,
        ack: Sender<Result<(), StoreError>>,
    },
    Happened {
        query: String,
        kind: String,
        limit: usize,
        ack: Sender<Result<Vec<Happened>, StoreError>>,
    },
    Heard {
        query: String,
        limit: usize,
        ack: Sender<Result<Vec<Heard>, StoreError>>,
    },
    HeardBetween {
        from_ms: i64,
        to_ms: i64,
        limit: usize,
        ack: Sender<Result<Vec<Heard>, StoreError>>,
    },
    FindSource {
        key: SourceKey,
        ack: Sender<Result<Option<QsoId>, StoreError>>,
    },
    ForgetHeard {
        query: String,
        kind: String,
        ack: Sender<Result<usize, StoreError>>,
    },
    Shutdown,
}

/// How many contacts of an import are stored at a time. Each time waits for
/// the disk, which for every contact alone takes minutes on a slow one.
const IMPORT_PART: usize = 200;

/// Handle to the logbook thread. Dropping it asks the thread to stop and joins it.
pub struct LogbookHandle {
    tx: Sender<Job>,
    join: Option<JoinHandle<()>>,
}

impl LogbookHandle {
    pub fn insert_qso(&self, qso: &Qso) -> Result<QsoId, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::Insert {
            qso: Box::new(qso.clone()),
            ack,
        })?;
        recv(rx)
    }

    pub fn insert_qso_once(&self, key: &SourceKey, qso: &Qso) -> Result<Saved, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::InsertOnce {
            key: key.clone(),
            qso: Box::new(qso.clone()),
            ack,
        })?;
        recv(rx)
    }

    /// Store each contact once under its fingerprint, a part at a time, so a
    /// contact logged meanwhile gets its turn.
    pub fn import_qsos(&self, qsos: &[Qso]) -> Result<Vec<Saved>, StoreError> {
        let mut saved = Vec::with_capacity(qsos.len());
        for part in qsos.chunks(IMPORT_PART) {
            let (ack, rx) = mpsc::channel();
            let qsos = part
                .iter()
                .map(|qso| (SourceKey::fingerprint(qso), qso.clone()))
                .collect();
            self.send(Job::InsertAllOnce { qsos, ack })?;
            saved.extend(recv(rx)?);
        }
        Ok(saved)
    }

    pub fn get_qso(&self, id: QsoId) -> Result<Option<Qso>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::Get { id, ack })?;
        recv(rx)
    }

    /// Edit, delete or restore a contact. See [`LogbookStore::change_qso`].
    pub fn change_qso(&self, change: &QsoChange) -> Result<Changed, StoreError> {
        let mut done = self.change_qsos(std::slice::from_ref(change))?;
        Ok(done.pop().unwrap_or(Changed::Unchanged))
    }

    /// Several changes, all or none. See [`LogbookStore::change_qsos`].
    pub fn change_qsos(&self, changes: &[QsoChange]) -> Result<Vec<Changed>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::Change {
            changes: changes.to_vec(),
            ack,
        })?;
        recv(rx)
    }

    pub fn revisions(&self, id: QsoId) -> Result<Vec<QsoRevision>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::Revisions { id, ack })?;
        recv(rx)
    }

    /// Deleted contacts, most recently deleted first.
    pub fn deleted(&self, limit: usize) -> Result<Vec<Qso>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::Deleted { limit, ack })?;
        recv(rx)
    }

    /// See [`LogbookStore::place_name`].
    pub fn place_name(&self, reference: &str) -> Result<Option<String>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::PlaceName {
            reference: reference.to_string(),
            ack,
        })?;
        recv(rx)
    }

    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<Qso>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::Search {
            query: query.to_string(),
            limit,
            ack,
        })?;
        recv(rx)
    }

    /// Every stored contact, oldest first.
    pub fn contacts(&self) -> Result<Vec<Qso>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::Contacts { ack })?;
        recv(rx)
    }

    /// The default station profile, if one is saved.
    pub fn default_profile(&self) -> Result<Option<StationProfile>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::DefaultProfile { ack })?;
        recv(rx)
    }

    pub fn save_profile(&self, profile: &StationProfile) -> Result<i64, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::SaveProfile {
            profile: Box::new(profile.clone()),
            ack,
        })?;
        recv(rx)
    }

    /// The newest shifts first, at most `limit`.
    pub fn shifts(&self, limit: usize) -> Result<Vec<Shift>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::Shifts { limit, ack })?;
        recv(rx)
    }

    pub fn shift_at(&self, at_ms: i64) -> Result<Option<Shift>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::ShiftAt { at_ms, ack })?;
        recv(rx)
    }

    pub fn start_shift(&self, shift: &Shift) -> Result<(), StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::StartShift {
            shift: Box::new(shift.clone()),
            ack,
        })?;
        recv(rx)
    }

    /// User-defined field declarations, for an export header.
    pub fn user_defs(&self) -> Result<Vec<UserDef>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::UserDefs { ack })?;
        recv(rx)
    }

    /// Keep the declarations from an imported header. Returns the names whose
    /// declaration differs from the one already stored.
    pub fn add_user_defs(&self, defs: &[UserDef]) -> Result<Vec<String>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::AddUserDefs {
            defs: defs.to_vec(),
            ack,
        })?;
        recv(rx)
    }

    pub fn sync_targets(&self) -> Result<Vec<(SyncTarget, i64)>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::SyncTargets { ack })?;
        recv(rx)
    }

    pub fn set_sync_target(
        &self,
        target: SyncTarget,
        since_ms: Option<i64>,
    ) -> Result<(), StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::SetSyncTarget {
            target,
            since_ms,
            ack,
        })?;
        recv(rx)
    }

    pub fn sync_jobs(&self) -> Result<Vec<SyncJob>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::SyncJobs { ack })?;
        recv(rx)
    }

    /// Save `save` and delete the jobs `remove` names, all or none.
    pub fn save_sync_jobs(&self, save: &[SyncJob], remove: &[i64]) -> Result<(), StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::SaveSyncJobs {
            save: save.to_vec(),
            remove: remove.to_vec(),
            ack,
        })?;
        recv(rx)
    }

    /// See [`LogbookStore::field_review`].
    pub fn field_review(&self, key: &[u8; 32]) -> Result<FieldReview, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::FieldReview { key: *key, ack })?;
        recv(rx)
    }

    /// See [`LogbookStore::exchange_field`].
    pub fn exchange_field(
        &self,
        key: &[u8; 32],
        since: (UtcDate, UtcTime),
        bundles: Vec<FieldBundle>,
    ) -> Result<FieldPass, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::ExchangeField {
            key: *key,
            since,
            bundles,
            ack,
        })?;
        recv(rx)
    }

    /// See [`LogbookStore::field_holding`].
    pub fn field_holding(
        &self,
        key: &[u8; 32],
        since: (UtcDate, UtcTime),
    ) -> Result<FieldHolding, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::FieldHolding {
            key: *key,
            since,
            ack,
        })?;
        recv(rx)
    }

    /// See [`LogbookStore::field_records`].
    pub fn field_records(
        &self,
        key: &[u8; 32],
        events: Vec<[u8; 16]>,
        limit: usize,
    ) -> Result<String, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::FieldRecords {
            key: *key,
            events,
            limit,
            ack,
        })?;
        recv(rx)
    }

    /// See [`LogbookStore::take_field`].
    pub fn take_field(&self, key: &[u8; 32], records: String) -> Result<FieldTaken, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::TakeField {
            key: *key,
            records,
            ack,
        })?;
        recv(rx)
    }

    /// See [`LogbookStore::resolve_field`].
    pub fn resolve_field(
        &self,
        key: &[u8; 32],
        event: &[u8; 16],
        version: &[u8; 32],
    ) -> Result<QsoId, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::ResolveField {
            key: *key,
            event: *event,
            version: *version,
            ack,
        })?;
        recv(rx)
    }

    /// See [`LogbookStore::keep_heard`].
    pub fn keep_heard(&self, heard: Vec<Heard>, now_ms: i64) -> Result<(), StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::KeepHeard { heard, now_ms, ack })?;
        recv(rx)
    }

    /// See [`LogbookStore::heard`].
    pub fn heard(&self, query: &str, limit: usize) -> Result<Vec<Heard>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::Heard {
            query: query.into(),
            limit,
            ack,
        })?;
        recv(rx)
    }

    /// See [`LogbookStore::heard_between`].
    pub fn heard_between(
        &self,
        from_ms: i64,
        to_ms: i64,
        limit: usize,
    ) -> Result<Vec<Heard>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::HeardBetween {
            from_ms,
            to_ms,
            limit,
            ack,
        })?;
        recv(rx)
    }

    /// See [`LogbookStore::keep_antenna`].
    pub fn keep_antenna(
        &self,
        stay: Option<AntennaStay>,
        signals: Vec<Signal>,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::KeepAntenna {
            stay,
            signals,
            now_ms,
            ack,
        })?;
        recv(rx)
    }

    /// See [`LogbookStore::antenna_stays`].
    pub fn antenna_stays(&self, since_ms: i64) -> Result<Vec<AntennaStay>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::AntennaStays { since_ms, ack })?;
        recv(rx)
    }

    /// See [`LogbookStore::signals`].
    pub fn signals(&self, since_ms: i64) -> Result<Vec<Signal>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::Signals { since_ms, ack })?;
        recv(rx)
    }

    /// See [`LogbookStore::forget_antennas`].
    pub fn forget_antennas(&self) -> Result<(), StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::ForgetAntennas { ack })?;
        recv(rx)
    }

    /// See [`LogbookStore::save_qtc`].
    pub fn save_qtc(&self, series: QtcSeries) -> Result<i64, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::SaveQtc { series, ack })?;
        recv(rx)
    }

    /// See [`LogbookStore::qtcs`].
    pub fn qtcs(&self, contest_id: String) -> Result<Vec<QtcSeries>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::Qtcs { contest_id, ack })?;
        recv(rx)
    }

    /// See [`LogbookStore::delete_qtc`].
    pub fn delete_qtc(&self, id: i64) -> Result<(), StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::DeleteQtc { id, ack })?;
        recv(rx)
    }

    /// See [`LogbookStore::keep_happened`].
    pub fn keep_happened(&self, happened: Vec<Happened>, now_ms: i64) -> Result<(), StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::KeepHappened {
            happened,
            now_ms,
            ack,
        })?;
        recv(rx)
    }

    /// See [`LogbookStore::happened`].
    pub fn happened(
        &self,
        query: &str,
        kind: &str,
        limit: usize,
    ) -> Result<Vec<Happened>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::Happened {
            query: query.into(),
            kind: kind.into(),
            limit,
            ack,
        })?;
        recv(rx)
    }

    /// See [`LogbookStore::find_source`].
    pub fn find_source(&self, key: &SourceKey) -> Result<Option<QsoId>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::FindSource {
            key: key.clone(),
            ack,
        })?;
        recv(rx)
    }

    /// See [`LogbookStore::forget_heard`].
    pub fn forget_heard(&self, query: &str, kind: &str) -> Result<usize, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::ForgetHeard {
            query: query.into(),
            kind: kind.into(),
            ack,
        })?;
        recv(rx)
    }

    pub fn shutdown(mut self) {
        let _ = self.tx.send(Job::Shutdown);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }

    fn send(&self, job: Job) -> Result<(), StoreError> {
        self.tx
            .send(job)
            .map_err(|_| StoreError::Storage("logbook thread stopped".into()))
    }
}

impl Drop for LogbookHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(Job::Shutdown);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

/// Move `store` onto a background thread. Callers only send commands.
pub fn spawn_logbook<S>(store: S) -> LogbookHandle
where
    S: LogbookStore + 'static,
{
    let (tx, rx) = mpsc::channel();
    let join = thread::spawn(move || worker(store, rx));
    LogbookHandle {
        tx,
        join: Some(join),
    }
}

fn worker<S: LogbookStore>(mut store: S, rx: Receiver<Job>) {
    while let Ok(job) = rx.recv() {
        match job {
            Job::Shutdown => break,
            Job::Insert { qso, ack } => {
                let _ = ack.send(store.insert_qso(&qso));
            }
            Job::InsertOnce { key, qso, ack } => {
                let _ = ack.send(store.insert_qso_once(&key, &qso));
            }
            Job::InsertAllOnce { qsos, ack } => {
                let _ = ack.send(store.insert_qsos_once(&qsos));
            }
            Job::Get { id, ack } => {
                let _ = ack.send(store.get_qso(id));
            }
            Job::Change { changes, ack } => {
                let _ = ack.send(store.change_qsos(&changes));
            }
            Job::Revisions { id, ack } => {
                let _ = ack.send(store.revisions(id));
            }
            Job::PlaceName { reference, ack } => {
                let _ = ack.send(store.place_name(&reference));
            }
            Job::Deleted { limit, ack } => {
                let _ = ack.send(store.deleted(limit));
            }
            Job::Search { query, limit, ack } => {
                let _ = ack.send(store.search(&query, limit));
            }
            Job::Contacts { ack } => {
                let _ = ack.send(store.contacts());
            }
            Job::DefaultProfile { ack } => {
                let _ = ack.send(store.default_profile());
            }
            Job::SaveProfile { profile, ack } => {
                let _ = ack.send(store.save_profile(&profile));
            }
            Job::Shifts { limit, ack } => {
                let _ = ack.send(store.shifts(limit));
            }
            Job::ShiftAt { at_ms, ack } => {
                let _ = ack.send(store.shift_at(at_ms));
            }
            Job::StartShift { shift, ack } => {
                let _ = ack.send(store.start_shift(&shift));
            }
            Job::UserDefs { ack } => {
                let _ = ack.send(store.user_defs());
            }
            Job::AddUserDefs { defs, ack } => {
                let _ = ack.send(store.add_user_defs(&defs));
            }
            Job::SyncTargets { ack } => {
                let _ = ack.send(store.sync_targets());
            }
            Job::SetSyncTarget {
                target,
                since_ms,
                ack,
            } => {
                let _ = ack.send(store.set_sync_target(target, since_ms));
            }
            Job::SyncJobs { ack } => {
                let _ = ack.send(store.sync_jobs());
            }
            Job::SaveSyncJobs { save, remove, ack } => {
                let _ = ack.send(store.save_sync_jobs(&save, &remove));
            }
            Job::KeepAntenna {
                stay,
                signals,
                now_ms,
                ack,
            } => {
                let _ = ack.send(store.keep_antenna(stay.as_ref(), &signals, now_ms));
            }
            Job::AntennaStays { since_ms, ack } => {
                let _ = ack.send(store.antenna_stays(since_ms));
            }
            Job::Signals { since_ms, ack } => {
                let _ = ack.send(store.signals(since_ms));
            }
            Job::ForgetAntennas { ack } => {
                let _ = ack.send(store.forget_antennas());
            }
            Job::SaveQtc { series, ack } => {
                let _ = ack.send(store.save_qtc(&series));
            }
            Job::Qtcs { contest_id, ack } => {
                let _ = ack.send(store.qtcs(&contest_id));
            }
            Job::DeleteQtc { id, ack } => {
                let _ = ack.send(store.delete_qtc(id));
            }
            Job::KeepHappened {
                happened,
                now_ms,
                ack,
            } => {
                let _ = ack.send(store.keep_happened(&happened, now_ms));
            }
            Job::Happened {
                query,
                kind,
                limit,
                ack,
            } => {
                let _ = ack.send(store.happened(&query, &kind, limit));
            }
            Job::KeepHeard { heard, now_ms, ack } => {
                let _ = ack.send(store.keep_heard(&heard, now_ms));
            }
            Job::Heard { query, limit, ack } => {
                let _ = ack.send(store.heard(&query, limit));
            }
            Job::HeardBetween {
                from_ms,
                to_ms,
                limit,
                ack,
            } => {
                let _ = ack.send(store.heard_between(from_ms, to_ms, limit));
            }
            Job::FindSource { key, ack } => {
                let _ = ack.send(store.find_source(&key));
            }
            Job::ForgetHeard { query, kind, ack } => {
                let _ = ack.send(store.forget_heard(&query, &kind));
            }
            Job::FieldReview { key, ack } => {
                let _ = ack.send(store.field_review(&key));
            }
            Job::ExchangeField {
                key,
                since,
                bundles,
                ack,
            } => {
                let _ = ack.send(store.exchange_field(&key, since, &bundles));
            }
            Job::FieldHolding { key, since, ack } => {
                let _ = ack.send(store.field_holding(&key, since));
            }
            Job::FieldRecords {
                key,
                events,
                limit,
                ack,
            } => {
                let _ = ack.send(store.field_records(&key, &events, limit));
            }
            Job::TakeField { key, records, ack } => {
                let _ = ack.send(store.take_field(&key, &records));
            }
            Job::ResolveField {
                key,
                event,
                version,
                ack,
            } => {
                let _ = ack.send(store.resolve_field(&key, &event, &version));
            }
        }
    }
}

fn recv<T>(rx: Receiver<Result<T, StoreError>>) -> Result<T, StoreError> {
    rx.recv()
        .map_err(|_| StoreError::Storage("logbook thread stopped".into()))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::band::Band;
    use crate::callsign::Callsign;
    use crate::grid::Grid;
    use crate::mode::Mode;
    use crate::time::{UtcDate, UtcTime};

    fn sample(comment: &str) -> Qso {
        let mut qso = Qso::new(
            Callsign::parse("N0CALL").unwrap(),
            UtcDate::parse_adif("20261217").unwrap(),
            UtcTime::parse_adif("194400").unwrap(),
        );
        qso.band = Some(Band::M20);
        qso.mode = Some(Mode::Cw);
        qso.freq_hz = Some(14_025_000);
        qso.grid = Some(Grid::parse("FN31").unwrap());
        qso.comment = Some(comment.into());
        qso
    }

    #[test]
    fn memory_search_and_profile() {
        let mut store = MemoryLogbook::new();
        let id = store.insert_qso(&sample("ridge trail")).unwrap();
        assert_eq!(store.get_qso(id).unwrap().unwrap().call.as_str(), "N0CALL");
        assert_eq!(store.search("ridge", 10).unwrap().len(), 1);
        assert!(store.search("absent", 10).unwrap().is_empty());
        let mut off = sample("ridge trail");
        off.band = Some(Band::M40);
        assert!(store.insert_qso(&off).is_err());

        let mut profile = StationProfile::new(Callsign::parse("K1AMXT").unwrap());
        profile.grid = Some(Grid::parse("FN31").unwrap());
        profile.is_default = true;
        let pid = store.save_profile(&profile).unwrap();
        assert_eq!(store.default_profile().unwrap().unwrap().id, Some(pid));
    }

    #[test]
    fn the_logbook_thread_answers_without_the_caller_touching_the_store() {
        let handle = spawn_logbook(MemoryLogbook::new());
        let id = handle.insert_qso(&sample("ridge trail")).unwrap();
        let found = handle.search("N0C", 5).unwrap();
        assert_eq!(found[0].id, Some(id));
        handle.shutdown();
    }

    #[test]
    fn the_memory_store_keeps_revisions_and_restores_with_the_same_id() {
        let handle = spawn_logbook(MemoryLogbook::new());
        let id = handle.insert_qso(&sample("first")).unwrap();
        let mut edited = sample("second");
        edited.id = Some(id);
        assert_eq!(
            handle
                .change_qso(&QsoChange::Update(id, Box::new(edited.clone())))
                .unwrap(),
            Changed::Revision(2)
        );
        assert_eq!(
            handle
                .change_qso(&QsoChange::Update(id, Box::new(edited)))
                .unwrap(),
            Changed::Unchanged
        );
        assert_eq!(
            handle.change_qso(&QsoChange::Delete(id)).unwrap(),
            Changed::Revision(3)
        );
        assert!(handle.contacts().unwrap().is_empty());
        assert_eq!(handle.deleted(5).unwrap().len(), 1);
        assert!(handle.change_qso(&QsoChange::Delete(id)).is_err());
        handle.change_qso(&QsoChange::Restore(id)).unwrap();
        assert_eq!(
            handle.get_qso(id).unwrap().unwrap().comment.as_deref(),
            Some("second")
        );
        assert_eq!(handle.revisions(id).unwrap().len(), 3);
    }
}
