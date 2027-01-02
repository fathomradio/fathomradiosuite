//! Offline activation exchange. The caller keeps the key off the log.
//!
//! A shared contact is a set of immutable versions. Each names the versions
//! it replaced, so an import is a set union: the order of bundles, repeats
//! and restored backups cannot change the result. A version nobody has
//! replaced is a leaf. One leaf is the current contact. Leaves that differ
//! are competing edits, kept for the operator. Clocks never pick a winner.
//!
//! Local edits need no extra write when they happen. The change is already
//! durable in `qsos`, and the next export, import or check records it as a
//! version.
use super::{change_in, insert, json, now_ms, qso_from_row, sql, SqliteLogbook, QSO_COLUMNS};
use chacha20poly1305::{aead::Aead, KeyInit, XChaCha20Poly1305, XNonce};
use fathomlogger_core::{
    FieldBundle, FieldHolding, FieldPass, FieldStanding, FieldTaken, Qso, QsoChange, QsoId,
    StoreError, UtcDate, UtcTime,
};
pub use fathomlogger_core::{FieldChoice, FieldConflict, FieldContact, FieldReview};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};

pub type EventId = [u8; 16];
pub type VersionId = [u8; 32];
pub type ActivationKey = [u8; 32];
pub const MAX_BYTES: usize = 32 * 1024 * 1024;
type Result<T> = std::result::Result<T, StoreError>;

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes)
        .map_err(|_| StoreError::Storage("random source unavailable".into()))?;
    Ok(bytes)
}

/// What an import did, counted in contacts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FieldImport {
    pub added: usize,
    /// Contacts here that took a newer edit, deletion or restore.
    pub updated: usize,
    pub unchanged: usize,
    /// Contacts in the bundle with competing edits waiting for a choice.
    pub conflicts: usize,
}

/// How this log compares with a bundle, counted in contacts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FieldCheck {
    pub missing: usize,
    pub local_only: usize,
    /// Both have the contact, but one side lacks some of its versions.
    pub different: usize,
    /// Contacts here with competing edits waiting for a choice.
    pub conflicts: usize,
}

impl FieldCheck {
    /// Both sides hold exactly the same versions, conflicts included.
    pub fn same(&self) -> bool {
        self.missing + self.local_only + self.different == 0
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Version {
    /// Sorted and distinct. Empty for the contact as first saved.
    parents: Vec<VersionId>,
    deleted: bool,
    /// The contact as JSON text, so the ID does not depend on how a later
    /// release would write it.
    qso: String,
}

impl Version {
    fn new(parents: BTreeSet<VersionId>, deleted: bool, qso: &Qso) -> Result<Self> {
        let mut qso = qso.clone();
        qso.id = None;
        Ok(Self {
            parents: parents.into_iter().collect(),
            deleted,
            qso: serde_json::to_string(&qso).map_err(json)?,
        })
    }

    fn id(&self, event: &EventId) -> VersionId {
        let mut hash = Sha256::new();
        hash.update(b"fathomlogger field version 1");
        hash.update(event);
        hash.update((self.parents.len() as u64).to_be_bytes());
        for parent in &self.parents {
            hash.update(parent);
        }
        hash.update([u8::from(self.deleted)]);
        hash.update(self.qso.as_bytes());
        hash.finalize().into()
    }

    fn contact(&self) -> Result<Qso> {
        let qso: Qso = serde_json::from_str(&self.qso).map_err(json)?;
        if qso.id.is_some() {
            return Err(invalid("a shared contact carries a local row ID"));
        }
        qso.validate()
            .map_err(|err| StoreError::Invalid(err.to_string()))?;
        Ok(qso)
    }
}

type Versions = BTreeMap<VersionId, Version>;

/// Versions nothing has replaced.
fn leaves(versions: &Versions) -> BTreeSet<VersionId> {
    let mut leaves: BTreeSet<_> = versions.keys().copied().collect();
    for parent in versions.values().flat_map(|v| &v.parents) {
        leaves.remove(parent);
    }
    leaves
}

fn is_ancestor(versions: &Versions, old: &VersionId, new: &VersionId) -> bool {
    let (mut todo, mut seen) = (vec![*new], BTreeSet::new());
    while let Some(id) = todo.pop() {
        if id == *old {
            return true;
        }
        if seen.insert(id) {
            todo.extend(versions.get(&id).into_iter().flat_map(|v| &v.parents));
        }
    }
    false
}

/// Two deletions agree whatever the contact held before.
fn same_state(a: &Version, b: &Version) -> Result<bool> {
    Ok(a.deleted == b.deleted && (a.deleted || a.qso == b.qso || a.contact()? == b.contact()?))
}

/// One leaf for each distinct state. More than one is a conflict.
fn choices(versions: &Versions, head: &VersionId) -> Result<Vec<VersionId>> {
    let leaves = leaves(versions);
    let mut out: Vec<VersionId> = Vec::new();
    // The shown version stands for its state, ahead of equal leaves.
    for id in leaves.get(head).into_iter().chain(&leaves) {
        let mut known = false;
        for other in &out {
            known |= same_state(&versions[id], &versions[other])?;
        }
        if !known {
            out.push(*id);
        }
    }
    Ok(out)
}

/// An answer of [`SqliteLogbook::field_holding`] and what it was for.
pub(crate) struct Kept {
    asked: (ActivationKey, (UtcDate, UtcTime)),
    stamp: (u64, i64),
    holding: FieldHolding,
}

struct Shared {
    id: QsoId,
    versions: Versions,
    head: VersionId,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    event: EventId,
    versions: Vec<Version>,
}

impl Record {
    fn checked(self) -> Result<Versions> {
        let mut versions = Versions::new();
        for version in self.versions {
            if !version.parents.windows(2).all(|w| w[0] < w[1]) {
                return Err(invalid("invalid contact history"));
            }
            version.contact()?;
            versions.insert(version.id(&self.event), version);
        }
        // Hashes rule out loops. A gap would hide what an edit replaced.
        let complete = versions
            .values()
            .flat_map(|v| &v.parents)
            .all(|parent| versions.contains_key(parent));
        if versions.is_empty() || !complete {
            return Err(invalid("incomplete contact history"));
        }
        Ok(versions)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u8,
    records: Vec<Record>,
}

/// Format 1 carried each contact as first saved.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FirstRecord {
    event: EventId,
    qso: Qso,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FirstSnapshot {
    #[allow(dead_code)]
    version: u8,
    records: Vec<FirstRecord>,
}

fn invalid(msg: &str) -> StoreError {
    StoreError::Invalid(msg.into())
}

fn decode(key: &ActivationKey, data: &[u8]) -> Result<BTreeMap<EventId, Versions>> {
    if data.len() > MAX_BYTES || data.len() < 40 {
        return Err(invalid("invalid bundle length"));
    }
    let (nonce, body) = data.split_at(24);
    let nonce: [u8; 24] = nonce
        .try_into()
        .map_err(|_| invalid("invalid bundle length"))?;
    let plain = XChaCha20Poly1305::new(key.into())
        .decrypt(&XNonce::from(nonce), body)
        .map_err(|_| invalid("wrong activation key or damaged bundle"))?;
    parse(&plain)
}

fn parse(plain: &[u8]) -> Result<BTreeMap<EventId, Versions>> {
    #[derive(Deserialize)]
    struct Format {
        version: u8,
    }
    let format: Format = serde_json::from_slice(plain).map_err(json)?;
    let records = match format.version {
        1 => serde_json::from_slice::<FirstSnapshot>(plain)
            .map_err(json)?
            .records
            .into_iter()
            .map(|r| {
                if r.qso.id.is_some() {
                    return Err(invalid("invalid or repeated event identity"));
                }
                Ok(Record {
                    event: r.event,
                    versions: vec![Version::new(BTreeSet::new(), false, &r.qso)?],
                })
            })
            .collect::<Result<Vec<_>>>()?,
        2 => {
            serde_json::from_slice::<Snapshot>(plain)
                .map_err(json)?
                .records
        }
        _ => return Err(invalid("unsupported field bundle version")),
    };
    let mut out = BTreeMap::new();
    for record in records {
        let event = record.event;
        if out.insert(event, record.checked()?).is_some() {
            return Err(invalid("invalid or repeated event identity"));
        }
    }
    Ok(out)
}

fn add_version(conn: &Connection, event: &EventId, id: &VersionId, v: &Version) -> Result<()> {
    conn.execute(
        "INSERT INTO field_versions(id, event_id, parents, deleted, qso_json)
         VALUES(?1, ?2, ?3, ?4, ?5)",
        params![id, event, v.parents.concat(), v.deleted, v.qso],
    )
    .map_err(sql)?;
    Ok(())
}

fn set_head(conn: &Connection, event: &EventId, id: &VersionId) -> Result<()> {
    conn.execute(
        "INSERT INTO field_heads(event_id, version) VALUES(?1, ?2)
         ON CONFLICT(event_id) DO UPDATE SET version = excluded.version",
        params![event, id],
    )
    .map_err(sql)?;
    Ok(())
}

/// The stored contact and whether it is deleted.
fn stored(conn: &Connection, id: QsoId) -> Result<(Qso, bool)> {
    let (mut qso, deleted) = conn
        .query_row(
            &format!(
                "SELECT {QSO_COLUMNS}, deleted_at_ms IS NOT NULL AS gone FROM qsos WHERE id = ?1"
            ),
            [id.0],
            |row| Ok((qso_from_row(row)?, row.get::<_, bool>("gone")?)),
        )
        .map_err(sql)?;
    qso.id = None;
    Ok((qso, deleted))
}

/// Add a version and record it as the shown one.
fn commit(
    conn: &Connection,
    event: &EventId,
    shared: &mut Shared,
    parents: BTreeSet<VersionId>,
    deleted: bool,
    qso: &Qso,
) -> Result<()> {
    let version = Version::new(parents, deleted, qso)?;
    let id = version.id(event);
    if let Entry::Vacant(slot) = shared.versions.entry(id) {
        add_version(conn, event, &id, &version)?;
        slot.insert(version);
    }
    set_head(conn, event, &id)?;
    shared.head = id;
    Ok(())
}

/// The versions of one shared contact, with local edits recorded.
fn load(conn: &Connection, event: &EventId, id: QsoId) -> Result<Shared> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT id, parents, deleted, qso_json FROM field_versions WHERE event_id = ?1",
        )
        .map_err(sql)?;
    let versions = stmt
        .query_map([event], |row| {
            let parents: Vec<u8> = row.get(1)?;
            Ok((
                row.get(0)?,
                Version {
                    parents: parents
                        .chunks_exact(32)
                        .map(|c| c.try_into().expect("32 bytes"))
                        .collect(),
                    deleted: row.get(2)?,
                    qso: row.get(3)?,
                },
            ))
        })
        .map_err(sql)?
        .collect::<rusqlite::Result<Versions>>()
        .map_err(sql)?;
    let head = conn
        .query_row(
            "SELECT version FROM field_heads WHERE event_id = ?1",
            [event],
            |r| r.get::<_, VersionId>(0),
        )
        .optional()
        .map_err(sql)?;
    let (qso, deleted) = stored(conn, id)?;
    let mut shared = Shared {
        id,
        versions,
        head: head.unwrap_or_default(),
    };
    if head.is_none() {
        // First use: start from the contact as first saved, which is what
        // other computers received.
        let first: Option<String> = conn
            .query_row(
                "SELECT before_json FROM qso_revisions WHERE qso_id = ?1 ORDER BY revision LIMIT 1",
                [id.0],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql)?;
        let first = match first {
            Some(text) => serde_json::from_str(&text).map_err(json)?,
            None => qso.clone(),
        };
        commit(conn, event, &mut shared, BTreeSet::new(), false, &first)?;
    }
    let now = Version::new(BTreeSet::new(), deleted, &qso)?;
    if !same_state(&shared.versions[&shared.head], &now)? {
        // The shown version and any leaf that already says the same.
        let mut parents = BTreeSet::new();
        for leaf in leaves(&shared.versions) {
            if same_state(&shared.versions[&leaf], &shared.versions[&shared.head])? {
                parents.insert(leaf);
            }
        }
        commit(conn, event, &mut shared, parents, deleted, &qso)?;
    }
    Ok(shared)
}

fn load_all(conn: &Connection, key: &ActivationKey) -> Result<BTreeMap<EventId, Shared>> {
    let mut stmt = conn
        .prepare(
            "SELECT event_id, qso_id FROM activation_contacts JOIN qso_creations USING(event_id)
             WHERE activation = ?1 ORDER BY event_id",
        )
        .map_err(sql)?;
    let found = stmt
        .query_map([&Sha256::digest(key)[..]], |r| {
            Ok((r.get::<_, EventId>(0)?, QsoId(r.get(1)?)))
        })
        .map_err(sql)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(sql)?;
    found
        .into_iter()
        .map(|(event, id)| Ok((event, load(conn, &event, id)?)))
        .collect()
}

/// Make the stored contact match a version, as ordinary recorded changes.
fn show(conn: &Connection, id: QsoId, version: &Version) -> Result<bool> {
    let now = now_ms();
    let (qso, deleted) = stored(conn, id)?;
    let current = Version::new(BTreeSet::new(), deleted, &qso)?;
    if same_state(&current, version)? {
        return Ok(false);
    }
    if version.deleted {
        change_in(conn, &QsoChange::Delete(id), now)?;
        return Ok(true);
    }
    if deleted {
        change_in(conn, &QsoChange::Restore(id), now)?;
    }
    change_in(
        conn,
        &QsoChange::Update(id, Box::new(version.contact()?)),
        now,
    )?;
    Ok(true)
}

/// Store a contact that is new to this log and put it in the activation.
fn create(conn: &Connection, key: &ActivationKey, event: &EventId, qso: &Qso) -> Result<QsoId> {
    let elsewhere: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM qso_creations WHERE event_id = ?1",
            [event],
            |r| r.get(0),
        )
        .optional()
        .map_err(sql)?;
    if elsewhere.is_some() {
        return Err(invalid(
            "this event ID belongs to a contact outside the activation",
        ));
    }
    let id = insert(conn, qso)?;
    conn.execute(
        "UPDATE qso_creations SET event_id=?1 WHERE qso_id=?2",
        params![event, id.0],
    )
    .map_err(sql)?;
    conn.execute(
        "INSERT INTO activation_contacts(event_id,activation) VALUES(?1,?2)",
        params![event, &Sha256::digest(key)[..]],
    )
    .map_err(sql)?;
    Ok(id)
}

/// The stored row of a contact in this activation.
fn find(conn: &Connection, key: &ActivationKey, event: &EventId) -> Result<Option<QsoId>> {
    conn.prepare_cached(
        "SELECT qso_id FROM activation_contacts JOIN qso_creations USING(event_id)
         WHERE event_id = ?1 AND activation = ?2",
    )
    .map_err(sql)?
    .query_row(params![event, &Sha256::digest(key)[..]], |r| r.get(0))
    .optional()
    .map_err(sql)
    .map(|id| id.map(QsoId))
}

/// Equal for two logs that hold the same versions of a contact.
fn digest(versions: &Versions) -> [u8; 32] {
    let mut hash = Sha256::new();
    for id in versions.keys() {
        hash.update(id);
    }
    hash.finalize().into()
}

/// Take in every version of one contact.
fn import_one(
    conn: &Connection,
    key: &ActivationKey,
    event: EventId,
    versions: Versions,
    done: &mut FieldImport,
) -> Result<Shared> {
    let shared = match find(conn, key, &event)? {
        Some(id) => {
            let mut here = load(conn, &event, id)?;
            for (id, version) in versions {
                if let Entry::Vacant(slot) = here.versions.entry(id) {
                    add_version(conn, &event, &id, &version)?;
                    slot.insert(version);
                }
            }
            let tips = leaves(&here.versions);
            let mut changed = false;
            if !tips.contains(&here.head) {
                // Someone built on what this log shows. If two did,
                // show the lower ID until the operator chooses.
                let next = tips
                    .into_iter()
                    .find(|tip| is_ancestor(&here.versions, &here.head, tip))
                    .ok_or_else(|| invalid("invalid contact history"))?;
                set_head(conn, &event, &next)?;
                here.head = next;
                changed = show(conn, here.id, &here.versions[&next])?;
            }
            if changed {
                done.updated += 1;
            } else {
                done.unchanged += 1;
            }
            here
        }
        None => {
            let head = *leaves(&versions)
                .first()
                .ok_or_else(|| invalid("invalid contact history"))?;
            let id = create(conn, key, &event, &versions[&head].contact()?)?;
            for (version_id, version) in &versions {
                add_version(conn, &event, version_id, version)?;
            }
            set_head(conn, &event, &head)?;
            show(conn, id, &versions[&head])?;
            done.added += 1;
            Shared { id, versions, head }
        }
    };
    Ok(shared)
}

fn compare(
    local: &BTreeMap<EventId, Shared>,
    remote: &BTreeMap<EventId, Versions>,
) -> Result<FieldCheck> {
    let mut check = FieldCheck::default();
    for (event, versions) in remote {
        match local.get(event) {
            None => check.missing += 1,
            Some(here) if !here.versions.keys().eq(versions.keys()) => check.different += 1,
            Some(_) => {}
        }
    }
    for (event, here) in local {
        check.local_only += usize::from(!remote.contains_key(event));
        check.conflicts += usize::from(choices(&here.versions, &here.head)?.len() > 1);
    }
    Ok(check)
}

impl SqliteLogbook {
    /// Retain the event ID across retries, including a lost commit response.
    /// A retry finds the contact even after it was edited.
    pub fn save_field(&mut self, key: &ActivationKey, event: EventId, qso: Qso) -> Result<QsoId> {
        if qso.id.is_some() {
            return Err(invalid("field entry must be a new QSO"));
        }
        let tx = self.conn.transaction().map_err(sql)?;
        let found = tx
            .query_row(
                "SELECT qso_id FROM qso_creations JOIN activation_contacts USING(event_id)
                 WHERE event_id=?1 AND activation=?2",
                params![event, &Sha256::digest(key)[..]],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql)?
            .map(QsoId);
        let id = match found {
            Some(id) => {
                let shared = load(&tx, &event, id)?;
                let offered = Version::new(BTreeSet::new(), false, &qso)?;
                let mut known = false;
                for first in shared.versions.values().filter(|v| v.parents.is_empty()) {
                    known |= same_state(first, &offered)?;
                }
                if !known {
                    return Err(invalid(&format!(
                        "conflicting contact {event:02x?}, no changes committed"
                    )));
                }
                id
            }
            None => {
                let id = create(&tx, key, &event, &qso)?;
                load(&tx, &event, id)?;
                id
            }
        };
        tx.commit().map_err(sql)?;
        Ok(id)
    }

    pub fn export_field(&mut self, key: &ActivationKey) -> Result<Vec<u8>> {
        let tx = self.conn.transaction().map_err(sql)?;
        let records: Vec<_> = load_all(&tx, key)?
            .into_iter()
            .map(|(event, shared)| Record {
                event,
                versions: shared.versions.into_values().collect(),
            })
            .collect();
        if records.is_empty() {
            return Err(invalid("no contacts for this activation"));
        }
        let plain = serde_json::to_vec(&Snapshot {
            version: 2,
            records,
        })
        .map_err(json)?;
        if plain.len() > MAX_BYTES - 40 {
            return Err(invalid("activation exceeds bundle limit"));
        }
        let nonce = random::<24>()?;
        let sealed = XChaCha20Poly1305::new(key.into())
            .encrypt(&XNonce::from(nonce), plain.as_slice())
            .map_err(|_| invalid("encryption failed"))?;
        // Another computer may keep what leaves here, so record it first.
        tx.commit().map_err(sql)?;
        let mut data = nonce.to_vec();
        data.extend(sealed);
        Ok(data)
    }

    /// Take every version in a bundle. A newer version of a contact is shown
    /// at once. Competing edits leave the shown contact alone and wait in
    /// [`field_conflicts`](Self::field_conflicts). A bad bundle changes
    /// nothing.
    pub fn import_field(&mut self, key: &ActivationKey, data: &[u8]) -> Result<FieldImport> {
        self.import_versions(key, decode(key, data)?)
    }

    fn import_versions(
        &mut self,
        key: &ActivationKey,
        remote: BTreeMap<EventId, Versions>,
    ) -> Result<FieldImport> {
        let tx = self.conn.transaction().map_err(sql)?;
        let mut done = FieldImport::default();
        for (event, versions) in remote {
            let shared = import_one(&tx, key, event, versions, &mut done)?;
            done.conflicts += usize::from(choices(&shared.versions, &shared.head)?.len() > 1);
        }
        tx.commit().map_err(sql)?;
        Ok(done)
    }

    /// What is stored of the activation, after contacts made at `since` or
    /// later join it. Quick while nothing was written since the last call.
    pub fn field_holding(
        &mut self,
        key: &ActivationKey,
        since: (UtcDate, UtcTime),
    ) -> Result<FieldHolding> {
        let asked = (*key, since);
        let stamp = self.stamp()?;
        if let Some(kept) = &self.holding {
            if kept.asked == asked && kept.stamp == stamp {
                return Ok(kept.holding.clone());
            }
        }
        self.join_field(key, since)?;
        let mut holding = FieldHolding::default();
        for (event, shared) in self.load_field(key)? {
            holding.conflicts += usize::from(choices(&shared.versions, &shared.head)?.len() > 1);
            holding.contacts.insert(event, digest(&shared.versions));
        }
        self.holding = Some(Kept {
            asked,
            stamp: self.stamp()?,
            holding: holding.clone(),
        });
        Ok(holding)
    }

    /// Changes with every write, by this connection or another program.
    fn stamp(&self) -> Result<(u64, i64)> {
        let others = self
            .conn
            .pragma_query_value(None, "data_version", |r| r.get(0))
            .map_err(sql)?;
        Ok((self.conn.total_changes(), others))
    }

    /// The named contacts with their whole history, for
    /// [`take_field`](Self::take_field) of another log. Stops after about
    /// `limit` bytes, but not before the first. Unknown ones are left out.
    pub fn field_records(
        &mut self,
        key: &ActivationKey,
        events: &[EventId],
        limit: usize,
    ) -> Result<String> {
        let tx = self.conn.transaction().map_err(sql)?;
        let (mut records, mut size) = (Vec::new(), 0);
        for event in events {
            if size >= limit {
                break;
            }
            let Some(id) = find(&tx, key, event)? else {
                continue;
            };
            let versions = load(&tx, event, id)?.versions.into_values().collect();
            let record = Record {
                event: *event,
                versions,
            };
            size += record.versions.iter().map(|v| v.qso.len()).sum::<usize>();
            records.push(record);
        }
        let text = serde_json::to_string(&Snapshot {
            version: 2,
            records,
        })
        .map_err(json)?;
        // Another computer may keep what leaves here, so record it first.
        tx.commit().map_err(sql)?;
        Ok(text)
    }

    /// Take in contacts from another log. One that cannot be taken is named
    /// and the others still count. The receipts are read back from what is
    /// stored, and returned only once it is committed.
    pub fn take_field(&mut self, key: &ActivationKey, records: &str) -> Result<FieldTaken> {
        let sent: Snapshot = serde_json::from_str(records).map_err(json)?;
        if sent.version != 2 {
            return Err(invalid("unsupported field bundle version"));
        }
        let mut tx = self.conn.transaction().map_err(sql)?;
        let mut taken = FieldTaken::default();
        let mut done = FieldImport::default();
        for record in sent.records {
            let event = record.event;
            let part = tx.savepoint().map_err(sql)?;
            let one = record.checked().and_then(|versions| {
                import_one(&part, key, event, versions, &mut done)?;
                let id = find(&part, key, &event)?.ok_or_else(|| invalid("not stored"))?;
                Ok(digest(&load(&part, &event, id)?.versions))
            });
            match one {
                Ok(held) => {
                    part.commit().map_err(sql)?;
                    taken.held.push((event, held));
                }
                // Dropping the savepoint undoes this contact alone.
                Err(StoreError::Invalid(why)) => taken.refused.push((event, why)),
                Err(e) => return Err(e),
            }
        }
        tx.commit().map_err(sql)?;
        (taken.added, taken.updated) = (done.added, done.updated);
        Ok(taken)
    }

    /// Put this log's own contacts made at `since` or later into the
    /// activation. One that belongs to another activation stays there.
    pub fn join_field(&mut self, key: &ActivationKey, since: (UtcDate, UtcTime)) -> Result<usize> {
        self.conn
            .execute(
                "INSERT INTO activation_contacts(event_id, activation)
                 SELECT c.event_id, ?1 FROM qso_creations c JOIN qsos q ON q.id = c.qso_id
                 WHERE q.deleted_at_ms IS NULL AND (q.qso_date, q.time_on) >= (?2, ?3)
                 AND NOT EXISTS (
                     SELECT 1 FROM activation_contacts a WHERE a.event_id = c.event_id)",
                params![
                    &Sha256::digest(key)[..],
                    since.0.to_adif(),
                    since.1.to_adif()
                ],
            )
            .map_err(sql)
    }

    /// One pass with every bundle of an activation. A bundle that cannot be
    /// taken in is reported and the others still count.
    pub fn exchange_field(
        &mut self,
        key: &ActivationKey,
        since: (UtcDate, UtcTime),
        bundles: &[FieldBundle],
    ) -> Result<FieldPass> {
        let mut pass = FieldPass {
            joined: self.join_field(key, since)?,
            ..FieldPass::default()
        };
        let mut local = self.load_field(key)?;
        let mut opened = Vec::with_capacity(bundles.len());
        for bundle in bundles {
            let taken = decode(key, &bundle.data).and_then(|remote| {
                let check = compare(&local, &remote)?;
                // Mostly nothing has changed since the pass before.
                if check.missing + check.different > 0 {
                    let done = self.import_versions(key, remote.clone())?;
                    pass.added += done.added;
                    pass.updated += done.updated;
                    local = self.load_field(key)?;
                }
                Ok(remote)
            });
            opened.push(taken);
        }
        let mut elsewhere = BTreeSet::new();
        let mut published = false;
        for (bundle, taken) in bundles.iter().zip(opened) {
            pass.standing.push(match taken {
                Err(e) => FieldStanding::Refused(e.to_string()),
                Ok(remote) => {
                    let check = compare(&local, &remote)?;
                    published |= bundle.own && check.same();
                    let has = |event: &&EventId| {
                        let versions = remote.get(*event);
                        versions.is_some_and(|v| v.contains_key(&local[*event].head))
                    };
                    if bundle.other_computer {
                        elsewhere.extend(local.keys().filter(has).copied());
                    }
                    FieldStanding::Behind(check.local_only + check.different)
                }
            });
        }
        pass.shared = local.len();
        pass.only_here = local.len() - elsewhere.len();
        for shared in local.values() {
            pass.conflicts += usize::from(choices(&shared.versions, &shared.head)?.len() > 1);
        }
        if !published && !local.is_empty() {
            pass.publish = Some(self.export_field(key)?);
        }
        Ok(pass)
    }

    fn load_field(&mut self, key: &ActivationKey) -> Result<BTreeMap<EventId, Shared>> {
        let tx = self.conn.transaction().map_err(sql)?;
        let all = load_all(&tx, key)?;
        // Local edits became versions while loading.
        tx.commit().map_err(sql)?;
        Ok(all)
    }

    /// Compare the stored contacts and their whole history with a bundle, in
    /// both directions. Independent of row IDs, counts and clocks.
    pub fn check_field(&mut self, key: &ActivationKey, data: &[u8]) -> Result<FieldCheck> {
        let remote = decode(key, data)?;
        let tx = self.conn.transaction().map_err(sql)?;
        let check = compare(&load_all(&tx, key)?, &remote)?;
        tx.commit().map_err(sql)?;
        Ok(check)
    }

    /// Succeeds only when both sides match and no conflict is waiting.
    pub fn verify_field(&mut self, key: &ActivationKey, data: &[u8]) -> Result<()> {
        let c = self.check_field(key, data)?;
        if c.same() && c.conflicts == 0 {
            return Ok(());
        }
        Err(invalid(&format!(
            "missing locally: {}, local only: {}, different: {}, conflicts to resolve: {}",
            c.missing, c.local_only, c.different, c.conflicts
        )))
    }

    /// Contacts with competing edits, every side included.
    pub fn field_conflicts(&mut self, key: &ActivationKey) -> Result<Vec<FieldConflict>> {
        Ok(self.field_review(key)?.conflicts)
    }

    /// The conflicts, and how many contacts the key covers here.
    pub fn field_review(&mut self, key: &ActivationKey) -> Result<FieldReview> {
        let tx = self.conn.transaction().map_err(sql)?;
        let all = load_all(&tx, key)?;
        let mut contacts = Vec::with_capacity(all.len());
        let mut out = Vec::new();
        for (event, shared) in all {
            let head = &shared.versions[&shared.head];
            contacts.push(FieldContact {
                event,
                version: shared.head,
                deleted: head.deleted,
                qso: head.contact()?,
            });
            let ids = choices(&shared.versions, &shared.head)?;
            if ids.len() < 2 {
                continue;
            }
            out.push(FieldConflict {
                event,
                id: shared.id,
                choices: ids
                    .into_iter()
                    .map(|id| {
                        let version = &shared.versions[&id];
                        Ok(FieldChoice {
                            version: id,
                            shown: id == shared.head,
                            deleted: version.deleted,
                            qso: version.contact()?,
                        })
                    })
                    .collect::<Result<_>>()?,
            });
        }
        tx.commit().map_err(sql)?;
        Ok(FieldReview {
            shared: contacts.len(),
            contacts,
            conflicts: out,
        })
    }

    /// Settle a conflict with one of its choices. The result replaces every
    /// side, so other computers take it on their next import. The versions
    /// not chosen stay in the history.
    pub fn resolve_field(
        &mut self,
        key: &ActivationKey,
        event: &EventId,
        version: &VersionId,
    ) -> Result<QsoId> {
        let tx = self.conn.transaction().map_err(sql)?;
        let mut shared = load_all(&tx, key)?
            .remove(event)
            .ok_or_else(|| invalid("no such contact in this activation"))?;
        let open = choices(&shared.versions, &shared.head)?;
        if open.len() < 2 || !open.contains(version) {
            return Err(invalid("not an open choice for this contact"));
        }
        let chosen = shared.versions[version].clone();
        let parents = leaves(&shared.versions);
        let qso = chosen.contact()?;
        show(&tx, shared.id, &chosen)?;
        commit(&tx, event, &mut shared, parents, chosen.deleted, &qso)?;
        tx.commit().map_err(sql)?;
        Ok(shared.id)
    }
}

#[cfg(test)]
mod tests;
