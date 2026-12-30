// SPDX-License-Identifier: GPL-2.0-or-later

//! Unfinished broadcasts, kept in a file across restarts.
//!
//! A station that keeps them writes what it has heard to one file. After a
//! restart, what the file holds is set aside: the station lists it and does
//! nothing with it until a client asks to resume or discard it. Until then
//! it stays in the file next to whatever the station hears now.
//!
//! The file is a [`Checkpoint`]: broadcast packets as received, with a
//! checksum. It is replaced whole by a thread of its own, so a slow disk
//! never holds up the modem.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathommodem_broadcast::transfer::MAX_ACTIVE_TRANSFERS;
use fathommodem_broadcast::Checkpoint;

use crate::engine::Engine;
use crate::transfer::broadcast_id;

/// Least time between two writes of the file.
const WRITE_PERIOD: Duration = Duration::from_secs(2);

/// The saved broadcasts of one station.
#[derive(Debug)]
pub struct SavedBroadcasts {
    /// Left from earlier runs, waiting for a decision.
    held: Checkpoint,
    /// Packets heard when the file was last brought up to date.
    heard: u64,
    dirty: bool,
    written: Option<Instant>,
    writer: FileWriter,
}

/// Replaces one file, on a thread of its own.
#[derive(Debug)]
pub(crate) struct FileWriter {
    /// The thread and its queue, until it is told to finish.
    running: Option<(Sender<Vec<u8>>, JoinHandle<()>)>,
}

impl FileWriter {
    pub fn start(path: PathBuf) -> io::Result<Self> {
        let (sender, contents) = mpsc::channel::<Vec<u8>>();
        let thread = thread::Builder::new()
            .name("saved".to_string())
            .spawn(move || {
                let mut failed = false;
                while let Ok(mut bytes) = contents.recv() {
                    // Only the latest matters.
                    while let Ok(newer) = contents.try_recv() {
                        bytes = newer;
                    }
                    let result = replace(&path, &bytes);
                    if let (Err(e), false) = (&result, failed) {
                        let _ = writeln!(io::stderr(), "cannot save {}: {e}", path.display());
                    }
                    failed = result.is_err();
                }
            })?;
        Ok(Self {
            running: Some((sender, thread)),
        })
    }

    /// Replace the file with `bytes`, soon.
    pub fn write(&self, bytes: Vec<u8>) {
        if let Some((sender, _)) = &self.running {
            let _ = sender.send(bytes);
        }
    }

    /// Wait until everything is on the disk. Nothing is written after that.
    pub fn finish(&mut self) {
        if let Some((sender, thread)) = self.running.take() {
            drop(sender);
            let _ = thread.join();
        }
    }
}

/// Move an unreadable file out of the way. Returns a warning to show.
pub(crate) fn set_aside(path: &Path, extension: &str) -> io::Result<String> {
    let aside = path.with_extension(extension);
    fs::rename(path, &aside)?;
    Ok(format!(
        "{} could not be read and is now {}",
        path.display(),
        aside.display()
    ))
}

impl SavedBroadcasts {
    /// Keep the station `call`'s broadcasts in `dir`, and set aside what
    /// is there. Returns a warning when an unreadable file was moved out
    /// of the way.
    ///
    /// # Errors
    ///
    /// If the directory or the file cannot be used.
    pub fn open(dir: &Path, call: &str) -> io::Result<(Self, Option<String>)> {
        fs::create_dir_all(dir)?;
        let path = dir.join(format!("{}.fmrc", call.replace('/', "_")));
        let mut warning = None;
        let held = match fs::read(&path) {
            Ok(bytes) => Checkpoint::parse(&bytes).or_else(|_| {
                warning = Some(set_aside(&path, "damaged")?);
                Ok::<_, io::Error>(Checkpoint::default())
            })?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Checkpoint::default(),
            Err(e) => return Err(e),
        };
        let saved = Self {
            held,
            heard: 0,
            dirty: false,
            written: None,
            writer: FileWriter::start(path)?,
        };
        Ok((saved, warning))
    }

    /// Transfer ID and packet count of each broadcast waiting for a
    /// decision.
    pub fn waiting(&self) -> impl Iterator<Item = (String, usize)> + '_ {
        self.held
            .files()
            .map(|(id, packets)| (broadcast_id(id), packets))
    }

    /// Hand the waiting broadcast `transfer`, or all of them, to `engine`.
    /// Returns how many.
    ///
    /// # Errors
    ///
    /// If none matches, or the station cannot follow that many at once.
    /// Nothing changes then.
    pub fn resume(
        &mut self,
        transfer: Option<&str>,
        engine: &mut Engine,
    ) -> Result<usize, &'static str> {
        let mut together =
            Checkpoint::parse(&engine.broadcast_checkpoint()).map_err(|_| "cannot resume")?;
        let mut left = self.held.clone();
        let (chosen, count) = Self::choose(&mut left, transfer)?;
        together.merge(chosen.clone());
        if together.files().count() > MAX_ACTIVE_TRANSFERS {
            return Err("too many broadcasts at once; resume or discard them one at a time");
        }
        engine
            .resume_broadcasts(&chosen.to_bytes())
            .map_err(|_| "cannot resume")?;
        self.held = left;
        self.dirty = true;
        Ok(count)
    }

    /// Forget the waiting broadcast `transfer`, or all of them. Returns
    /// how many.
    ///
    /// # Errors
    ///
    /// If none matches.
    pub fn discard(&mut self, transfer: Option<&str>) -> Result<usize, &'static str> {
        let (_, count) = Self::choose(&mut self.held, transfer)?;
        self.dirty = true;
        Ok(count)
    }

    /// The station received `transfer` whole without the saved part.
    pub fn finished(&mut self, transfer: &str) {
        let _ = self.discard(Some(transfer));
    }

    fn choose(
        from: &mut Checkpoint,
        transfer: Option<&str>,
    ) -> Result<(Checkpoint, usize), &'static str> {
        let mut chosen = Checkpoint::default();
        let ids: Vec<u32> = from.files().map(|(id, _)| id).collect();
        for id in ids {
            if transfer.is_none_or(|t| t == broadcast_id(id)) {
                chosen.merge(from.take(id).unwrap_or_default());
            }
        }
        match chosen.files().count() {
            0 => Err("no such saved broadcast"),
            count => Ok((chosen, count)),
        }
    }

    /// Bring the file up to date with `engine` when it is time to. Returns
    /// how long until it should be called again, if there is more to write.
    pub fn update(&mut self, engine: &Engine) -> Option<Duration> {
        let heard = engine.broadcast_stats().packets;
        if heard != self.heard {
            self.heard = heard;
            self.dirty = true;
        }
        if !self.dirty {
            return None;
        }
        let since = self.written.map_or(WRITE_PERIOD, |t| t.elapsed());
        if since < WRITE_PERIOD {
            return Some(WRITE_PERIOD - since);
        }
        self.write(engine);
        None
    }

    fn write(&mut self, engine: &Engine) {
        let Ok(mut all) = Checkpoint::parse(&engine.broadcast_checkpoint()) else {
            return;
        };
        all.merge(self.held.clone());
        self.writer.write(all.to_bytes());
        self.dirty = false;
        self.written = Some(Instant::now());
    }

    /// Write what is left and wait until it is on the disk.
    pub fn close(mut self, engine: &Engine) {
        let _ = self.update(engine);
        if self.dirty {
            self.write(engine);
        }
        self.writer.finish();
    }
}

/// Replace `path` whole, so a crash leaves the old file or the new one.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut fresh = path.as_os_str().to_owned();
    fresh.push(".new");
    let fresh = PathBuf::from(fresh);
    let mut file = File::create(&fresh)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&fresh, path)
}
