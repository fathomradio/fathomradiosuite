use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use std::collections::HashMap;

use crate::adif_field::UserDef;
use crate::error::{DomainError, StoreError};
use crate::handoff::{reconcile, Reconcile, Saved, SourceKey};
use crate::qso::{Qso, QsoId};
use crate::search::search_tokens;
use crate::station::StationProfile;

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
    fn get_qso(&self, id: QsoId) -> Result<Option<Qso>, StoreError>;
    fn search(&self, query: &str, limit: usize) -> Result<Vec<Qso>, StoreError>;
    /// Every stored contact, oldest first, for export.
    fn contacts(&self) -> Result<Vec<Qso>, StoreError>;
    fn save_profile(&mut self, profile: &StationProfile) -> Result<i64, StoreError>;
    fn default_profile(&self) -> Result<Option<StationProfile>, StoreError>;
    /// User-defined field declarations from imported files, in the order first seen.
    fn user_defs(&self) -> Result<Vec<UserDef>, StoreError>;
    /// Keep each declaration whose name is new. A name already stored keeps its
    /// first declaration; the names whose offered declaration differs are returned.
    fn add_user_defs(&mut self, defs: &[UserDef]) -> Result<Vec<String>, StoreError>;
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
    profiles: Vec<StationProfile>,
    sources: HashMap<SourceKey, QsoId>,
    user_defs: Vec<UserDef>,
    next_qso: i64,
    next_profile: i64,
}

impl MemoryLogbook {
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
            let Some(stored) = self.get_qso(id)? else {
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

    fn search(&self, query: &str, limit: usize) -> Result<Vec<Qso>, StoreError> {
        let tokens = search_tokens(query);
        let mut hits: Vec<Qso> = if tokens.is_empty() {
            self.qsos.clone()
        } else {
            self.qsos
                .iter()
                .filter(|qso| {
                    let haystack = Self::haystack(qso);
                    tokens.iter().all(|token| haystack.contains(token))
                })
                .cloned()
                .collect()
        };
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

    fn user_defs(&self) -> Result<Vec<UserDef>, StoreError> {
        Ok(self.user_defs.clone())
    }

    fn add_user_defs(&mut self, defs: &[UserDef]) -> Result<Vec<String>, StoreError> {
        Ok(merge_user_defs(&mut self.user_defs, defs))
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
    Get {
        id: QsoId,
        ack: Sender<Result<Option<Qso>, StoreError>>,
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
    UserDefs {
        ack: Sender<Result<Vec<UserDef>, StoreError>>,
    },
    AddUserDefs {
        defs: Vec<UserDef>,
        ack: Sender<Result<Vec<String>, StoreError>>,
    },
    Shutdown,
}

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

    pub fn get_qso(&self, id: QsoId) -> Result<Option<Qso>, StoreError> {
        let (ack, rx) = mpsc::channel();
        self.send(Job::Get { id, ack })?;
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
            Job::Get { id, ack } => {
                let _ = ack.send(store.get_qso(id));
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
            Job::UserDefs { ack } => {
                let _ = ack.send(store.user_defs());
            }
            Job::AddUserDefs { defs, ack } => {
                let _ = ack.send(store.add_user_defs(&defs));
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
}
