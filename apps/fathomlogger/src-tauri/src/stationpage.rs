//! The log on the page of a paired device. `fathom-stationd` serves that page
//! and asks over the station API. Nothing is answered until the operator turns
//! it on here, and nothing can be corrected or deleted from there.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use fathomlogger_ipc::{LogAdded, LogAnswer, LogAsk, LogEntry, LogLine, LogRequest};
use fathomlogger_screens::{Entry, Written};
use serde::{Deserialize, Serialize};

use crate::desk::{Desk, Row};
use crate::screens;

const OFF: &str =
    "FathomLogger does not show its log here. Its operator turns it on under TV or second screen";
const LOOKS: &str = "FathomLogger takes no contacts from here";
/// The keys of added contacts that are remembered.
const KEYS: usize = 200;
/// Longest text that the station passes on, in characters.
const LONGEST: usize = 80;

/// What the station's page may do with the log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PageLog {
    #[default]
    Nothing,
    /// Read and search it.
    Log,
    /// Add contacts, too.
    Write,
}

pub struct StationPage {
    file: PathBuf,
    may: Mutex<PageLog>,
    /// The newest contacts that were added, by the key of the page.
    added: Mutex<VecDeque<(String, LogAdded)>>,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One line of the log's text, no longer than the station takes.
fn short(text: &str) -> String {
    let text = text.chars().filter(|c| !c.is_control());
    text.take(LONGEST).collect()
}

fn line(row: &Row) -> LogLine {
    LogLine {
        date: short(&row.date),
        time: short(&row.time),
        call: short(&row.call),
        band: short(&row.band),
        mode: short(&row.mode),
        sent: short(&row.rst_sent),
        received: short(&row.rst_rcvd),
        place: short(&row.their_ref),
    }
}

impl StationPage {
    /// `path` is the log's file. What cannot be read is off.
    pub fn open(path: &Path) -> Self {
        let file = path.with_extension("stationpage.json");
        let may = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            file,
            may: Mutex::new(may),
            added: Mutex::default(),
        }
    }

    pub fn may(&self) -> PageLog {
        *lock(&self.may)
    }

    pub fn allow(&self, may: PageLog) -> Result<(), String> {
        let mut now = lock(&self.may);
        // Taken back at once, whether or not it can be written down.
        if may == PageLog::Nothing {
            *now = may;
        }
        let text = serde_json::to_string(&may).map_err(|e| e.to_string())?;
        crate::keep::write(&self.file, text)
            .map_err(|e| format!("this choice could not be saved: {e}"))?;
        *now = may;
        Ok(())
    }

    /// Answer the station's page. A contact is added as if it had been typed
    /// here, and not while a `contest` is open.
    pub fn answer(&self, desk: &Desk, contest: bool, request: &LogRequest) -> LogAnswer {
        let may = self.may();
        if may == PageLog::Nothing {
            return LogAnswer::none(request, OFF);
        }
        let mut answer = LogAnswer {
            request_id: request.request_id.clone(),
            adds: may == PageLog::Write,
            ..LogAnswer::default()
        };
        match &request.ask {
            LogAsk::Find { text, most } => {
                let most = usize::from(*most);
                let Ok(rows) = desk.find(text.trim(), None, most + 1) else {
                    return LogAnswer::none(request, "The log could not be read");
                };
                answer.more = rows.len() > most;
                answer.lines = rows.iter().take(most).map(line).collect();
            }
            LogAsk::Add(_) if !answer.adds => return LogAnswer::none(request, LOOKS),
            LogAsk::Add(entry) => answer.added = Some(self.add(desk, contest, entry)),
        }
        answer
    }

    fn add(&self, desk: &Desk, contest: bool, entry: &LogEntry) -> LogAdded {
        // Held while it is added, so two requests with one key add one.
        let mut added = lock(&self.added);
        if let Some((_, said)) = added.iter().find(|(key, _)| *key == entry.key) {
            return said.clone();
        }
        #[allow(clippy::cast_precision_loss)]
        let mhz = entry.freq_hz as f64 / 1e6;
        let typed = Entry {
            key: entry.key.clone(),
            call: entry.call.clone(),
            mhz: format!("{mhz:.6}"),
            mode: entry.mode.clone(),
            sent: entry.sent.clone(),
            received: entry.received.clone(),
            place: entry.place.clone(),
            note: entry.note.clone(),
            again: entry.again,
        };
        let said = match screens::write(desk, contest, &typed) {
            Written::Saved(text) => LogAdded::Saved(short(&text)),
            Written::Dupe(text) => LogAdded::Dupe(short(&text)),
            Written::Refused(text) => LogAdded::Refused(crate::lookup::one_line(&text)),
        };
        if matches!(said, LogAdded::Saved(_)) {
            added.truncate(KEYS - 1);
            added.push_front((entry.key.clone(), said.clone()));
        }
        said
    }
}
