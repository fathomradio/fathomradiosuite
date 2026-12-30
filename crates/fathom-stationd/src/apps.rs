// SPDX-License-Identifier: GPL-2.0-or-later

//! Start the suite's desktop apps from the station panel.
//!
//! The page can only name one of the apps below. Where each one is, is found
//! in the places where its installer puts it, or told by the operator with
//! `--app`. No option and no file can be passed to one.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// Long enough for an app that cannot start to say so.
const START_WAIT: Duration = Duration::from_millis(1500);

/// A desktop app of the suite.
struct App {
    /// What the page and `--app` call it.
    id: &'static str,
    /// Its name in menus and folders.
    name: &'static str,
    /// Its program, without `.exe`.
    program: &'static str,
}

const APPS: [App; 3] = [
    App {
        id: "logger",
        name: "Fathom Logger",
        program: "fathomlogger-desktop",
    },
    App {
        id: "cw",
        name: "FathomCW",
        program: "fathom-desktop",
    },
    App {
        id: "digital",
        name: "Fathom Digital",
        program: "fathomdigital-desktop",
    },
];

/// An app that is somewhere else than usual.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    id: &'static str,
    program: PathBuf,
}

/// `logger=/home/op/FathomLogger.AppImage`
///
/// # Errors
///
/// There is no such app, or the path is not absolute.
pub fn place(text: &str) -> Result<Place, String> {
    let (id, program) = text
        .split_once('=')
        .ok_or("--app looks like logger=/path/to/FathomLogger.AppImage")?;
    let app = APPS.iter().find(|a| a.id == id.trim());
    let app = app.ok_or("--app knows logger, cw and digital")?;
    let program = PathBuf::from(program.trim());
    if !program.is_absolute() {
        return Err("--app needs the whole path of the program".into());
    }
    Ok(Place {
        id: app.id,
        program,
    })
}

/// An app on this computer, for the page.
#[derive(Debug, serde::Serialize)]
pub(crate) struct Here {
    id: &'static str,
    name: &'static str,
}

/// The apps that can be started.
pub(crate) fn here(places: &[Place]) -> Vec<Here> {
    let all = APPS.iter().filter(|app| find(app, places).is_some());
    all.map(|app| Here {
        id: app.id,
        name: app.name,
    })
    .collect()
}

fn find(app: &App, places: &[Place]) -> Option<PathBuf> {
    if let Some(place) = places.iter().find(|p| p.id == app.id) {
        return place.program.exists().then(|| place.program.clone());
    }
    usual(app).into_iter().find(|p| p.exists())
}

/// Where installers put it. `PATH` comes last: what is found there first may
/// be anything of that name.
fn usual(app: &App) -> Vec<PathBuf> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let mut all = Vec::new();
    if cfg!(target_os = "macos") {
        let bundle = format!("{}.app", app.name);
        all.push(Path::new("/Applications").join(&bundle));
        all.extend(var("HOME").map(|home| home.join("Applications").join(&bundle)));
        return all;
    }
    let file = format!("{}{}", app.program, std::env::consts::EXE_SUFFIX);
    if cfg!(windows) {
        for folder in ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"] {
            all.extend(var(folder).map(|f| f.join(app.name).join(&file)));
        }
    } else {
        all.push(Path::new("/usr/bin").join(&file));
    }
    let beside = std::env::current_exe().ok();
    all.extend(beside.and_then(|exe| Some(exe.parent()?.join(&file))));
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs = std::env::split_paths(&path).filter(|dir| dir.is_absolute());
    all.extend(dirs.map(|dir| dir.join(&file)));
    all
}

/// Start an app. One that runs already shows its window instead.
pub(crate) fn start(places: &[Place], id: &str) -> Result<(), String> {
    let app = APPS.iter().find(|a| a.id == id);
    let app = app.ok_or("there is no app of that name")?;
    let program = find(app, places)
        .ok_or_else(|| format!("{} is not on this computer any more", app.name))?;
    let bundle = program.extension().is_some_and(|e| e == "app");
    let mut command = if bundle {
        let mut open = Command::new("/usr/bin/open");
        open.arg(&program);
        open
    } else {
        Command::new(&program)
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Ctrl+C in this station's terminal is not meant for the app.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    {
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
        std::os::windows::process::CommandExt::creation_flags(
            &mut command,
            CREATE_NEW_PROCESS_GROUP,
        );
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("{} did not start: {e}", app.name))?;
    let until = Instant::now() + START_WAIT;
    while Instant::now() < until {
        match child.try_wait() {
            // It showed the window of the one that runs.
            Ok(Some(how)) if how.success() => return Ok(()),
            Ok(Some(_)) => {
                let text = "did not start. Start it from the menu to see why";
                return Err(format!("{} {text}", app.name));
            }
            Ok(None) => thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(e.to_string()),
        }
    }
    // Its end is taken note of, so that no dead process is left behind.
    let _ = thread::Builder::new()
        .name("station-app".into())
        .spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_names_an_app_and_a_whole_path() {
        let path = std::env::temp_dir().join("Some App.AppImage");
        let text = format!("logger={}", path.display());
        let got = place(&text).unwrap();
        assert_eq!((got.id, got.program), ("logger", path));
        for bad in ["logger", "logger=app", "other=/bin/sh", "logger="] {
            assert!(place(bad).is_err(), "{bad}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn only_a_known_app_is_started_and_a_failure_is_told() {
        let to = |id: &'static str, program: &str| Place {
            id,
            program: program.into(),
        };
        let program = |name: &str| {
            ["/usr/bin", "/bin"]
                .into_iter()
                .map(|dir| format!("{dir}/{name}"))
                .find(|path| Path::new(path).is_file())
                .unwrap()
        };
        let places = [
            to("logger", &program("true")),
            to("cw", &program("false")),
            to("digital", "/nowhere/app"),
        ];
        let found: Vec<_> = here(&places).iter().map(|h| h.id).collect();
        assert_eq!(found, ["logger", "cw"]);
        assert_eq!(start(&places, "logger"), Ok(()));
        assert!(start(&places, "cw").unwrap_err().contains("did not start"));
        assert!(start(&places, "digital").is_err());
        assert!(start(&places, &program("true")).is_err());
    }
}
