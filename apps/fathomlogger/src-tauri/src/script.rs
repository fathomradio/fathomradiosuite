//! A program of the operator's that hears about alerts.
//!
//! The operator picks one file on this computer and turns it on. When an
//! alert comes, it is started with no arguments and gets the spot list as JSON
//! on its standard input. What a station or a spotter sent is only ever in
//! that JSON: it never becomes a command, an argument or a file name. There
//! is no shell. The page can start the chosen file and switch it off or on,
//! but only the system's file dialog can choose it.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::phone::Feeds;

/// A script that takes longer is stopped.
const LONGEST: Duration = Duration::from_secs(10);
/// The most JSON handed over at once.
const MAX_JSON: usize = 2_000_000;
/// The most of what a script says that goes into the log.
const MAX_SAID: u64 = 500;
const KEPT: usize = 20;

/// What the operator chose. Kept in a file beside the logbook.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Choice {
    pub path: Option<PathBuf>,
    pub on: bool,
    #[serde(flatten)]
    pub feeds: Feeds,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub at_ms: i64,
    /// Empty when it went well.
    pub problem: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptView {
    #[serde(flatten)]
    pub choice: Choice,
    /// The newest first.
    pub runs: Vec<Run>,
}

#[derive(Default)]
struct State {
    choice: Choice,
    runs: VecDeque<Run>,
    running: bool,
    /// The newest alert that came while the script ran. Older ones are left out.
    next: Option<Vec<u8>>,
}

#[derive(Clone)]
pub struct Script {
    file: PathBuf,
    state: Arc<Mutex<State>>,
}

impl Script {
    /// Read the choice from `file`. One that cannot be read starts nothing.
    pub fn open(file: PathBuf) -> Self {
        let choice = std::fs::read(&file)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        let state = State {
            choice,
            ..State::default()
        };
        Self {
            file,
            state: Arc::new(Mutex::new(state)),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn view(&self) -> ScriptView {
        let state = self.state();
        ScriptView {
            choice: state.choice.clone(),
            runs: state.runs.iter().rev().cloned().collect(),
        }
    }

    fn change(&self, change: impl FnOnce(&mut Choice)) -> Result<ScriptView, String> {
        {
            let mut state = self.state();
            let mut choice = state.choice.clone();
            change(&mut choice);
            let text = serde_json::to_vec_pretty(&choice).map_err(|e| e.to_string())?;
            crate::keep::write(&self.file, text)
                .map_err(|e| format!("cannot keep the choice of script: {e}"))?;
            state.choice = choice;
            // One that waited was for the old choice.
            state.next = None;
        }
        Ok(self.view())
    }

    /// Take a file the operator picked. It stays off until they turn it on.
    pub fn choose(&self, path: PathBuf) -> Result<ScriptView, String> {
        self.change(|choice| {
            *choice = Choice {
                path: Some(path),
                on: false,
                feeds: Feeds::default(),
            }
        })
    }

    pub fn forget(&self) -> Result<ScriptView, String> {
        self.change(|choice| *choice = Choice::default())
    }

    pub fn set(&self, on: bool, feeds: Feeds) -> Result<ScriptView, String> {
        if on && self.state().choice.path.is_none() {
            return Err("choose a script first".into());
        }
        self.change(|choice| {
            choice.on = on;
            choice.feeds = feeds;
        })
    }

    /// Hand `roster` to the script. `test` runs it while it is off. Returns at
    /// once, and what happened goes into the log.
    pub fn run(&self, roster: &Value, test: bool) -> Result<(), String> {
        let json = serde_json::to_vec(roster).map_err(|e| e.to_string())?;
        if !roster.is_object() || json.len() > MAX_JSON {
            return Err("the spot list is too long for the script".into());
        }
        let mut state = self.state();
        let Some(path) = state.choice.path.clone() else {
            return Err("choose a script first".into());
        };
        if !state.choice.on && !test {
            return Ok(());
        }
        if state.running {
            state.next = Some(json);
            return Ok(());
        }
        state.running = true;
        drop(state);
        let script = self.clone();
        thread::spawn(move || {
            let mut json = Some(json);
            while let Some(now) = json {
                let problem = start(&path, now).err().unwrap_or_default();
                let mut state = script.state();
                state.runs.push_back(Run {
                    at_ms: crate::desk::now_ms(),
                    problem,
                });
                if state.runs.len() > KEPT {
                    state.runs.pop_front();
                }
                json = state.next.take();
                state.running = json.is_some();
            }
        });
        Ok(())
    }
}

/// Start `path`, give it `json`, and wait for it to end.
fn start(path: &Path, json: Vec<u8>) -> Result<(), String> {
    let mut child = Command::new(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start: {e}"))?;
    // In threads, since a script may read nothing or say a lot. They are not
    // waited for: something the script left running could hold on to them.
    if let Some(mut stdin) = child.stdin.take() {
        thread::spawn(move || {
            let _ = stdin.write_all(&json);
        });
    }
    let said = Arc::new(Mutex::new(Vec::new()));
    if let Some(mut stderr) = child.stderr.take() {
        let said = said.clone();
        thread::spawn(move || {
            let mut piece = [0; 256];
            while let Ok(n @ 1..) = stderr.read(&mut piece) {
                let mut said = said.lock().unwrap_or_else(|p| p.into_inner());
                if (said.len() as u64) < MAX_SAID {
                    said.extend_from_slice(&piece[..n]);
                }
            }
        });
    }
    let began = Instant::now();
    let ended = loop {
        match child.try_wait() {
            Ok(Some(ended)) => break ended,
            Ok(None) if began.elapsed() < LONGEST => thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("stopped after {} seconds", LONGEST.as_secs()));
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    if ended.success() {
        return Ok(());
    }
    // Its last words may still be on the way.
    thread::sleep(Duration::from_millis(50));
    let said = said.lock().unwrap_or_else(|p| p.into_inner());
    let said = String::from_utf8_lossy(&said);
    let first = said.trim().lines().next().unwrap_or_default();
    Err(if first.is_empty() {
        format!("ended with {ended}")
    } else {
        format!("ended with {ended}: {first}")
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn folder(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("fathomlogger-script-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn runs(script: &Script, count: usize) -> Vec<Run> {
        for _ in 0..500 {
            let runs = script.view().runs;
            if runs.len() >= count {
                return runs;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("the script did not run {count} times");
    }

    #[test]
    fn a_script_gets_the_list_as_data_only_once_it_is_on() {
        let dir = folder("data");
        let out = dir.join("out");
        let hook = script(
            &dir,
            "hook",
            &format!("echo $# >> {0}; cat >> {0}", out.display()),
        );
        let choice = dir.join("choice.json");
        let ours = Script::open(choice.clone());
        let list = serde_json::json!({"call": "$(touch pwned); `id`"});
        assert!(ours.run(&list, false).is_err() && ours.set(true, Feeds::default()).is_err());
        assert!(!ours.choose(hook.clone()).unwrap().choice.on);
        ours.run(&list, false).unwrap();
        assert!(ours.view().runs.is_empty(), "it is off");
        ours.set(
            true,
            Feeds {
                suite: false,
                ..Feeds::default()
            },
        )
        .unwrap();
        ours.run(&list, false).unwrap();
        assert_eq!(runs(&ours, 1)[0].problem, "");
        let said = std::fs::read_to_string(&out).unwrap();
        assert_eq!(said, format!("0\n{list}"));
        // The choice outlasts a restart, and what was sent did nothing.
        let again = Script::open(choice).view().choice;
        assert_eq!(
            (again.path, again.on, again.feeds.suite),
            (Some(hook), true, false)
        );
        assert_eq!(ours.forget().unwrap().choice, Choice::default());
        assert!(ours.run(&Value::Null, true).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failures_are_logged_and_the_newest_waits_its_turn() {
        let dir = folder("fail");
        let ours = Script::open(dir.join("choice.json"));
        let list = serde_json::json!({});
        ours.choose(script(&dir, "bad", "echo no disk >&2; exit 3"))
            .unwrap();
        ours.run(&list, true).unwrap();
        let problem = &runs(&ours, 1)[0].problem;
        assert!(
            problem.contains('3') && problem.ends_with("no disk"),
            "{problem}"
        );
        ours.choose(dir.join("missing")).unwrap();
        ours.run(&list, true).unwrap();
        assert!(runs(&ours, 2)[0].problem.starts_with("could not start"));
        ours.choose(script(&dir, "slow", "sleep 0.3")).unwrap();
        for _ in 0..4 {
            ours.run(&list, true).unwrap();
        }
        runs(&ours, 4);
        thread::sleep(Duration::from_millis(500));
        assert_eq!(ours.view().runs.len(), 4, "one ran and one waited");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
