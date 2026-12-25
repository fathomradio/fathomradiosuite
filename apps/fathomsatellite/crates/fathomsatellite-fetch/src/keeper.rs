//! Runs the downloads one at a time in the background, and reads local files
//! again when they change.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fathom_update::{Updates, MAX_ANSWER};
use serde::Serialize;

use crate::feed::{Feed, Holds, NewFeed};
use crate::push::Pusher;
use crate::store::count;
use crate::{Get, Push, Sent, Standing, Store, Want};

/// How often local files are looked at, and whether a feed is due.
const LOOK: Duration = Duration::from_secs(2);
const MAX_FILE: u64 = crate::MAX_BYTES;

/// UTC Unix seconds.
pub type Clock = fn() -> i64;

pub(crate) fn system_clock() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |t| t.as_secs() as i64)
}

/// One source, as the page shows it. A login is never part of it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub id: String,
    pub name: String,
    /// The address, or the path of a local file.
    pub from: String,
    pub holds: Holds,
    pub on: bool,
    pub credit: String,
    pub login: bool,
    pub own: bool,
    /// A file on this computer, read again when it changes.
    pub local: bool,
    /// It is being asked for, or waits for its turn.
    pub busy: bool,
    /// Seconds until it may be asked for again.
    pub wait: i64,
    #[serde(flatten)]
    pub standing: Standing,
}

struct Local {
    path: PathBuf,
    /// When it was changed, and its length, at the last look.
    stamp: Option<(SystemTime, u64)>,
    text: Option<String>,
    standing: Standing,
}

struct State {
    store: Store,
    locals: Vec<Local>,
    queue: VecDeque<String>,
    now: Option<String>,
    stop: bool,
}

struct Shared {
    folder: PathBuf,
    state: Mutex<State>,
    wake: Condvar,
    get: Arc<dyn Get>,
    clock: Clock,
    /// Whether a newer version is out. Off until the operator turns it on.
    updates: Updates,
}

/// The downloads of a running program. Drop waits for a request under way.
pub struct Keeper {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    pusher: Pusher,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn now_ms(&self) -> i64 {
        (self.clock)().saturating_mul(1000)
    }

    /// Ask GitHub which versions there are.
    fn ask_versions(&self) -> fathom_update::View {
        self.updates.check(self.now_ms(), &|address| {
            let want = Want {
                url: address.into(),
                ..Want::default()
            };
            let answer = self.get.get(&want).map_err(|f| f.why)?;
            if answer.status != 200 {
                return Err(format!("GitHub answered with code {}", answer.status));
            }
            if answer.body.len() > MAX_ANSWER {
                return Err("GitHub's answer is too long".into());
            }
            String::from_utf8(answer.body).map_err(|e| e.to_string())
        })
    }
}

impl Keeper {
    /// Look after `store`, and the `watched` files of this computer.
    ///
    /// # Errors
    ///
    /// The system starts no thread.
    pub fn start(
        store: Store,
        watched: Vec<PathBuf>,
        get: impl Get,
        clock: Option<Clock>,
    ) -> Result<Self, String> {
        let locals = watched.into_iter().map(|path| Local {
            path,
            stamp: None,
            text: None,
            standing: Standing::default(),
        });
        let mut state = State {
            store,
            locals: locals.collect(),
            queue: VecDeque::new(),
            now: None,
            stop: false,
        };
        let clock = clock.unwrap_or(system_clock);
        look_at_files(&mut state, clock());
        let app = fathom_update::App {
            repo: "fathomsatellite",
            version: env!("CARGO_PKG_VERSION"),
        };
        let folder = state.store.folder().to_owned();
        let updates = Updates::open(app, Some(state.store.updates()));
        let get: Arc<dyn Get> = Arc::new(get);
        let pusher = Pusher::start(Arc::clone(&get), clock)?;
        let shared = Arc::new(Shared {
            state: Mutex::new(state),
            wake: Condvar::new(),
            get,
            clock,
            folder,
            updates,
        });
        let work = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("downloads".into())
            .spawn(move || run(&work))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            shared,
            thread: Some(thread),
            pusher,
        })
    }

    /// Where the downloads and settings are kept.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.shared.folder
    }

    /// What is known about newer versions. Nobody is asked.
    pub fn versions(&self) -> fathom_update::View {
        self.shared.updates.view()
    }

    /// Ask now which versions there are, and wait for the answer.
    ///
    /// # Errors
    ///
    /// The operator keeps this program off the internet.
    pub fn ask_versions(&self) -> Result<fathom_update::View, String> {
        self.shared.lock().store.online()?;
        Ok(self.shared.ask_versions())
    }

    /// Ask once a day, or never. `test` counts the versions made for testing.
    ///
    /// # Errors
    ///
    /// The choice could not be kept.
    pub fn watch_versions(&self, on: bool, test: bool) -> Result<(), String> {
        self.shared.updates.set(on, test)?;
        self.shared.wake.notify_all();
        Ok(())
    }

    /// Say no more about this version.
    ///
    /// # Errors
    ///
    /// The choice could not be kept.
    pub fn skip_version(&self, version: &str) -> Result<(), String> {
        self.shared.updates.skip(version)
    }

    /// The site that announcements go to, and how the last one went.
    pub fn push(&self) -> (Option<String>, Sent) {
        let state = self.shared.lock();
        let site = state.store.push().map(|p| p.site().to_owned());
        (site, self.pusher.last())
    }

    /// Set where announcements go, or stop them.
    ///
    /// # Errors
    ///
    /// See [`Store`].
    pub fn set_push(&self, to: Option<Push>) -> Result<(), String> {
        self.shared.lock().store.set_push(to)?;
        self.pusher.forget();
        Ok(())
    }

    /// Send one announcement now. It is not kept for later when it fails. The
    /// same words are sent once in five minutes, unless `again` is set.
    ///
    /// # Errors
    ///
    /// No address is set up, the text cannot be sent, or too many are waiting.
    pub fn say(&self, text: &str, again: bool) -> Result<(), String> {
        let to = {
            let state = self.shared.lock();
            state.store.online()?;
            state.store.push().cloned()
        };
        let to = to.ok_or("no address for announcements is set up")?;
        self.pusher.say(to, text, again)
    }

    /// Whether the operator keeps this program off the internet.
    pub fn offline(&self) -> bool {
        self.shared.lock().store.offline()
    }

    pub fn daily(&self) -> bool {
        self.shared.lock().store.daily()
    }

    pub fn view(&self) -> Vec<View> {
        let state = self.shared.lock();
        let now = (self.shared.clock)();
        let feeds = state.store.feeds().into_iter().map(|feed| {
            let Feed {
                id,
                name,
                url,
                holds,
                on,
                credit,
                login,
                own,
            } = feed;
            View {
                busy: state.now.as_ref() == Some(&id) || state.queue.contains(&id),
                wait: (state.store.free_at(&id, now) - now).max(0),
                standing: state.store.standing(&id),
                id,
                name,
                from: url,
                holds,
                on,
                credit,
                login: login.is_some(),
                own,
                local: false,
            }
        });
        let locals = state.locals.iter().enumerate().map(|(n, local)| View {
            id: format!("file-{n}"),
            name: local.path.file_name().map_or_else(
                || local.path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            ),
            from: local.path.display().to_string(),
            holds: Holds::Elements,
            on: true,
            credit: String::new(),
            login: false,
            own: false,
            local: true,
            busy: false,
            wait: 0,
            standing: local.standing.clone(),
        });
        feeds.chain(locals).collect()
    }

    /// The kept file of a feed, or a local file as last read. None when there
    /// is none yet.
    ///
    /// # Errors
    ///
    /// It cannot be read, or there is no such source.
    pub fn text(&self, id: &str) -> Result<Option<String>, String> {
        let state = self.shared.lock();
        if let Some(n) = id.strip_prefix("file-") {
            let local = n.parse().ok().and_then(|n: usize| state.locals.get(n));
            return local
                .map(|l| l.text.clone())
                .ok_or_else(|| "there is no such file".into());
        }
        state.store.text(id)
    }

    /// Ask for a feed now, or for all that are on and may be asked. Says how
    /// many will be.
    ///
    /// # Errors
    ///
    /// The one named may not be asked yet, or there is none.
    pub fn refresh(&self, id: Option<&str>) -> Result<usize, String> {
        let mut state = self.shared.lock();
        state.store.online()?;
        let now = (self.shared.clock)();
        let ids: Vec<String> = match id {
            Some(id) => {
                state.store.check(id, now)?;
                vec![id.into()]
            }
            None => {
                let feeds = state.store.feeds().into_iter().filter(|f| f.on);
                feeds
                    .map(|f| f.id)
                    .filter(|id| state.store.free_at(id, now) <= now)
                    .collect()
            }
        };
        let mut count = 0;
        for id in ids {
            if state.now.as_ref() != Some(&id) && !state.queue.contains(&id) {
                state.queue.push_back(id);
                count += 1;
            }
        }
        self.shared.wake.notify_all();
        Ok(count)
    }

    /// # Errors
    ///
    /// See [`Store`]. The same holds for the calls below.
    pub fn set_daily(&self, on: bool) -> Result<(), String> {
        let done = self.shared.lock().store.set_daily(on);
        self.shared.wake.notify_all();
        done
    }

    /// Ask no site for anything and send no announcement, or go back to it.
    /// What waits is dropped. Only a request under way is still finished. The
    /// station and the other apps on this computer are not the internet.
    ///
    /// # Errors
    ///
    /// See [`Store`].
    pub fn set_offline(&self, off: bool) -> Result<(), String> {
        let done = {
            let mut state = self.shared.lock();
            if off {
                state.queue.clear();
            }
            state.store.set_offline(off)
        };
        if off {
            self.pusher.drop_waiting();
        }
        self.shared.wake.notify_all();
        done
    }

    /// Switch a feed on or off.
    ///
    /// # Errors
    ///
    /// See [`Store`].
    pub fn switch(&self, id: &str, on: bool) -> Result<(), String> {
        self.shared.lock().store.switch(id, on)
    }

    /// Add an address and ask for it.
    ///
    /// # Errors
    ///
    /// See [`Store`].
    pub fn add(&self, new: NewFeed) -> Result<(), String> {
        let id = self.shared.lock().store.add(new)?;
        // The operator just asked for it, so it starts at once unless its
        // site has to be left alone.
        let _ = self.refresh(Some(&id));
        Ok(())
    }

    /// Remove an address that was added.
    ///
    /// # Errors
    ///
    /// See [`Store`].
    pub fn remove(&self, id: &str) -> Result<(), String> {
        let mut state = self.shared.lock();
        state.queue.retain(|waiting| waiting != id);
        state.store.remove(id)
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.wake.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(shared: &Shared) {
    let mut state = shared.lock();
    while !state.stop {
        let now = (shared.clock)();
        look_at_files(&mut state, now);
        if state.queue.is_empty() {
            state.queue = state.store.due(now).into();
        }
        let Some(id) = state.queue.pop_front() else {
            if state.store.online().is_ok() && shared.updates.due(shared.now_ms()) {
                drop(state);
                shared.ask_versions();
                state = shared.lock();
                continue;
            }
            state = shared
                .wake
                .wait_timeout(state, LOOK)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
            continue;
        };
        // A site that refused one file a moment ago is not asked for the next.
        let Ok(want) = state.store.begin(&id, now) else {
            continue;
        };
        state.now = Some(id.clone());
        drop(state);
        let answer = shared.get.get(&want);
        state = shared.lock();
        // The reason is kept with the feed.
        let _ = state.store.finish(&id, (shared.clock)(), answer);
        state.now = None;
    }
}

/// Read each watched file that changed. The last good text stays when the
/// file goes away or is only half written.
fn look_at_files(state: &mut State, now: i64) {
    for local in &mut state.locals {
        let stamp = std::fs::metadata(&local.path).and_then(|m| Ok((m.modified()?, m.len())));
        let standing = &mut local.standing;
        let stamp = match stamp {
            Ok(stamp) => stamp,
            Err(e) => {
                local.stamp = None;
                standing.error = Some(e.to_string());
                continue;
            }
        };
        if local.stamp == Some(stamp) {
            continue;
        }
        local.stamp = Some(stamp);
        standing.tried = Some(now);
        let read = if stamp.1 > MAX_FILE {
            Err("the file is too large".to_string())
        } else {
            std::fs::read_to_string(&local.path).map_err(|e| e.to_string())
        };
        match read.and_then(|text| Ok((count(Holds::Elements, &text)?, text))) {
            Ok(((good, skipped), text)) => {
                (standing.count, standing.skipped) = (good, skipped);
                standing.good = Some(now);
                standing.error = None;
                standing.version += 1;
                local.text = Some(text);
            }
            Err(e) => standing.error = Some(e),
        }
    }
}
