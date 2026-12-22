use fathomlogger_db::{
    field::{random, ActivationKey, FieldChoice, FieldImport, MAX_BYTES},
    SqliteLogbook,
};
use std::{
    fmt::Write as _,
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::Path,
};

fn read(path: &str, limit: usize) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    File::open(path)
        .and_then(|f| f.take(limit as u64 + 1).read_to_end(&mut data))
        .map_err(|e| format!("{path}: {e}"))?;
    if data.len() > limit {
        return Err("file too large".into());
    }
    Ok(data)
}

fn create(path: &str, data: &[u8]) -> Result<(), String> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path).map_err(|e| format!("{path}: {e}"))?;
    file.write_all(data)
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("{path}: incomplete file, discard it: {e}"))
}

/// One reconciliation pass over an operator-selected exchange directory.
/// Only complete snapshots with the field extension participate.
fn sync(db: &mut SqliteLogbook, key: &ActivationKey, folder: &str) -> Result<String, String> {
    let mut total = FieldImport::default();
    let mut matched = None;
    let mut checked = 0;
    for entry in std::fs::read_dir(folder).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("fqs") {
            continue;
        }
        if !entry.file_type().map_err(|e| e.to_string())?.is_file() {
            return Err("expected a regular snapshot file".into());
        }
        let name = path.to_str().ok_or("invalid snapshot path")?;
        let data = read(name, MAX_BYTES)?;
        db.import_field(key, &data)
            .map(|done| {
                total.added += done.added;
                total.updated += done.updated;
            })
            .map_err(|e| format!("{name}: {e}"))?;
        checked += 1;
        // A later bundle can add to what this one matches, so the last
        // match is checked again at the end.
        if db
            .check_field(key, &data)
            .map_err(|e| format!("{name}: {e}"))?
            .same()
        {
            matched = Some(data);
        }
    }
    // Conflicts do not stop the exchange: every computer should see them.
    let waiting = db.field_conflicts(key).map_err(|e| e.to_string())?.len();
    let summary = format!(
        "checked {checked} bundles, added {}, updated {}{}",
        total.added,
        total.updated,
        if waiting > 0 {
            format!(", {waiting} in conflict (see field conflicts)")
        } else {
            String::new()
        }
    );
    if let Some(data) = matched {
        let check = db.check_field(key, &data).map_err(|e| e.to_string())?;
        if check.same() {
            return Ok(format!("{summary}, local activation matches a snapshot"));
        }
    }
    let data = db.export_field(key).map_err(|e| e.to_string())?;
    let stem = format!(
        "{:032x}",
        u128::from_be_bytes(random().map_err(|e| e.to_string())?)
    );
    let path = Path::new(folder).join(format!("{stem}.fqs"));
    let partial = path.with_extension("partial");
    create(partial.to_str().ok_or("invalid folder path")?, &data)?;
    std::fs::rename(&partial, &path).map_err(|e| e.to_string())?;
    Ok(format!("{summary}, published {stem}.fqs"))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

/// One side of a conflict, named by UTC, call and originating station.
fn describe(choice: &FieldChoice) -> String {
    let q = &choice.qso;
    let mut out = format!(
        "  {} {} {} {}",
        &hex(&choice.version)[..12],
        q.qso_date.to_adif(),
        q.time_on.to_adif(),
        q.call.as_str()
    );
    if let Some(station) = &q.station_call {
        let _ = write!(out, " logged by {}", station.as_str());
    }
    if choice.deleted {
        out.push_str(" DELETED");
    }
    if choice.shown {
        out.push_str(" (shown here)");
    }
    out
}

/// Every open conflict, with the fields that differ between its sides.
fn conflicts(db: &mut SqliteLogbook, key: &ActivationKey) -> Result<String, String> {
    let open = db.field_conflicts(key).map_err(|e| e.to_string())?;
    if open.is_empty() {
        return Ok("No conflicts".into());
    }
    let mut lines = Vec::new();
    for conflict in &open {
        lines.push(format!("contact {}", hex(&conflict.event)));
        let fields: Vec<Vec<(String, String)>> = conflict
            .choices
            .iter()
            .map(|c| {
                c.qso
                    .to_fields()
                    .into_iter()
                    .map(|f| (f.name.to_ascii_uppercase(), f.value))
                    .collect()
            })
            .collect();
        for (choice, own) in conflict.choices.iter().zip(&fields) {
            lines.push(describe(choice));
            if choice.deleted {
                continue;
            }
            let names = fields.iter().flatten().map(|(name, _)| name);
            let mut seen = std::collections::BTreeSet::new();
            for name in names.filter(|name| seen.insert(name.as_str())) {
                let of = |side: &[(String, String)]| {
                    side.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone())
                };
                let mine = of(own);
                if fields.iter().any(|side| of(side) != mine) {
                    lines.push(format!(
                        "    {name}: {}",
                        mine.as_deref().unwrap_or("(none)")
                    ));
                }
            }
        }
    }
    lines.push("Choose with: fathomlogger field resolve DB KEY CONTACT VERSION".into());
    Ok(lines.join("\n"))
}

fn resolve(
    db: &mut SqliteLogbook,
    key: &ActivationKey,
    contact: &str,
    version: &str,
) -> Result<String, String> {
    let open = db.field_conflicts(key).map_err(|e| e.to_string())?;
    // At least 8 digits, so a slip cannot pick a side by chance.
    let matches = |full: &[u8], given: &str| {
        given.len() >= 8 && hex(full).starts_with(&given.to_ascii_lowercase())
    };
    let mut found = open.iter().flat_map(|c| {
        c.choices
            .iter()
            .filter(|side| matches(&c.event, contact) && matches(&side.version, version))
            .map(|side| (c.event, side.version))
    });
    let (Some((event, version)), None) = (found.next(), found.next()) else {
        return Err("no single open conflict matches; see field conflicts".into());
    };
    db.resolve_field(key, &event, &version)
        .map_err(|e| e.to_string())?;
    Ok("Resolved. Run field sync so the other computers take it.".into())
}

pub fn run(args: Vec<String>) -> Result<String, String> {
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["key", path] => {
            create(path, &random::<32>().map_err(|e| e.to_string())?)?;
            return Ok("Activation key created. Share separately with trusted stations.".into());
        }
        ["id"] => return Ok(u128::from_be_bytes(random().map_err(|e| e.to_string())?).to_string()),
        ["save" | "resolve", _, _, _, _]
        | ["import" | "export" | "verify" | "sync", _, _, _]
        | ["conflicts", _, _] => {}
        _ => return Err(super::help()),
    }
    let (cmd, path) = (args[0], args[1]);
    let key: ActivationKey = read(args[2], 32)?
        .try_into()
        .map_err(|_| "expected a 32-byte activation key")?;
    if matches!(cmd, "verify" | "export" | "conflicts" | "resolve") && !Path::new(path).is_file() {
        return Err("missing logbook".into());
    }
    if cmd == "save" {
        let id = args[3]
            .parse::<u128>()
            .map_err(|_| "use the number from field id")?
            .to_be_bytes();
        let input = read(args[4], MAX_BYTES)?;
        let mut contacts =
            fathomlogger_adif::parse(std::str::from_utf8(&input).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?
                .qsos()
                .map_err(|e| e.to_string())?;
        if contacts.len() != 1 {
            return Err("expected exactly one ADIF contact".into());
        }
        let mut db = SqliteLogbook::open(path).map_err(|e| e.to_string())?;
        let saved = db
            .save_field(&key, id, contacts.remove(0))
            .map_err(|e| e.to_string())?;
        return Ok(format!("saved locally: {}", saved.0));
    }
    let mut db = SqliteLogbook::open(path).map_err(|e| e.to_string())?;
    if cmd == "conflicts" {
        return conflicts(&mut db, &key);
    }
    let file = args[3];
    if cmd == "resolve" {
        return resolve(&mut db, &key, file, args[4]);
    }
    if cmd == "sync" {
        return sync(&mut db, &key, file);
    }
    if cmd == "export" {
        create(file, &db.export_field(&key).map_err(|e| e.to_string())?)?;
        return Ok("Encrypted snapshot written".into());
    }
    let data = read(file, MAX_BYTES)?;
    if cmd == "verify" {
        db.verify_field(&key, &data).map_err(|e| e.to_string())?;
        return Ok("Local activation matches this snapshot".into());
    }
    let done = db.import_field(&key, &data).map_err(|e| e.to_string())?;
    Ok(format!(
        "added: {}, updated: {}, already present: {}, in conflict: {}",
        done.added, done.updated, done.unchanged, done.conflicts
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folder_sync_is_repeatable_and_ignores_partial_files() {
        let root =
            std::env::temp_dir().join(format!("field-{}", u128::from_be_bytes(random().unwrap())));
        std::fs::create_dir(&root).unwrap();
        let folder = root.to_str().unwrap();
        let call = |args: &[&str]| run(args.iter().map(|arg| arg.to_string()).collect()).unwrap();
        let paths = ["key", "one.db", "two.db", "sample.adi", "check.bin"]
            .map(|name| root.join(name).to_str().unwrap().to_string());
        let [key, a, b, adif, check] = paths.each_ref().map(String::as_str);
        call(&["key", key]);
        create(
            adif,
            b"<CALL:6>N0CALL<QSO_DATE:8>20261217<TIME_ON:6>194400<BAND:3>20M<MODE:2>CW<EOR>",
        )
        .unwrap();
        for db in [a, b] {
            let id = call(&["id"]);
            let save = ["save", db, key, &id, adif];
            assert_eq!(call(&save), call(&save));
        }
        std::fs::write(root.join("incomplete.partial"), b"partial").unwrap();
        assert!(call(&["sync", a, key, folder]).contains("published"));
        assert!(call(&["sync", b, key, folder]).contains("added 1"));
        assert!(call(&["sync", a, key, folder]).contains("added 1"));
        assert!(call(&["sync", b, key, folder]).contains("added 0"));
        call(&["export", b, key, check]);
        call(&["verify", a, key, check]);
        assert_eq!(
            std::fs::read_dir(&root)
                .unwrap()
                .flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "fqs"))
                .count(),
            2
        );
        for entry in std::fs::read_dir(&root).unwrap() {
            std::fs::remove_file(entry.unwrap().path()).unwrap();
        }
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    fn a_conflict_is_listed_by_what_differs_and_resolved_by_version() {
        use fathomlogger_core::{LogbookStore, QsoChange};
        let root =
            std::env::temp_dir().join(format!("field-{}", u128::from_be_bytes(random().unwrap())));
        std::fs::create_dir(&root).unwrap();
        let try_call = |args: &[&str]| run(args.iter().map(|arg| arg.to_string()).collect());
        let call = |args: &[&str]| try_call(args).unwrap();
        let paths = ["key", "one.db", "two.db", "sample.adi"]
            .map(|name| root.join(name).to_str().unwrap().to_string());
        let [key, a, b, adif] = paths.each_ref().map(String::as_str);
        let folder = root.to_str().unwrap();
        call(&["key", key]);
        create(
            adif,
            b"<CALL:6>N0CALL<QSO_DATE:8>20261217<TIME_ON:6>194400<BAND:3>20M<MODE:2>CW<EOR>",
        )
        .unwrap();
        call(&["save", a, key, "7", adif]);
        call(&["sync", a, key, folder]);
        call(&["sync", b, key, folder]);
        assert_eq!(call(&["conflicts", a, key]), "No conflicts");
        for (db, name) in [(a, "Ann"), (b, "Bob")] {
            let mut log = SqliteLogbook::open(db).unwrap();
            let mut qso = log.contacts().unwrap().remove(0);
            qso.name = Some(name.into());
            log.change_qsos(&[QsoChange::Update(qso.id.unwrap(), Box::new(qso))])
                .unwrap();
        }
        call(&["sync", a, key, folder]);
        assert!(call(&["sync", b, key, folder]).contains("1 in conflict"));
        assert!(call(&["sync", a, key, folder]).contains("1 in conflict"));
        // Waiting for a choice does not publish the same thing again.
        assert!(call(&["sync", a, key, folder]).contains("matches a snapshot"));
        let list = call(&["conflicts", a, key]);
        assert!(
            list.contains("NAME: Ann") && list.contains("NAME: Bob"),
            "{list}"
        );
        assert!(!list.contains("BAND"), "only what differs: {list}");
        let contact = "00000000000000000000000000000007";
        let bob = list
            .lines()
            .take_while(|line| !line.contains("Bob"))
            .filter(|line| line.contains("N0CALL"))
            .last()
            .and_then(|line| line.split_whitespace().next())
            .unwrap();
        assert!(try_call(&["resolve", a, key, contact, "0000"]).is_err());
        call(&["resolve", a, key, contact, bob]);
        call(&["sync", a, key, folder]);
        assert!(call(&["sync", b, key, folder]).contains("matches a snapshot"));
        for db in [a, b] {
            let log = SqliteLogbook::open(db).unwrap();
            assert_eq!(log.contacts().unwrap()[0].name.as_deref(), Some("Bob"));
            assert_eq!(call(&["conflicts", db, key]), "No conflicts");
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
