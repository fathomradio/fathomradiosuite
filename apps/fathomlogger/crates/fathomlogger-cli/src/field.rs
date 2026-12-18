use fathomlogger_db::{
    field::{random, ActivationKey, MAX_BYTES},
    SqliteLogbook,
};
use std::{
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
    let mut added = 0;
    let mut covered = false;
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
        let (new, _) = db
            .import_field(key, &data)
            .map_err(|e| format!("{name}: {e}"))?;
        checked += 1;
        added += new;
        if new > 0 {
            covered = false;
        }
        if !covered && db.verify_field(key, &data).is_ok() {
            covered = true;
        }
    }
    if covered {
        return Ok(format!(
            "checked {checked} bundles, added {added}, local activation matches a snapshot"
        ));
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
    Ok(format!(
        "checked {checked} bundles, added {added}, published {stem}.fqs"
    ))
}

pub fn run(args: Vec<String>) -> Result<String, String> {
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["key", path] => {
            create(path, &random::<32>().map_err(|e| e.to_string())?)?;
            return Ok("Activation key created. Share separately with trusted stations.".into());
        }
        ["id"] => return Ok(u128::from_be_bytes(random().map_err(|e| e.to_string())?).to_string()),
        ["save", _, _, _, _] | ["import" | "export" | "verify" | "sync", _, _, _] => {}
        _ => return Err(super::help()),
    }
    let (cmd, path) = (args[0], args[1]);
    let key: ActivationKey = read(args[2], 32)?
        .try_into()
        .map_err(|_| "expected a 32-byte activation key")?;
    if matches!(cmd, "verify" | "export") && !Path::new(path).is_file() {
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
    let file = args[3];
    let mut db = SqliteLogbook::open(path).map_err(|e| e.to_string())?;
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
    let (added, existing) = db.import_field(&key, &data).map_err(|e| e.to_string())?;
    Ok(format!("added: {added}, already present: {existing}"))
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
}
