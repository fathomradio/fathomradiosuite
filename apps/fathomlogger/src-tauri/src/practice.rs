//! A practice: a second copy of the app with a throwaway folder in place of
//! the logbook's. It never connects to the station or a network, so nothing
//! in it can key a radio or reach the operator's log.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

const FLAG: &str = "--practice";
const NAME: &str = "fathomlogger-practice-";
const SEED: &str = "seed.json";
/// More than the settings that a page hands over ever take.
const MOST_BYTES: usize = 1_000_000;

static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// The folder of this practice. None in the usual app.
pub fn folder() -> Option<&'static Path> {
    FOLDER.get().map(PathBuf::as_path)
}

/// Read `--practice FOLDER`. Ends the program when that is not a folder which
/// [`start_practice`] made.
pub fn choose() {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|first| first != FLAG) {
        return;
    }
    match args.next().map(PathBuf::from) {
        Some(folder) if ours(&folder, &std::env::temp_dir()) => {
            let _ = FOLDER.set(folder);
        }
        _ => {
            eprintln!("fathomlogger: a practice starts from the Contest dialog");
            std::process::exit(2);
        }
    }
}

/// Whether `folder` was made for a practice. It is deleted at the end, so
/// nothing else may pass.
fn ours(folder: &Path, temp: &Path) -> bool {
    let named = folder
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with(NAME));
    let real = fs::symlink_metadata(folder).is_ok_and(|m| m.is_dir());
    named && real && folder.parent() == Some(temp) && folder.join(SEED).is_file()
}

fn make(temp: &Path, seed: &Value) -> io::Result<PathBuf> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let folder = temp.join(format!("{NAME}{}-{}", std::process::id(), now.as_millis()));
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    // Fails when it is there already.
    builder.create(&folder)?;
    fs::write(folder.join(SEED), seed.to_string())?;
    Ok(folder)
}

/// Delete the folder of this practice, when this is one.
pub fn clear() {
    if let Some(folder) = folder() {
        let _ = fs::remove_dir_all(folder);
    }
}

/// Open a practice window. `seed` is what its page takes over from this one.
#[tauri::command(async)]
pub fn start_practice(seed: Value) -> Result<(), String> {
    if folder().is_some() {
        return Err("This is a practice already".into());
    }
    if seed.to_string().len() > MOST_BYTES {
        return Err("The settings are too large for a practice".into());
    }
    let failed = |e: io::Error| format!("The practice did not start: {e}");
    let folder = make(&std::env::temp_dir(), &seed).map_err(failed)?;
    let mut practice = std::env::current_exe()
        .and_then(|app| Command::new(app).arg(FLAG).arg(&folder).spawn())
        .map_err(|e| {
            let _ = fs::remove_dir_all(&folder);
            failed(e)
        })?;
    // Ended by its own window. It deletes its folder, but some systems keep
    // the files that it has open, so this looks again after it.
    thread::spawn(move || {
        if practice.wait().is_ok() {
            let _ = fs::remove_dir_all(folder);
        }
    });
    Ok(())
}

/// What the page of a practice starts with. Null in the usual app.
#[tauri::command(async)]
pub fn practice_seed() -> Result<Option<Value>, String> {
    let Some(folder) = folder() else {
        return Ok(None);
    };
    let text = fs::read_to_string(folder.join(SEED)).map_err(|e| e.to_string())?;
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_folder_made_for_it_is_a_practice() {
        let temp = std::env::temp_dir().join(format!("fathomlogger-made-{}", std::process::id()));
        fs::create_dir_all(&temp).unwrap();
        let folder = make(&temp, &serde_json::json!({ "kept": {} })).unwrap();
        assert!(ours(&folder, &temp));
        assert!(!ours(&folder, &std::env::temp_dir()), "elsewhere");
        assert!(!ours(&temp, &std::env::temp_dir()), "another name");
        assert!(!ours(&folder.join(".."), &temp));
        fs::remove_file(folder.join(SEED)).unwrap();
        assert!(!ours(&folder, &temp), "nothing was handed over");
        fs::remove_dir_all(&temp).unwrap();
    }
}
