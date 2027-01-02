//! SQLite logbook. One connection lives on the logbook thread from
//! [`fathomlogger_core::spawn_logbook`]. The file is WAL mode so a reader can
//! be added later without blocking a write, and FTS5 indexes callsign, comment,
//! park references, and grid.

#![forbid(unsafe_code)]

use std::path::Path;
use std::time::{Duration, Instant};

use fathomlogger_core::{
    reconcile, refused, AdifField, AntennaStay, Band, Callsign, ChangeKind, Changed, DomainError,
    FieldBundle, FieldHolding, FieldPass, FieldReview, FieldTaken, Grid, Happened, Heard,
    HistoryQuery, LogbookStore, Mode, ParkRef, Qso, QsoChange, QsoId, QsoRevision, QtcSeries,
    Reconcile, Saved, Shift, Signal, SourceKey, StationProfile, StoreError, SummitRef, UserDef,
    UtcDate, UtcTime,
};
use fathomlogger_sync::{ConflictNote, SyncJob, SyncState, SyncSubject, SyncTarget};
use rusqlite::{
    params, Connection, ErrorCode, OptionalExtension, Row, Statement, TransactionBehavior,
};

mod antenna;
pub mod field;
mod heard;
mod qtc;

/// How long another program that writes is waited for.
const BUSY: Duration = Duration::from_secs(5);

const MIGRATIONS: &[&str] = &[
    include_str!("../sql/001_init.sql"),
    include_str!("../sql/002_qso_creations.sql"),
    include_str!("../sql/003_activation.sql"),
    include_str!("../sql/004_qso_sources.sql"),
    include_str!("../sql/005_qso_reviews.sql"),
    include_str!("../sql/006_user_defs.sql"),
    include_str!("../sql/007_qso_revisions.sql"),
    include_str!("../sql/008_sync_targets.sql"),
    include_str!("../sql/009_field_versions.sql"),
    include_str!("../sql/010_heard.sql"),
    include_str!("../sql/011_happened.sql"),
    include_str!("../sql/012_shifts.sql"),
    include_str!("../sql/013_antennas.sql"),
    include_str!("../sql/014_qtcs.sql"),
    include_str!("../sql/015_no_pota_queue.sql"),
];

const QSO_COLUMNS: &str = "\
id, callsign, station_callsign, operator, qso_date, time_on, time_off, band, mode, submode, \
freq_hz, rst_sent, rst_rcvd, grid, dxcc, state, cqz, ituz, iota, sig, sig_info, my_sig, \
my_sig_info, comment, name, contest_id, stx, srx, tx_pwr, adif_json";

/// To recognize a file later.
#[must_use]
pub fn sha256(data: &[u8]) -> [u8; 32] {
    use sha2::Digest as _;
    sha2::Sha256::digest(data).into()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogPlace {
    pub reference: String,
    pub name: String,
    pub detail: String,
}

/// A contact offered under a stored source key with different content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldContact {
    pub id: i64,
    pub key: SourceKey,
    /// The contact already in the log, which was kept.
    pub stored: QsoId,
    /// What was offered instead.
    pub offered: Qso,
}

/// Where the logbook lives unless the operator names a file:
/// `FATHOMLOGGER_DB`, else `logbook.sqlite` in the platform config folder
/// (`%APPDATA%\FathomLogger` on Windows, `~/Library/Application
/// Support/FathomLogger` on macOS, `$XDG_CONFIG_HOME/fathomlogger` or
/// `~/.config/fathomlogger` elsewhere). `None` when no folder can be found.
pub fn default_logbook_path() -> Option<std::path::PathBuf> {
    use std::path::PathBuf;
    let env = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    if let Some(path) = env("FATHOMLOGGER_DB") {
        return Some(PathBuf::from(path));
    }
    let dir = if cfg!(windows) {
        env("APPDATA").map(|d| PathBuf::from(d).join("FathomLogger"))
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| PathBuf::from(h).join("Library/Application Support/FathomLogger"))
    } else {
        env("XDG_CONFIG_HOME")
            .map(|d| PathBuf::from(d).join("fathomlogger"))
            .or_else(|| env("HOME").map(|h| PathBuf::from(h).join(".config/fathomlogger")))
    };
    dir.map(|d| d.join("logbook.sqlite"))
}

pub struct SqliteLogbook {
    conn: Connection,
    /// The last answer of `field_holding`, good while nothing was written.
    holding: Option<field::Kept>,
}

impl SqliteLogbook {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let mut conn = Connection::open(path).map_err(sql)?;
        init(&mut conn)?;
        Ok(Self {
            conn,
            holding: None,
        })
    }

    pub fn open_in_memory() -> Result<Self, StoreError> {
        let mut conn = Connection::open_in_memory().map_err(sql)?;
        init(&mut conn)?;
        Ok(Self {
            conn,
            holding: None,
        })
    }

    pub fn journal_mode(&self) -> Result<String, StoreError> {
        self.conn
            .pragma_query_value(None, "journal_mode", |row| row.get(0))
            .map_err(sql)
    }

    pub fn upsert_park(
        &self,
        park: &ParkRef,
        name: &str,
        location: &str,
    ) -> Result<(), StoreError> {
        self.conn
            .execute(
                "INSERT INTO parks (reference, name, location) VALUES (?1, ?2, ?3)
                 ON CONFLICT(reference) DO UPDATE SET name = excluded.name, location = excluded.location",
                params![park.as_str(), name, location],
            )
            .map_err(sql)?;
        Ok(())
    }

    pub fn park(&self, reference: &ParkRef) -> Result<Option<CatalogPlace>, StoreError> {
        self.conn
            .query_row(
                "SELECT reference, name, location FROM parks WHERE reference = ?1",
                params![reference.as_str()],
                read_place,
            )
            .optional()
            .map_err(sql)
    }

    pub fn search_parks(&self, query: &str, limit: usize) -> Result<Vec<CatalogPlace>, StoreError> {
        self.search_catalog(
            "SELECT reference, name, location FROM parks
             WHERE reference LIKE ?1 ESCAPE '\\' OR name LIKE ?1 ESCAPE '\\'
                OR location LIKE ?1 ESCAPE '\\'
             ORDER BY reference LIMIT ?2",
            query,
            limit,
        )
    }

    pub fn upsert_summit(
        &self,
        summit: &SummitRef,
        name: &str,
        region: &str,
    ) -> Result<(), StoreError> {
        self.conn
            .execute(
                "INSERT INTO summits (reference, name, region) VALUES (?1, ?2, ?3)
                 ON CONFLICT(reference) DO UPDATE SET name = excluded.name, region = excluded.region",
                params![summit.as_str(), name, region],
            )
            .map_err(sql)?;
        Ok(())
    }

    pub fn summit(&self, reference: &SummitRef) -> Result<Option<CatalogPlace>, StoreError> {
        self.conn
            .query_row(
                "SELECT reference, name, region FROM summits WHERE reference = ?1",
                params![reference.as_str()],
                read_place,
            )
            .optional()
            .map_err(sql)
    }

    pub fn search_summits(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<CatalogPlace>, StoreError> {
        self.search_catalog(
            "SELECT reference, name, region FROM summits
             WHERE reference LIKE ?1 ESCAPE '\\' OR name LIKE ?1 ESCAPE '\\'
                OR region LIKE ?1 ESCAPE '\\'
             ORDER BY reference LIMIT ?2",
            query,
            limit,
        )
    }

    /// Add or replace parks from an operator-supplied catalog in one
    /// transaction, so a failed import leaves the catalog as it was.
    /// Returns how many rows were written.
    pub fn import_parks(
        &mut self,
        rows: &[(ParkRef, String, String)],
    ) -> Result<usize, StoreError> {
        self.import_catalog(
            "INSERT INTO parks (reference, name, location) VALUES (?1, ?2, ?3)
             ON CONFLICT(reference) DO UPDATE SET name = excluded.name, location = excluded.location",
            rows.iter().map(|(r, n, d)| (r.as_str(), n.as_str(), d.as_str())),
        )
    }

    /// Add or replace summits in one transaction. See [`Self::import_parks`].
    pub fn import_summits(
        &mut self,
        rows: &[(SummitRef, String, String)],
    ) -> Result<usize, StoreError> {
        self.import_catalog(
            "INSERT INTO summits (reference, name, region) VALUES (?1, ?2, ?3)
             ON CONFLICT(reference) DO UPDATE SET name = excluded.name, region = excluded.region",
            rows.iter()
                .map(|(r, n, d)| (r.as_str(), n.as_str(), d.as_str())),
        )
    }

    fn import_catalog<'a>(
        &mut self,
        sql_text: &str,
        rows: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
    ) -> Result<usize, StoreError> {
        let tx = self.conn.transaction().map_err(sql)?;
        let mut written = 0;
        {
            let mut stmt = tx.prepare(sql_text).map_err(sql)?;
            for (reference, name, detail) in rows {
                written += stmt
                    .execute(params![reference, name, detail])
                    .map_err(sql)?;
            }
        }
        tx.commit().map_err(sql)?;
        Ok(written)
    }

    pub fn save_sync_job(&self, job: &SyncJob) -> Result<(), StoreError> {
        save_job(&self.conn, job)
    }

    pub fn sync_jobs(&self) -> Result<Vec<SyncJob>, StoreError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, target, qso_id, callsign, state, attempts, max_attempts,
                        next_attempt_ms, started_at_ms, last_error, payload, conflict_json
                 FROM sync_jobs ORDER BY id",
            )
            .map_err(sql)?;
        let rows = stmt
            .query_map([], |row| Ok(read_job_parts(row)))
            .map_err(sql)?;
        let mut jobs = Vec::new();
        for row in rows {
            let parts = row.map_err(sql)?;
            jobs.push(parts?);
        }
        Ok(jobs)
    }

    /// Contacts held for review: offered again under a stored key with
    /// different content. Oldest first.
    pub fn reviews(&self) -> Result<Vec<HeldContact>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, source_key, qso_id, offered_json FROM qso_reviews ORDER BY id")
            .map_err(sql)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .map_err(sql)?;
        let mut held = Vec::new();
        for row in rows {
            let (id, key, stored, offered) = row.map_err(sql)?;
            held.push(HeldContact {
                id,
                key: SourceKey::from_stored(key),
                stored: QsoId(stored),
                offered: serde_json::from_str(&offered).map_err(json)?,
            });
        }
        Ok(held)
    }

    /// Drop a held contact once reviewed. The stored contact is not touched.
    /// False when there is no such review.
    pub fn dismiss_review(&self, id: i64) -> Result<bool, StoreError> {
        let changed = self
            .conn
            .execute("DELETE FROM qso_reviews WHERE id = ?1", params![id])
            .map_err(sql)?;
        Ok(changed == 1)
    }

    fn search_catalog(
        &self,
        sql_text: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<CatalogPlace>, StoreError> {
        let pattern = like_pattern(query);
        let mut stmt = self.conn.prepare(sql_text).map_err(sql)?;
        let rows = stmt
            .query_map(params![pattern, limit as i64], read_place)
            .map_err(sql)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(sql)
    }
}

fn insert(conn: &Connection, qso: &Qso) -> Result<QsoId, StoreError> {
    write(conn, qso, None)
}

/// Replace the columns of contact `id` with `qso`. `inserted_at` and the
/// creation journal stay as they were; the FTS trigger follows the update.
fn update(conn: &Connection, id: QsoId, qso: &Qso) -> Result<(), StoreError> {
    write(conn, qso, Some(id)).map(|_| ())
}

/// `?30` is `inserted_at` for an insert and the row id for an update, so the
/// two statements share one parameter list.
fn write(conn: &Connection, qso: &Qso, existing: Option<QsoId>) -> Result<QsoId, StoreError> {
    qso.validate()
        .map_err(|err: DomainError| StoreError::Invalid(err.to_string()))?;
    let adif = serde_json::to_string(&qso.adif_fields).map_err(json)?;
    let last: rusqlite::types::Value = match existing {
        Some(id) => id.0.into(),
        None => format!("{}{}", qso.qso_date.to_adif(), qso.time_on.to_adif()).into(),
    };
    let sql_text = if existing.is_some() {
        "UPDATE qsos SET
            callsign = ?1, station_callsign = ?2, operator = ?3, qso_date = ?4, time_on = ?5,
            time_off = ?6, band = ?7, mode = ?8, submode = ?9, freq_hz = ?10, rst_sent = ?11,
            rst_rcvd = ?12, grid = ?13, dxcc = ?14, state = ?15, cqz = ?16, ituz = ?17,
            iota = ?18, sig = ?19, sig_info = ?20, my_sig = ?21, my_sig_info = ?22,
            comment = ?23, name = ?24, contest_id = ?25, stx = ?26, srx = ?27, tx_pwr = ?28,
            adif_json = ?29
         WHERE id = ?30"
    } else {
        "INSERT INTO qsos (
                    callsign, station_callsign, operator, qso_date, time_on, time_off, band, mode,
                    submode, freq_hz, rst_sent, rst_rcvd, grid, dxcc, state, cqz, ituz, iota, sig,
                    sig_info, my_sig, my_sig_info, comment, name, contest_id, stx, srx, tx_pwr,
                    adif_json, inserted_at
                 ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                    ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30
                 )"
    };
    let changed = conn
        .execute(
            sql_text,
            params![
                qso.call.as_str(),
                qso.station_call.as_ref().map(Callsign::as_str),
                qso.operator.as_ref().map(Callsign::as_str),
                qso.qso_date.to_adif(),
                qso.time_on.to_adif(),
                qso.time_off.map(|time| time.to_adif()),
                qso.band.map(|band| band.as_adif()),
                qso.mode.as_ref().map(Mode::as_adif),
                qso.submode.as_deref(),
                qso.freq_hz.map(|hz| hz as i64),
                qso.rst_sent.as_deref(),
                qso.rst_rcvd.as_deref(),
                qso.grid.as_ref().map(Grid::as_str),
                qso.dxcc.map(i64::from),
                qso.state.as_deref(),
                qso.cqz.map(i64::from),
                qso.ituz.map(i64::from),
                qso.iota.as_deref(),
                qso.sig.as_deref(),
                qso.sig_info.as_deref(),
                qso.my_sig.as_deref(),
                qso.my_sig_info.as_deref(),
                qso.comment.as_deref(),
                qso.name.as_deref(),
                qso.contest_id.as_deref(),
                qso.stx.as_deref(),
                qso.srx.as_deref(),
                qso.tx_pwr.as_deref(),
                adif,
                last,
            ],
        )
        .map_err(sql)?;
    match existing {
        Some(id) if changed == 1 => Ok(id),
        Some(id) => Err(StoreError::Storage(format!("unknown contact {}", id.0))),
        None => Ok(QsoId(conn.last_insert_rowid())),
    }
}

/// Store `qso` under `key` unless there is a contact for it already.
fn insert_once(tx: &Connection, key: &SourceKey, qso: &Qso) -> Result<Saved, StoreError> {
    let found: Option<i64> = tx
        .query_row(
            "SELECT qso_id FROM qso_sources WHERE source_key = ?1",
            params![key.as_str()],
            |row| row.get(0),
        )
        .optional()
        .map_err(sql)?;
    Ok(match found {
        Some(id) => {
            let stored = tx
                .query_row(
                    &format!("SELECT {QSO_COLUMNS} FROM qsos WHERE id = ?1"),
                    params![id],
                    qso_from_row,
                )
                .optional()
                .map_err(sql)?;
            let outcome = match &stored {
                Some(stored) => reconcile(stored, qso),
                None => Reconcile::Conflict,
            };
            if let Reconcile::Fills(merged) = &outcome {
                update(tx, QsoId(id), merged)?;
            }
            let differs = outcome == Reconcile::Conflict;
            if differs {
                let mut offered = qso.clone();
                offered.id = None;
                let offered = serde_json::to_string(&offered).map_err(json)?;
                tx.execute(
                    "INSERT OR IGNORE INTO qso_reviews (source_key, qso_id, offered_json)
                     VALUES (?1, ?2, ?3)",
                    params![key.as_str(), id, offered],
                )
                .map_err(sql)?;
            }
            match outcome {
                Reconcile::Fills(_) => Saved::Filled(QsoId(id)),
                _ => Saved::AlreadyStored {
                    id: QsoId(id),
                    differs,
                },
            }
        }
        None => {
            let id = insert(tx, qso)?;
            tx.execute(
                "INSERT INTO qso_sources (source_key, qso_id) VALUES (?1, ?2)",
                params![key.as_str(), id.0],
            )
            .map_err(sql)?;
            Saved::Inserted(id)
        }
    })
}

fn save_job(conn: &Connection, job: &SyncJob) -> Result<(), StoreError> {
    let (qso_id, callsign) = match &job.subject {
        SyncSubject::Qso(id) => (Some(id.0), None),
        SyncSubject::Call(call) => (None, Some(call.as_str().to_string())),
    };
    let conflict = match &job.conflict {
        Some(note) => Some(serde_json::to_string(note).map_err(json)?),
        None => None,
    };
    conn.execute(
        "INSERT INTO sync_jobs (
                id, target, qso_id, callsign, state, attempts, max_attempts,
                next_attempt_ms, started_at_ms, last_error, payload, conflict_json
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(id) DO UPDATE SET
                target = excluded.target,
                qso_id = excluded.qso_id,
                callsign = excluded.callsign,
                state = excluded.state,
                attempts = excluded.attempts,
                max_attempts = excluded.max_attempts,
                next_attempt_ms = excluded.next_attempt_ms,
                started_at_ms = excluded.started_at_ms,
                last_error = excluded.last_error,
                payload = excluded.payload,
                conflict_json = excluded.conflict_json",
        params![
            job.id,
            job.target.as_str(),
            qso_id,
            callsign,
            job.state.as_str(),
            job.attempts,
            job.max_attempts,
            job.next_attempt_ms,
            job.started_at_ms,
            job.last_error,
            job.payload,
            conflict,
        ],
    )
    .map_err(sql)?;
    Ok(())
}

impl LogbookStore for SqliteLogbook {
    fn place_name(&self, reference: &str) -> Result<Option<String>, StoreError> {
        let place = if let Ok(park) = ParkRef::parse(reference) {
            self.park(&park)?
        } else if let Ok(summit) = SummitRef::parse(reference) {
            self.summit(&summit)?
        } else {
            None
        };
        Ok(place.map(|p| p.name).filter(|name| !name.is_empty()))
    }

    fn insert_qso(&mut self, qso: &Qso) -> Result<QsoId, StoreError> {
        insert(&self.conn, qso)
    }

    fn insert_qso_once(&mut self, key: &SourceKey, qso: &Qso) -> Result<Saved, StoreError> {
        let tx = self.conn.transaction().map_err(sql)?;
        let saved = insert_once(&tx, key, qso)?;
        tx.commit().map_err(sql)?;
        Ok(saved)
    }

    fn insert_qsos_once(&mut self, qsos: &[(SourceKey, Qso)]) -> Result<Vec<Saved>, StoreError> {
        let tx = self.conn.transaction().map_err(sql)?;
        let saved = qsos
            .iter()
            .map(|(key, qso)| insert_once(&tx, key, qso))
            .collect::<Result<_, _>>()?;
        tx.commit().map_err(sql)?;
        Ok(saved)
    }

    fn get_qso(&self, id: QsoId) -> Result<Option<Qso>, StoreError> {
        self.conn
            .query_row(
                &format!("SELECT {QSO_COLUMNS} FROM qsos WHERE id = ?1 AND deleted_at_ms IS NULL"),
                params![id.0],
                qso_from_row,
            )
            .optional()
            .map_err(sql)
    }

    fn change_qsos(&mut self, changes: &[QsoChange]) -> Result<Vec<Changed>, StoreError> {
        let tx = self.conn.transaction().map_err(sql)?;
        let now = now_ms();
        let done = changes
            .iter()
            .map(|change| change_in(&tx, change, now))
            .collect::<Result<Vec<_>, _>>()?;
        tx.commit().map_err(sql)?;
        Ok(done)
    }

    fn revisions(&self, id: QsoId) -> Result<Vec<QsoRevision>, StoreError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT revision, kind, at_ms, before_json, after_json FROM qso_revisions
                 WHERE qso_id = ?1 ORDER BY revision",
            )
            .map_err(sql)?;
        let rows = stmt
            .query_map(params![id.0], |row| {
                let kind: String = row.get(1)?;
                let before: String = row.get(3)?;
                let after: Option<String> = row.get(4)?;
                let parse = |text: &str| serde_json::from_str::<Qso>(text).map_err(to_sql);
                Ok(QsoRevision {
                    qso: id,
                    revision: row.get::<_, i64>(0)? as u32,
                    kind: ChangeKind::parse(&kind).ok_or_else(|| {
                        to_sql(DomainError::Message(format!("unknown change kind {kind}")))
                    })?,
                    at_ms: row.get(2)?,
                    before: parse(&before)?,
                    after: after.as_deref().map(parse).transpose()?,
                })
            })
            .map_err(sql)?;
        rows.collect::<Result<_, _>>().map_err(sql)
    }

    fn deleted(&self, limit: usize) -> Result<Vec<Qso>, StoreError> {
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {QSO_COLUMNS} FROM qsos WHERE deleted_at_ms IS NOT NULL
                 ORDER BY deleted_at_ms DESC, id DESC LIMIT ?1"
            ))
            .map_err(sql)?;
        map_qsos(&mut stmt, params![limit as i64])
    }

    fn search(&self, query: &str, limit: usize) -> Result<Vec<Qso>, StoreError> {
        let Some(q) = HistoryQuery::parse(query) else {
            return Ok(Vec::new());
        };
        let mut statement = format!("SELECT {} FROM qsos AS q", prefixed_columns());
        let mut values: Vec<String> = Vec::new();
        if !q.words.is_empty() {
            statement
                .push_str(" JOIN qsos_fts ON q.id = qsos_fts.rowid WHERE qsos_fts MATCH ? AND");
            values.push(
                q.words
                    .iter()
                    .map(|word| format!(r#""{word}"*"#))
                    .collect::<Vec<_>>()
                    .join(" AND "),
            );
        } else {
            statement.push_str(" WHERE");
        }
        statement.push_str(" q.deleted_at_ms IS NULL");
        // Only these fixed expressions enter SQL. Values are always bound.
        // They narrow what is read; `matches` then decides.
        let whole_call = q.call.clone().filter(|call| !call.contains('*'));
        for (test, filter) in [
            ("q.callsign = ?", &whole_call),
            ("q.station_callsign = ?", &q.station),
            ("q.operator = ?", &q.operator),
            ("q.band = ?", &q.band),
            ("q.mode = ?", &q.mode),
            ("substr(q.time_on,1,4) = ?", &q.minute),
            // Digits only, so nothing in it but the added * is a wildcard.
            ("q.qso_date GLOB ? || '*'", &q.date),
        ] {
            if let Some(value) = filter {
                statement.push_str(&format!(" AND {test}"));
                values.push(value.clone());
            }
        }
        statement.push_str(" ORDER BY q.qso_date DESC, q.time_on DESC, q.id DESC");
        let mut stmt = self.conn.prepare(&statement).map_err(sql)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(values), qso_from_row)
            .map_err(sql)?;
        rows.filter(|row| row.as_ref().map_or(true, |qso| q.matches(qso)))
            .take(limit)
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql)
    }

    fn contacts(&self) -> Result<Vec<Qso>, StoreError> {
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {QSO_COLUMNS} FROM qsos WHERE deleted_at_ms IS NULL
                 ORDER BY qso_date, time_on, id"
            ))
            .map_err(sql)?;
        map_qsos(&mut stmt, [])
    }

    fn save_profile(&mut self, profile: &StationProfile) -> Result<i64, StoreError> {
        // All or nothing, so that a refused change never leaves no default.
        let tx = self.conn.transaction().map_err(sql)?;
        if profile.is_default {
            tx.execute("UPDATE station_profiles SET is_default = 0", [])
                .map_err(sql)?;
        }
        let values = profile_values(profile);
        if let Some(id) = profile.id {
            let changed = tx
                .execute(
                    "UPDATE station_profiles SET
                        callsign = ?1, operator = ?2, grid = ?3, dxcc = ?4, power_w = ?5,
                        antenna = ?6, rig = ?7, my_sig = ?8, my_sig_info = ?9, is_default = ?10
                     WHERE id = ?11",
                    params![
                        values.call,
                        values.operator,
                        values.grid,
                        values.dxcc,
                        values.power_w,
                        values.antenna,
                        values.rig,
                        values.my_sig,
                        values.my_sig_info,
                        values.is_default,
                        id,
                    ],
                )
                .map_err(sql)?;
            if changed == 0 {
                return Err(StoreError::Storage(format!("unknown profile {id}")));
            }
            tx.commit().map_err(sql)?;
            return Ok(id);
        }
        tx.execute(
                "INSERT INTO station_profiles (
                    callsign, operator, grid, dxcc, power_w, antenna, rig, my_sig, my_sig_info, is_default
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    values.call,
                    values.operator,
                    values.grid,
                    values.dxcc,
                    values.power_w,
                    values.antenna,
                    values.rig,
                    values.my_sig,
                    values.my_sig_info,
                    values.is_default,
                ],
            )
            .map_err(sql)?;
        let id = tx.last_insert_rowid();
        tx.commit().map_err(sql)?;
        Ok(id)
    }

    fn shifts(&self, limit: usize) -> Result<Vec<Shift>, StoreError> {
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {SHIFT_COLUMNS} FROM shifts ORDER BY id DESC LIMIT ?1"
            ))
            .map_err(sql)?;
        let rows = stmt
            .query_map(params![limit as i64], shift_from_row)
            .map_err(sql)?;
        rows.collect::<Result<_, _>>().map_err(sql)
    }

    fn shift_at(&self, at_ms: i64) -> Result<Option<Shift>, StoreError> {
        self.conn
            .query_row(
                &format!(
                    "SELECT {SHIFT_COLUMNS} FROM shifts
                     WHERE start_ms <= ?1 AND (end_ms IS NULL OR end_ms > ?1)
                     ORDER BY id DESC LIMIT 1"
                ),
                params![at_ms],
                shift_from_row,
            )
            .optional()
            .map_err(sql)
    }

    fn start_shift(&mut self, shift: &Shift) -> Result<(), StoreError> {
        let tx = self.conn.transaction().map_err(sql)?;
        // The clock may have been set back since the last one began.
        tx.execute(
            "UPDATE shifts SET end_ms = MAX(start_ms, ?1) WHERE end_ms IS NULL",
            params![shift.start_ms],
        )
        .map_err(sql)?;
        tx.execute(
            &format!("INSERT INTO shifts ({SHIFT_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6)"),
            params![
                shift.station_call.as_str(),
                shift.operator.as_ref().map(Callsign::as_str),
                shift.helper.as_ref().map(Callsign::as_str),
                shift.position,
                shift.start_ms,
                shift.end_ms,
            ],
        )
        .map_err(sql)?;
        tx.commit().map_err(sql)
    }

    fn user_defs(&self) -> Result<Vec<UserDef>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT name, type_indicator, value_spec FROM user_defs ORDER BY rowid")
            .map_err(sql)?;
        let rows = stmt
            .query_map([], |row| {
                Ok(UserDef {
                    name: row.get(0)?,
                    type_indicator: row.get(1)?,
                    values: row.get(2)?,
                })
            })
            .map_err(sql)?;
        rows.collect::<Result<_, _>>().map_err(sql)
    }

    fn add_user_defs(&mut self, defs: &[UserDef]) -> Result<Vec<String>, StoreError> {
        let tx = self.conn.transaction().map_err(sql)?;
        let mut differ = Vec::new();
        for def in defs {
            let stored: Option<(Option<String>, Option<String>)> = tx
                .query_row(
                    "SELECT type_indicator, value_spec FROM user_defs WHERE name = ?1",
                    params![def.name],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(sql)?;
            match stored {
                Some(have) if have != (def.type_indicator.clone(), def.values.clone()) => {
                    differ.push(def.name.clone())
                }
                Some(_) => {}
                None => {
                    tx.execute(
                        "INSERT INTO user_defs (name, type_indicator, value_spec) VALUES (?1, ?2, ?3)",
                        params![def.name, def.type_indicator, def.values],
                    )
                    .map_err(sql)?;
                }
            }
        }
        tx.commit().map_err(sql)?;
        Ok(differ)
    }

    fn default_profile(&self) -> Result<Option<StationProfile>, StoreError> {
        let profile = self
            .conn
            .query_row(
                "SELECT id, callsign, operator, grid, dxcc, power_w, antenna, rig, my_sig,
                        my_sig_info, is_default
                 FROM station_profiles WHERE is_default = 1 ORDER BY id LIMIT 1",
                [],
                profile_from_row,
            )
            .optional()
            .map_err(sql)?;
        if profile.is_some() {
            return Ok(profile);
        }
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM station_profiles", [], |row| {
                row.get(0)
            })
            .map_err(sql)?;
        if count != 1 {
            return Ok(None);
        }
        self.conn
            .query_row(
                "SELECT id, callsign, operator, grid, dxcc, power_w, antenna, rig, my_sig,
                        my_sig_info, is_default
                 FROM station_profiles LIMIT 1",
                [],
                profile_from_row,
            )
            .optional()
            .map_err(sql)
    }

    fn sync_targets(&self) -> Result<Vec<(SyncTarget, i64)>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT target, enabled_at_ms FROM sync_targets ORDER BY target")
            .map_err(sql)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(sql)?;
        let mut targets = Vec::new();
        for row in rows {
            let (name, since) = row.map_err(sql)?;
            let target = SyncTarget::parse(&name)
                .ok_or_else(|| StoreError::Storage(format!("unknown sync target {name}")))?;
            targets.push((target, since));
        }
        Ok(targets)
    }

    fn set_sync_target(
        &mut self,
        target: SyncTarget,
        since_ms: Option<i64>,
    ) -> Result<(), StoreError> {
        match since_ms {
            Some(since) => self.conn.execute(
                "INSERT INTO sync_targets (target, enabled_at_ms) VALUES (?1, ?2)
                 ON CONFLICT(target) DO UPDATE SET enabled_at_ms = excluded.enabled_at_ms",
                params![target.as_str(), since],
            ),
            None => self.conn.execute(
                "DELETE FROM sync_targets WHERE target = ?1",
                params![target.as_str()],
            ),
        }
        .map_err(sql)?;
        Ok(())
    }

    fn keep_heard(&mut self, heard: &[Heard], now_ms: i64) -> Result<(), StoreError> {
        heard::keep(&mut self.conn, heard, now_ms)
    }

    fn heard(&self, query: &str, limit: usize) -> Result<Vec<Heard>, StoreError> {
        heard::search(&self.conn, query, limit)
    }

    fn heard_between(
        &self,
        from_ms: i64,
        to_ms: i64,
        limit: usize,
    ) -> Result<Vec<Heard>, StoreError> {
        heard::between(&self.conn, from_ms, to_ms, limit)
    }

    fn keep_antenna(
        &mut self,
        stay: Option<&AntennaStay>,
        signals: &[Signal],
        now_ms: i64,
    ) -> Result<(), StoreError> {
        antenna::keep(&mut self.conn, stay, signals, now_ms)
    }

    fn antenna_stays(&self, since_ms: i64) -> Result<Vec<AntennaStay>, StoreError> {
        antenna::stays(&self.conn, since_ms)
    }

    fn signals(&self, since_ms: i64) -> Result<Vec<Signal>, StoreError> {
        antenna::signals(&self.conn, since_ms)
    }

    fn forget_antennas(&mut self) -> Result<(), StoreError> {
        antenna::forget(&self.conn)
    }

    fn save_qtc(&mut self, series: &QtcSeries) -> Result<i64, StoreError> {
        qtc::save(&self.conn, series)
    }

    fn qtcs(&self, contest_id: &str) -> Result<Vec<QtcSeries>, StoreError> {
        qtc::all(&self.conn, contest_id)
    }

    fn delete_qtc(&mut self, id: i64) -> Result<(), StoreError> {
        qtc::delete(&self.conn, id)
    }

    fn keep_happened(&mut self, happened: &[Happened], now_ms: i64) -> Result<(), StoreError> {
        heard::keep_happened(&mut self.conn, happened, now_ms)
    }

    fn happened(&self, query: &str, kind: &str, limit: usize) -> Result<Vec<Happened>, StoreError> {
        heard::happened(&self.conn, query, kind, limit)
    }

    fn find_source(&self, key: &SourceKey) -> Result<Option<QsoId>, StoreError> {
        self.conn
            .query_row(
                "SELECT qso_id FROM qso_sources WHERE source_key = ?1",
                params![key.as_str()],
                |row| row.get(0).map(QsoId),
            )
            .optional()
            .map_err(sql)
    }

    fn forget_heard(&mut self, query: &str, kind: &str) -> Result<usize, StoreError> {
        heard::forget(&self.conn, query, kind)
    }

    fn sync_jobs(&self) -> Result<Vec<SyncJob>, StoreError> {
        SqliteLogbook::sync_jobs(self)
    }

    fn save_sync_jobs(&mut self, save: &[SyncJob], remove: &[i64]) -> Result<(), StoreError> {
        let tx = self.conn.transaction().map_err(sql)?;
        for id in remove {
            tx.execute("DELETE FROM sync_jobs WHERE id = ?1", params![id])
                .map_err(sql)?;
        }
        for job in save {
            save_job(&tx, job)?;
        }
        tx.commit().map_err(sql)
    }

    fn field_review(&mut self, key: &[u8; 32]) -> Result<FieldReview, StoreError> {
        // The method of the same name in `field`.
        SqliteLogbook::field_review(self, key)
    }

    fn exchange_field(
        &mut self,
        key: &[u8; 32],
        since: (UtcDate, UtcTime),
        bundles: &[FieldBundle],
    ) -> Result<FieldPass, StoreError> {
        SqliteLogbook::exchange_field(self, key, since, bundles)
    }

    fn field_holding(
        &mut self,
        key: &[u8; 32],
        since: (UtcDate, UtcTime),
    ) -> Result<FieldHolding, StoreError> {
        SqliteLogbook::field_holding(self, key, since)
    }

    fn field_records(
        &mut self,
        key: &[u8; 32],
        events: &[[u8; 16]],
        limit: usize,
    ) -> Result<String, StoreError> {
        SqliteLogbook::field_records(self, key, events, limit)
    }

    fn take_field(&mut self, key: &[u8; 32], records: &str) -> Result<FieldTaken, StoreError> {
        SqliteLogbook::take_field(self, key, records)
    }

    fn resolve_field(
        &mut self,
        key: &[u8; 32],
        event: &[u8; 16],
        version: &[u8; 32],
    ) -> Result<QsoId, StoreError> {
        SqliteLogbook::resolve_field(self, key, event, version)
    }
}

struct ProfileValues {
    call: String,
    operator: Option<String>,
    grid: Option<String>,
    dxcc: Option<i64>,
    power_w: Option<f64>,
    antenna: Option<String>,
    rig: Option<String>,
    my_sig: Option<String>,
    my_sig_info: Option<String>,
    is_default: i64,
}

fn profile_values(profile: &StationProfile) -> ProfileValues {
    ProfileValues {
        call: profile.call.as_str().to_string(),
        operator: profile
            .operator
            .as_ref()
            .map(|call| call.as_str().to_string()),
        grid: profile.grid.as_ref().map(|grid| grid.as_str().to_string()),
        dxcc: profile.dxcc.map(i64::from),
        power_w: profile.power_w,
        antenna: profile.antenna.clone(),
        rig: profile.rig.clone(),
        my_sig: profile.my_sig.clone(),
        my_sig_info: profile.my_sig_info.clone(),
        is_default: if profile.is_default { 1 } else { 0 },
    }
}

/// Turn on the write-ahead log. SQLite does not wait by itself for another
/// program that does the same to a new file.
fn write_ahead(conn: &Connection) -> Result<(), StoreError> {
    let since = Instant::now();
    loop {
        match conn.pragma_update(None, "journal_mode", "WAL") {
            Err(why)
                if why.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
                    && since.elapsed() < BUSY =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            done => return done.map_err(sql),
        }
    }
}

fn init(conn: &mut Connection) -> Result<(), StoreError> {
    conn.busy_timeout(BUSY).map_err(sql)?;
    conn.pragma_update(None, "foreign_keys", "ON")
        .map_err(sql)?;
    write_ahead(conn)?;
    conn.pragma_update(None, "synchronous", "FULL")
        .map_err(sql)?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            applied_at TEXT NOT NULL
        )",
    )
    .map_err(sql)?;
    // A change that reads before it writes waits its turn from the start.
    // Otherwise it fails at once when another program wrote in between.
    conn.set_transaction_behavior(TransactionBehavior::Immediate);
    if schema(conn)? > MIGRATIONS.len() as i64 {
        return Err(StoreError::Storage(
            "a newer FathomLogger has used this log. Update this one to open it".into(),
        ));
    }
    for (index, script) in MIGRATIONS.iter().enumerate() {
        let version = index as i64 + 1;
        if version <= schema(conn)? {
            continue;
        }
        let tx = conn.transaction().map_err(sql)?;
        // Another program may have done it meanwhile.
        if version <= schema(&tx)? {
            continue;
        }
        tx.execute_batch(script).map_err(sql)?;
        tx.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, 'applied')",
            params![version],
        )
        .map_err(sql)?;
        tx.commit().map_err(sql)?;
    }
    Ok(())
}

/// The number of the last migration the log has had.
fn schema(conn: &Connection) -> Result<i64, StoreError> {
    conn.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |row| row.get(0),
    )
    .map_err(sql)
}

const SHIFT_COLUMNS: &str = "station_callsign, operator, helper, position, start_ms, end_ms";

fn shift_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Shift> {
    let call = |at: usize, text: String| {
        Callsign::parse(&text).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(
                at,
                rusqlite::types::Type::Text,
                e.to_string().into(),
            )
        })
    };
    let maybe = |at: usize| {
        let text: Option<String> = row.get(at)?;
        text.map(|t| call(at, t)).transpose()
    };
    Ok(Shift {
        station_call: call(0, row.get(0)?)?,
        operator: maybe(1)?,
        helper: maybe(2)?,
        position: row.get(3)?,
        start_ms: row.get(4)?,
        end_ms: row.get(5)?,
    })
}

/// One change inside the caller's transaction.
fn change_in(tx: &Connection, change: &QsoChange, now: i64) -> Result<Changed, StoreError> {
    let id = change.id();
    let found: Option<(Qso, Option<i64>)> = tx
        .query_row(
            &format!("SELECT {QSO_COLUMNS}, deleted_at_ms FROM qsos WHERE id = ?1"),
            params![id.0],
            |row| Ok((qso_from_row(row)?, row.get(30)?)),
        )
        .optional()
        .map_err(sql)?;
    let (before, after) = match (change, found) {
        (QsoChange::Update(_, qso), Some((stored, None))) => {
            let mut next = (**qso).clone();
            next.id = Some(id);
            if next == stored {
                return Ok(Changed::Unchanged);
            }
            update(tx, id, &next)?;
            (stored, Some(next))
        }
        (QsoChange::Delete(_), Some((stored, None))) => {
            tx.execute(
                "UPDATE qsos SET deleted_at_ms = ?1 WHERE id = ?2",
                params![now, id.0],
            )
            .map_err(sql)?;
            (stored, None)
        }
        (QsoChange::Restore(_), Some((stored, Some(_)))) => {
            tx.execute(
                "UPDATE qsos SET deleted_at_ms = NULL WHERE id = ?1",
                params![id.0],
            )
            .map_err(sql)?;
            (stored.clone(), Some(stored))
        }
        _ => return Err(refused(change)),
    };
    let revision: i64 = tx
        .query_row(
            "UPDATE qso_creations SET revision = revision + 1 WHERE qso_id = ?1
             RETURNING revision",
            params![id.0],
            |row| row.get(0),
        )
        .map_err(sql)?;
    let before = serde_json::to_string(&before).map_err(json)?;
    let after = after
        .map(|q| serde_json::to_string(&q))
        .transpose()
        .map_err(json)?;
    tx.execute(
        "INSERT INTO qso_revisions (qso_id, revision, kind, at_ms, before_json, after_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id.0, revision, change.kind().as_str(), now, before, after],
    )
    .map_err(sql)?;
    Ok(Changed::Revision(revision as u32))
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn map_qsos(
    stmt: &mut Statement<'_>,
    values: impl rusqlite::Params,
) -> Result<Vec<Qso>, StoreError> {
    stmt.query_map(values, qso_from_row)
        .map_err(sql)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sql)
}

fn prefixed_columns() -> String {
    QSO_COLUMNS
        .split(", ")
        .map(|column| format!("q.{column}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn qso_from_row(row: &Row<'_>) -> rusqlite::Result<Qso> {
    let id: i64 = row.get(0)?;
    let call: String = row.get(1)?;
    let date: String = row.get(4)?;
    let time_on: String = row.get(5)?;
    let mut qso = Qso::new(
        parse_call(&call)?,
        UtcDate::parse_adif(&date).map_err(to_sql)?,
        UtcTime::parse_adif(&time_on).map_err(to_sql)?,
    );
    qso.id = Some(QsoId(id));
    qso.station_call = optional_call(row, 2)?;
    qso.operator = optional_call(row, 3)?;
    qso.time_off = optional_time(row, 6)?;
    qso.band = optional_band(row, 7)?;
    qso.mode = optional_string(row, 8)?.map(|mode| Mode::parse(&mode));
    qso.submode = optional_string(row, 9)?;
    qso.freq_hz = optional_u64(row, 10)?;
    qso.rst_sent = optional_string(row, 11)?;
    qso.rst_rcvd = optional_string(row, 12)?;
    qso.grid = match optional_string(row, 13)? {
        Some(value) => Some(Grid::parse(&value).map_err(to_sql)?),
        None => None,
    };
    qso.dxcc = optional_u16(row, 14)?;
    qso.state = optional_string(row, 15)?;
    qso.cqz = optional_u8(row, 16)?;
    qso.ituz = optional_u8(row, 17)?;
    qso.iota = optional_string(row, 18)?;
    qso.sig = optional_string(row, 19)?;
    qso.sig_info = optional_string(row, 20)?;
    qso.my_sig = optional_string(row, 21)?;
    qso.my_sig_info = optional_string(row, 22)?;
    qso.comment = optional_string(row, 23)?;
    qso.name = optional_string(row, 24)?;
    qso.contest_id = optional_string(row, 25)?;
    qso.stx = optional_string(row, 26)?;
    qso.srx = optional_string(row, 27)?;
    qso.tx_pwr = optional_string(row, 28)?;
    let adif: String = row.get(29)?;
    qso.adif_fields = serde_json::from_str::<Vec<AdifField>>(&adif).map_err(to_sql)?;
    Ok(qso)
}

fn profile_from_row(row: &Row<'_>) -> rusqlite::Result<StationProfile> {
    let call: String = row.get(1)?;
    let mut profile = StationProfile::new(parse_call(&call)?);
    profile.id = Some(row.get(0)?);
    profile.operator = optional_call(row, 2)?;
    profile.grid = match optional_string(row, 3)? {
        Some(value) => Some(Grid::parse(&value).map_err(to_sql)?),
        None => None,
    };
    profile.dxcc = optional_u16(row, 4)?;
    profile.power_w = row.get(5)?;
    profile.antenna = optional_string(row, 6)?;
    profile.rig = optional_string(row, 7)?;
    profile.my_sig = optional_string(row, 8)?;
    profile.my_sig_info = optional_string(row, 9)?;
    let flag: i64 = row.get(10)?;
    profile.is_default = flag != 0;
    Ok(profile)
}

fn read_place(row: &Row<'_>) -> rusqlite::Result<CatalogPlace> {
    Ok(CatalogPlace {
        reference: row.get(0)?,
        name: row.get(1)?,
        detail: row.get(2)?,
    })
}

fn read_job_parts(row: &Row<'_>) -> Result<SyncJob, StoreError> {
    let id: i64 = row.get(0).map_err(sql)?;
    let target: String = row.get(1).map_err(sql)?;
    let qso_id: Option<i64> = row.get(2).map_err(sql)?;
    let callsign: Option<String> = row.get(3).map_err(sql)?;
    let state: String = row.get(4).map_err(sql)?;
    let attempts: i64 = row.get(5).map_err(sql)?;
    let max_attempts: i64 = row.get(6).map_err(sql)?;
    let next_attempt_ms: i64 = row.get(7).map_err(sql)?;
    let started_at_ms: Option<i64> = row.get(8).map_err(sql)?;
    let last_error: Option<String> = row.get(9).map_err(sql)?;
    let payload: String = row.get(10).map_err(sql)?;
    let conflict_json: Option<String> = row.get(11).map_err(sql)?;
    let target = SyncTarget::parse(&target)
        .ok_or_else(|| StoreError::Storage(format!("unknown sync target {target}")))?;
    let state = SyncState::parse(&state)
        .ok_or_else(|| StoreError::Storage(format!("unknown sync state {state}")))?;
    let subject = match (qso_id, callsign) {
        (Some(id), _) => SyncSubject::Qso(QsoId(id)),
        (None, Some(call)) => SyncSubject::Call(
            Callsign::parse(&call).map_err(|err| StoreError::Invalid(err.to_string()))?,
        ),
        (None, None) => return Err(StoreError::Storage(format!("sync job {id} has no subject"))),
    };
    let conflict = match conflict_json {
        Some(text) => Some(serde_json::from_str::<ConflictNote>(&text).map_err(json)?),
        None => None,
    };
    Ok(SyncJob {
        id,
        target,
        subject,
        state,
        attempts: attempts as u32,
        max_attempts: max_attempts as u32,
        next_attempt_ms,
        started_at_ms,
        last_error,
        payload,
        conflict,
    })
}

fn optional_string(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<String>> {
    row.get(index)
}

fn optional_call(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<Callsign>> {
    match optional_string(row, index)? {
        Some(value) => Ok(Some(parse_call(&value)?)),
        None => Ok(None),
    }
}

fn optional_time(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<UtcTime>> {
    match optional_string(row, index)? {
        Some(value) => Ok(Some(UtcTime::parse_adif(&value).map_err(to_sql)?)),
        None => Ok(None),
    }
}

fn optional_band(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<Band>> {
    match optional_string(row, index)? {
        Some(value) => Ok(Some(Band::parse(&value).map_err(to_sql)?)),
        None => Ok(None),
    }
}

fn optional_u64(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<u64>> {
    let value: Option<i64> = row.get(index)?;
    Ok(value.map(|hz| hz as u64))
}

fn optional_u16(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<u16>> {
    let value: Option<i64> = row.get(index)?;
    Ok(value.map(|n| n as u16))
}

fn optional_u8(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<u8>> {
    let value: Option<i64> = row.get(index)?;
    Ok(value.map(|n| n as u8))
}

fn parse_call(value: &str) -> rusqlite::Result<Callsign> {
    Callsign::parse(value).map_err(to_sql)
}

fn to_sql(err: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::ToSqlConversionFailure(Box::new(err))
}

fn sql(err: rusqlite::Error) -> StoreError {
    StoreError::Storage(err.to_string())
}

fn json(err: serde_json::Error) -> StoreError {
    StoreError::Storage(err.to_string())
}

fn like_pattern(query: &str) -> String {
    let mut escaped = String::new();
    for ch in query.chars() {
        if matches!(ch, '%' | '_' | '\\') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    format!("%{escaped}%")
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathomlogger_core::app_field;
    use fathomlogger_sync::SyncQueue;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn sample() -> Qso {
        let mut qso = Qso::new(
            Callsign::parse("N0CALL").unwrap(),
            UtcDate::parse_adif("20261217").unwrap(),
            UtcTime::parse_adif("194400").unwrap(),
        );
        qso.station_call = Some(Callsign::parse("K1AMXT").unwrap());
        qso.band = Some(Band::M20);
        qso.mode = Some(Mode::Cw);
        qso.freq_hz = Some(14_025_000);
        qso.grid = Some(Grid::parse("FN31").unwrap());
        qso.comment = Some("ridge trail".into());
        qso.sig = Some("POTA".into());
        qso.sig_info = Some("US-9998".into());
        qso.adif_fields = vec![
            AdifField::new("CALL", "N0CALL"),
            AdifField::new(app_field("rig"), "home"),
        ];
        qso
    }

    #[test]
    fn history_filters_apply_before_the_limit_and_combine_with_text() {
        let mut db = SqliteLogbook::open_in_memory().unwrap();
        let mut first = sample();
        first.operator = Some(Callsign::parse("W1AMXY").unwrap());
        let id = db.insert_qso(&first).unwrap();
        let mut later = sample();
        later.time_on = UtcTime::parse_adif("194500").unwrap();
        db.insert_qso(&later).unwrap();
        let found=db.search("rid call:n0call station:k1amxt operator:w1amxy date:2026-12-17 utc:19:44 band:20m mode:cw",1).unwrap();
        assert_eq!(found[0].id, Some(id));
        assert_eq!(
            db.search("date:20261217 utc:1944", 1).unwrap()[0].id,
            Some(id)
        );
        for filter in [
            "call:N0C* operator:w1amxy",
            "grid:FN3 utc:19:44",
            "park:us-9998 utc:1944 mode:cw",
            "confirmed:no date:2026-12 utc:1944",
        ] {
            assert_eq!(db.search(filter, 1).unwrap()[0].id, Some(id), "{filter}");
        }
        assert_eq!(db.search("call:*CALL", 10).unwrap().len(), 2);
        for filter in [
            "utc:24:00",
            "date:20260230",
            "station:",
            "band:20m band:40m",
            "mode:SSB",
            "call:N0C",
            "call:N0C*X",
            "grid:FN32",
            "park:US-9999",
            "confirmed:yes",
            "date:2026-11",
            "station:K1ABC",
            "operator:K1ABC",
            "band:40m",
            "date:20261218",
            "call:'OR'",
        ] {
            assert!(db.search(filter, 10).unwrap().is_empty(), "{filter}");
        }
    }

    struct TempDb {
        path: PathBuf,
    }

    impl TempDb {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(1);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("fathomlogger-{}-{n}.sqlite", std::process::id()));
            Self { path }
        }

        fn open(&self) -> SqliteLogbook {
            SqliteLogbook::open(&self.path).unwrap()
        }
    }

    impl Drop for TempDb {
        fn drop(&mut self) {
            let text = self.path.display().to_string();
            let _ = std::fs::remove_file(&self.path);
            let _ = std::fs::remove_file(format!("{text}-wal"));
            let _ = std::fs::remove_file(format!("{text}-shm"));
        }
    }

    fn events(db: &SqliteLogbook) -> Vec<(i64, Vec<u8>, i64, i64)> {
        db.conn
            .prepare(
                "SELECT sequence, event_id, qso_id, revision FROM qso_creations ORDER BY sequence",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn user_defs_keep_the_first_declaration_and_survive_reopen() {
        let dir =
            std::env::temp_dir().join(format!("fathomlogger-userdefs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("log.sqlite");
        let def = |name: &str, kind: &str, values: Option<&str>| UserDef {
            name: name.into(),
            type_indicator: Some(kind.into()),
            values: values.map(str::to_string),
        };
        {
            let mut db = SqliteLogbook::open(&path).unwrap();
            assert!(db.user_defs().unwrap().is_empty());
            let first = [
                def("SWEATERSIZE", "E", Some("{S,M,L}")),
                def("EPC", "N", None),
            ];
            assert!(db.add_user_defs(&first).unwrap().is_empty());
            assert!(db.add_user_defs(&first).unwrap().is_empty());
            let differ = db
                .add_user_defs(&[def("EPC", "S", None), def("RIG_TEMP", "N", None)])
                .unwrap();
            assert_eq!(differ, ["EPC"]);
        }
        let db = SqliteLogbook::open(&path).unwrap();
        let names: Vec<_> = db
            .user_defs()
            .unwrap()
            .into_iter()
            .map(|d| (d.name, d.type_indicator.unwrap()))
            .collect();
        assert_eq!(
            names,
            [
                ("SWEATERSIZE".to_string(), "E".to_string()),
                ("EPC".into(), "N".into()),
                ("RIG_TEMP".into(), "N".into())
            ]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn journal_failure_rolls_back_contact_and_search_index() {
        let mut db = SqliteLogbook::open_in_memory().unwrap();
        db.conn
            .execute_batch(
                "CREATE TEMP TRIGGER fail_write BEFORE INSERT ON qso_creations
            BEGIN SELECT RAISE(ABORT, 'journal unavailable'); END;",
            )
            .unwrap();
        assert!(db.insert_qso(&sample()).is_err());
        assert!(events(&db).is_empty());
        assert!(db.search("ridge", 10).unwrap().is_empty());
        assert_eq!(
            db.conn
                .query_row("SELECT count(*) FROM qsos", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            0
        );
        db.conn.execute_batch("DROP TRIGGER fail_write").unwrap();
        db.insert_qso(&sample()).unwrap();
        assert_eq!(events(&db).len(), 1);
    }

    #[test]
    fn migrate_existing_log_once_and_keep_both_contact_identities() {
        let file = TempDb::new();
        let original = {
            let conn = Connection::open(&file.path).unwrap();
            conn.execute_batch(MIGRATIONS[0]).unwrap();
            conn.execute_batch("CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL);
                INSERT INTO schema_migrations VALUES (1, 'applied');").unwrap();
            SqliteLogbook {
                conn,
                holding: None,
            }
            .insert_qso(&sample())
            .unwrap()
        };
        let saved = {
            let mut db = file.open();
            let second = db.insert_qso(&sample()).unwrap();
            let rows = events(&db);
            assert_eq!(rows.len(), 2);
            assert_eq!((rows[0].2, rows[1].2), (original.0, second.0));
            assert_ne!(rows[0].1, rows[1].1);
            assert!(rows[0].0 < rows[1].0);
            assert!(rows.iter().all(|row| row.1.len() == 16 && row.3 == 1));
            rows
        };
        let db = file.open();
        assert_eq!(events(&db), saved);
        assert_eq!(db.search("ridge", 10).unwrap().len(), 2);
        assert!(db.sync_jobs().unwrap().is_empty());
    }

    #[test]
    fn committed_contact_and_event_survive_abrupt_process_exit() {
        const CHILD: &str = "FATHOMLOGGER_CRASH_TEST_PATH";
        if let Some(path) = std::env::var_os(CHILD) {
            let mut db = SqliteLogbook::open(path).unwrap();
            db.insert_qso(&sample()).unwrap();
            // Skip connection destructors and the normal close checkpoint.
            std::process::exit(42);
        }
        let file = TempDb::new();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::committed_contact_and_event_survive_abrupt_process_exit",
            ])
            .env(CHILD, &file.path)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(42));
        let db = file.open();
        let level: i64 = db
            .conn
            .pragma_query_value(None, "synchronous", |r| r.get(0))
            .unwrap();
        assert_eq!(level, 2);
        let rows = events(&db);
        assert_eq!(rows.len(), 1);
        assert_eq!(
            db.search("ridge", 10).unwrap()[0].id,
            Some(QsoId(rows[0].2))
        );
    }

    fn counts(done: field::FieldImport) -> (usize, usize) {
        assert_eq!((done.updated, done.conflicts), (0, 0));
        (done.added, done.unchanged)
    }

    #[test]
    fn field_laptops_converge_after_restarts_and_duplicate_delivery() {
        let (a, b) = (TempDb::new(), TempDb::new());
        let key = [5; 32];
        let mut left = a.open();
        let mut right = b.open();
        left.insert_qso(&sample()).unwrap();
        left.save_field(&[9; 32], [99; 16], sample()).unwrap();
        for i in 0..50 {
            let db = if i % 2 == 0 { &mut left } else { &mut right };
            let mut q = sample();
            q.comment = Some(format!("ridge {i}"));
            let id = db.save_field(&key, [i; 16], q.clone()).unwrap();
            assert_eq!(db.save_field(&key, [i; 16], q).unwrap(), id);
        }
        let old = left.export_field(&key).unwrap();
        let other = right.export_field(&key).unwrap();
        assert!(left.verify_field(&key, &other).is_err());
        drop(left);
        let mut left = a.open();
        assert_eq!(counts(left.import_field(&key, &other).unwrap()), (25, 0));
        assert_eq!(counts(right.import_field(&key, &old).unwrap()), (25, 0));
        drop(right);
        let mut right = b.open();
        for _ in 0..2 {
            assert_eq!(counts(right.import_field(&key, &old).unwrap()), (0, 25));
            assert_eq!(counts(left.import_field(&key, &other).unwrap()), (0, 25));
        }
        let final_log = right.export_field(&key).unwrap();
        left.verify_field(&key, &final_log).unwrap();
        right
            .verify_field(&key, &left.export_field(&key).unwrap())
            .unwrap();
        assert_eq!(right.search("ridge", 100).unwrap().len(), 50);
        assert!(right.sync_jobs().unwrap().is_empty());
        let spare = TempDb::new();
        let mut restored = spare.open();
        restored.import_field(&key, &old).unwrap();
        assert!(restored.verify_field(&key, &final_log).is_err());
        assert_eq!(
            counts(restored.import_field(&key, &final_log).unwrap()),
            (25, 25)
        );
        drop(restored);
        spare.open().verify_field(&key, &final_log).unwrap();
    }

    #[test]
    fn damaged_field_snapshots_leave_no_partial_import_and_a_conflict_blocks_only_itself() {
        let key = [4; 32];
        let mut a = SqliteLogbook::open_in_memory().unwrap();
        let mut b = SqliteLogbook::open_in_memory().unwrap();
        a.save_field(&key, [1; 16], sample()).unwrap();
        a.save_field(&key, [2; 16], sample()).unwrap();
        let mut changed = sample();
        changed.comment = Some("different".into());
        b.save_field(&key, [2; 16], changed).unwrap();
        assert!(b.save_field(&key, [2; 16], sample()).is_err());
        let mut data = a.export_field(&key).unwrap();
        let done = b.import_field(&key, &data).unwrap();
        assert_eq!((done.added, done.unchanged, done.conflicts), (1, 1, 1));
        assert!(b.verify_field(&key, &data).is_err());
        assert_eq!(events(&b).len(), 2);
        assert_eq!(b.search("different", 10).unwrap().len(), 1);
        let mut fresh = SqliteLogbook::open_in_memory().unwrap();
        assert!(fresh.import_field(&[8; 32], &data).is_err());
        assert!(fresh.import_field(&key, &data[..15]).is_err());
        data[30] ^= 1;
        assert!(fresh.import_field(&key, &data).is_err());
        assert!(events(&fresh).is_empty());
    }

    #[test]
    fn wal_fts_and_a_reopen_keep_the_application_field() {
        let file = TempDb::new();
        let id = {
            let mut db = file.open();
            assert_eq!(db.journal_mode().unwrap(), "wal");
            let id = db.insert_qso(&sample()).unwrap();
            let found = db.search("ridge", 10).unwrap();
            assert_eq!(found.len(), 1);
            assert_eq!(db.search("N0C", 10).unwrap()[0].id, Some(id));
            assert_eq!(db.search("US-9998", 10).unwrap().len(), 1);
            let mut off = sample();
            off.band = Some(Band::M40);
            assert!(db.insert_qso(&off).is_err());
            db.upsert_park(&ParkRef::parse("US-9998").unwrap(), "Example Ridge", "FN31")
                .unwrap();
            assert_eq!(
                db.park(&ParkRef::parse("US-9998").unwrap())
                    .unwrap()
                    .unwrap()
                    .name,
                "Example Ridge"
            );
            db.upsert_summit(&SummitRef::parse("W1/XX-001").unwrap(), "Example", "XX")
                .unwrap();
            assert!(db
                .summit(&SummitRef::parse("W1/XX-001").unwrap())
                .unwrap()
                .is_some());
            id
        };
        let db = file.open();
        let stored = db.get_qso(id).unwrap().unwrap();
        assert!(stored
            .adif_fields
            .iter()
            .any(|field| field.name == "APP_FATHOMLOGGER_RIG" && field.value == "home"));
        assert_eq!(db.search("US-9998", 5).unwrap().len(), 1);
    }

    #[test]
    fn a_sync_job_survives_a_reload_of_the_queue() {
        let file = TempDb::new();
        let db = file.open();
        let mut queue = SyncQueue::with_policy(1_000, 3, 5_000);
        let id = queue.enqueue(
            SyncTarget::Lotw,
            SyncSubject::Qso(QsoId(4)),
            "<CALL:6>N0CALL<EOR>",
            0,
        );
        queue.begin(id, 0).unwrap();
        queue.fail_transient(id, 10, "timeout").unwrap();
        for job in queue.jobs() {
            db.save_sync_job(job).unwrap();
        }
        let loaded = SyncQueue::load(db.sync_jobs().unwrap());
        assert_eq!(loaded.jobs()[0].state, SyncState::RetryWait);
        assert_eq!(loaded.jobs()[0].attempts, 1);
        assert_eq!(loaded.due(1_010), vec![id]);
    }

    #[test]
    fn target_switches_and_job_batches_survive_a_restart() {
        let file = TempDb::new();
        let mut db = file.open();
        assert!(LogbookStore::sync_targets(&db).unwrap().is_empty());
        db.set_sync_target(SyncTarget::Lotw, Some(5)).unwrap();
        db.set_sync_target(SyncTarget::Qrz, Some(6)).unwrap();
        db.set_sync_target(SyncTarget::Qrz, None).unwrap();
        let mut queue = SyncQueue::new();
        let done = queue.refresh(
            SyncTarget::Lotw,
            &[(QsoId(1), Some("a".into())), (QsoId(2), Some("b".into()))],
            0,
        );
        let saved: Vec<_> = done
            .saved
            .iter()
            .map(|id| queue.job(*id).unwrap().clone())
            .collect();
        db.save_sync_jobs(&saved, &[]).unwrap();
        let gone = queue.refresh(SyncTarget::Lotw, &[(QsoId(2), None)], 1);
        db.save_sync_jobs(&[], &gone.withdrawn).unwrap();
        drop(db);

        let db = file.open();
        assert_eq!(
            LogbookStore::sync_targets(&db).unwrap(),
            vec![(SyncTarget::Lotw, 5)]
        );
        let jobs = LogbookStore::sync_jobs(&db).unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].subject, SyncSubject::Qso(QsoId(1)));
    }

    #[test]
    fn a_replayed_event_leaves_one_contact_across_reconnects_and_restarts() {
        let file = TempDb::new();
        let key = SourceKey::event("wsjtx-qso-00c0ffee00c0ffee").unwrap();
        let first = file.open().insert_qso_once(&key, &sample()).unwrap();
        assert!(first.inserted());
        // The bus reconnects and replays the event twice.
        let mut db = file.open();
        for _ in 0..2 {
            assert_eq!(
                db.insert_qso_once(&key, &sample()).unwrap(),
                Saved::AlreadyStored {
                    id: first.id(),
                    differs: false
                }
            );
        }
        assert_eq!(db.search("", 10).unwrap().len(), 1);
        assert_eq!(events(&db).len(), 1);
    }

    #[test]
    fn a_replay_with_different_content_is_flagged_and_changes_nothing() {
        let mut db = SqliteLogbook::open_in_memory().unwrap();
        let key = SourceKey::fingerprint(&sample());
        let id = db.insert_qso_once(&key, &sample()).unwrap().id();
        let mut edited = sample();
        edited.comment = Some("lake trail".into());
        assert_eq!(
            db.insert_qso_once(&key, &edited).unwrap(),
            Saved::AlreadyStored { id, differs: true }
        );
        assert_eq!(
            db.get_qso(id).unwrap().unwrap().comment.as_deref(),
            Some("ridge trail")
        );
        // Held once, however often it is replayed, until dismissed.
        db.insert_qso_once(&key, &edited).unwrap();
        let held = db.reviews().unwrap();
        assert_eq!(held.len(), 1);
        assert_eq!((held[0].stored, &held[0].key), (id, &key));
        assert_eq!(held[0].offered.comment.as_deref(), Some("lake trail"));
        assert!(db.dismiss_review(held[0].id).unwrap());
        assert!(!db.dismiss_review(held[0].id).unwrap());
        assert!(db.reviews().unwrap().is_empty());
        assert_eq!(db.search("", 10).unwrap().len(), 1);
    }

    #[test]
    fn distinct_keys_store_distinct_contacts_and_plain_inserts_are_unaffected() {
        let mut db = SqliteLogbook::open_in_memory().unwrap();
        let a = SourceKey::event("a").unwrap();
        let b = SourceKey::event("b").unwrap();
        assert!(db.insert_qso_once(&a, &sample()).unwrap().inserted());
        assert!(db.insert_qso_once(&b, &sample()).unwrap().inserted());
        db.insert_qso(&sample()).unwrap();
        assert_eq!(db.search("", 10).unwrap().len(), 3);
    }

    #[test]
    fn a_failed_insert_records_no_source_key() {
        let mut db = SqliteLogbook::open_in_memory().unwrap();
        let key = SourceKey::event("bad").unwrap();
        let mut bad = sample();
        bad.freq_hz = Some(7_030_000); // off the 20 m band
        assert!(db.insert_qso_once(&key, &bad).is_err());
        let rows: i64 = db
            .conn
            .query_row("SELECT COUNT(*) FROM qso_sources", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0);
        assert!(db.insert_qso_once(&key, &sample()).unwrap().inserted());
    }

    #[test]
    fn a_log_of_a_newer_version_is_refused_and_left_alone() {
        let dir = TempDb::new();
        let mut db = dir.open();
        db.insert_qso(&sample()).unwrap();
        let next = MIGRATIONS.len() as i64 + 1;
        db.conn
            .execute(
                "INSERT INTO schema_migrations VALUES (?1, 'applied')",
                [next],
            )
            .unwrap();
        drop(db);
        let refused = SqliteLogbook::open(&dir.path).err().unwrap();
        assert!(refused.to_string().contains("newer"), "{refused}");
        let conn = Connection::open(&dir.path).unwrap();
        assert_eq!(schema(&conn).unwrap(), next);
    }

    #[test]
    fn programs_that_write_at_once_wait_for_each_other() {
        let dir = TempDb::new();
        // Each makes the log when it finds none, and both may find none.
        let writers: Vec<_> = (0..4)
            .map(|writer| {
                let path = dir.path.clone();
                std::thread::spawn(move || {
                    let mut db = SqliteLogbook::open(&path).unwrap();
                    for n in 0..25 {
                        let mut qso = sample();
                        qso.time_on = UtcTime::new(writer, n, 0).unwrap();
                        let key = SourceKey::fingerprint(&qso);
                        db.insert_qso_once(&key, &qso).unwrap();
                    }
                })
            })
            .collect();
        for writer in writers {
            writer.join().unwrap();
        }
        assert_eq!(dir.open().contacts().unwrap().len(), 100);
    }

    #[test]
    fn a_log_from_before_source_keys_upgrades_in_place() {
        let file = TempDb::new();
        {
            let mut conn = Connection::open(&file.path).unwrap();
            conn.execute_batch(
                "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL)",
            )
            .unwrap();
            for (i, script) in MIGRATIONS[..3].iter().enumerate() {
                let tx = conn.transaction().unwrap();
                tx.execute_batch(script).unwrap();
                tx.execute(
                    "INSERT INTO schema_migrations VALUES (?1, 'applied')",
                    params![i as i64 + 1],
                )
                .unwrap();
                tx.commit().unwrap();
            }
            insert(&conn, &sample()).unwrap();
        }
        let mut db = file.open();
        assert_eq!(db.search("", 10).unwrap().len(), 1);
        let key = SourceKey::event("after-upgrade").unwrap();
        assert!(db.insert_qso_once(&key, &sample()).unwrap().inserted());
        assert!(!db.insert_qso_once(&key, &sample()).unwrap().inserted());
        assert_eq!(db.search("", 10).unwrap().len(), 2);
    }

    #[test]
    fn a_log_with_the_old_pota_queue_opens_without_it() {
        let file = TempDb::new();
        {
            let mut conn = Connection::open(&file.path).unwrap();
            conn.execute_batch(
                "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL)",
            )
            .unwrap();
            for (i, script) in MIGRATIONS[..14].iter().enumerate() {
                let tx = conn.transaction().unwrap();
                tx.execute_batch(script).unwrap();
                tx.execute(
                    "INSERT INTO schema_migrations VALUES (?1, 'applied')",
                    params![i as i64 + 1],
                )
                .unwrap();
                tx.commit().unwrap();
            }
            insert(&conn, &sample()).unwrap();
            conn.execute_batch(
                "INSERT INTO sync_targets (target, enabled_at_ms) VALUES ('lotw', 5), ('pota', 6);
                 INSERT INTO sync_jobs (target, qso_id, state, attempts, max_attempts, next_attempt_ms, payload)
                 VALUES ('lotw', 1, 'pending', 0, 3, 0, 'a'), ('pota', 1, 'pending', 0, 3, 0, 'a');",
            )
            .unwrap();
        }
        let db = file.open();
        assert_eq!(
            LogbookStore::sync_targets(&db).unwrap(),
            vec![(SyncTarget::Lotw, 5)]
        );
        let jobs = LogbookStore::sync_jobs(&db).unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].target, SyncTarget::Lotw);
        assert_eq!(db.search("", 10).unwrap().len(), 1, "the contact stays");
    }

    #[test]
    fn the_second_wsjtx_datagram_fills_gaps_without_a_review() {
        let mut db = SqliteLogbook::open_in_memory().unwrap();
        let key = SourceKey::event("wsjtx-qso-pair").unwrap();
        let mut udp = sample();
        udp.grid = None;
        udp.comment = None;
        udp.adif_fields.clear();
        let id = db.insert_qso_once(&key, &udp).unwrap().id();
        let mut adif = sample();
        adif.freq_hz = None;
        assert_eq!(db.insert_qso_once(&key, &adif).unwrap(), Saved::Filled(id));
        let stored = db.get_qso(id).unwrap().unwrap();
        assert_eq!(stored.freq_hz, Some(14_025_000), "stored value kept");
        assert_eq!(stored.grid.as_ref().map(Grid::as_str), Some("FN31"));
        assert_eq!(
            stored.adif_fields,
            sample().adif_fields,
            "lossless record kept"
        );
        assert_eq!(
            db.search("FN31", 10).unwrap().len(),
            1,
            "index follows the fill"
        );
        assert!(db.reviews().unwrap().is_empty());
        assert_eq!(events(&db).len(), 1);
        // Both datagrams again: nothing changes.
        for offer in [&udp, &adif] {
            assert_eq!(
                db.insert_qso_once(&key, offer).unwrap(),
                Saved::AlreadyStored { id, differs: false }
            );
        }
    }

    #[test]
    fn edits_deletions_and_restores_are_revisions_that_survive_a_reopen() {
        let file = TempDb::new();
        let key = SourceKey::event("wsjtx-qso-00c0ffee00c0ffee").unwrap();
        let id = file.open().insert_qso_once(&key, &sample()).unwrap().id();
        let mut db = file.open();

        let mut edited = sample();
        edited.comment = Some("lower trail".into());
        assert_eq!(
            db.change_qso(&QsoChange::Update(id, Box::new(edited.clone())))
                .unwrap(),
            Changed::Revision(2)
        );
        // Saving the same values again records nothing.
        assert_eq!(
            db.change_qso(&QsoChange::Update(id, Box::new(edited)))
                .unwrap(),
            Changed::Unchanged
        );
        let stored = db.get_qso(id).unwrap().unwrap();
        assert_eq!(stored.comment.as_deref(), Some("lower trail"));
        assert_eq!(
            stored.adif_fields,
            sample().adif_fields,
            "the original record is kept"
        );
        assert_eq!(db.search("lower", 10).unwrap().len(), 1);

        assert_eq!(
            db.change_qso(&QsoChange::Delete(id)).unwrap(),
            Changed::Revision(3)
        );
        assert_eq!(db.get_qso(id).unwrap(), None);
        assert!(db.search("", 10).unwrap().is_empty());
        assert!(db.search("lower", 10).unwrap().is_empty());
        assert!(db.contacts().unwrap().is_empty());
        assert_eq!(db.deleted(10).unwrap()[0].id, Some(id));
        // Neither an edit nor a second delete reaches a deleted contact,
        // and a replay of the same event does not bring it back.
        assert!(db.change_qso(&QsoChange::Delete(id)).is_err());
        assert!(db
            .change_qso(&QsoChange::Update(id, Box::new(sample())))
            .is_err());
        assert!(!db.insert_qso_once(&key, &sample()).unwrap().inserted());
        assert!(db.contacts().unwrap().is_empty());
        drop(db);

        let mut db = file.open();
        assert_eq!(
            db.change_qso(&QsoChange::Restore(id)).unwrap(),
            Changed::Revision(4)
        );
        assert!(db.change_qso(&QsoChange::Restore(id)).is_err());
        let back = db.contacts().unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].id, Some(id), "a restore keeps the original id");
        assert!(db.deleted(10).unwrap().is_empty());

        let history = db.revisions(id).unwrap();
        let kinds: Vec<_> = history.iter().map(|r| (r.revision, r.kind)).collect();
        assert_eq!(
            kinds,
            [
                (2, ChangeKind::Edit),
                (3, ChangeKind::Delete),
                (4, ChangeKind::Restore)
            ]
        );
        assert_eq!(history[0].before.comment.as_deref(), Some("ridge trail"));
        assert_eq!(
            history[0].after.as_ref().unwrap().comment.as_deref(),
            Some("lower trail")
        );
        assert!(history[1].after.is_none());
        assert_eq!(events(&db).len(), 1, "still one contact identity");
    }

    #[test]
    fn an_unknown_or_invalid_change_is_refused_and_records_nothing() {
        let mut db = SqliteLogbook::open_in_memory().unwrap();
        assert!(db.change_qso(&QsoChange::Delete(QsoId(99))).is_err());
        let id = db.insert_qso(&sample()).unwrap();
        let mut bad = sample();
        bad.freq_hz = Some(7_030_000);
        assert!(db
            .change_qso(&QsoChange::Update(id, Box::new(bad)))
            .is_err());
        assert!(db.revisions(id).unwrap().is_empty());
        assert_eq!(db.get_qso(id).unwrap().unwrap().freq_hz, Some(14_025_000));
    }

    #[test]
    fn several_changes_store_all_or_none() {
        let mut db = SqliteLogbook::open_in_memory().unwrap();
        let first = db.insert_qso(&sample()).unwrap();
        let mut other = sample();
        other.time_on = UtcTime::parse_adif("195000").unwrap();
        let second = db.insert_qso(&other).unwrap();
        let mut fixed = sample();
        fixed.comment = Some("fixed".into());

        // The second delete names a contact that is not there: nothing changes.
        let refused = db.change_qsos(&[
            QsoChange::Update(first, Box::new(fixed.clone())),
            QsoChange::Delete(QsoId(99)),
        ]);
        assert!(refused.is_err());
        assert!(db.revisions(first).unwrap().is_empty());
        assert_eq!(
            db.get_qso(first).unwrap().unwrap().comment.as_deref(),
            Some("ridge trail")
        );

        let done = db
            .change_qsos(&[
                QsoChange::Update(first, Box::new(fixed)),
                QsoChange::Delete(second),
            ])
            .unwrap();
        assert_eq!(done, [Changed::Revision(2), Changed::Revision(2)]);
        assert_eq!(
            db.get_qso(first).unwrap().unwrap().comment.as_deref(),
            Some("fixed")
        );
        assert!(db.get_qso(second).unwrap().is_none());
    }
}
