// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! One list of the recordings that the suite's apps made on this computer.
//!
//! Each app keeps its files where it always did. When a recording is
//! complete, the app adds a short note about it to a folder of the user, and
//! any app of that user can list and find them. The folder holds no sound, and
//! nothing here moves, changes or deletes a recording.
//!
//! ```
//! use fathom_recordings::{add, list, Kind, Recording};
//!
//! # let folder = std::env::temp_dir().join(format!("fathom-example-{}", std::process::id()));
//! # std::fs::create_dir_all(&folder)?;
//! # let wav = folder.join("evening.wav");
//! # std::fs::write(&wav, b"RIFF")?;
//! let library = folder.join("library");
//! add(&library, &Recording {
//!     from: "FathomDigital".into(),
//!     start_ms: 1_700_000_000_000,
//!     seconds: 90.0,
//!     freq_hz: Some(14_074_000),
//!     ..Recording::new(&wav, Kind::Audio)
//! })?;
//! let all = list(&library)?;
//! assert_eq!(all[0].recording.freq_hz, Some(14_074_000));
//! # std::fs::remove_dir_all(folder)?;
//! # Ok::<(), std::io::Error>(())
//! ```

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Most recordings that are listed, the newest.
pub const MOST: usize = 2_000;
/// Longest text of an entry, in characters.
const LONGEST: usize = 200;
/// Longest entry that is read, in bytes.
const MOST_BYTES: u64 = 16_384;

/// What a file holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Sound from a receiver.
    Audio,
    /// I/Q samples, which a receiver program can tune in.
    Iq,
    /// Both sides of a contact.
    Contact,
}

/// A recording and what its app knows of it. An empty text, or `None`, is not
/// known.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recording {
    pub file: PathBuf,
    pub kind: Kind,
    /// The app that made it.
    #[serde(default)]
    pub from: String,
    /// UTC milliseconds since 1970 of the first sample. Zero is not known.
    #[serde(default)]
    pub start_ms: i64,
    #[serde(default)]
    pub seconds: f64,
    /// The dial, or the middle of I/Q, in hertz.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freq_hz: Option<u64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
    /// The station that is heard.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub call: String,
    /// Anything else, such as the satellite or the contest.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl Recording {
    /// A recording of which nothing else is known yet.
    #[must_use]
    pub fn new(file: &Path, kind: Kind) -> Self {
        Self {
            file: file.into(),
            kind,
            from: String::new(),
            start_ms: 0,
            seconds: 0.0,
            freq_hz: None,
            mode: String::new(),
            call: String::new(),
            note: String::new(),
        }
    }
}

/// A recording in the list.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Found {
    /// Names the entry. The same file always has the same.
    pub id: String,
    /// Size of the file. None while it cannot be reached, as on a drive that
    /// is not plugged in.
    pub bytes: Option<u64>,
    #[serde(flatten)]
    pub recording: Recording,
}

/// `fathom/recordings` in the user's data folder.
#[must_use]
pub fn library_dir() -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let base = if cfg!(windows) {
        var("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|home| home.join(".local/share")))
    };
    base.map(|base| base.join("fathom").join("recordings"))
}

/// Sixteen hexadecimal digits of the path (FNV-1a, 64 bits).
fn id_of(file: &Path) -> String {
    let hash = file
        .to_string_lossy()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("{hash:016x}")
}

fn is_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn private(options: &mut OpenOptions) -> &mut OpenOptions {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    options
}

/// Put a complete recording into the list at `library`, or replace what is
/// known of it. The answer names the entry.
///
/// # Errors
///
/// There is no such file, or the list cannot be written.
pub fn add(library: &Path, recording: &Recording) -> io::Result<String> {
    let mut kept = recording.clone();
    kept.file = std::path::absolute(&recording.file)?;
    if !kept.file.is_file() {
        return Err(io::Error::new(
            ErrorKind::NotFound,
            format!("{} is not a file", kept.file.display()),
        ));
    }
    for text in [
        &mut kept.from,
        &mut kept.mode,
        &mut kept.call,
        &mut kept.note,
    ] {
        let plain = text.chars().filter(|c| !c.is_control());
        *text = plain.take(LONGEST).collect::<String>().trim().into();
    }
    if !kept.seconds.is_finite() || kept.seconds < 0.0 {
        kept.seconds = 0.0;
    }
    fs::create_dir_all(library)?;
    let id = id_of(&kept.file);
    // Beside it first, so nobody reads half of it.
    let partial = library.join(format!("{id}.{}.partial", std::process::id()));
    let mut open = OpenOptions::new();
    let mut file = private(open.create(true).truncate(true).write(true)).open(&partial)?;
    file.write_all(&serde_json::to_vec(&kept)?)?;
    drop(file);
    fs::rename(&partial, library.join(format!("{id}.json")))?;
    Ok(id)
}

/// The recordings, newest first. An entry whose file was deleted is taken out
/// of the list, but not one whose whole folder is away.
///
/// # Errors
///
/// The folder cannot be read. One that is not there yet lists nothing.
pub fn list(library: &Path) -> io::Result<Vec<Found>> {
    let entries = match fs::read_dir(library) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut all: Vec<Found> = entries
        .filter_map(|entry| look(&entry.ok()?.path()))
        .collect();
    all.sort_by(|a, b| {
        let newest = b.recording.start_ms.cmp(&a.recording.start_ms);
        newest.then_with(|| a.recording.file.cmp(&b.recording.file))
    });
    all.truncate(MOST);
    Ok(all)
}

/// The recording that `id` names.
///
/// # Errors
///
/// There is none, or the list cannot be read.
pub fn find(library: &Path, id: &str) -> io::Result<Found> {
    let found = is_id(id).then(|| look(&library.join(format!("{id}.json"))));
    found.flatten().ok_or_else(|| {
        io::Error::new(
            ErrorKind::NotFound,
            "this recording is not in the list any more",
        )
    })
}

/// Take an entry out of the list. The recording itself stays.
///
/// # Errors
///
/// It cannot be removed. One that is gone is no error.
pub fn forget(library: &Path, id: &str) -> io::Result<()> {
    if !is_id(id) {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "that names no entry",
        ));
    }
    match fs::remove_file(library.join(format!("{id}.json"))) {
        Err(err) if err.kind() != ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

/// One entry, when it is whole and its recording was not deleted.
fn look(entry: &Path) -> Option<Found> {
    let id = entry.file_name()?.to_str()?.strip_suffix(".json")?;
    if !is_id(id) {
        return None;
    }
    let mut text = Vec::new();
    File::open(entry)
        .ok()?
        .take(MOST_BYTES + 1)
        .read_to_end(&mut text)
        .ok()?;
    if text.len() as u64 > MOST_BYTES {
        return None;
    }
    let recording: Recording = serde_json::from_slice(&text).ok()?;
    // An entry that somebody copied or changed does not stand for another file.
    if id_of(&recording.file) != id {
        return None;
    }
    let bytes = match fs::metadata(&recording.file) {
        Ok(what) if what.is_file() => Some(what.len()),
        Ok(_) => return None,
        Err(err) => {
            let folder = recording.file.parent();
            if err.kind() == ErrorKind::NotFound && folder.is_some_and(Path::is_dir) {
                let _ = fs::remove_file(entry);
                return None;
            }
            None
        }
    };
    Some(Found {
        id: id.into(),
        bytes,
        recording,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("fathom-recordings-{name}-{}", std::process::id());
            let folder = Self(std::env::temp_dir().join(name));
            let _ = fs::remove_dir_all(&folder.0);
            fs::create_dir_all(folder.0.join("kept")).unwrap();
            folder
        }

        fn library(&self) -> PathBuf {
            self.0.join("library")
        }

        fn wav(&self, name: &str) -> PathBuf {
            let file = self.0.join("kept").join(name);
            fs::write(&file, b"RIFF").unwrap();
            file
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn what_apps_add_is_listed_newest_first() {
        let folder = Folder::new("list");
        let library = folder.library();
        assert_eq!(list(&library).unwrap(), []);
        let old = Recording {
            start_ms: 1_000,
            note: " RS-44\n ".into(),
            seconds: f64::NAN,
            ..Recording::new(&folder.wav("old.wav"), Kind::Audio)
        };
        let new = Recording {
            start_ms: 2_000,
            call: "K1ABC".into(),
            ..Recording::new(&folder.wav("new.wav"), Kind::Contact)
        };
        let id = add(&library, &old).unwrap();
        add(&library, &new).unwrap();
        let all = list(&library).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].recording, new);
        assert_eq!(
            (all[1].recording.note.as_str(), all[1].bytes),
            ("RS-44", Some(4))
        );
        assert_eq!(all[1].recording.seconds, 0.0);

        // The same file again is the same entry.
        let better = Recording {
            seconds: 12.5,
            ..old
        };
        assert_eq!(add(&library, &better).unwrap(), id);
        assert_eq!(find(&library, &id).unwrap().recording.seconds, 12.5);
        assert_eq!(list(&library).unwrap().len(), 2);

        forget(&library, &id).unwrap();
        forget(&library, &id).unwrap();
        assert!(better.file.is_file());
        assert!(find(&library, &id).is_err());
    }

    #[test]
    fn a_deleted_file_leaves_the_list_and_an_unplugged_drive_does_not() {
        let folder = Folder::new("gone");
        let library = folder.library();
        let one = folder.wav("one.wav");
        let two = folder.wav("two.wav");
        for file in [&one, &two] {
            add(&library, &Recording::new(file, Kind::Audio)).unwrap();
        }
        fs::remove_file(&one).unwrap();
        assert_eq!(list(&library).unwrap().len(), 1);
        let away = folder.0.join("away");
        fs::rename(folder.0.join("kept"), &away).unwrap();
        assert_eq!(list(&library).unwrap()[0].bytes, None);
        fs::rename(&away, folder.0.join("kept")).unwrap();
        assert_eq!(list(&library).unwrap()[0].bytes, Some(4));
    }

    #[test]
    fn nothing_else_is_taken_for_an_entry() {
        let folder = Folder::new("odd");
        let library = folder.library();
        let missing = Recording::new(&folder.0.join("none.wav"), Kind::Iq);
        assert!(add(&library, &missing).is_err());
        let id = add(&library, &Recording::new(&folder.wav("a.wav"), Kind::Iq)).unwrap();
        // A copy under another name, half an entry and a note of somebody.
        let entry = library.join(format!("{id}.json"));
        fs::copy(&entry, library.join("0123456789abcdef.json")).unwrap();
        fs::write(library.join("fedcba9876543210.json"), "{").unwrap();
        fs::write(library.join("notes.json"), "{}").unwrap();
        assert_eq!(list(&library).unwrap().len(), 1);
        for bad in ["", "../kept/a", "0123456789ABCDEF"] {
            assert!(find(&library, bad).is_err());
            assert!(forget(&library, bad).is_err());
        }
    }
}
