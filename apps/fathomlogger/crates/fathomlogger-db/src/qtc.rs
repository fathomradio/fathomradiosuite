//! QTC series of a contest. See `sql/014_qtcs.sql`.

use fathomlogger_core::{Band, QtcLine, QtcSeries, StoreError, UtcDate, UtcTime};
use rusqlite::types::Type;
use rusqlite::{params, Connection, Row};

use crate::sql;

/// Store a series, or change the one with its id.
pub(crate) fn save(conn: &Connection, s: &QtcSeries) -> Result<i64, StoreError> {
    s.check().map_err(StoreError::Storage)?;
    let reports: Vec<String> = s
        .lines
        .iter()
        .map(|l| format!("{} {} {}", l.time, l.call, l.number))
        .collect();
    conn.execute(
        "INSERT INTO qtc_series (id, contest_id, callsign, sent, qso_date, time_on, freq_hz,
                                 band, mode, number, reports)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT (id) DO UPDATE SET contest_id = excluded.contest_id,
             callsign = excluded.callsign, sent = excluded.sent, qso_date = excluded.qso_date,
             time_on = excluded.time_on, freq_hz = excluded.freq_hz, band = excluded.band,
             mode = excluded.mode, number = excluded.number, reports = excluded.reports",
        params![
            (s.id > 0).then_some(s.id),
            s.contest_id.trim(),
            s.call.trim().to_ascii_uppercase(),
            s.sent,
            s.date.to_adif(),
            s.time.to_adif(),
            s.freq_hz.and_then(|hz| i64::try_from(hz).ok()),
            s.band.map(Band::as_adif),
            s.mode,
            s.number,
            reports.join("\n"),
        ],
    )
    .map_err(sql)?;
    Ok(if s.id > 0 {
        s.id
    } else {
        conn.last_insert_rowid()
    })
}

/// Every series of a contest, the oldest first.
pub(crate) fn all(conn: &Connection, contest_id: &str) -> Result<Vec<QtcSeries>, StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT id, contest_id, callsign, sent, qso_date, time_on, freq_hz, band, mode,
                    number, reports
             FROM qtc_series WHERE contest_id = ?1 ORDER BY qso_date, time_on, id",
        )
        .map_err(sql)?;
    let rows = stmt.query_map([contest_id.trim()], read).map_err(sql)?;
    rows.collect::<Result<_, _>>().map_err(sql)
}

fn read(row: &Row<'_>) -> rusqlite::Result<QtcSeries> {
    let wrong = |column: usize, why: String| {
        rusqlite::Error::FromSqlConversionFailure(column, Type::Text, why.into())
    };
    let text = |column: usize| row.get::<_, String>(column);
    let mut lines: Vec<QtcLine> = Vec::new();
    for report in text(10)?.lines() {
        lines.push(QtcLine::read(report, None).map_err(|e| wrong(10, e))?);
    }
    let band = row.get::<_, Option<String>>(7)?;
    Ok(QtcSeries {
        id: row.get(0)?,
        contest_id: text(1)?,
        call: text(2)?,
        sent: row.get(3)?,
        date: UtcDate::parse_adif(&text(4)?).map_err(|e| wrong(4, e.to_string()))?,
        time: UtcTime::parse_adif(&text(5)?).map_err(|e| wrong(5, e.to_string()))?,
        freq_hz: row
            .get::<_, Option<i64>>(6)?
            .and_then(|hz| u64::try_from(hz).ok()),
        band: band
            .map(|b| Band::parse(&b).map_err(|e| wrong(7, e.to_string())))
            .transpose()?,
        mode: text(8)?,
        number: row.get(9)?,
        lines,
    })
}

pub(crate) fn delete(conn: &Connection, id: i64) -> Result<(), StoreError> {
    conn.execute("DELETE FROM qtc_series WHERE id = ?1", [id])
        .map(|_| ())
        .map_err(sql)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SqliteLogbook;
    use fathomlogger_core::LogbookStore;

    #[test]
    fn a_series_is_stored_changed_and_deleted() {
        let mut db = SqliteLogbook::open_in_memory().unwrap();
        let mut series = QtcSeries {
            id: 0,
            contest_id: "WAE-CW".into(),
            call: "DL1ABC".into(),
            sent: true,
            date: UtcDate::parse_adif("20270814").unwrap(),
            time: UtcTime::parse_adif("102800").unwrap(),
            freq_hz: Some(21_011_000),
            band: Some(Band::M15),
            mode: "CW".into(),
            number: 1,
            lines: vec![QtcLine::read("0932 S50ABC 112", None).unwrap()],
        };
        series.id = db.save_qtc(&series).unwrap();
        assert_eq!(db.qtcs("wae-cw").unwrap(), [series.clone()]);
        assert!(db.qtcs("WAE-SSB").unwrap().is_empty());
        series
            .lines
            .push(QtcLine::read("0933 F5ABC 4", None).unwrap());
        assert_eq!(db.save_qtc(&series).unwrap(), series.id);
        assert_eq!(db.qtcs("WAE-CW").unwrap(), [series.clone()]);
        series
            .lines
            .push(QtcLine::read("0934 DL1ABC 4", None).unwrap());
        assert!(db.save_qtc(&series).is_err(), "its own contact");
        db.delete_qtc(series.id).unwrap();
        assert!(db.qtcs("WAE-CW").unwrap().is_empty());
    }
}
