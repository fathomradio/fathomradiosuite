// SPDX-License-Identifier: GPL-2.0-or-later

//! The names of the streams that run on this computer.
//!
//! Without a name a program must be told the address of a stream. With one,
//! the source writes where it is into a folder of the user, and any program of
//! that user can list what runs. The folder holds no samples and starts
//! nothing. A source holds a lock as long as it runs, and the operating system
//! lets go of it however the program ends, so one that crashed is not listed.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::{Payload, StreamServer};

/// Most streams that are listed.
pub const MOST_NAMED: usize = 32;
/// Longest name, in characters.
const LONGEST: usize = 32;
/// A program that only looks holds the lock for a moment.
const LOCK_WAIT: Duration = Duration::from_millis(300);
/// Longest file that is read, in bytes.
const MOST_BYTES: u64 = 4096;

/// A stream that runs now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    pub name: String,
    /// The program that offers it.
    pub from: String,
    pub addr: SocketAddr,
    /// Samples per second, when it offers I/Q.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iq: Option<u32>,
    /// Samples per second, when it offers audio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<u32>,
}

impl Named {
    /// The rate of `payload`, when it is offered.
    #[must_use]
    pub fn rate(&self, payload: Payload) -> Option<u32> {
        match payload {
            Payload::Iq => self.iq,
            Payload::Audio => self.audio,
        }
    }
}

/// Keeps a stream in the list until dropped.
#[derive(Debug)]
pub struct Listing {
    file: PathBuf,
    _alive: File,
}

impl Drop for Listing {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.file);
    }
}

/// `fathom/streams` in the user's data folder.
#[must_use]
pub fn streams_dir() -> Option<PathBuf> {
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
    base.map(|base| base.join("fathom").join("streams"))
}

/// Whether `name` can name a stream: letters, digits, spaces, `-`, `_` and `.`.
#[must_use]
pub fn is_stream_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && !name.starts_with('-')
        && name.chars().count() <= LONGEST
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || " -_.".contains(c))
}

/// The same for names that differ only in case, and safe on every system.
fn stem(name: &str) -> String {
    name.to_lowercase()
        .bytes()
        .fold("s-".to_string(), |all, b| match b {
            b'a'..=b'z' | b'0'..=b'9' => all + &char::from(b).to_string(),
            _ => format!("{all}_{b:02x}"),
        })
}

fn private(options: &mut OpenOptions) -> &mut OpenOptions {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    options
}

/// List `server` as `name` in the folder `dir`, for as long as the result is
/// kept.
///
/// # Errors
///
/// The name cannot be used or names a stream that runs, or the folder cannot
/// be written.
pub fn name_stream(
    dir: &Path,
    name: &str,
    from: &str,
    server: &StreamServer,
) -> io::Result<Listing> {
    if !is_stream_name(name) {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            format!("a stream's name has 1 to {LONGEST} letters, digits, spaces, - _ or ."),
        ));
    }
    fs::create_dir_all(dir)?;
    let stem = stem(name);
    let alive = private(OpenOptions::new().create(true).truncate(false).write(true))
        .open(dir.join(format!("{stem}.lock")))?;
    let until = Instant::now() + LOCK_WAIT;
    loop {
        match alive.try_lock() {
            Ok(()) => break,
            Err(TryLockError::Error(err)) => return Err(err),
            Err(TryLockError::WouldBlock) if Instant::now() >= until => {
                return Err(io::Error::new(
                    ErrorKind::AlreadyExists,
                    format!("a stream with the name {name} runs already"),
                ));
            }
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    let entry = Named {
        name: name.into(),
        from: from.into(),
        addr: server.local_addr(),
        iq: server.offered(Payload::Iq),
        audio: server.offered(Payload::Audio),
    };
    let file = dir.join(format!("{stem}.json"));
    // Beside it first, so nobody reads half of it.
    let partial = dir.join(format!("{stem}.partial"));
    let text = serde_json::to_vec(&entry)?;
    io::Write::write_all(
        &mut private(OpenOptions::new().create(true).truncate(true).write(true)).open(&partial)?,
        &text,
    )?;
    fs::rename(&partial, &file)?;
    Ok(Listing {
        file,
        _alive: alive,
    })
}

/// The streams that run, by name. Nothing is connected to.
///
/// # Errors
///
/// The folder cannot be read. One that is not there yet lists nothing.
pub fn named_streams(dir: &Path) -> io::Result<Vec<Named>> {
    let files = match fs::read_dir(dir) {
        Ok(files) => files,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut all: Vec<Named> = files.filter_map(|file| read(&file.ok()?.path())).collect();
    all.sort_by_cached_key(|one| one.name.to_lowercase());
    all.truncate(MOST_NAMED);
    Ok(all)
}

/// The stream that runs under `name`.
///
/// # Errors
///
/// None does, or the folder cannot be read.
pub fn find_stream(dir: &Path, name: &str) -> io::Result<Named> {
    let wanted = stem(name.trim());
    named_streams(dir)?
        .into_iter()
        .find(|one| stem(&one.name) == wanted)
        .ok_or_else(|| {
            io::Error::new(
                ErrorKind::NotFound,
                format!("no stream with the name {} runs", name.trim()),
            )
        })
}

fn read(file: &Path) -> Option<Named> {
    if file.extension()? != "json" {
        return None;
    }
    let lock = File::open(file.with_extension("lock")).ok()?;
    // Whoever can have it finds that the source is gone.
    if !matches!(lock.try_lock_shared(), Err(TryLockError::WouldBlock)) {
        return None;
    }
    if fs::metadata(file).ok()?.len() > MOST_BYTES {
        return None;
    }
    let one: Named = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
    let sound = is_stream_name(&one.name)
        && file.file_stem()?.to_str()? == stem(&one.name)
        && one.addr.ip().is_loopback()
        && one.from.chars().count() <= 64
        && !one.from.chars().any(char::is_control);
    sound.then_some(one)
}
