// SPDX-License-Identifier: MIT

//! The gateway's own files: `gateway.json`, the log, and the controls link.
//!
//! All of them can be read only by the user who runs the station. On Windows
//! that follows from the folder, which belongs to the user's profile.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

const REGISTRY: &str = "gateway.json";
const LOG: &str = "gateway-log.jsonl";
const LINK: &str = "controls-link.txt";
/// The log is moved aside once at this size, so it cannot fill a disk.
const MAX_LOG: u64 = 1024 * 1024;

/// A device that joined with a code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Device {
    pub id: String,
    pub name: String,
    /// The operator lets it set the dial and mode.
    #[serde(default)]
    pub tune: bool,
    /// SHA-256 of its key.
    pub key: String,
    /// UTC.
    pub added: String,
    #[serde(default)]
    pub seen: Option<String>,
}

/// The key and certificate, in hexadecimal.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Identity {
    pub key: String,
    pub certificate: String,
    /// Seconds since 1970 when the certificate ends.
    pub until: i64,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Saved {
    #[serde(default)]
    pub devices: Vec<Device>,
    /// Argon2id. None while the shared password is off.
    #[serde(default)]
    pub password: Option<String>,
    /// Shown to viewers when set.
    #[serde(default)]
    pub callsign: Option<String>,
    #[serde(default)]
    pub identity: Option<Identity>,
}

/// One line of the log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Entry {
    pub at: String,
    pub what: &'static str,
    pub name: String,
    pub from: String,
}

#[derive(Clone, Debug)]
pub(crate) struct Store {
    dir: PathBuf,
}

impl Store {
    pub(crate) fn open(dir: &Path) -> io::Result<(Self, Saved)> {
        let mut make = fs::DirBuilder::new();
        make.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        make.create(dir)?;
        let store = Self {
            dir: dir.to_path_buf(),
        };
        // A damaged file is left alone. Starting afresh would drop every
        // device and the key they trust.
        let saved = match fs::read(store.dir.join(REGISTRY)) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| {
                io::Error::new(
                    ErrorKind::InvalidData,
                    format!("{}: {e}", store.dir.join(REGISTRY).display()),
                )
            })?,
            Err(err) if err.kind() == ErrorKind::NotFound => Saved::default(),
            Err(err) => return Err(err),
        };
        Ok((store, saved))
    }

    pub(crate) fn save(&self, saved: &Saved) -> io::Result<()> {
        self.write(REGISTRY, &serde_json::to_vec_pretty(saved)?)
    }

    pub(crate) fn save_link(&self, link: &str) -> io::Result<()> {
        self.write(LINK, format!("{link}\n").as_bytes())
    }

    pub(crate) fn link_path(dir: &Path) -> PathBuf {
        dir.join(LINK)
    }

    /// Whole or not at all: a new file takes the old one's place.
    fn write(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let part = self.dir.join(format!("{name}.part"));
        match fs::remove_file(&part) {
            Err(err) if err.kind() != ErrorKind::NotFound => return Err(err),
            _ => {}
        }
        let mut file = private(OpenOptions::new().write(true).create_new(true), &part)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&part, self.dir.join(name))
    }

    pub(crate) fn log(&self, entry: &Entry) -> io::Result<()> {
        let path = self.dir.join(LOG);
        if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_LOG) {
            fs::rename(&path, self.dir.join(format!("{LOG}.old")))?;
        }
        let mut line = serde_json::to_vec(entry)?;
        line.push(b'\n');
        private(OpenOptions::new().append(true).create(true), &path)?.write_all(&line)
    }
}

fn private(options: &mut OpenOptions, path: &Path) -> io::Result<File> {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    options.open(path)
}

/// `2026-12-22T19:44:59Z`.
pub(crate) fn utc() -> String {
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
