//! Recordings of the input: where they are written, and the list of
//! recordings that the Fathom apps on this computer share.
//!
//! The page can name a new file in the operator's download folder, never
//! another folder and never a file that is there already. It can read only
//! what is on the list.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use fathom_recordings::{Found, Kind, Recording};
use tauri::ipc::{InvokeBody, Request, Response};
use tauri::{AppHandle, Manager, State};

/// The page records at most 400 MB.
const MOST_BYTES: u64 = 500 << 20;
/// What the page can decode.
const SOUND: [&str; 5] = ["wav", "flac", "ogg", "opus", "mp3"];

/// A recording that the page hands over in parts.
struct Part {
    file: File,
    path: PathBuf,
    bytes: u64,
}

#[derive(Default)]
pub struct Keeping(Mutex<Option<Part>>);

impl Keeping {
    fn now(&self) -> MutexGuard<'_, Option<Part>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Start a file in `folder`. One that was never ended is taken away.
    fn start(&self, folder: &Path, name: &str) -> Result<(), String> {
        let mut now = self.now();
        if let Some(old) = now.take() {
            let _ = std::fs::remove_file(old.path);
        }
        let (file, path) = new_file(folder, name)?;
        *now = Some(Part {
            file,
            path,
            bytes: 0,
        });
        Ok(())
    }

    fn add(&self, bytes: &[u8]) -> Result<(), String> {
        let mut now = self.now();
        let part = now.as_mut().ok_or("no recording is being saved")?;
        part.bytes += bytes.len() as u64;
        if part.bytes > MOST_BYTES {
            return Err("the recording is too long".into());
        }
        part.file.write_all(bytes).map_err(|e| e.to_string())
    }

    fn end(&self) -> Result<PathBuf, String> {
        let part = self.now().take().ok_or("no recording is being saved")?;
        part.file.sync_all().map_err(|e| e.to_string())?;
        Ok(part.path)
    }
}

/// A file that was not there, named as the page names recordings.
fn new_file(folder: &Path, name: &str) -> Result<(File, PathBuf), String> {
    let stem = name.strip_suffix(".wav").ok_or("that is no recording")?;
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'.';
    if stem.is_empty() || stem.len() > 80 || stem.starts_with('.') || !stem.bytes().all(plain) {
        return Err("that is no name for a recording".into());
    }
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    for n in 1..100 {
        let name = if n == 1 {
            format!("{stem}.wav")
        } else {
            format!("{stem}-{n}.wav")
        };
        let path = folder.join(name);
        match File::options().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    Err("there are too many recordings of that minute".into())
}

fn library() -> Result<PathBuf, String> {
    fathom_recordings::library_dir().ok_or_else(|| "this computer has no data folder".into())
}

/// Begin to save a recording in the download folder.
#[tauri::command(async)]
pub fn recording_start(
    app: AppHandle,
    keeping: State<'_, Keeping>,
    name: String,
) -> Result<(), String> {
    let folder = app.path().download_dir().map_err(|e| e.to_string())?;
    keeping.start(&folder, &name)
}

/// The next part of it, as plain bytes.
#[tauri::command(async)]
pub fn recording_add(keeping: State<'_, Keeping>, request: Request<'_>) -> Result<(), String> {
    match request.body() {
        InvokeBody::Raw(bytes) => keeping.add(bytes),
        InvokeBody::Json(_) => Err("a part of a recording is bytes".into()),
    }
}

/// What the page knows of a recording.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct About {
    start_ms: i64,
    seconds: f64,
    khz: f64,
    iq: bool,
}

/// End it and put it on the shared list. Returns where it is.
#[tauri::command(async)]
pub fn recording_end(keeping: State<'_, Keeping>, about: About) -> Result<String, String> {
    let path = keeping.end()?;
    let kind = if about.iq { Kind::Iq } else { Kind::Audio };
    let mut entry = Recording::new(&path, kind);
    entry.from = "FathomCW".into();
    entry.start_ms = about.start_ms;
    entry.seconds = about.seconds.max(0.0);
    entry.freq_hz = (about.khz > 0.0).then_some((about.khz * 1_000.0).round() as u64);
    if !about.iq {
        entry.mode = "CW".into();
    }
    // It is saved either way.
    if let Err(e) =
        library().and_then(|l| fathom_recordings::add(&l, &entry).map_err(|e| e.to_string()))
    {
        log::warn!("the shared list of recordings: {e}");
    }
    Ok(path.display().to_string())
}

/// The recordings that the apps of the suite made on this computer.
#[tauri::command(async)]
pub fn recordings() -> Result<Vec<Found>, String> {
    fathom_recordings::list(&library()?).map_err(|e| e.to_string())
}

/// Take one off the list. Its file stays.
#[tauri::command(async)]
pub fn recording_forget(id: String) -> Result<(), String> {
    fathom_recordings::forget(&library()?, &id).map_err(|e| e.to_string())
}

/// The bytes of a sound file that is on the list.
#[tauri::command(async)]
pub fn recording_read(id: String) -> Result<Response, String> {
    let found = fathom_recordings::find(&library()?, &id).map_err(|e| e.to_string())?;
    read(&found.recording.file).map(Response::new)
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    let kind = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    if !SOUND.contains(&kind.to_ascii_lowercase().as_str()) {
        return Err("this window cannot read that kind of file".into());
    }
    let why = |e: std::io::Error| format!("{}: {e}", path.display());
    if std::fs::metadata(path).map_err(why)?.len() > MOST_BYTES {
        return Err("that recording is too long for this window".into());
    }
    std::fs::read(path).map_err(why)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_is_written_in_parts_and_never_over_another() {
        let dir = std::env::temp_dir().join(format!("fathomcw-kept-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let keeping = Keeping::default();
        assert!(keeping.add(b"x").is_err() && keeping.end().is_err());
        for bad in ["a.txt", "../a.wav", ".wav", "a/b.wav", "..wav", "a b.wav"] {
            assert!(keeping.start(&dir, bad).is_err(), "{bad}");
        }
        let name = "fathom-20261206-0612Z-7025.000kHz.wav";
        let mut paths = Vec::new();
        for _ in 0..2 {
            keeping.start(&dir, name).unwrap();
            keeping.add(b"RI").unwrap();
            keeping.add(b"FF").unwrap();
            paths.push(keeping.end().unwrap());
        }
        assert_ne!(paths[0], paths[1]);
        assert!(paths.iter().all(|p| read(p).unwrap() == b"RIFF"));
        // One that the page gave up does not stay.
        keeping.start(&dir, "half.wav").unwrap();
        keeping.start(&dir, "whole.wav").unwrap();
        assert!(!dir.join("half.wav").exists());
        assert!(read(&dir.join("notes.txt")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
