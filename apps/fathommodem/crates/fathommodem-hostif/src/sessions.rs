// SPDX-License-Identifier: GPL-2.0-or-later

//! Broken sessions, kept in a file across restarts.
//!
//! A station that keeps them uses on-air version 4 for the sessions a client
//! asks to make resumable, and answers other stations that do. One file
//! holds a [`Checkpoint`] of every session that broke and of the one under
//! way. After a restart the station can answer a caller that resumes one of
//! them; it calls back itself only when a client asks.
//!
//! The file changes when a session starts or ends, when this station has
//! received more, and when a host adds data. How far the other station got
//! is not worth a write: it says so itself when the session is resumed.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use fathommodem_link::{Callsign, Checkpoint, SessionMark};

use crate::engine::Engine;
use crate::saved::{set_aside, FileWriter};

/// The broken sessions of one station.
#[derive(Debug)]
pub struct SavedSessions {
    dir: PathBuf,
    call: Callsign,
    /// What the file holds.
    marks: Vec<SessionMark>,
    writer: FileWriter,
}

fn path(dir: &Path, call: Callsign) -> PathBuf {
    dir.join(format!("{}.fmrs", call.as_str().replace('/', "_")))
}

fn encode(sessions: &[Checkpoint]) -> Vec<u8> {
    let mut out = Vec::new();
    for session in sessions {
        let bytes = session.to_bytes();
        out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        out.extend_from_slice(&bytes);
    }
    out
}

fn decode(mut bytes: &[u8]) -> Option<Vec<Checkpoint>> {
    let mut sessions = Vec::new();
    while !bytes.is_empty() {
        let (len, rest) = bytes.split_first_chunk::<4>()?;
        let len = usize::try_from(u32::from_be_bytes(*len)).ok()?;
        let (session, rest) = rest.split_at_checked(len)?;
        sessions.push(Checkpoint::from_bytes(session)?);
        bytes = rest;
    }
    Some(sessions)
}

impl SavedSessions {
    /// Keep `engine`'s sessions in `dir`, and hand it those that are there.
    /// Returns a warning when an unreadable file was moved out of the way.
    ///
    /// # Errors
    ///
    /// If the directory or the file cannot be used.
    pub fn open(dir: &Path, engine: &mut Engine) -> io::Result<(Self, Option<String>)> {
        fs::create_dir_all(dir)?;
        let call = engine.call();
        let path = path(dir, call);
        let mut warning = None;
        let sessions = match fs::read(&path) {
            Ok(bytes) => match decode(&bytes) {
                Some(sessions) => sessions,
                None => {
                    warning = Some(set_aside(&path, "damaged-sessions")?);
                    Vec::new()
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        for session in sessions {
            engine.keep_session(session);
        }
        let saved = Self {
            dir: dir.to_path_buf(),
            call,
            marks: engine.session_marks(),
            writer: FileWriter::start(path)?,
        };
        Ok((saved, warning))
    }

    /// Bring the file up to date with `engine`. When its callsign changed,
    /// turn to that callsign's file; the old one stays as it is.
    ///
    /// # Errors
    ///
    /// If the new callsign's file cannot be used. Nothing is kept then.
    pub fn update(&mut self, engine: &mut Engine) -> io::Result<Option<String>> {
        if engine.call() != self.call {
            // Wait for the last write, in case that callsign comes back.
            self.writer.finish();
            let (fresh, warning) = Self::open(&self.dir, engine)?;
            *self = fresh;
            return Ok(warning);
        }
        let marks = engine.session_marks();
        if marks != self.marks {
            self.marks = marks;
            self.writer.write(encode(&engine.session_checkpoints()));
        }
        Ok(None)
    }

    /// Write how things stand and wait until it is on the disk.
    pub fn close(mut self, engine: &Engine) {
        if engine.call() == self.call {
            self.writer.write(encode(&engine.session_checkpoints()));
        }
        self.writer.finish();
    }
}
