//! Tells the operator that a newer version of a Fathom app is out, and keeps
//! track of installing it.
//!
//! Off until the operator turns it on. Then the app asks the project's site
//! once a day for the list of its published versions. The question holds
//! nothing about the operator or the computer. Nothing is downloaded and
//! nothing is installed until the operator says so for that version. Older
//! versions are listed too, for going back by hand.
//!
//! The list is one file for each app at [`LISTS`], written by
//! `scripts/update-list.mjs`. It says where the page and the files of a version
//! are, so those can move without a change to the copies that are out there.
//! The list itself is not signed. What an app installs is: the app checks the
//! signature of the file, and the version and the app that were signed with it.
//!
//! This crate has no network code and installs nothing. The app does both.

mod version;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub use version::Version;

/// Time between two questions, and after one that failed.
const EVERY_MS: i64 = 24 * 3_600_000;
const RETRY_MS: i64 = 3_600_000;
/// Longest text of a version that is kept.
const MAX_NOTES: usize = 4_000;
/// The largest answer that is read.
pub const MAX_ANSWER: usize = 4 * 1024 * 1024;
/// Where the lists are. Every copy that is out there asks here, so this
/// address has to go on working. See `docs/updates.md`.
pub const LISTS: &str = "https://www.fathomradio.com/updates";

/// Gets the text at an `https` address, at most [`MAX_ANSWER`] bytes. Where
/// there is no file (code 404) the text is empty. The error is for the
/// operator.
pub type Fetch<'a> = &'a dyn Fn(&str) -> Result<String, String>;

/// Which app this is.
#[derive(Clone, Copy, Debug)]
pub struct App {
    /// The name of its list, `fathomlogger`.
    pub name: &'static str,
    /// The version that runs, `env!("CARGO_PKG_VERSION")`.
    pub version: &'static str,
}

/// One file of a version for this computer.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct File {
    pub name: String,
    pub size: u64,
    /// To check a download by hand with.
    #[serde(default)]
    pub sha256: Option<String>,
}

/// A published version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Release {
    pub version: String,
    /// Made for testing.
    pub test: bool,
    /// Its page, to open in a browser.
    pub page: String,
    /// When it was published, `2026-01-02T03:04:05Z`.
    pub published: String,
    pub notes: String,
    pub files: Vec<File>,
    /// This copy can install it by itself.
    pub install: bool,
}

/// How far the download of a version is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Got {
    pub version: String,
    pub percent: u8,
    /// All of it is here, and its signature fits.
    pub ready: bool,
}

/// What the operator sees.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct View {
    pub on: bool,
    pub test: bool,
    pub current: String,
    /// The newest one, when it is newer than the one that runs and was not
    /// skipped.
    pub newer: Option<Release>,
    /// To go back to, the newest first.
    pub older: Vec<Release>,
    /// When the site last answered, Unix milliseconds.
    pub checked_ms: Option<i64>,
    pub problem: Option<String>,
    /// The version that is being downloaded, or waits to be installed.
    pub got: Option<Got>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    on: bool,
    test: bool,
    skipped: Option<String>,
    asked_ms: Option<i64>,
}

#[derive(Default)]
struct State {
    kept: Kept,
    releases: Vec<Known>,
    checked_ms: Option<i64>,
    problem: Option<String>,
    got: Option<Got>,
}

struct Known {
    version: Version,
    release: Release,
    /// What this copy would install.
    signed: Option<Signed>,
}

/// The versions of one app, and what the operator chose about them.
pub struct Updates {
    app: App,
    file: Option<PathBuf>,
    target: Option<String>,
    state: Mutex<State>,
}

#[derive(Deserialize)]
struct List {
    /// Each is read by itself, so that one of a later kind hides no other.
    releases: Vec<Value>,
}

#[derive(Deserialize)]
struct Listed {
    version: String,
    #[serde(default)]
    test: bool,
    page: String,
    #[serde(default)]
    published: String,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    files: Vec<File>,
    /// By [`target`].
    #[serde(default)]
    platforms: HashMap<String, Signed>,
}

#[derive(Clone, Deserialize, Serialize)]
struct Signed {
    url: String,
    signature: String,
}

/// What this copy installs, `linux-x86_64-deb`. `package` is the kind of
/// package it came in: `deb`, `rpm`, `appimage`, `nsis`, `msi` or `app`.
#[must_use]
pub fn target(package: &str) -> String {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        os => os,
    };
    let arch = match std::env::consts::ARCH {
        "x86" => "i686",
        "arm" => "armv7",
        arch => arch,
    };
    format!("{os}-{arch}-{package}")
}

/// `page` when it is the page of a version on GitHub or on the project's site.
#[must_use]
pub fn page(page: &str) -> Option<&str> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "._-+".contains(c);
    let part = |p: &str| p.starts_with(|c: char| c.is_ascii_alphanumeric()) && p.chars().all(plain);
    if let Some(rest) = page.strip_prefix("https://github.com/fathomradio/") {
        let (repo, tag) = rest.split_once("/releases/tag/")?;
        return (part(repo) && part(tag)).then_some(page);
    }
    let rest = page.strip_prefix("https://www.fathomradio.com/")?;
    rest.trim_end_matches('/')
        .split('/')
        .all(part)
        .then_some(page)
}

/// Whether `signature` was made for a file of `product`, by the file name that
/// was signed with it. One key signs all the apps, so without this look another
/// app of the same version would fit. The signature has to be verified first.
#[must_use]
pub fn signed_for(signature: &str, product: &str) -> bool {
    let read = base64::engine::general_purpose::STANDARD.decode(signature.trim());
    let Some(text) = read.ok().and_then(|bytes| String::from_utf8(bytes).ok()) else {
        return false;
    };
    text.lines()
        .find_map(|line| line.strip_prefix("trusted comment: "))
        .and_then(|comment| comment.split('\t').find_map(|f| f.strip_prefix("file:")))
        .and_then(|file| file.strip_prefix(product))
        .is_some_and(|rest| rest.starts_with(['_', '-', '.']))
}

impl Updates {
    /// The choices kept in `file`. One that is not there or cannot be read
    /// leaves the question off.
    #[must_use]
    pub fn open(app: App, file: Option<PathBuf>) -> Self {
        let kept = file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            app,
            file,
            target: None,
            state: Mutex::new(State {
                kept,
                ..State::default()
            }),
        }
    }

    /// This copy can install the files for `target` by itself. Without one it
    /// only tells of new versions.
    #[must_use]
    pub fn installs(mut self, target: Option<String>) -> Self {
        self.target = target;
        self
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn keep(&self, kept: &Kept) -> Result<(), String> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let write = || {
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let partial = file.with_extension("partial");
            std::fs::write(&partial, serde_json::to_string(kept)?)?;
            std::fs::rename(&partial, file)
        };
        write().map_err(|e| format!("this choice could not be kept: {e}"))
    }

    fn change(&self, change: impl FnOnce(&mut Kept)) -> Result<(), String> {
        let mut state = self.state();
        let mut kept = state.kept.clone();
        change(&mut kept);
        self.keep(&kept)?;
        state.kept = kept;
        Ok(())
    }

    /// Ask once a day from now on, or never again. `test` also offers the
    /// versions made for testing.
    ///
    /// # Errors
    ///
    /// The choice could not be kept, and nothing changed.
    pub fn set(&self, on: bool, test: bool) -> Result<(), String> {
        self.change(|kept| (kept.on, kept.test) = (on, test))
    }

    /// Say no more about this version. The next one is told again.
    ///
    /// # Errors
    ///
    /// The choice could not be kept, and nothing changed.
    pub fn skip(&self, version: &str) -> Result<(), String> {
        self.change(|kept| kept.skipped = Some(version.into()))
    }

    /// Whether it is time for the daily question. Never while it is off.
    #[must_use]
    pub fn due(&self, now_ms: i64) -> bool {
        let state = self.state();
        let wait = if state.problem.is_some() {
            RETRY_MS
        } else {
            EVERY_MS
        };
        // A clock that was set back does not stop it.
        let rests = |asked: i64| (0..wait).contains(&(now_ms - asked));
        state.kept.on && !state.kept.asked_ms.is_some_and(rests)
    }

    /// Ask now. For the daily question, or when the operator presses a button.
    /// It waits for the answer, so call it on a thread of its own.
    pub fn check(&self, now_ms: i64, fetch: Fetch<'_>) -> View {
        // Counted when it is asked, so that an app that is started often does
        // not ask each time.
        let _ = self.change(|kept| kept.asked_ms = Some(now_ms));
        let address = format!("{LISTS}/{}.json", self.app.name);
        let answer = fetch(&address).and_then(|text| self.read(&text));
        let mut state = self.state();
        match answer {
            Ok(releases) => {
                state.releases = releases;
                state.checked_ms = Some(now_ms);
                state.problem = None;
            }
            Err(why) => state.problem = Some(why),
        }
        drop(state);
        self.view()
    }

    fn read(&self, text: &str) -> Result<Vec<Known>, String> {
        if text.is_empty() {
            return Err("No version has been published yet.".into());
        }
        let list: List = serde_json::from_str(text)
            .map_err(|_| "The list of versions could not be read.".to_string())?;
        let mut releases: Vec<_> = list
            .releases
            .into_iter()
            .filter_map(|listed| serde_json::from_value::<Listed>(listed).ok())
            .filter(|listed| page(&listed.page).is_some())
            .filter_map(|listed| Some((listed.version.parse::<Version>().ok()?, listed)))
            .map(|(version, mut listed)| {
                let signed = self
                    .target
                    .as_ref()
                    .and_then(|target| listed.platforms.remove(target))
                    .filter(|signed| signed.url.starts_with("https://"));
                let release = Release {
                    version: version.to_string(),
                    test: listed.test || version.is_test(),
                    page: listed.page,
                    published: listed.published,
                    notes: listed.notes.chars().take(MAX_NOTES).collect(),
                    files: here(listed.files, std::env::consts::OS, std::env::consts::ARCH),
                    install: signed.is_some(),
                };
                Known {
                    version,
                    release,
                    signed,
                }
            })
            .collect();
        releases.sort_by(|a, b| b.version.cmp(&a.version));
        Ok(releases)
    }

    /// What the updater of the app needs to download `version`: its number, and
    /// the address and signature of the file for this copy. Only a version that
    /// is newer than the one that runs has it.
    ///
    /// # Errors
    ///
    /// The text is for the operator.
    pub fn signed(&self, version: &str) -> Result<Value, String> {
        let current: Option<Version> = self.app.version.parse().ok();
        let state = self.state();
        let known = state
            .releases
            .iter()
            .find(|known| known.release.version == version)
            .filter(|known| Some(&known.version) > current.as_ref())
            .ok_or("There is no newer version of that number.")?;
        let signed = known.signed.as_ref().zip(self.target.as_ref());
        let (signed, target) = signed.ok_or("This copy cannot install it by itself.")?;
        Ok(json!({ "version": version, "platforms": { target: signed } }))
    }

    /// The download of `version` begins.
    ///
    /// # Errors
    ///
    /// Another one is under way.
    pub fn begin(&self, version: &str) -> Result<(), String> {
        let mut state = self.state();
        if state.got.as_ref().is_some_and(|got| !got.ready) {
            return Err("A version is being downloaded already.".into());
        }
        state.got = Some(Got {
            version: version.into(),
            percent: 0,
            ready: false,
        });
        Ok(())
    }

    /// So much of `all` bytes has come.
    pub fn came(&self, bytes: u64, all: Option<u64>) {
        if let Some(got) = &mut self.state().got {
            let share = all
                .filter(|all| *all > 0)
                .map_or(0, |all| bytes.saturating_mul(100) / all);
            got.percent = u8::try_from(share.min(100)).unwrap_or(100);
        }
    }

    /// The download ended. `ready` when all of it is here and may be installed,
    /// otherwise it is forgotten.
    pub fn ended(&self, ready: bool) {
        let mut state = self.state();
        if ready {
            if let Some(got) = &mut state.got {
                (got.percent, got.ready) = (100, true);
            }
        } else {
            state.got = None;
        }
    }

    /// What to show now.
    #[must_use]
    pub fn view(&self) -> View {
        let state = self.state();
        let current: Option<Version> = self.app.version.parse().ok();
        // Who runs a test version hears of the next one, too.
        let test = state.kept.test || current.as_ref().is_some_and(Version::is_test);
        let offered = |release: &Release| test || !release.test;
        let skipped = state.kept.skipped.as_deref();
        let newer = state
            .releases
            .iter()
            .find(|known| offered(&known.release))
            .filter(|known| Some(&known.version) > current.as_ref())
            .map(|known| known.release.clone())
            .filter(|release| Some(&*release.version) != skipped);
        let older = state
            .releases
            .iter()
            .filter(|known| Some(&known.version) < current.as_ref() && offered(&known.release))
            .take(5)
            .map(|known| known.release.clone())
            .collect();
        View {
            on: state.kept.on,
            test: state.kept.test,
            current: self.app.version.into(),
            newer,
            older,
            checked_ms: state.checked_ms,
            problem: state.problem.clone(),
            got: state.got.clone(),
        }
    }
}

/// The files that fit this kind of computer, by the names that the packages
/// have.
fn here(files: Vec<File>, os: &str, arch: &str) -> Vec<File> {
    let ends: &[&str] = match os {
        "linux" => &[".deb", ".rpm", ".pkg.tar.zst", ".appimage", ".tar.gz"],
        "windows" => &[".exe", ".msi", ".zip"],
        "macos" => &[".dmg", ".app.tar.gz"],
        _ => &[],
    };
    let words: &[&str] = match arch {
        "x86_64" => &["amd64", "x86_64", "x64", "universal"],
        "aarch64" => &["arm64", "aarch64", "universal"],
        "arm" => &["armhf", "armv7", "armv7hl", "armv7h"],
        "x86" => &["x86", "i686", "i386"],
        _ => &[],
    };
    let fits = |name: &str| {
        let name = name.to_ascii_lowercase();
        // `x86` is not the start of `x86_64`.
        let word = |w: &&str| {
            name.match_indices(*w).any(|(at, _)| {
                let edge =
                    |b: Option<u8>| !b.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_');
                let before = at.checked_sub(1).map(|i| name.as_bytes()[i]);
                let after = name.as_bytes().get(at + w.len()).copied();
                (edge(before) || before == Some(b'_')) && edge(after)
            })
        };
        ends.iter().any(|end| name.ends_with(end)) && words.iter().any(word)
    };
    files.into_iter().filter(|f| fits(&f.name)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: App = App {
        name: "fathom",
        version: "1.2.0",
    };
    const DAY: i64 = 24 * 3_600_000;

    fn release(tag: &str, test: bool) -> serde_json::Value {
        json!({
            "version": tag, "test": test,
            "page": format!("https://github.com/fathomradio/fathom/releases/tag/{tag}"),
            "notes": "What changed", "published": "2026-01-02T03:04:05Z", "files": []
        })
    }

    fn answer(all: &[serde_json::Value]) -> impl Fn(&str) -> Result<String, String> {
        let text = json!({ "releases": all }).to_string();
        move |address| {
            assert_eq!(address, "https://www.fathomradio.com/updates/fathom.json");
            Ok(text.clone())
        }
    }

    #[test]
    fn only_a_newer_version_of_the_chosen_kind_is_told() {
        let updates = Updates::open(APP, None);
        let all = [
            release("v1.10.0-test.1", true),
            release("v1.1.0", false),
            release("v1.9.0", false),
            release("v1.2.0", false),
            release("nightly", false),
            release("v1.0.0", false),
        ];
        let view = updates.check(0, &answer(&all));
        assert_eq!(view.newer.unwrap().version, "1.9.0");
        let older: Vec<_> = view.older.iter().map(|r| &*r.version).collect();
        assert_eq!(older, ["1.1.0", "1.0.0"]);

        updates.set(true, true).unwrap();
        assert_eq!(updates.view().newer.unwrap().version, "1.10.0-test.1");
        updates.skip("1.10.0-test.1").unwrap();
        assert_eq!(updates.view().newer, None);
        // The next one is told again.
        let more = [release("v1.10.0-test.2", true)];
        let view = updates.check(DAY, &answer(&more));
        assert_eq!(view.newer.unwrap().version, "1.10.0-test.2");

        let same = updates.check(DAY, &answer(&[release("v1.2.0", false)]));
        assert_eq!((same.newer, same.older.len()), (None, 0));
    }

    #[test]
    fn an_entry_that_does_not_fit_hides_no_other() {
        let updates = Updates::open(APP, None);
        let mut elsewhere = release("v3.0.0", false);
        elsewhere["page"] = json!("https://github.com/fathomradio.example/x");
        let later = json!({ "version": "v2.0.0", "page": 7 });
        let view = updates.check(0, &answer(&[elsewhere, later, release("v1.3.0", false)]));
        assert_eq!(view.newer.unwrap().version, "1.3.0");
        let none = updates.check(0, &|_| Ok(String::new()));
        assert!(none.problem.unwrap().contains("published yet"));
    }

    #[test]
    fn only_pages_of_the_project_are_opened() {
        for good in [
            "https://github.com/fathomradio/fathomcw/releases/tag/v0.2.0-beta.1",
            // One repository for all apps.
            "https://github.com/fathomradio/fathomradiosuite/releases/tag/fathomcw-v1.0.0",
            "https://www.fathomradio.com/downloads/fathomcw/",
        ] {
            assert_eq!(page(good), Some(good));
        }
        for bad in [
            "https://github.com/fathomradio/fathomcw/releases/tag/",
            "https://github.com/fathomradio/fathomcw/releases/tag/v1/../../x",
            "https://github.com/fathomradio/../x/releases/tag/v1",
            "https://www.fathomradio.com.example.com/x",
            "https://www.fathomradio.com/../x",
            "https://www.fathomradio.com/x?y",
            "http://www.fathomradio.com/x",
            "https://example.com/v0.2.0",
            "file:///etc/hosts",
        ] {
            assert_eq!(page(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_newer_version_with_a_file_for_this_copy_can_be_installed() {
        let mine = target("deb");
        let with = |tag: &str, url: &str| {
            let mut release = release(tag, false);
            release["platforms"] = json!({ &mine: { "url": url, "signature": "s" } });
            release
        };
        let all = [
            with("v1.4.0", "http://example.com/a.deb"),
            with("v1.3.0", "https://example.com/a.deb"),
            with("v1.1.0", "https://example.com/a.deb"),
        ];
        let updates = Updates::open(APP, None).installs(Some(mine.clone()));
        let view = updates.check(0, &answer(&all));
        assert!(!view.newer.unwrap().install, "not over https");
        assert!(updates.signed("1.4.0").is_err() && updates.signed("9.0.0").is_err());
        assert!(updates.signed("1.1.0").is_err(), "never an older one");
        let signed = updates.signed("1.3.0").unwrap();
        assert_eq!(signed["version"], "1.3.0");
        assert_eq!(
            signed["platforms"][&mine]["url"],
            "https://example.com/a.deb"
        );

        // A copy of another kind, or one without a key, only tells.
        for other in [None, Some(target("rpm"))] {
            let updates = Updates::open(APP, None).installs(other);
            let view = updates.check(0, &answer(&all[1..]));
            assert!(!view.newer.unwrap().install);
            assert!(updates.signed("1.3.0").is_err());
        }
    }

    #[test]
    fn one_download_at_a_time_and_a_failed_one_is_forgotten() {
        let updates = Updates::open(APP, None);
        updates.begin("1.3.0").unwrap();
        assert!(updates.begin("1.3.0").is_err());
        updates.came(50, Some(200));
        assert_eq!(updates.view().got.unwrap().percent, 25);
        updates.came(50, None);
        updates.came(50, Some(0));
        assert_eq!(updates.view().got.unwrap().percent, 0);
        updates.ended(true);
        assert!(updates.view().got.unwrap().ready);
        updates.begin("1.3.0").unwrap();
        updates.ended(false);
        assert_eq!(updates.view().got, None);
    }

    #[test]
    fn a_signature_names_the_app_it_was_made_for() {
        let of = |file: &str| {
            let text = format!(
                "untrusted comment: signature from tauri secret key\nAAAA\n\
                 trusted comment: timestamp:1\tfile:{file}\tversion:1.3.0\nBBBB\n"
            );
            base64::engine::general_purpose::STANDARD.encode(text)
        };
        assert!(signed_for(
            &of("Fathom Logger_1.3.0_amd64.deb"),
            "Fathom Logger"
        ));
        assert!(signed_for(&of("FathomCW.app.tar.gz"), "FathomCW"));
        assert!(!signed_for(
            &of("FathomCW_1.3.0_amd64.deb"),
            "Fathom Logger"
        ));
        assert!(!signed_for(&of("FathomCWX_1.3.0_amd64.deb"), "FathomCW"));
        assert!(!signed_for("not base64", "FathomCW"));
        assert!(!signed_for("", "FathomCW"));
    }

    #[test]
    fn it_asks_only_when_it_is_on_and_once_a_day() {
        let dir = std::env::temp_dir().join(format!("fathom-update-{}", std::process::id()));
        let file = dir.join("updates.json");
        let updates = Updates::open(APP, Some(file.clone()));
        assert!(!updates.due(DAY));
        updates.set(true, false).unwrap();
        assert!(updates.due(DAY));
        updates.check(DAY, &answer(&[]));
        assert!(!updates.due(DAY + 1) && updates.due(2 * DAY));
        // Also after a restart.
        let again = Updates::open(APP, Some(file));
        assert!(again.view().on && !again.due(DAY + 1));
        // A clock that was set back does not stop it.
        assert!(again.due(0));

        let view = again.check(2 * DAY, &|_| Err("no network".into()));
        assert_eq!(view.problem.as_deref(), Some("no network"));
        assert!(!again.due(2 * DAY + 1) && again.due(2 * DAY + RETRY_MS));
        let view = again.check(3 * DAY, &|_| Ok("<html>".into()));
        assert!(view.problem.unwrap().contains("could not be read"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_files_are_those_for_this_computer() {
        let names = [
            "fathom-station_1.0.0_amd64.deb",
            "fathom-station_1.0.0_arm64.deb",
            "fathom-station_1.0.0_armhf.deb",
            "fathom-station-1.0.0-linux-amd64.tar.gz",
            "FathomCW_1.0.0_x64-setup.exe",
            "FathomCW_1.0.0_x86-setup.exe",
            "FathomCW_1.0.0_universal.dmg",
            "FathomCW-1.0.0-1.x86_64.rpm",
            "fathom-station-1.0.0-1.armv7hl.rpm",
            "fathom-station-1.0.0-1-armv7h.pkg.tar.zst",
            "SHA256SUMS",
        ];
        let of = |os, arch| {
            let files = names.iter().map(|name| File {
                name: (*name).into(),
                size: 1,
                sha256: None,
            });
            let files = here(files.collect(), os, arch);
            files.into_iter().map(|f| f.name).collect::<Vec<_>>()
        };
        assert_eq!(of("linux", "x86_64"), [names[0], names[3], names[7]]);
        assert_eq!(of("linux", "aarch64"), [names[1]]);
        assert_eq!(of("linux", "arm"), [names[2], names[8], names[9]]);
        assert_eq!(of("windows", "x86_64"), [names[4]]);
        assert_eq!(of("windows", "x86"), [names[5]]);
        assert_eq!(of("macos", "aarch64"), [names[6]]);
        assert!(of("freebsd", "x86_64").is_empty());
    }
}
