//! Offline, create-only activation exchange. The caller keeps the key off the log.
use super::{insert, json, qso_from_row, sql, SqliteLogbook, QSO_COLUMNS};
use chacha20poly1305::{aead::Aead, KeyInit, XChaCha20Poly1305, XNonce};
use fathomlogger_core::{Qso, QsoId, StoreError};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub type EventId = [u8; 16];
pub type ActivationKey = [u8; 32];
pub const MAX_BYTES: usize = 32 * 1024 * 1024;
type Result<T> = std::result::Result<T, StoreError>;

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes)
        .map_err(|_| StoreError::Storage("random source unavailable".into()))?;
    Ok(bytes)
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Record {
    event: EventId,
    qso: Qso,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u8,
    records: Vec<Record>,
}

fn invalid(msg: &str) -> StoreError {
    StoreError::Invalid(msg.into())
}

fn decode(key: &ActivationKey, data: &[u8]) -> Result<Vec<Record>> {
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
    let snapshot: Snapshot = serde_json::from_slice(&plain).map_err(json)?;
    if snapshot.version != 1 {
        return Err(invalid("unsupported field bundle version"));
    }
    let mut prev = None;
    for record in &snapshot.records {
        if record.qso.id.is_some() || prev.is_some_and(|id| id >= record.event) {
            return Err(invalid("invalid or repeated event identity"));
        }
        prev = Some(record.event);
    }
    Ok(snapshot.records)
}

fn rows(conn: &Connection, key: &ActivationKey) -> Result<Vec<Record>> {
    let query = format!(
        "SELECT {QSO_COLUMNS}, event_id, revision FROM qsos
        JOIN qso_creations ON qsos.id=qso_id JOIN activation_contacts USING(event_id)
        WHERE activation=?1 ORDER BY event_id"
    );
    let mut stmt = conn.prepare(&query).map_err(sql)?;
    let mut cursor = stmt.query([&Sha256::digest(key)[..]]).map_err(sql)?;
    let mut records = Vec::new();
    while let Some(row) = cursor.next().map_err(sql)? {
        if row.get::<_, i64>("revision").map_err(sql)? != 1 {
            return Err(invalid("unsupported revision"));
        }
        let mut qso = qso_from_row(row).map_err(sql)?;
        qso.id = None;
        records.push(Record {
            event: row.get("event_id").map_err(sql)?,
            qso,
        });
    }
    Ok(records)
}

fn apply(conn: &Connection, key: &ActivationKey, record: &Record) -> Result<(QsoId, bool)> {
    let activation = Sha256::digest(key);
    let found = conn
        .query_row(
            "SELECT qso_id FROM qso_creations JOIN activation_contacts USING(event_id)
      WHERE event_id=?1 AND activation=?2 AND revision=1",
            params![record.event, &activation[..]],
            |r| r.get::<_, i64>(0),
        )
        .optional()
        .map_err(sql)?;
    let id = if let Some(id) = found {
        QsoId(id)
    } else {
        let id = insert(conn, &record.qso)?;
        conn.execute(
            "UPDATE qso_creations SET event_id=?1 WHERE qso_id=?2",
            params![record.event, id.0],
        )
        .map_err(sql)?;
        conn.execute(
            "INSERT INTO activation_contacts(event_id,activation) VALUES(?1,?2)",
            params![record.event, &activation[..]],
        )
        .map_err(sql)?;
        id
    };
    let mut saved = conn
        .query_row(
            &format!("SELECT {QSO_COLUMNS} FROM qsos WHERE id=?1"),
            [id.0],
            qso_from_row,
        )
        .map_err(sql)?;
    saved.id = None;
    if saved != record.qso {
        return Err(invalid(&format!(
            "conflicting contact {:02x?}, no changes committed",
            record.event
        )));
    }
    Ok((id, found.is_none()))
}

impl SqliteLogbook {
    /// Retain the event ID across retries, including a lost commit response.
    pub fn save_field(&mut self, key: &ActivationKey, event: EventId, qso: Qso) -> Result<QsoId> {
        if qso.id.is_some() {
            return Err(invalid("field entry must be a new QSO"));
        }
        let tx = self.conn.transaction().map_err(sql)?;
        let (id, _) = apply(&tx, key, &Record { event, qso })?;
        tx.commit().map_err(sql)?;
        Ok(id)
    }

    pub fn export_field(&self, key: &ActivationKey) -> Result<Vec<u8>> {
        let records = rows(&self.conn, key)?;
        if records.is_empty() {
            return Err(invalid("no contacts for this activation"));
        }
        let plain = serde_json::to_vec(&Snapshot {
            version: 1,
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
        let mut data = nonce.to_vec();
        data.extend(sealed);
        Ok(data)
    }

    /// Returns (added, already present). Divergence aborts the entire import.
    pub fn import_field(&mut self, key: &ActivationKey, data: &[u8]) -> Result<(usize, usize)> {
        let records = decode(key, data)?;
        let tx = self.conn.transaction().map_err(sql)?;
        let mut added = 0;
        for record in &records {
            added += usize::from(apply(&tx, key, record)?.1);
        }
        tx.commit().map_err(sql)?;
        Ok((added, records.len() - added))
    }

    /// Compare full persisted records in both directions, independent of row IDs.
    pub fn verify_field(&self, key: &ActivationKey, data: &[u8]) -> Result<()> {
        let remote = decode(key, data)?;
        let mut local: BTreeMap<_, _> = rows(&self.conn, key)?
            .into_iter()
            .map(|r| (r.event, r.qso))
            .collect();
        let (mut missing, mut different) = (0, 0);
        for r in remote {
            match local.remove(&r.event) {
                None => missing += 1,
                Some(q) if q != r.qso => different += 1,
                _ => {}
            }
        }
        if missing + different + local.len() != 0 {
            return Err(invalid(&format!(
                "missing locally: {missing}, local only: {}, conflicting: {different}",
                local.len()
            )));
        }
        Ok(())
    }
}
