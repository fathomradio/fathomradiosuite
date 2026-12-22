//! The folder an activation is exchanged through: a memory stick or a drive
//! the field computers share. Each computer keeps one encrypted file there,
//! named `LABEL.ID.fqs`, and reads everyone's. Nothing here listens on a
//! network, and the key stays in its own file.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use fathomlogger_core::FieldBundle;

/// As large as a bundle can be.
const MAX_BYTES: u64 = fathomlogger_db::field::MAX_BYTES as u64;
/// More files than this is not an exchange folder.
const MAX_FILES: usize = 200;

/// This computer in the folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Computer {
    label: String,
    id: String,
}

impl Computer {
    /// `label` is what the other computers show. `id` is 16 hex digits this
    /// computer made up once.
    pub fn new(label: &str, id: &str) -> Result<Self, String> {
        let label = label.trim();
        let plain = |c: char| c.is_ascii_alphanumeric() || c == ' ' || c == '-';
        if label.is_empty() || label.len() > 24 || !label.chars().all(plain) {
            return Err(
                "name this computer with up to 24 letters, digits, spaces or dashes".into(),
            );
        }
        if !is_id(id) {
            return Err("this computer has no id for the shared folder".into());
        }
        Ok(Self {
            label: label.into(),
            id: id.into(),
        })
    }

    fn file(&self, extension: &str) -> String {
        format!("{}.{}.{extension}", self.label, self.id)
    }
}

fn is_id(text: &str) -> bool {
    text.len() == 16 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A file in the folder. `computer` is `None` for a loose snapshot, such as
/// one from the command line.
pub struct Found {
    pub name: String,
    pub computer: Option<String>,
    pub bundle: FieldBundle,
}

/// Read every bundle. A file that cannot be read is named in the second list.
pub fn read(folder: &Path, own: &Computer) -> Result<(Vec<Found>, Vec<String>), String> {
    let at = |e: std::io::Error| format!("{}: {e}", folder.display());
    let mut names = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(at)? {
        let entry = entry.map_err(at)?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.ends_with(".fqs") && entry.file_type().map_err(at)?.is_file() {
            names.push(name);
        }
    }
    if names.len() > MAX_FILES {
        return Err(format!("{} has too many files", folder.display()));
    }
    names.sort();
    let (mut found, mut problems) = (Vec::new(), Vec::new());
    for name in names {
        let mut data = Vec::new();
        let done = File::open(folder.join(&name))
            .and_then(|f| f.take(MAX_BYTES + 1).read_to_end(&mut data));
        if let Err(e) = done {
            problems.push(format!("{name}: {e}"));
            continue;
        }
        let mut parts = name.trim_end_matches(".fqs").splitn(2, '.');
        let (label, id) = (parts.next(), parts.next());
        let computer = id.filter(|id| is_id(id)).and(label).map(str::to_string);
        let mine = id == Some(own.id.as_str());
        found.push(Found {
            bundle: FieldBundle {
                other_computer: computer.is_some() && !mine,
                own: name == own.file("fqs"),
                data,
            },
            computer: computer.filter(|_| !mine),
            name,
        });
    }
    Ok((found, problems))
}

/// Leave this computer's bundle, replacing the one before. The file appears
/// whole or not at all.
pub fn publish(folder: &Path, own: &Computer, data: &[u8]) -> Result<PathBuf, String> {
    let path = folder.join(own.file("fqs"));
    let partial = folder.join(own.file("partial"));
    File::create(&partial)
        .and_then(|mut f| f.write_all(data).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::rename(&partial, &path))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// After a new name is published, take away this computer's files under the
/// old one. Other computers' files are never touched.
pub fn retire(folder: &Path, own: &Computer, found: &[Found]) {
    let mine = format!(".{}.fqs", own.id);
    for old in found.iter().filter(|f| f.name.ends_with(&mine)) {
        if old.name != own.file("fqs") {
            let _ = std::fs::remove_file(folder.join(&old.name));
        }
    }
}

/// Make a new activation key. An existing file is never replaced.
pub fn new_key(path: &Path) -> Result<(), String> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let key = fathomlogger_db::field::random::<32>().map_err(|e| e.to_string())?;
    options
        .open(path)
        .and_then(|mut file| file.write_all(&key).and_then(|()| file.sync_all()))
        .map_err(|e| format!("{}: {e}", path.display()))
}
