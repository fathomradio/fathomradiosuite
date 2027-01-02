//! The messages of this computer, in one folder: a list, and each message in
//! a file of its own as it was or will be sent.
//!
//! The window and the command line use the same folder at once. Each change is
//! made under one lock.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use fathomdigital_core::store::Store;
use serde::{Deserialize, Serialize};

use crate::message::{self, Message};
use crate::session::{Fate, Outgoing, Post};

/// Received messages that were removed, so that they are not taken again.
const MOST_GONE: usize = 1000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum State {
    /// Written, and goes out in the next session.
    Waiting,
    /// A gateway has it. Whether it was read is not known.
    Delivered {
        at_ms: i64,
        /// Given to this station itself, and to no gateway.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        station: Option<String>,
    },
    /// A gateway did not want it.
    Refused {
        at_ms: i64,
    },
    Received {
        at_ms: i64,
        unread: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileInfo {
    pub name: String,
    pub size: usize,
}

/// A message in the list, without its text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub number: u32,
    pub id: String,
    pub date_ms: Option<i64>,
    pub from: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    /// Bytes on the way, after compression, of one that was written here.
    pub packed: Option<usize>,
    pub files: Vec<FileInfo>,
    #[serde(flatten)]
    pub state: State,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct List {
    /// The operator allowed connections over the internet.
    pub internet: bool,
    last: u32,
    pub messages: Vec<Entry>,
    gone: Vec<String>,
}

/// What the operator writes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Draft {
    pub call: String,
    pub to: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    pub subject: String,
    pub body: String,
    #[serde(default)]
    pub files: Vec<PathBuf>,
}

fn now_ms() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// `call` as it stands in a message, or why it is none.
pub fn own_call(call: &str) -> Result<String, String> {
    let call = call.trim().to_ascii_uppercase();
    if message::is_call(&call) {
        Ok(call)
    } else {
        Err("Winlink needs your callsign".into())
    }
}

pub struct Book {
    dir: PathBuf,
    store: Store<List>,
}

impl Book {
    /// # Errors
    ///
    /// The folder cannot be used.
    pub fn open(dir: &Path) -> Result<Self, String> {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Self {
            dir: dir.into(),
            store: Store::new(Some(dir.join("messages.json")), "")?,
        })
    }

    /// # Errors
    ///
    /// The list cannot be read.
    pub fn list(&self) -> Result<List, String> {
        self.store.read()
    }

    /// # Errors
    ///
    /// The change cannot be saved.
    pub fn allow_internet(&self, on: bool) -> Result<(), String> {
        self.change(|list| {
            list.internet = on;
            Ok(())
        })
    }

    fn change<R>(&self, change: impl FnOnce(&mut List) -> Result<R, String>) -> Result<R, String> {
        self.store.change(change)
    }

    fn file(&self, number: u32) -> PathBuf {
        self.dir.join(format!("{number}.b2f"))
    }

    /// Put `bytes` into a file of their own, and then into the list.
    fn add(&self, bytes: &[u8], mut entry: Entry) -> Result<u32, String> {
        self.change(|list| {
            list.last += 1;
            entry.number = list.last;
            let file = self.file(entry.number);
            File::create(&file)
                .and_then(|mut file| {
                    file.write_all(bytes)?;
                    file.sync_all()
                })
                .map_err(|e| format!("{}: {e}", file.display()))?;
            list.messages.push(entry);
            Ok(list.last)
        })
    }

    /// Put a message into the outbox. Nothing is sent.
    ///
    /// # Errors
    ///
    /// Something is missing in it, or a file cannot be read.
    pub fn write(&self, draft: &Draft) -> Result<u32, String> {
        let mut files = Vec::new();
        for path in &draft.files {
            let why = |e: io::Error| format!("{}: {e}", path.display());
            // Far more than fits, so that a huge file is not read first.
            if fs::metadata(path).map_err(why)?.len() > 8 << 20 {
                return Err(format!("{}: the file is too large", path.display()));
            }
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            files.push(message::Attachment {
                name: name.into_owned(),
                data: fs::read(path).map_err(why)?,
            });
        }
        self.queue(
            &draft.call,
            Message {
                kind: "Private".into(),
                date_ms: Some(now_ms()),
                to: draft.to.clone(),
                cc: draft.cc.clone(),
                subject: draft.subject.trim().into(),
                body: draft.body.clone(),
                files,
                ..Message::default()
            },
        )
    }

    /// Put a report of a typed position into the outbox. Nothing is sent.
    ///
    /// # Errors
    ///
    /// There is no such place, or the comment does not fit.
    pub fn position(&self, call: &str, lat: f64, lon: f64, comment: &str) -> Result<u32, String> {
        self.queue(call, Message::position(lat, lon, comment, now_ms())?)
    }

    fn queue(&self, call: &str, mut message: Message) -> Result<u32, String> {
        let call = own_call(call)?;
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH);
        message.id = message::new_id(&call, nanos.map_or(0, |d| d.as_nanos()));
        message.from.clone_from(&call);
        message.origin = call;
        let packed = Outgoing::new(&message)?.packed.len();
        let bytes = message.encode()?;
        // As they will read, with every address in its written form.
        let entry = Self::entry(&Message::decode(&bytes)?, Some(packed), State::Waiting);
        self.add(&bytes, entry)
    }

    fn entry(message: &Message, packed: Option<usize>, state: State) -> Entry {
        let info = |file: &message::Attachment| FileInfo {
            name: file.name.clone(),
            size: file.data.len(),
        };
        Entry {
            number: 0,
            id: message.id.clone(),
            date_ms: message.date_ms,
            from: message.from.clone(),
            to: message.to.clone(),
            cc: message.cc.clone(),
            subject: message.subject.clone(),
            packed,
            files: message.files.iter().map(info).collect(),
            state,
        }
    }

    /// # Errors
    ///
    /// There is no such message, or it cannot be read.
    pub fn read(&self, number: u32) -> Result<Message, String> {
        let known = self.list()?.messages.iter().any(|m| m.number == number);
        if !known {
            return Err(format!("there is no message {number}"));
        }
        let file = self.file(number);
        let bytes = fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        // One that makes no sense as a message is shown as it came.
        Ok(Message::decode(&bytes).unwrap_or_else(|_| Message {
            body: crate::words::read(&bytes),
            ..Message::default()
        }))
    }

    /// The operator saw a received message.
    ///
    /// # Errors
    ///
    /// The change cannot be saved.
    pub fn seen(&self, number: u32) -> Result<(), String> {
        self.change(|list| {
            for entry in list.messages.iter_mut().filter(|m| m.number == number) {
                if let State::Received { unread, .. } = &mut entry.state {
                    *unread = false;
                }
            }
            Ok(())
        })
    }

    /// Put a refused message back into the outbox.
    ///
    /// # Errors
    ///
    /// It is not one that was refused.
    pub fn again(&self, number: u32) -> Result<(), String> {
        self.change(|list| {
            let entry = list.messages.iter_mut().find(|m| m.number == number);
            match entry.map(|m| &mut m.state) {
                Some(state @ State::Refused { .. }) => {
                    *state = State::Waiting;
                    Ok(())
                }
                _ => Err(format!("message {number} was not refused")),
            }
        })
    }

    /// # Errors
    ///
    /// There is no such message, or the change cannot be saved.
    pub fn remove(&self, number: u32) -> Result<(), String> {
        self.change(|list| {
            let at = list.messages.iter().position(|m| m.number == number);
            let entry = list
                .messages
                .remove(at.ok_or(format!("there is no message {number}"))?);
            if matches!(entry.state, State::Received { .. }) {
                list.gone.push(entry.id);
                let extra = list.gone.len().saturating_sub(MOST_GONE);
                list.gone.drain(..extra);
            }
            Ok(())
        })?;
        match fs::remove_file(self.file(number)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }

    /// Copy attached file `index` of a message to `to`. An existing file is
    /// not replaced.
    ///
    /// # Errors
    ///
    /// There is no such file, or `to` cannot be written.
    pub fn save(&self, number: u32, index: usize, to: &Path) -> Result<(), String> {
        let message = self.read(number)?;
        let file = message.files.get(index).ok_or("there is no such file")?;
        let why = |e: io::Error| format!("{}: {e}", to.display());
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(to)
            .map_err(why)?;
        out.write_all(&file.data)
            .and_then(|()| out.sync_all())
            .map_err(why)
    }

    /// Only one session at a time uses the messages, whichever program has it.
    ///
    /// # Errors
    ///
    /// There is one already.
    pub fn claim(&self) -> Result<File, String> {
        let file = self.dir.join("session.lock");
        let lock = File::create(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        match lock.try_lock() {
            Ok(()) => Ok(lock),
            Err(_) => Err("a Winlink session is under way already".into()),
        }
    }
}

/// Whether every address of `m` is the station `call`, whatever its SSID.
fn is_only_for(m: &Entry, call: &str) -> bool {
    let plain = |call: &str| call.split('-').next().unwrap_or(call).to_ascii_uppercase();
    let mut all = m.to.iter().chain(&m.cc).peekable();
    all.peek().is_some() && all.all(|to| plain(to) == plain(call))
}

/// The messages during a session, and where its news go.
pub struct Desk<'a, S> {
    pub book: &'a Book,
    /// The other side, when it is no gateway.
    pub station: Option<String>,
    pub show: S,
}

impl<S: FnMut(&str, usize, usize)> Post for Desk<'_, S> {
    fn outgoing(&mut self, only: Option<&str>) -> Result<Vec<Outgoing>, String> {
        let list = self.book.list()?;
        // One with other addresses would not reach those from there.
        let fits = |m: &&Entry| only.is_none_or(|only| is_only_for(m, only));
        let waiting = list.messages.iter().filter(|m| m.state == State::Waiting);
        let waiting = waiting.filter(fits);
        waiting
            .map(|entry| Outgoing::new(&self.book.read(entry.number)?))
            .collect()
    }

    fn fate(&mut self, id: &str, fate: Fate) -> Result<(), String> {
        let at_ms = now_ms();
        let state = match fate {
            Fate::Taken => State::Delivered {
                at_ms,
                station: self.station.clone(),
            },
            Fate::Refused => State::Refused { at_ms },
            Fate::Later => return Ok(()),
        };
        self.book.change(|list| {
            let ours = |m: &&mut Entry| m.id == id && m.state == State::Waiting;
            if let Some(entry) = list.messages.iter_mut().find(ours) {
                entry.state = state;
            }
            Ok(())
        })
    }

    fn has(&mut self, id: &str) -> Result<bool, String> {
        let list = self.book.list()?;
        let came = |m: &Entry| m.id == id && matches!(m.state, State::Received { .. });
        Ok(list.messages.iter().any(came) || list.gone.iter().any(|gone| gone == id))
    }

    fn keep(&mut self, id: &str, title: &str, bytes: &[u8]) -> Result<(), String> {
        let state = State::Received {
            at_ms: now_ms(),
            unread: true,
        };
        let message = Message::decode(bytes).unwrap_or_else(|_| Message {
            subject: format!("{title} (cannot be read as a message)"),
            ..Message::default()
        });
        let mut entry = Book::entry(&message, None, state);
        entry.id = id.into();
        self.book.add(bytes, entry).map(|_| ())
    }

    fn show(&mut self, doing: &str, done: usize, total: usize) {
        (self.show)(doing, done, total);
    }
}
