//! `import`, `search` and `export`: keep a logbook file with no network and
//! no other suite app running.
//!
//! Every command talks to the logbook thread through [`spawn_logbook`], the
//! same boundary the desktop shell uses. An import stores each contact once
//! under its fingerprint (call, UTC date and minute, band and mode), so a
//! file imported twice, or a contact that also came over the station bus,
//! leaves one record. A record that disagrees with the stored contact is held
//! for `fathomlogger review`. Unknown and application-defined ADIF fields are
//! kept on import and written back on export.

use std::fs;
use std::path::Path;

use fathomlogger_adif::AdifFile;
use fathomlogger_core::{spawn_logbook, AdifField, LogbookHandle, Qso, Saved, SourceKey};
use fathomlogger_db::SqliteLogbook;

const IMPORT_USAGE: &str = "usage: fathomlogger import DB FILE.adi";
const SEARCH_USAGE: &str = "usage: fathomlogger search DB [QUERY] [--limit N]";
const EXPORT_USAGE: &str = "usage: fathomlogger export DB FILE.adi [--force]";

/// Rows `search` prints unless `--limit` says otherwise.
const DEFAULT_LIMIT: usize = 50;
/// Invalid records listed before the rest are counted.
const SHOWN_ERRORS: usize = 20;

fn open(path: &str) -> Result<LogbookHandle, String> {
    let db = SqliteLogbook::open(path).map_err(|e| format!("{path}: {e}"))?;
    Ok(spawn_logbook(db))
}

pub fn import(args: Vec<String>) -> Result<String, String> {
    let [db, file] = args.as_slice() else {
        return Err(IMPORT_USAGE.into());
    };
    let text = fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let adif = fathomlogger_adif::parse(&text).map_err(|e| format!("{file}: {e}"))?;
    // Check the whole file first, so a bad record leaves the logbook as it was.
    let mut qsos = Vec::with_capacity(adif.records.len());
    let mut errors = Vec::new();
    for (index, fields) in adif.records.iter().enumerate() {
        match Qso::from_fields(fields).and_then(|qso| qso.validate().map(|()| qso)) {
            Ok(qso) => qsos.push(qso),
            Err(err) => errors.push(format!("record {}: {err}", index + 1)),
        }
    }
    if !errors.is_empty() {
        let more = errors.len().saturating_sub(SHOWN_ERRORS);
        let mut text = format!(
            "{file}: {} of {} records are not valid contacts; nothing was imported",
            errors.len(),
            adif.records.len()
        );
        for line in errors.iter().take(SHOWN_ERRORS) {
            text.push_str("\n  ");
            text.push_str(line);
        }
        if more > 0 {
            text.push_str(&format!("\n  and {more} more"));
        }
        return Err(text);
    }
    let logbook = open(db)?;
    let (mut new, mut filled, mut same, mut held) = (0, 0, 0, 0);
    for qso in &qsos {
        match logbook
            .insert_qso_once(&SourceKey::fingerprint(qso), qso)
            .map_err(|e| format!("{db}: {e}"))?
        {
            Saved::Inserted(_) => new += 1,
            Saved::Filled(_) => filled += 1,
            Saved::AlreadyStored { differs: false, .. } => same += 1,
            Saved::AlreadyStored { differs: true, .. } => held += 1,
        }
    }
    logbook.shutdown();
    let mut text = format!(
        "imported {} records from {file}: {new} new, {same} already stored",
        qsos.len()
    );
    if filled > 0 {
        text.push_str(&format!(", {filled} filled in"));
    }
    if held > 0 {
        text.push_str(&format!(
            ", {held} held because they differ from the stored contact (see `fathomlogger review {db}`)"
        ));
    }
    Ok(text)
}

pub fn search(args: Vec<String>) -> Result<String, String> {
    let mut args = args.into_iter();
    let db = args
        .next()
        .filter(|a| !a.starts_with("--"))
        .ok_or(SEARCH_USAGE)?;
    let mut words = Vec::new();
    let mut limit = DEFAULT_LIMIT;
    while let Some(arg) = args.next() {
        if arg == "--limit" {
            limit = args
                .next()
                .and_then(|v| v.parse::<usize>().ok())
                .filter(|n| *n > 0)
                .ok_or(SEARCH_USAGE)?;
        } else if arg.starts_with("--") {
            return Err(SEARCH_USAGE.into());
        } else {
            words.push(arg);
        }
    }
    let logbook = open(&db)?;
    let hits = logbook
        .search(&words.join(" "), limit)
        .map_err(|e| format!("{db}: {e}"))?;
    logbook.shutdown();
    if hits.is_empty() {
        return Ok("no contacts".into());
    }
    Ok(hits.iter().map(row).collect::<Vec<_>>().join("\n"))
}

pub fn export(args: Vec<String>) -> Result<String, String> {
    let (db, file, force) = match args.as_slice() {
        [db, file] => (db, file, false),
        [db, file, flag] if flag == "--force" => (db, file, true),
        _ => return Err(EXPORT_USAGE.into()),
    };
    if !force && Path::new(file).exists() {
        return Err(format!("{file} already exists; pass --force to replace it"));
    }
    let logbook = open(db)?;
    let qsos = logbook.contacts().map_err(|e| format!("{db}: {e}"))?;
    logbook.shutdown();
    let text = fathomlogger_adif::write(&AdifFile {
        header: vec![
            AdifField::new("ADIF_VER", "3.1.4"),
            AdifField::new("PROGRAMID", "FathomLogger"),
            AdifField::new("PROGRAMVERSION", env!("CARGO_PKG_VERSION")),
        ],
        records: qsos.iter().map(Qso::to_fields).collect(),
    });
    // Write beside the target and rename, so a failed write never leaves half a log.
    let partial = format!("{file}.partial");
    fs::write(&partial, text).map_err(|e| format!("{partial}: {e}"))?;
    fs::rename(&partial, file).map_err(|e| format!("{file}: {e}"))?;
    Ok(format!("exported {} contacts to {file}", qsos.len()))
}

/// One contact on a line: date, time, call, band, mode, MHz, then the park,
/// summit or comment.
fn row(qso: &Qso) -> String {
    let fields = qso.to_fields();
    let get = |name: &str| {
        fields
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(name))
            .map_or("", |f| f.value.as_str())
    };
    let date = get("QSO_DATE");
    let date = if date.len() == 8 {
        format!("{}-{}-{}", &date[..4], &date[4..6], &date[6..])
    } else {
        date.to_string()
    };
    let time: String = get("TIME_ON").chars().take(4).collect();
    let note = [get("SIG_INFO"), get("SOTA_REF"), get("COMMENT")]
        .into_iter()
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join("  ");
    format!(
        "{date} {time}  {:<10} {:<5} {:<6} {:>10}  {note}",
        get("CALL"),
        get("BAND"),
        get("MODE"),
        get("FREQ"),
    )
    .trim_end()
    .to_string()
}
