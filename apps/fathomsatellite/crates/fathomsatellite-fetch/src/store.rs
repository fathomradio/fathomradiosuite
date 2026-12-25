//! What was downloaded, and when a site may be asked again. All of it is a
//! function of the time given, and none of it uses the network.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

use fathom_pairing::store::write_private;
use fathomsatellite_core::{import_elements, import_transmitters};
use serde::{Deserialize, Serialize};

use crate::feed::{host, known, Feed, Holds, NewFeed, Push};
use crate::{Answer, Failure, Want};

/// Seconds between two requests for one file, also when the operator asks.
/// CelesTrak looks for new data this often, and asks for no more.
pub const GAP: i64 = 2 * 3600;
/// Seconds between two automatic requests.
pub const DAY: i64 = 24 * 3600;
/// Seconds before trying again after no site was reached at all.
pub const OFFLINE_GAP: i64 = 3600;
/// Addresses the operator may add.
pub const MAX_ADDED: usize = 10;

const FILE: &str = "downloads.json";

/// How one feed stands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Standing {
    /// UTC Unix seconds at which the kept file was found to be current.
    pub good: Option<i64>,
    /// When a site last answered a request, however it did.
    pub answered: Option<i64>,
    /// When the last request was made.
    pub tried: Option<i64>,
    /// Records in the kept file, and those that cannot be used.
    pub count: usize,
    pub skipped: usize,
    /// What went wrong with the last request.
    pub error: Option<String>,
    /// The site refused or failed. Nothing asks it until the operator does.
    pub halted: bool,
    /// A request was made and how it ended is not known, which stays so when
    /// the program is stopped meanwhile.
    pub asking: bool,
    /// Raised when another file is kept.
    pub version: u64,
    etag: Option<String>,
    modified: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Saved {
    daily: bool,
    offline: bool,
    /// Which of the known feeds the operator switched, and to what.
    switched: BTreeMap<String, bool>,
    added: Vec<Feed>,
    next: u64,
    standing: BTreeMap<String, Standing>,
    #[serde(skip_serializing_if = "Option::is_none")]
    push: Option<Push>,
}

/// The kept files and settings of one folder.
pub struct Store {
    dir: PathBuf,
    saved: Saved,
    /// Held while the folder is in use, so that two programs cannot both ask
    /// a site, or undo what the other noted.
    _lock: File,
}

/// Where downloads are kept when the operator names no folder.
pub fn default_dir() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    let home = |rest: &str| var("HOME").map(|home| PathBuf::from(home).join(rest));
    if cfg!(windows) {
        var("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("FathomSatellite"))
    } else if cfg!(target_os = "macos") {
        home("Library/Application Support/FathomSatellite")
    } else {
        let shared = var("XDG_DATA_HOME").map(PathBuf::from);
        shared
            .filter(|dir| dir.is_absolute())
            .or_else(|| home(".local/share"))
            .map(|dir| dir.join("fathomsatellite"))
    }
}

fn told(path: &Path, error: impl Display) -> String {
    format!("{}: {error}", path.display())
}

/// How many records can be used, and how many not.
pub(crate) fn count(holds: Holds, text: &str) -> Result<(usize, usize), String> {
    let (good, bad) = match holds {
        Holds::Transmitters => {
            let read = import_transmitters(text)?;
            (read.active.len(), read.skipped)
        }
        Holds::Elements | Holds::Fallback => {
            let read = import_elements(text, "", 0);
            (read.sets.len(), read.rejected.len())
        }
    };
    if good == 0 {
        return Err("it holds nothing that can be used".into());
    }
    Ok((good, bad))
}

impl Store {
    pub(crate) fn folder(&self) -> &Path {
        &self.dir
    }

    /// Use a folder, which is made when it is not there.
    ///
    /// # Errors
    ///
    /// The folder cannot be used, another program uses it, or its settings
    /// are damaged.
    pub fn open(dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|e| told(dir, e))?;
        let path = dir.join("in-use");
        let lock = File::create(&path).map_err(|e| told(&path, e))?;
        lock.try_lock().map_err(|e| match e {
            TryLockError::WouldBlock => format!(
                "{}: FathomSatellite is using this folder already",
                dir.display()
            ),
            TryLockError::Error(e) => told(&path, e),
        })?;
        let path = dir.join(FILE);
        let saved = match std::fs::read(&path) {
            Ok(text) => serde_json::from_slice(&text).map_err(|e| told(&path, e))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Saved::default(),
            Err(e) => return Err(told(&path, e)),
        };
        Ok(Self {
            dir: dir.into(),
            saved,
            _lock: lock,
        })
    }

    fn save(&self) -> Result<(), String> {
        let path = self.dir.join(FILE);
        let text = serde_json::to_vec_pretty(&self.saved).map_err(|e| told(&path, e))?;
        // It can hold a login.
        write_private(&path, &text).map_err(|e| told(&path, e))
    }

    /// Every feed, the known ones first.
    pub fn feeds(&self) -> Vec<Feed> {
        let mut feeds = known();
        for feed in &mut feeds {
            if let Some(on) = self.saved.switched.get(&feed.id) {
                feed.on = *on;
            }
        }
        feeds.extend(self.saved.added.iter().cloned());
        feeds
    }

    fn feed(&self, id: &str) -> Result<Feed, String> {
        self.feeds()
            .into_iter()
            .find(|f| f.id == id)
            .ok_or_else(|| "there is no such download".into())
    }

    pub fn standing(&self, id: &str) -> Standing {
        self.saved.standing.get(id).cloned().unwrap_or_default()
    }

    /// Whether the feeds that are on are refreshed once a day.
    pub fn daily(&self) -> bool {
        self.saved.daily
    }

    /// Whether the operator keeps this program off the internet.
    pub fn offline(&self) -> bool {
        self.saved.offline
    }

    /// Ask no site for anything, or go back to it. The other settings stay.
    ///
    /// # Errors
    ///
    /// The settings cannot be saved. The same holds for the calls below.
    pub fn set_offline(&mut self, off: bool) -> Result<(), String> {
        self.saved.offline = off;
        self.save()
    }

    /// # Errors
    ///
    /// See above.
    pub fn set_daily(&mut self, on: bool) -> Result<(), String> {
        self.saved.daily = on;
        self.save()
    }

    /// Switch a feed on or off. What was downloaded stays.
    ///
    /// # Errors
    ///
    /// There is none with this id.
    pub fn switch(&mut self, id: &str, on: bool) -> Result<(), String> {
        self.feed(id)?;
        match self.saved.added.iter_mut().find(|f| f.id == id) {
            Some(feed) => feed.on = on,
            None => {
                self.saved.switched.insert(id.into(), on);
            }
        }
        self.save()
    }

    /// Add an address of the operator's own.
    ///
    /// # Errors
    ///
    /// The address or name cannot be used, or there are too many.
    pub fn add(&mut self, new: NewFeed) -> Result<String, String> {
        if self.saved.added.len() >= MAX_ADDED {
            return Err(format!("remove one first, {MAX_ADDED} is the most"));
        }
        let feed = new.check(format!("own-{}", self.saved.next + 1))?;
        if self.feeds().iter().any(|f| f.name == feed.name) {
            return Err("another download has this name".into());
        }
        if self.feeds().iter().any(|f| f.url == feed.url) {
            return Err("this address is in the list already".into());
        }
        self.saved.next += 1;
        let id = feed.id.clone();
        self.saved.added.push(feed);
        self.save()?;
        Ok(id)
    }

    /// Remove an address of the operator's own, with its file and login.
    ///
    /// # Errors
    ///
    /// It is not one of them.
    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        let Some(at) = self.saved.added.iter().position(|f| f.id == id) else {
            return Err("only an address that you added can be removed".into());
        };
        self.saved.added.remove(at);
        self.saved.standing.remove(id);
        self.save()?;
        let path = self.path(id);
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(told(&path, e)),
            _ => Ok(()),
        }
    }

    /// Where announcements are sent, if anywhere.
    pub fn push(&self) -> Option<&Push> {
        self.saved.push.as_ref()
    }

    /// Set where announcements are sent. None stops it and forgets the login.
    ///
    /// # Errors
    ///
    /// The address or login cannot be used.
    pub fn set_push(&mut self, to: Option<Push>) -> Result<(), String> {
        self.saved.push = to.map(Push::check).transpose()?;
        self.save()
    }

    /// Where the file of a feed is kept.
    pub fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.txt"))
    }

    /// Where the choices about new versions are kept.
    pub(crate) fn updates(&self) -> PathBuf {
        self.dir.join("updates.json")
    }

    /// The kept file. None before the first download.
    ///
    /// # Errors
    ///
    /// It cannot be read.
    pub fn text(&self, id: &str) -> Result<Option<String>, String> {
        self.feed(id)?;
        if self.standing(id).good.is_none() {
            return Ok(None);
        }
        let path = self.path(id);
        std::fs::read_to_string(&path)
            .map(Some)
            .map_err(|e| told(&path, e))
    }

    /// UTC Unix seconds from which a feed may be asked for again. The whole
    /// site is left alone after it refused, not only this file.
    pub fn free_at(&self, id: &str, now: i64) -> i64 {
        let Ok(feed) = self.feed(id) else {
            return i64::MAX;
        };
        let after = |at: Option<i64>| match at {
            // A clock that was set back must not lock the feed for years.
            Some(at) if at <= now + 60 => at + GAP,
            _ => now,
        };
        let same = self
            .feeds()
            .into_iter()
            .filter(|other| host(&other.url) == host(&feed.url) && self.standing(&other.id).halted);
        let own = self.standing(id);
        same.map(|other| after(self.standing(&other.id).answered))
            .chain([after(own.answered)])
            .chain(own.asking.then(|| after(own.tried)))
            .max()
            .unwrap_or(now)
    }

    /// # Errors
    ///
    /// The operator keeps this program off the internet.
    pub fn online(&self) -> Result<(), String> {
        if self.saved.offline {
            return Err("offline: turn Work offline off under Downloads first".into());
        }
        Ok(())
    }

    /// The feeds to ask for now without being told to.
    pub fn due(&self, now: i64) -> Vec<String> {
        if !self.saved.daily || self.saved.offline {
            return Vec::new();
        }
        let feeds = self.feeds();
        let halted: Vec<&str> = feeds
            .iter()
            .filter(|f| self.standing(&f.id).halted)
            .map(|f| host(&f.url))
            .collect();
        let past = |at: Option<i64>, gap: i64| at.is_none_or(|at| at > now + 60 || now >= at + gap);
        feeds
            .iter()
            .filter(|f| f.on && !halted.contains(&host(&f.url)))
            .filter(|f| {
                let s = self.standing(&f.id);
                past(s.good, DAY) && past(s.tried, OFFLINE_GAP) && self.free_at(&f.id, now) <= now
            })
            .map(|f| f.id.clone())
            .collect()
    }

    /// Whether a feed may be asked for now.
    ///
    /// # Errors
    ///
    /// It is too early, or there is none with this id.
    pub fn check(&self, id: &str, now: i64) -> Result<(), String> {
        self.feed(id)?;
        let wait = self.free_at(id, now) - now;
        if wait <= 0 {
            return Ok(());
        }
        let minutes = (wait + 59) / 60;
        Err(format!(
            "The site answered less than 2 hours ago. It can be asked again in {} h {:02} min",
            minutes / 60,
            minutes % 60
        ))
    }

    /// Prepare a request, and note that it is made.
    ///
    /// # Errors
    ///
    /// It is too early, or it cannot be noted. Without the note the next
    /// start could ask again at once.
    pub fn begin(&mut self, id: &str, now: i64) -> Result<Want, String> {
        self.online()?;
        let feed = self.feed(id)?;
        self.check(id, now)?;
        let kept = self.path(id).exists();
        let standing = self.saved.standing.entry(id.into()).or_default();
        standing.tried = Some(now);
        standing.asking = true;
        // Without the file, "not changed" would be of no use.
        let had = |v: &Option<String>| v.clone().filter(|_| kept);
        let want = Want {
            url: feed.url,
            login: feed.login.map(|l| l.header()),
            etag: had(&standing.etag),
            modified: had(&standing.modified),
        };
        self.save()?;
        Ok(want)
    }

    /// Take in how a request ended. The kept file changes only for a better
    /// one.
    ///
    /// # Errors
    ///
    /// What went wrong, as it is shown.
    pub fn finish(
        &mut self,
        id: &str,
        now: i64,
        answer: Result<Answer, Failure>,
    ) -> Result<(), String> {
        // Removed while it was asked for.
        let feed = self.feed(id)?;
        let path = self.path(id);
        let mut standing = self.standing(id);
        standing.asking = false;
        let done = match answer {
            Err(failure) => {
                // When no site was reached, none is bothered by trying again.
                if failure.reached {
                    standing.answered = Some(now);
                }
                Err(format!("No answer: {}", failure.why))
            }
            Ok(answer) => {
                standing.answered = Some(now);
                let done = take(&feed, &path, now, answer, &mut standing);
                standing.halted = done.is_err();
                done
            }
        };
        standing.error = done.as_ref().err().cloned();
        self.saved.standing.insert(id.into(), standing);
        self.save()?;
        done
    }
}

fn take(
    feed: &Feed,
    path: &Path,
    now: i64,
    answer: Answer,
    standing: &mut Standing,
) -> Result<(), String> {
    match answer.status {
        200 => {}
        304 if standing.good.is_some() => {
            standing.good = Some(now);
            return Ok(());
        }
        status => {
            let host = host(&feed.url);
            return Err(match (status, answer.moved) {
                (300..=399, Some(to)) => {
                    let to: String = to.chars().take(300).collect();
                    format!("{host} says that the file moved to {to}")
                }
                (401 | 407, _) => format!("{host} wants a login, or does not accept it"),
                (403, _) => format!("{host} refused. It may be asked too often from here"),
                (404 | 410, _) => format!("{host} does not have this file any more"),
                (429, _) => format!("{host} is asked too often from here"),
                (500..=599, _) => format!("{host} has a problem of its own, error {status}"),
                _ => format!("{host} answered with error {status}"),
            });
        }
    }
    let text = String::from_utf8(answer.body)
        .map_err(|_| "The file is not text, so the old one stays".to_string())?;
    let (count, skipped) =
        count(feed.holds, &text).map_err(|why| format!("The file was not taken, {why}"))?;
    let same =
        standing.good.is_some() && std::fs::read_to_string(path).is_ok_and(|old| old == text);
    if !same {
        write_private(path, text.as_bytes()).map_err(|e| told(path, e))?;
        standing.version += 1;
    }
    standing.good = Some(now);
    standing.count = count;
    standing.skipped = skipped;
    standing.etag = answer.etag;
    standing.modified = answer.modified;
    Ok(())
}
