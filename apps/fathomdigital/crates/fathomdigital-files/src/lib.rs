//! File transfers over a running FathomModem.
//!
//! [`Files`] keeps a list of transfers and the files received, in one folder
//! of this computer. It talks to the modem's native port on loopback. The
//! modem owns the radio. A file goes out only when the operator sends it or
//! resumes it. The modem answers stations that call only after
//! [`Files::receive`], and then sends the answer that a file arrived whole, in
//! the session the other station opened.

#![forbid(unsafe_code)]

mod book;
pub mod envelope;
pub mod link;
mod tell;
mod worker;

pub use book::{Direction, Entry, State};
pub use tell::{Notices, Teller};
pub use worker::{Ask, View, Worker};

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use book::{Book, Step};
use link::Link;
use serde_json::{json, Value};

/// Save progress at most this often. A change of state is saved at once.
const SAVE_EVERY_MS: u64 = 2_000;

fn now_ms() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |d| d.as_millis() as u64)
}

/// The transfers of this computer.
pub struct Files {
    dir: PathBuf,
    book: Book,
    link: Option<Link>,
    /// This station's callsign, as the modem has it.
    call: String,
    saved_ms: u64,
    /// One program at a time has the folder.
    _lock: File,
}

impl Files {
    /// Open the folder `dir`, and make it when it is new.
    pub fn open(dir: &Path) -> Result<Self, String> {
        let why = |e: io::Error| format!("{}: {e}", dir.display());
        fs::create_dir_all(dir.join("held")).map_err(why)?;
        let lock = File::create(dir.join("lock")).map_err(why)?;
        if lock.try_lock().is_err() {
            return Err("the file transfers are open in another window or command".into());
        }
        let file = dir.join("transfers.json");
        let book = match fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| format!("{} cannot be read: {e}", file.display()))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Book::default(),
            Err(e) => return Err(why(e)),
        };
        let mut files = Self {
            dir: dir.into(),
            book,
            link: None,
            call: String::new(),
            saved_ms: 0,
            _lock: lock,
        };
        // What was under way when the program stopped.
        files.book.modem_gone(now_ms());
        Ok(files)
    }

    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.book.entries
    }

    #[must_use]
    pub fn entry(&self, number: u32) -> Option<&Entry> {
        self.book.get(number)
    }

    #[must_use]
    pub fn call(&self) -> Option<&str> {
        self.link.as_ref().map(|_| self.call.as_str())
    }

    /// Connect to the modem's native port. Nothing is transmitted.
    pub fn connect(&mut self, addr: SocketAddr) -> Result<(), String> {
        let mut link = Link::open(addr)?;
        let hello = link.ask(json!({"op": "hello"}))?;
        self.call = hello["call"].as_str().unwrap_or_default().to_string();
        link.ask(json!({"op": "transfers", "on": true}))?;
        let kept = link.ask(json!({"op": "saved"}))?;
        self.book.kept(&kept);
        self.link = Some(link);
        self.save()
    }

    /// Take files from now on: the modem answers stations that call, until
    /// this connection ends. That keys the radio without asking again.
    pub fn receive(&mut self) -> Result<(), String> {
        self.link()?.answer(true)
    }

    /// Leave the modem. A transfer under way counts as stopped here, though
    /// the modem may finish it.
    pub fn disconnect(&mut self) {
        if self.link.take().is_some() {
            self.book.modem_gone(now_ms());
            let _ = self.save();
        }
    }

    fn link(&mut self) -> Result<&mut Link, String> {
        self.link
            .as_mut()
            .ok_or("not connected to the modem".into())
    }

    /// Send a file to one station and ask it to check the whole. The modem
    /// calls it as soon as the channel is clear. A `resumable` transfer can go
    /// on after a break. It needs both modems to keep sessions, and uses a
    /// draft of their next on-air format.
    pub fn send(
        &mut self,
        to: &str,
        name: &str,
        data: &[u8],
        resumable: bool,
    ) -> Result<u32, String> {
        let to = to.trim().to_ascii_uppercase();
        self.may_start(data)?;
        let (number, wire) = self.book.send(&to, name, data, now_ms());
        // Written before the modem has it, so a crash cannot hide a call.
        self.save()?;
        let request = json!({
            "op": "connect", "to": to, "resumable": resumable, "base64": link::base64(&wire)
        });
        let asked = self.link()?.ask(request);
        self.asked(number, asked)
    }

    /// Send a file to every station that hears it. Nobody confirms it.
    pub fn broadcast(&mut self, name: &str, data: &[u8]) -> Result<u32, String> {
        self.may_start(data)?;
        let number = self.book.broadcast(name, data, now_ms());
        self.save()?;
        let name = envelope::plain_name(name);
        let request = json!({"op": "broadcast", "name": name, "base64": link::base64(data)});
        let asked = self.link()?.ask(request);
        self.asked(number, asked)
    }

    fn may_start(&mut self, data: &[u8]) -> Result<(), String> {
        self.link()?;
        if self.book.busy() {
            return Err("a transfer is under way".into());
        }
        if data.is_empty() {
            return Err("the file is empty".into());
        }
        if data.len() > envelope::MAX_FILE - 1024 {
            return Err("the file is larger than 16 MB".into());
        }
        Ok(())
    }

    fn asked(&mut self, number: u32, asked: Result<Value, String>) -> Result<u32, String> {
        let done = match &asked {
            Ok(reply) => {
                self.book.accepted(number, reply);
                Ok(number)
            }
            Err(why) => {
                self.book.refused(number, why, now_ms());
                Err(why.clone())
            }
        };
        self.save()?;
        done
    }

    /// Stop the transfer that is under way. When the modem keeps sessions it
    /// can go on later.
    pub fn pause(&mut self, number: u32) -> Result<(), String> {
        let entry = self.book.get(number).ok_or("no such transfer")?;
        if !entry.state.is_active() {
            return Err("that transfer is not under way".into());
        }
        self.link()?.ask(json!({"op": "abort"})).map(|_| ())
    }

    /// Call the other station and go on where a transfer stopped.
    pub fn resume(&mut self, number: u32) -> Result<(), String> {
        let entry = self.book.get(number).ok_or("no such transfer")?;
        let (
            State::Stopped {
                can_resume: true, ..
            },
            Some(session),
        ) = (&entry.state, entry.session.clone())
        else {
            return Err("that transfer cannot go on; send the file again".into());
        };
        if self.book.busy() {
            return Err("a transfer is under way".into());
        }
        let asked = self
            .link()?
            .ask(json!({"op": "resume", "session": session}));
        match asked {
            Ok(_) => {
                self.book.resuming(number, now_ms());
                self.save()
            }
            Err(why) => {
                self.book.refused(number, &why, now_ms());
                self.save()?;
                Err(why)
            }
        }
    }

    /// Copy a received file to where the operator wants it. An existing file
    /// is not replaced.
    pub fn save_as(&mut self, number: u32, to: &Path) -> Result<(), String> {
        let entry = self.book.get(number).ok_or("no such transfer")?;
        if !entry.held || entry.state.is_active() {
            return Err("there is no received file to save".into());
        }
        let why = |e: io::Error| format!("{}: {e}", to.display());
        let data = fs::read(self.held(number)).map_err(why)?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(to)
            .map_err(why)?;
        file.write_all(&data)
            .and_then(|()| file.sync_all())
            .map_err(why)?;
        if let Some(entry) = self.book.get_mut(number) {
            entry.saved_to = Some(to.display().to_string());
        }
        self.save()
    }

    /// Take a transfer off the list, with its received file and what the
    /// modem kept of it.
    pub fn remove(&mut self, number: u32) -> Result<(), String> {
        let entry = self.book.get(number).ok_or("no such transfer")?;
        if entry.state.is_active() {
            return Err("stop the transfer first".into());
        }
        if let Some(session) = entry.session.clone() {
            self.link()?
                .ask(json!({"op": "discard", "session": session}))?;
        }
        match fs::remove_file(self.held(number)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
        self.book.remove(number);
        self.save()
    }

    /// Take in what the modem has to say for up to `wait`. True when the list
    /// changed. An error means the modem is gone.
    pub fn poll(&mut self, wait: Duration) -> Result<bool, String> {
        let now = now_ms();
        let event = match self.link()?.next(wait) {
            Ok(event) => event,
            Err(why) => {
                self.link = None;
                self.book.modem_gone(now);
                self.save()?;
                return Err(why);
            }
        };
        let before: Vec<State> = self.book.entries.iter().map(|e| e.state.clone()).collect();
        let mut steps = self.book.tick(now);
        if let Some(event) = &event {
            steps.extend(self.book.event(event, now));
        }
        self.run(steps, now)?;
        let after = self.book.entries.iter().map(|e| &e.state);
        let same = before.len() == self.book.entries.len() && before.iter().eq(after);
        // Received bytes on disk and their count have to agree.
        let data = event
            .as_ref()
            .is_some_and(|e| e["event"] == json!("received"));
        if !same || data || (event.is_some() && now > self.saved_ms + SAVE_EVERY_MS) {
            self.save()?;
        }
        // The modem decides which broken sessions it keeps.
        let broke = event.as_ref().is_some_and(|e| {
            matches!(
                e["event"].as_str(),
                Some("failed" | "aborted" | "disconnected")
            )
        });
        if broke {
            if let Ok(kept) = self.link()?.ask(json!({"op": "saved"})) {
                self.book.kept(&kept);
                self.save()?;
            }
        }
        Ok(event.is_some())
    }

    fn run(&mut self, mut steps: Vec<Step>, now: u64) -> Result<(), String> {
        while !steps.is_empty() {
            match steps.remove(0) {
                Step::Ask(request) => {
                    // A refusal here means the session has just ended, which
                    // comes as an event of its own.
                    let _ = self.link()?.ask(request);
                }
                Step::Append(number, data) => {
                    let mut file = OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(self.held(number))
                        .map_err(|e| e.to_string())?;
                    file.write_all(&data).map_err(|e| e.to_string())?;
                }
                Step::Check(number) => {
                    let stream = fs::read(self.held(number)).map_err(|e| e.to_string())?;
                    steps.extend(self.book.arrived(number, &stream, now));
                }
                // Before the answer goes out: it promises that the file is here.
                Step::Store(number, data) => replace(&self.held(number), &data)?,
            }
        }
        Ok(())
    }

    fn held(&self, number: u32) -> PathBuf {
        self.dir.join("held").join(number.to_string())
    }

    fn save(&mut self) -> Result<(), String> {
        self.saved_ms = now_ms();
        let bytes = serde_json::to_vec(&self.book).map_err(|e| e.to_string())?;
        replace(&self.dir.join("transfers.json"), &bytes)
    }
}

/// Write a whole new file over an old one, so a crash leaves one of them.
fn replace(path: &Path, data: &[u8]) -> Result<(), String> {
    let fresh = path.with_extension("new");
    File::create(&fresh)
        .and_then(|mut file| {
            file.write_all(data)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&fresh, path))
        .map_err(|e| format!("{}: {e}", path.display()))
}
