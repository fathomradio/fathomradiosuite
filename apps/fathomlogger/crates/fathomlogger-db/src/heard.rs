//! Heard stations and what other apps report. See `sql/010_heard.sql` and
//! `sql/011_happened.sql`.

use fathomlogger_core::{
    Band, Callsign, Happened, Heard, HistoryQuery, Mode, ModeFamily, StoreError, HEARD_KEEP_MS,
    STAY_GAP_MS, STAY_TOLERANCE_HZ,
};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Rows};

use crate::sql;

/// Add `heard`, or stretch the stay it belongs to. A replayed report changes
/// nothing. Stays older than [`HEARD_KEEP_MS`] before `now_ms` go.
pub(crate) fn keep(conn: &mut Connection, heard: &[Heard], now_ms: i64) -> Result<(), StoreError> {
    let tx = conn.transaction().map_err(sql)?;
    for h in heard {
        let stay: Option<(i64, i64, i64)> = tx
            .query_row(
                "SELECT id, first_ms, last_ms FROM heard
                 WHERE callsign = ?1 AND source = ?2 AND reporter = ?3
                   AND abs(freq_hz - ?4) <= ?5 AND ?6 <= last_ms + ?8 AND ?7 >= first_ms - ?8
                 ORDER BY last_ms DESC LIMIT 1",
                params![
                    h.call.as_str(),
                    h.source,
                    h.reporter,
                    h.freq_hz as i64,
                    STAY_TOLERANCE_HZ as i64,
                    h.first_ms,
                    h.last_ms,
                    STAY_GAP_MS
                ],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(sql)?;
        let mode = h.mode.as_ref().map(Mode::as_adif);
        match stay {
            // The newest report says what the station is doing now.
            Some((id, first, last)) if h.last_ms > last => tx.execute(
                "UPDATE heard SET first_ms = ?2, last_ms = ?3, freq_hz = ?4, band = ?5,
                     mode = COALESCE(?6, mode), comment = ?7 WHERE id = ?1",
                params![
                    id,
                    first.min(h.first_ms),
                    h.last_ms,
                    h.freq_hz as i64,
                    h.band().map(|b| b.as_adif()),
                    mode,
                    h.comment
                ],
            ),
            Some((id, first, _)) if h.first_ms < first => tx.execute(
                "UPDATE heard SET first_ms = ?2 WHERE id = ?1",
                params![id, h.first_ms],
            ),
            Some(_) => Ok(0),
            None => tx.execute(
                "INSERT INTO heard (source, reporter, callsign, freq_hz, band, mode, comment,
                     first_ms, last_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    h.source,
                    h.reporter,
                    h.call.as_str(),
                    h.freq_hz as i64,
                    h.band().map(|b| b.as_adif()),
                    mode,
                    h.comment,
                    h.first_ms,
                    h.last_ms
                ],
            ),
        }
        .map_err(sql)?;
    }
    tx.execute(
        "DELETE FROM heard WHERE last_ms < ?1",
        params![now_ms - HEARD_KEEP_MS],
    )
    .map_err(sql)?;
    tx.commit().map_err(sql)
}

/// The modes counted as phone, as a JSON list.
fn phone() -> String {
    r#"["SSB","USB","LSB","FM","AM","DIGITALVOICE"]"#.into()
}

/// The rows a log search also finds here. `None` when it can find none: the
/// search is not finished, or asks for something only a contact has.
fn filter(query: &str) -> Option<(String, Vec<String>)> {
    let q = HistoryQuery::parse(query)?;
    if q.station.is_some() || q.operator.is_some() || !q.contact.is_empty() {
        return None;
    }
    let (mut text, mut values) = (String::from("1"), Vec::new());
    // Only these fixed expressions enter SQL. Values are always bound.
    let mut add = |clause: &str, value: String| {
        text.push_str(" AND ");
        text.push_str(clause);
        values.push(value);
    };
    for word in q.words {
        // Tokens hold only letters, digits, - and /, so none is a wildcard.
        add(
            // A file name is searched by its parts, as the words are.
            "' ' || callsign || ' ' || reporter || ' '
                 || replace(replace(comment, '.', ' '), '_', ' ') LIKE '% ' || ? || '%'",
            word,
        );
    }
    for (clause, value) in [
        // A checked call holds letters, digits, / and *, which GLOB also uses.
        ("callsign GLOB ?", q.call),
        ("band = ?", q.band),
        ("mode = ?", q.mode),
    ] {
        if let Some(value) = value {
            add(clause, value);
        }
    }
    match q.family {
        Some(ModeFamily::Phone) => add("mode IN (SELECT value FROM json_each(?))", phone()),
        Some(_) => add(
            "mode NOT IN ('', 'CW') AND mode NOT IN (SELECT value FROM json_each(?))",
            phone(),
        ),
        None => {}
    }
    // Minutes since 1970. A stay is found by any minute or day it touches.
    let minute = q
        .minute
        .and_then(|m| Some(m[..2].parse::<i64>().ok()? * 60 + m[2..].parse::<i64>().ok()?));
    let day = q.date.map(|d| match d.len() {
        8 => format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..]),
        6 => format!("{}-{}", &d[..4], &d[4..6]),
        _ => d,
    });
    // A month or year holds many days, and a stay is short, so either end
    // of it will do.
    let day = match day {
        Some(part) if part.len() < 10 => {
            add(
                "strftime('%Y-%m-%d', first_ms / 1000, 'unixepoch') || ' '
                 || strftime('%Y-%m-%d', last_ms / 1000, 'unixepoch') LIKE '%' || ? || '-%'",
                part,
            );
            None
        }
        day => day,
    };
    match (day, minute) {
        (Some(day), Some(minute)) => add(
            "(SELECT strftime('%s', ?) / 60) BETWEEN first_ms / 60000 AND last_ms / 60000",
            format!("{day} {:02}:{:02}", minute / 60, minute % 60),
        ),
        (Some(day), None) => add(
            "(SELECT strftime('%s', ?) / 86400) BETWEEN first_ms / 86400000 AND last_ms / 86400000",
            day,
        ),
        (None, Some(minute)) => add(
            "(CAST(? AS INTEGER) - (first_ms / 60000) % 1440 + 1440) % 1440
                 <= last_ms / 60000 - first_ms / 60000",
            minute.to_string(),
        ),
        (None, None) => {}
    }
    Some((text, values))
}

pub(crate) fn search(
    conn: &Connection,
    query: &str,
    limit: usize,
) -> Result<Vec<Heard>, StoreError> {
    let Some((clause, mut values)) = filter(query) else {
        return Ok(Vec::new());
    };
    values.push(limit.to_string());
    let mut stmt = conn
        .prepare(&format!(
            "SELECT source, reporter, callsign, freq_hz, mode, comment, first_ms, last_ms
             FROM heard WHERE {clause} ORDER BY last_ms DESC, id DESC LIMIT ?"
        ))
        .map_err(sql)?;
    let rows = stmt.query(params_from_iter(values)).map_err(sql)?;
    read(rows)
}

/// See `LogbookStore::heard_between`.
pub(crate) fn between(
    conn: &Connection,
    from_ms: i64,
    to_ms: i64,
    limit: usize,
) -> Result<Vec<Heard>, StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT source, reporter, callsign, freq_hz, mode, comment, first_ms, last_ms
             FROM heard WHERE last_ms >= ?1 AND first_ms < ?2 ORDER BY first_ms, id LIMIT ?3",
        )
        .map_err(sql)?;
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let rows = stmt.query(params![from_ms, to_ms, limit]).map_err(sql)?;
    read(rows)
}

fn read(mut rows: Rows<'_>) -> Result<Vec<Heard>, StoreError> {
    let mut found = Vec::new();
    while let Some(row) = rows.next().map_err(sql)? {
        let call: String = row.get(2).map_err(sql)?;
        let mode: Option<String> = row.get(4).map_err(sql)?;
        found.push(Heard {
            source: row.get(0).map_err(sql)?,
            reporter: row.get(1).map_err(sql)?,
            call: Callsign::parse(&call).map_err(|e| StoreError::Storage(e.to_string()))?,
            freq_hz: row.get::<_, i64>(3).map_err(sql)? as u64,
            mode: mode.map(|m| Mode::parse(&m)),
            comment: row.get(5).map_err(sql)?,
            first_ms: row.get(6).map_err(sql)?,
            last_ms: row.get(7).map_err(sql)?,
        });
    }
    Ok(found)
}

/// The search, for one kind of report. Empty is all of them.
fn of_kind(clause: String, mut values: Vec<String>, kind: &str) -> (String, Vec<String>) {
    if kind.is_empty() {
        return (clause, values);
    }
    values.push(kind.into());
    (format!("{clause} AND kind = ?"), values)
}

/// Delete what `query` finds of `kind`: `heard`, a kind of report, or empty
/// for all. Returns how many rows went.
pub(crate) fn forget(conn: &Connection, query: &str, kind: &str) -> Result<usize, StoreError> {
    let Some((clause, values)) = filter(query) else {
        return Ok(0);
    };
    let mut gone = 0;
    if kind.is_empty() || kind == "heard" {
        gone += conn
            .execute(
                &format!("DELETE FROM heard WHERE {clause}"),
                params_from_iter(&values),
            )
            .map_err(sql)?;
    }
    if kind != "heard" {
        let (clause, values) = of_kind(clause, values, kind);
        gone += conn
            .execute(
                &format!("DELETE FROM happened WHERE {clause}"),
                params_from_iter(&values),
            )
            .map_err(sql)?;
    }
    Ok(gone)
}

/// Add what happened, or bring it up to date. An older report than the one
/// kept changes nothing but the beginning.
pub(crate) fn keep_happened(
    conn: &mut Connection,
    happened: &[Happened],
    now_ms: i64,
) -> Result<(), StoreError> {
    let tx = conn.transaction().map_err(sql)?;
    for h in happened {
        tx.execute(
            "INSERT INTO happened (event_id, reporter, kind, state, callsign, freq_hz, band,
                 comment, first_ms, last_ms, mode)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT (reporter, event_id) DO UPDATE SET
                 kind = iif(excluded.last_ms >= last_ms, excluded.kind, kind),
                 state = iif(excluded.last_ms >= last_ms, excluded.state, state),
                 callsign = iif(excluded.last_ms >= last_ms, excluded.callsign, callsign),
                 freq_hz = iif(excluded.last_ms >= last_ms, excluded.freq_hz, freq_hz),
                 band = iif(excluded.last_ms >= last_ms, excluded.band, band),
                 mode = iif(excluded.last_ms >= last_ms, excluded.mode, mode),
                 comment = iif(excluded.last_ms >= last_ms, excluded.comment, comment),
                 first_ms = min(first_ms, excluded.first_ms),
                 last_ms = max(last_ms, excluded.last_ms)",
            params![
                h.event_id,
                h.reporter,
                h.kind,
                h.state,
                h.call.as_ref().map_or("", |c| c.as_str()),
                h.freq_hz.map(|hz| hz as i64),
                h.freq_hz.and_then(Band::from_hz).map(|b| b.as_adif()),
                h.comment,
                h.first_ms,
                h.last_ms,
                h.mode.as_ref().map(Mode::as_adif)
            ],
        )
        .map_err(sql)?;
    }
    tx.execute(
        "DELETE FROM happened WHERE last_ms < ?1",
        params![now_ms - HEARD_KEEP_MS],
    )
    .map_err(sql)?;
    tx.commit().map_err(sql)
}

pub(crate) fn happened(
    conn: &Connection,
    query: &str,
    kind: &str,
    limit: usize,
) -> Result<Vec<Happened>, StoreError> {
    let Some((clause, values)) = filter(query) else {
        return Ok(Vec::new());
    };
    let (clause, mut values) = of_kind(clause, values, kind);
    values.push(limit.to_string());
    let mut stmt = conn
        .prepare(&format!(
            "SELECT event_id, reporter, kind, state, callsign, freq_hz, comment, first_ms, last_ms,
                 mode FROM happened WHERE {clause} ORDER BY last_ms DESC, id DESC LIMIT ?"
        ))
        .map_err(sql)?;
    let rows = stmt
        .query_map(params_from_iter(values), |row| {
            Ok(Happened {
                event_id: row.get(0)?,
                reporter: row.get(1)?,
                kind: row.get(2)?,
                state: row.get(3)?,
                call: Callsign::parse(&row.get::<_, String>(4)?).ok(),
                freq_hz: row.get::<_, Option<i64>>(5)?.map(|hz| hz as u64),
                comment: row.get(6)?,
                first_ms: row.get(7)?,
                last_ms: row.get(8)?,
                mode: row.get::<_, Option<String>>(9)?.map(|m| Mode::parse(&m)),
            })
        })
        .map_err(sql)?;
    rows.collect::<Result<_, _>>().map_err(sql)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SqliteLogbook;
    use fathomlogger_core::LogbookStore;

    const MINUTE: i64 = 60_000;
    /// 2026-12-17 23:55 UTC.
    const START: i64 = 1_797_551_700_000;

    fn heard(call: &str, freq_hz: u64, at: i64) -> Heard {
        Heard {
            source: "suite".into(),
            reporter: "fathomcw".into(),
            call: Callsign::parse(call).unwrap(),
            freq_hz,
            mode: Some(Mode::Cw),
            comment: "CQ US-9998".into(),
            first_ms: at,
            last_ms: at,
        }
    }

    fn times(db: &SqliteLogbook, query: &str) -> Vec<(i64, i64)> {
        let found = db.heard(query, 50).unwrap();
        found
            .iter()
            .map(|h| ((h.first_ms - START) / MINUTE, (h.last_ms - START) / MINUTE))
            .collect()
    }

    #[test]
    fn a_time_has_the_stays_that_touch_it() {
        let mut db = SqliteLogbook::open_in_memory().unwrap();
        let at = |call: &str, minute: i64| heard(call, 14_025_000, START + minute * MINUTE);
        let all = [
            at("K1ABC", 0),
            at("K1ABC", 8),
            at("K1ABD", 20),
            at("W1AMXY", 4),
        ];
        db.keep_heard(&all, START).unwrap();
        let there = |from: i64, to: i64, limit| {
            let found = db.heard_between(START + from * MINUTE, START + to * MINUTE, limit);
            let calls = found.unwrap().into_iter();
            calls
                .map(|h| h.call.as_str().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(there(0, 30, 9), ["K1ABC", "W1AMXY", "K1ABD"]);
        assert_eq!(there(5, 20, 9), ["K1ABC"], "it was there from 0 to 8");
        assert_eq!(there(0, 30, 2), ["K1ABC", "W1AMXY"]);
    }

    #[test]
    fn reports_of_one_stay_are_one_row_and_a_replay_changes_nothing() {
        let mut db = SqliteLogbook::open_in_memory().unwrap();
        let at = |minute: i64| heard("K1ABC", 14_025_000, START + minute * MINUTE);
        db.keep_heard(&[at(0), at(4), at(12)], START).unwrap();
        assert_eq!(times(&db, ""), [(0, 12)]);
        // The same reports again, in any order.
        db.keep_heard(&[at(12), at(0), at(4)], START).unwrap();
        assert_eq!(times(&db, ""), [(0, 12)]);
        // Later, elsewhere, or from someone else is another stay.
        db.keep_heard(&[at(23)], START).unwrap();
        assert_eq!(times(&db, ""), [(23, 23), (0, 12)]);
        let mut other = at(5);
        other.reporter = "W1AMXY".into();
        db.keep_heard(&[other, heard("K1ABC", 14_030_000, START)], START)
            .unwrap();
        assert_eq!(times(&db, "").len(), 4);
        // The newest report wins, and a missing mode does not erase one.
        let mut last = at(24);
        (last.freq_hz, last.mode, last.comment) = (14_025_300, None, "QRT".into());
        db.keep_heard(&[last], START).unwrap();
        let row = &db.heard("", 1).unwrap()[0];
        assert_eq!((row.freq_hz, row.comment.as_str()), (14_025_300, "QRT"));
        assert_eq!(row.mode, Some(Mode::Cw));
    }

    #[test]
    fn the_log_search_language_finds_them() {
        let mut db = SqliteLogbook::open_in_memory().unwrap();
        // Across midnight UTC.
        let mut stay = heard("K1ABC", 14_025_000, START);
        stay.last_ms = START + 8 * MINUTE;
        db.keep_heard(
            &[stay, heard("W1AMXY", 7_030_000, START - 60 * MINUTE)],
            START,
        )
        .unwrap();
        let count = |query: &str| db.heard(query, 50).unwrap().len();
        for (query, found) in [
            ("", 2),
            ("call:K1ABC", 1),
            ("call:K1AB", 0),
            ("k1a", 1),
            ("us-9998 fathom", 2),
            ("9998", 0),
            ("band:40m mode:cw", 1),
            ("date:2026-12-17", 2),
            ("date:2026-12-18", 1),
            ("date:2026-12-19", 0),
            ("date:2026-12", 2),
            ("date:2026", 2),
            ("date:2026-11", 0),
            ("date:2012", 0),
            ("call:K1*", 1),
            ("call:*", 2),
            ("mode:phone", 0),
            ("mode:digital", 0),
            ("grid:FN31", 0),
            ("confirmed:no", 0),
            ("utc:23:58", 1),
            ("utc:00:03", 1),
            ("utc:00:04", 0),
            ("date:2026-12-18 utc:00:01", 1),
            ("date:2026-12-17 utc:00:01", 0),
            // Contacts have these; a heard station does not.
            ("station:N0CALL", 0),
            ("operator:N0CALL", 0),
            // Unfinished or repeated.
            ("call:", 0),
            ("band:20m band:40m", 0),
        ] {
            assert_eq!(count(query), found, "{query:?}");
        }
        assert_eq!(db.heard("", 1).unwrap().len(), 1);
    }

    #[test]
    fn it_is_forgotten_on_request_and_with_age_and_the_log_stays() {
        let mut db = SqliteLogbook::open_in_memory().unwrap();
        let contact = fathomlogger_core::Qso::new(
            Callsign::parse("K1ABC").unwrap(),
            fathomlogger_core::UtcDate::parse_adif("20261217").unwrap(),
            fathomlogger_core::UtcTime::parse_adif("2355").unwrap(),
        );
        db.insert_qso(&contact).unwrap();
        db.keep_heard(
            &[
                heard("K1ABC", 14_025_000, START),
                heard("W1AMXY", 7_030_000, START),
            ],
            START,
        )
        .unwrap();
        // A half-typed search deletes nothing.
        assert_eq!(db.forget_heard("call:", "").unwrap(), 0);
        assert_eq!(db.forget_heard("call:K1ABC", "").unwrap(), 1);
        assert_eq!(db.heard("", 9).unwrap().len(), 1);
        db.keep_heard(&[], START + HEARD_KEEP_MS).unwrap();
        assert_eq!(db.heard("", 9).unwrap().len(), 1);
        db.keep_heard(&[], START + HEARD_KEEP_MS + 1).unwrap();
        assert!(db.heard("", 9).unwrap().is_empty());
        assert_eq!(db.search("call:K1ABC", 9).unwrap().len(), 1);
    }

    #[test]
    fn a_transfer_is_one_row_from_start_to_end_and_is_searched_like_a_station() {
        let mut db = SqliteLogbook::open_in_memory().unwrap();
        let says = |id: &str, call: &str, state: &str, at: i64| Happened {
            event_id: id.into(),
            reporter: "fathomdigital".into(),
            kind: "transfer".into(),
            state: state.into(),
            call: Callsign::parse(call).ok(),
            freq_hz: Some(14_100_000),
            mode: None,
            comment: format!("net.txt: {state}"),
            first_ms: START + at * MINUTE,
            last_ms: START + at * MINUTE,
        };
        db.keep_happened(
            &[
                says("1", "K1ABC", "started", 0),
                says("1", "K1ABC", "verified", 5),
                says("2", "", "sent", 7),
            ],
            START,
        )
        .unwrap();
        // The start arrives again, late.
        db.keep_happened(&[says("1", "K1ABC", "started", 0)], START)
            .unwrap();
        let all = db.happened("", "", 9).unwrap();
        assert_eq!((all.len(), all[0].call.as_ref()), (2, None));
        assert_eq!(all[1].state, "verified");
        assert_eq!(all[1].last_ms - all[1].first_ms, 5 * MINUTE);
        let count = |db: &SqliteLogbook, query: &str| db.happened(query, "", 9).unwrap().len();
        assert_eq!(
            [
                count(&db, "call:K1ABC"),
                count(&db, "net.txt"),
                count(&db, "band:20m")
            ],
            [1, 2, 2]
        );
        assert_eq!(
            [count(&db, "band:40m"), count(&db, "station:K1ABC")],
            [0, 0]
        );
        assert_eq!(db.forget_heard("call:K1ABC", "").unwrap(), 1);
        db.keep_happened(&[], START + HEARD_KEEP_MS + 8 * MINUTE)
            .unwrap();
        assert_eq!(count(&db, ""), 0);
    }

    #[test]
    fn one_kind_is_shown_and_deleted_by_itself() {
        let mut db = SqliteLogbook::open_in_memory().unwrap();
        let says = |kind: &str| Happened {
            event_id: kind.into(),
            reporter: "fathomlogger".into(),
            kind: kind.into(),
            state: String::new(),
            call: None,
            freq_hz: Some(14_025_000),
            mode: Some(Mode::Cw),
            comment: String::new(),
            first_ms: START,
            last_ms: START,
        };
        db.keep_happened(&[says("frequency"), says("equipment")], START)
            .unwrap();
        db.keep_heard(&[heard("K1ABC", 14_025_000, START)], START)
            .unwrap();
        let found = db.happened("band:20m mode:cw", "frequency", 9).unwrap();
        assert_eq!(found, [says("frequency")]);
        assert_eq!(db.forget_heard("", "frequency").unwrap(), 1);
        assert_eq!(db.forget_heard("", "heard").unwrap(), 1);
        assert_eq!(db.happened("", "", 9).unwrap(), [says("equipment")]);
        assert_eq!(db.forget_heard("", "").unwrap(), 1);
    }
}
