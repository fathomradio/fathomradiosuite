//! Tells the operator that a newer version of a Fathom app can be downloaded.
//!
//! Off until the operator turns it on. Then the app asks GitHub once a day for
//! the list of its published versions. The question holds nothing about the
//! operator or the computer. Nothing is downloaded and nothing is installed:
//! the operator opens the page of a version and does that. Older versions are
//! listed too, for going back.
//!
//! This crate has no network code. The app hands over [`Fetch`].
//!
//! The answer is read as `release` and `release-asset` in GitHub's published
//! `OpenAPI` description of its REST API (github/rest-api-description, version
//! 2022-11-28, MIT).

mod version;

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

pub use version::Version;

/// Time between two questions, and after one that failed.
const EVERY_MS: i64 = 24 * 3_600_000;
const RETRY_MS: i64 = 3_600_000;
/// Longest text of a version that is kept.
const MAX_NOTES: usize = 4_000;
/// The largest answer that is read.
pub const MAX_ANSWER: usize = 4 * 1024 * 1024;

/// Gets the text at an `https` address, at most [`MAX_ANSWER`] bytes. The
/// error is for the operator.
pub type Fetch<'a> = &'a dyn Fn(&str) -> Result<String, String>;

/// Which app this is.
#[derive(Clone, Copy, Debug)]
pub struct App {
    /// Its repository under `fathomradio`.
    pub repo: &'static str,
    /// The version that runs, `env!("CARGO_PKG_VERSION")`.
    pub version: &'static str,
}

/// One file of a version for this computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct File {
    pub name: String,
    pub size: u64,
    /// To check the download with, as GitHub computed it.
    pub sha256: Option<String>,
}

/// A published version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Release {
    pub version: String,
    /// Made for testing.
    pub test: bool,
    /// Its page on GitHub, to open in a browser.
    pub page: String,
    /// When it was published, as GitHub writes it.
    pub published: String,
    pub notes: String,
    pub files: Vec<File>,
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
    /// When GitHub last answered, Unix milliseconds.
    pub checked_ms: Option<i64>,
    pub problem: Option<String>,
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
    releases: Vec<(Version, Release)>,
    checked_ms: Option<i64>,
    problem: Option<String>,
}

/// The versions of one app, and what the operator chose about them.
pub struct Updates {
    app: App,
    file: Option<PathBuf>,
    state: Mutex<State>,
}

#[derive(Deserialize)]
struct Answer {
    tag_name: String,
    html_url: String,
    body: Option<String>,
    draft: bool,
    prerelease: bool,
    published_at: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    state: String,
    digest: Option<String>,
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
            state: Mutex::new(State {
                kept,
                ..State::default()
            }),
        }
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
        let address = format!(
            "https://api.github.com/repos/fathomradio/{}/releases?per_page=30",
            self.app.repo
        );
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

    fn read(&self, text: &str) -> Result<Vec<(Version, Release)>, String> {
        let answers: Vec<Answer> = serde_json::from_str(text)
            .map_err(|_| "GitHub's answer could not be read".to_string())?;
        let home = format!("https://github.com/fathomradio/{}/releases/", self.app.repo);
        let mut releases: Vec<_> = answers
            .into_iter()
            .filter(|a| !a.draft && a.html_url.starts_with(&home))
            // A tag that is no version belongs to something else.
            .filter_map(|a| Some((a.tag_name.parse::<Version>().ok()?, a)))
            .map(|(version, a)| {
                let release = Release {
                    version: version.to_string(),
                    test: a.prerelease || version.is_test(),
                    page: a.html_url,
                    published: a.published_at.unwrap_or_default(),
                    notes: a.body.unwrap_or_default().chars().take(MAX_NOTES).collect(),
                    files: here(a.assets, std::env::consts::OS, std::env::consts::ARCH),
                };
                (version, release)
            })
            .collect();
        releases.sort_by(|a, b| b.0.cmp(&a.0));
        Ok(releases)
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
            .find(|(_, r)| offered(r))
            .filter(|(v, r)| Some(v) > current.as_ref() && Some(&*r.version) != skipped)
            .map(|(_, r)| r.clone());
        let older = state
            .releases
            .iter()
            .filter(|(v, r)| Some(v) < current.as_ref() && offered(r))
            .take(5)
            .map(|(_, r)| r.clone())
            .collect();
        View {
            on: state.kept.on,
            test: state.kept.test,
            current: self.app.version.into(),
            newer,
            older,
            checked_ms: state.checked_ms,
            problem: state.problem.clone(),
        }
    }
}

/// The files that fit this kind of computer, by the names that the packages
/// have.
fn here(assets: Vec<Asset>, os: &str, arch: &str) -> Vec<File> {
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
    assets
        .into_iter()
        .filter(|a| a.state == "uploaded" && fits(&a.name))
        .map(|a| File {
            sha256: a
                .digest
                .and_then(|d| d.strip_prefix("sha256:").map(String::from))
                .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit())),
            name: a.name,
            size: a.size,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const APP: App = App {
        repo: "fathom",
        version: "1.2.0",
    };
    const DAY: i64 = 24 * 3_600_000;

    fn release(tag: &str, test: bool) -> serde_json::Value {
        json!({
            "tag_name": tag, "draft": false, "prerelease": test, "name": null,
            "html_url": format!("https://github.com/fathomradio/fathom/releases/tag/{tag}"),
            "body": "What changed", "published_at": "2026-01-02T03:04:05Z", "assets": []
        })
    }

    fn answer(all: &[serde_json::Value]) -> impl Fn(&str) -> Result<String, String> {
        let text = json!(all).to_string();
        move |address| {
            assert_eq!(
                address,
                "https://api.github.com/repos/fathomradio/fathom/releases?per_page=30"
            );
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
    fn a_page_elsewhere_and_a_draft_are_left_out() {
        let updates = Updates::open(APP, None);
        let mut elsewhere = release("v2.0.0", false);
        elsewhere["html_url"] = json!("https://github.com/fathomradio/fathom.example/x");
        let mut draft = release("v3.0.0", false);
        draft["draft"] = json!(true);
        let view = updates.check(0, &answer(&[elsewhere, draft]));
        assert_eq!((view.newer, view.problem), (None, None));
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
            let assets = names.iter().map(|name| Asset {
                name: (*name).into(),
                size: 1,
                state: "uploaded".into(),
                digest: Some(format!("sha256:{}", "a".repeat(64))),
            });
            let files = here(assets.collect(), os, arch);
            assert!(files.iter().all(|f| f.sha256.is_some()));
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
