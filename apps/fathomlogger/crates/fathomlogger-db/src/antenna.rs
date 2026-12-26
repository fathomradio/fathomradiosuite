//! Antennas in use and the signals received from them. See
//! `sql/013_antennas.sql`.

use fathomlogger_core::{AntennaStay, Band, Signal, StoreError, SIGNAL_KEEP_MS};
use rusqlite::{params, Connection};

use crate::sql;

/// Bring `stay` up to date by its beginning, and add `signals`. One already
/// kept changes nothing. What is older than [`SIGNAL_KEEP_MS`] goes.
pub(crate) fn keep(
    conn: &mut Connection,
    stay: Option<&AntennaStay>,
    signals: &[Signal],
    now_ms: i64,
) -> Result<(), StoreError> {
    let tx = conn.transaction().map_err(sql)?;
    if let Some(s) = stay {
        tx.execute(
            "INSERT INTO antenna_stays (from_ms, to_ms, antenna) VALUES (?1, ?2, ?3)
             ON CONFLICT (from_ms) DO UPDATE SET to_ms = excluded.to_ms, antenna = excluded.antenna",
            params![s.from_ms, s.to_ms, s.antenna],
        )
        .map_err(sql)?;
    }
    for s in signals {
        tx.execute(
            "INSERT OR IGNORE INTO signals (callsign, reporter, band, mode, at_ms, db, antenna)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                s.call,
                s.reporter,
                s.band.as_adif(),
                s.mode,
                s.at_ms,
                s.db,
                s.antenna
            ],
        )
        .map_err(sql)?;
    }
    let oldest = now_ms - SIGNAL_KEEP_MS;
    tx.execute("DELETE FROM signals WHERE at_ms < ?1", [oldest])
        .map_err(sql)?;
    tx.execute("DELETE FROM antenna_stays WHERE to_ms < ?1", [oldest])
        .map_err(sql)?;
    tx.commit().map_err(sql)
}

/// The stays that ended since `since_ms`, the newest first.
pub(crate) fn stays(conn: &Connection, since_ms: i64) -> Result<Vec<AntennaStay>, StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT antenna, from_ms, to_ms FROM antenna_stays WHERE to_ms >= ?1
             ORDER BY from_ms DESC",
        )
        .map_err(sql)?;
    let rows = stmt
        .query_map([since_ms], |row| {
            Ok(AntennaStay {
                antenna: row.get(0)?,
                from_ms: row.get(1)?,
                to_ms: row.get(2)?,
            })
        })
        .map_err(sql)?;
    rows.collect::<Result<_, _>>().map_err(sql)
}

/// The signals since `since_ms`, the oldest first.
pub(crate) fn signals(conn: &Connection, since_ms: i64) -> Result<Vec<Signal>, StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT callsign, reporter, band, mode, at_ms, db, antenna FROM signals
             WHERE at_ms >= ?1 ORDER BY at_ms",
        )
        .map_err(sql)?;
    let mut rows = stmt.query([since_ms]).map_err(sql)?;
    let mut found = Vec::new();
    while let Some(row) = rows.next().map_err(sql)? {
        let band: String = row.get(2).map_err(sql)?;
        found.push(Signal {
            call: row.get(0).map_err(sql)?,
            reporter: row.get(1).map_err(sql)?,
            band: Band::parse(&band).map_err(|e| StoreError::Storage(e.to_string()))?,
            mode: row.get(3).map_err(sql)?,
            at_ms: row.get(4).map_err(sql)?,
            db: row.get(5).map_err(sql)?,
            antenna: row.get(6).map_err(sql)?,
        });
    }
    Ok(found)
}

pub(crate) fn forget(conn: &Connection) -> Result<(), StoreError> {
    conn.execute_batch("DELETE FROM signals; DELETE FROM antenna_stays;")
        .map_err(sql)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SqliteLogbook;
    use fathomlogger_core::LogbookStore;

    #[test]
    fn antennas_and_signals_are_kept_once_and_forgotten() {
        let mut db = SqliteLogbook::open_in_memory().unwrap();
        let start = SIGNAL_KEEP_MS;
        let stay = |to_ms| AntennaStay {
            antenna: "Beam".into(),
            from_ms: start,
            to_ms,
        };
        let signal = |at_ms, db| Signal {
            call: "N0CALL".into(),
            reporter: "K1ABC".into(),
            band: Band::M20,
            mode: "FT8".into(),
            at_ms,
            db,
            antenna: "Beam".into(),
        };
        db.keep_antenna(Some(&stay(start)), &[signal(start, -5)], start)
            .unwrap();
        // The same report again, and the stay goes on.
        let again = [signal(start, -9), signal(start + 1, 3)];
        db.keep_antenna(Some(&stay(start + 5)), &again, start + 5)
            .unwrap();
        assert_eq!(db.antenna_stays(0).unwrap(), [stay(start + 5)]);
        assert_eq!(
            db.signals(0).unwrap(),
            [signal(start, -5), signal(start + 1, 3)]
        );
        assert_eq!(db.signals(start + 1).unwrap().len(), 1);
        db.keep_antenna(None, &[], start + 1 + SIGNAL_KEEP_MS)
            .unwrap();
        assert_eq!(db.signals(0).unwrap(), [signal(start + 1, 3)]);
        db.forget_antennas().unwrap();
        assert!(db.signals(0).unwrap().is_empty() && db.antenna_stays(0).unwrap().is_empty());
    }
}
