//! What this program writes to its log for diagnosis: when the station, the
//! radio or the cluster came and went, and how many contacts a service did not
//! take. No contact, call, name, account or place.
//!
//! The log is `fathomlogger.log` in the folder `log` beside the logbook.

use std::path::Path;
use std::sync::{Mutex, PoisonError};

use fathom_applog::View;
use log::Level;
use tauri::State;

use crate::bus::BusView;
use crate::desk::{Desk, TargetView};

/// What the log and its lines are called.
const APP: &str = "fathomlogger";

/// Starts the log beside `logbook`.
pub fn start(logbook: &Path) {
    let folder = logbook.with_file_name("log");
    fathom_applog::start(APP, env!("CARGO_PKG_VERSION"), folder);
}

/// Remembers what was said of each part, so that only a change is written.
#[derive(Default)]
struct Parts(Vec<(String, String)>);

impl Parts {
    /// `says` when it is something else than the last time.
    fn news(&mut self, part: &str, says: String) -> Option<String> {
        match self.0.iter_mut().find(|(name, _)| name == part) {
            Some((_, last)) if *last == says => return None,
            Some((_, last)) => last.clone_from(&says),
            None => self.0.push((part.into(), says.clone())),
        }
        Some(format!("{part}: {says}"))
    }
}

static PARTS: Mutex<Parts> = Mutex::new(Parts(Vec::new()));

fn part(level: Level, part: &str, says: impl Into<String>) {
    let mut parts = PARTS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(line) = parts.news(part, says.into()) {
        log::log!(target: APP, level, "{line}");
    }
}

fn level(good: bool) -> Level {
    if good {
        Level::Info
    } else {
        Level::Warn
    }
}

/// The station, its radio and the cluster, when one of them changed.
pub fn bus(view: &BusView) {
    let station = if view.connected {
        "connected"
    } else {
        "not there"
    };
    part(Level::Info, "station", station);
    let (good, radio) = match &view.rig {
        None => (true, "none"),
        Some(rig) if rig.stale => (false, "does not answer"),
        Some(_) => (true, "answers"),
    };
    part(level(good), "radio", radio);
    let cluster = if !view.clusters.is_empty() {
        "connected"
    } else {
        "not connected"
    };
    part(Level::Info, "cluster", cluster);
    let kept = view.history_problem.is_none();
    let says = if kept { "no problem" } else { "cannot be kept" };
    part(level(kept), "heard stations", says);
}

/// How many contacts each service that is on did not take.
pub fn uploads(targets: &[TargetView]) {
    for t in targets.iter().filter(|t| t.on) {
        let says = refused(t.failed, t.conflicts);
        part(level(t.failed + t.conflicts == 0), &t.name, says);
    }
}

fn refused(failed: usize, held: usize) -> String {
    match (failed, held) {
        (0, 0) => "nothing refused".into(),
        (failed, 0) => format!("{failed} refused"),
        (failed, held) => format!("{failed} refused, {held} held for the operator"),
    }
}

/// The newest lines, for the help page.
#[tauri::command(async)]
pub fn log_look() -> Option<View> {
    fathom_applog::view()
}

/// What the window said, which it has cleaned of calls and places.
#[tauri::command(async)]
pub fn log_note(text: String) {
    fathom_applog::from_window(false, &text);
}

/// Open the folder that holds the logbook.
#[tauri::command(async)]
pub fn show_data_folder(
    app: tauri::AppHandle,
    desk: State<'_, std::sync::Arc<Desk>>,
) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let folder = Path::new(&desk.info()?.path).with_file_name("");
    app.opener()
        .open_path(folder.display().to_string(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_change_of_a_part_is_news() {
        let mut parts = Parts::default();
        let mut news = |part: &str, says: &str| parts.news(part, says.into());
        assert_eq!(news("radio", "answers").as_deref(), Some("radio: answers"));
        assert_eq!(news("radio", "answers"), None);
        assert!(news("station", "answers").is_some());
        assert!(news("radio", "none").is_some() && news("radio", "answers").is_some());
    }

    #[test]
    fn a_service_is_told_in_numbers_only() {
        assert_eq!(refused(0, 0), "nothing refused");
        assert_eq!(refused(3, 0), "3 refused");
        assert_eq!(refused(0, 1), "0 refused, 1 held for the operator");
    }
}
