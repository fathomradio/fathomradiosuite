// SPDX-License-Identifier: GPL-2.0-or-later

//! The registry of devices and its log.
//!
//! Both can be read only by the user who runs the program. On Windows
//! that follows from the folder, which belongs to the user's profile.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

/// The log is moved aside once at this size, so it cannot fill a disk.
const MAX_LOG: u64 = 1024 * 1024;

/// A device that joined with a code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    /// Random, and not a secret.
    pub id: String,
    /// What the device calls itself.
    pub name: String,
    /// The one permission beyond joining, off until the operator gives it. The
    /// station gateway uses it for tuning.
    #[serde(default, rename = "tune", skip_serializing_if = "std::ops::Not::not")]
    pub granted: bool,
    /// SHA-256 of its key.
    pub key: String,
    /// UTC.
    pub added: String,
    /// UTC, written down now and then.
    #[serde(default)]
    pub seen: Option<String>,
}

/// The key and certificate, in hexadecimal.
#[derive(Clone, Serialize, Deserialize)]
pub struct Identity {
    /// The private key.
    pub key: String,
    /// The certificate.
    pub certificate: String,
    /// Seconds since 1970 when the certificate ends.
    pub until: i64,
}

/// The registry file. `E` is what the app keeps beside its devices.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Saved<E> {
    /// The devices that may connect.
    #[serde(default)]
    pub devices: Vec<Device>,
    /// The listener's key and certificate.
    #[serde(default)]
    pub identity: Option<Identity>,
    /// The app's own settings, on the same level of the file.
    #[serde(flatten)]
    pub extra: E,
}

/// One line of the log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    /// UTC.
    pub at: String,
    /// What happened.
    pub what: &'static str,
    /// The device's name.
    pub name: String,
    /// Its address.
    pub from: String,
}

/// Where the registry is kept.
#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
    name: &'static str,
}

impl Store {
    /// Use `NAME.json` and `NAME-log.jsonl` in `dir`, which is made if needed.
    ///
    /// # Errors
    ///
    /// The folder cannot be used, or the registry is damaged. A damaged file is
    /// left alone: starting afresh would drop every device and the key they
    /// trust.
    pub fn open<E: Default + DeserializeOwned>(
        dir: &Path,
        name: &'static str,
    ) -> io::Result<(Self, Saved<E>)> {
        let mut make = fs::DirBuilder::new();
        make.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        make.create(dir)?;
        let store = Self {
            dir: dir.to_path_buf(),
            name,
        };
        let path = store.registry();
        let saved = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| {
                io::Error::new(ErrorKind::InvalidData, format!("{}: {e}", path.display()))
            })?,
            Err(err) if err.kind() == ErrorKind::NotFound => Saved::default(),
            Err(err) => return Err(err),
        };
        Ok((store, saved))
    }

    fn registry(&self) -> PathBuf {
        self.dir.join(format!("{}.json", self.name))
    }

    /// Save the registry.
    ///
    /// # Errors
    ///
    /// It could not be written. The file before it is still whole.
    pub fn save<E: Serialize>(&self, saved: &Saved<E>) -> io::Result<()> {
        write_private(&self.registry(), &serde_json::to_vec_pretty(saved)?)
    }

    /// Add a line to the log.
    ///
    /// # Errors
    ///
    /// It could not be written.
    pub fn log(&self, entry: &Entry) -> io::Result<()> {
        let path = self.dir.join(format!("{}-log.jsonl", self.name));
        if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_LOG) {
            fs::rename(&path, path.with_extension("jsonl.old"))?;
        }
        let mut line = serde_json::to_vec(entry)?;
        line.push(b'\n');
        private(OpenOptions::new().append(true).create(true), &path)?.write_all(&line)
    }
}

/// Write a file only this user can read, whole or not at all: a new file takes
/// the old one's place.
///
/// # Errors
///
/// It could not be written.
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    match fs::remove_file(&part) {
        Err(err) if err.kind() != ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    let mut file = private(OpenOptions::new().write(true).create_new(true), &part)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&part, path)
}

fn private(options: &mut OpenOptions, path: &Path) -> io::Result<File> {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    options.open(path)
}

/// `2026-12-22T19:44:59Z`.
#[must_use]
pub fn utc() -> String {
    let now = OffsetDateTime::now_utc();
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}
