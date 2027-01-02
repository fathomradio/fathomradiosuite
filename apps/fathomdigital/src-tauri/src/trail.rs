//! What the window's program writes to its log for diagnosis: when something
//! started, went away or came back, and why. No message, call or place.
//!
//! The log is `fathomdigital.log` in the folder `log` of this copy's data.

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use fathom_applog::View;
use fathomdigital_server::compose::{Ending, Sending};
use fathomdigital_server::radio::RadioView;
use fathomdigital_server::receive::Heard;
use log::Level;

/// What the log and its lines are called.
pub const APP: &str = "fathomdigital";

/// The last thing said of each part, so that only a change is written.
static LAST: Mutex<[Option<String>; 6]> = Mutex::new([const { None }; 6]);

#[derive(Clone, Copy)]
pub enum Part {
    Radio,
    Sharing,
    Transfers,
    Mail,
    Setup,
    Winlink,
}

/// Starts the log, before anything else that can fail.
pub fn start() {
    if let Some(folder) = fathomdigital_core::data_dir() {
        let version = env!("CARGO_PKG_VERSION");
        fathom_applog::start(APP, version, folder.join("log"));
    }
}

/// Writes what `part` says now, when that is something else than before.
fn part(which: Part, level: Level, says: String) {
    if changed(&LAST, which, &says) {
        log::log!(target: APP, level, "{says}");
    }
}

fn changed(last: &Mutex<[Option<String>; 6]>, which: Part, says: &str) -> bool {
    let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
    let last = &mut last[which as usize];
    let new = last.as_deref() != Some(says);
    if new {
        *last = Some(says.into());
    }
    new
}

/// A part that has a problem, or has none any more.
pub fn problem(which: Part, problem: Option<&str>) {
    let name = match which {
        Part::Radio => "radio",
        Part::Sharing => "giving to the station",
        Part::Transfers => "file transfers",
        Part::Mail => "mail",
        Part::Setup => "setup",
        Part::Winlink => "Winlink",
    };
    match problem {
        Some(why) => part(which, Level::Warn, format!("{name}: {why}")),
        None => part(which, Level::Info, format!("{name}: no problem")),
    }
}

/// Only whether a Winlink session is under way or went well: why one failed
/// can name a station or a message.
pub fn winlink(view: &fathomdigital_winlink::desk::View) {
    let says = match (&view.doing, &view.problem, &view.ended) {
        (Some(_), ..) => "a session is under way",
        (None, Some(_), _) => "a problem is shown",
        (None, None, Some(_)) => "a session ended well",
        (None, None, None) => "no session yet",
    };
    let level = match says {
        "a problem is shown" => Level::Warn,
        _ => Level::Info,
    };
    part(Part::Winlink, level, format!("Winlink: {says}"));
}

pub fn radio(view: &RadioView) {
    let state = match (view.connected, view.stale) {
        (false, _) => "not there",
        (true, true) => "does not answer",
        (true, false) => "answers",
    };
    let why = view.why.as_deref().map(|why| format!(": {why}"));
    let level = if view.connected && !view.stale {
        Level::Info
    } else {
        Level::Warn
    };
    part(
        Part::Radio,
        level,
        format!("radio {state}{}", why.unwrap_or_default()),
    );
}

/// The receiver opened, went away or ended. Nothing of what it read.
pub fn heard(heard: &Heard) {
    match heard {
        Heard::Started { rate_hz, .. } => log::info!(target: APP, "receiving at {rate_hz} Hz"),
        Heard::Away { why } => log::warn!(target: APP, "the source went away: {why}"),
        Heard::Ended { why: Some(why) } => log::warn!(target: APP, "receiving ended: {why}"),
        Heard::Ended { why: None } => log::info!(target: APP, "receiving ended"),
        _ => {}
    }
}

/// How a transmission ended, once the radio is unkeyed. What it said stays
/// out. Nothing is written before, so that no disk holds up a transmission.
pub fn sending(news: &Sending) {
    if let Sending::Ended {
        outcome,
        why,
        keyed,
    } = news
    {
        let keyed = if *keyed { "" } else { ", never keyed" };
        match (outcome, why) {
            (Ending::Sent, _) => log::info!(target: APP, "sending ended: sent{keyed}"),
            (_, Some(why)) => log::warn!(target: APP, "sending ended: {outcome:?}{keyed}: {why}"),
            (_, None) => log::warn!(target: APP, "sending ended: {outcome:?}{keyed}"),
        }
    }
}

/// The newest lines, for the help page.
#[tauri::command(async)]
pub fn log_look() -> Option<View> {
    fathom_applog::view()
}

/// What the window showed, which it has cleaned of calls and places.
#[tauri::command(async)]
pub fn log_note(text: String) {
    fathom_applog::from_window(true, &text);
}

/// Open the folder that holds this copy's data.
#[tauri::command(async)]
pub fn show_data_folder(app: tauri::AppHandle) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let folder: PathBuf = fathomdigital_core::data_dir().ok_or("this user has no data folder")?;
    app.opener()
        .open_path(folder.display().to_string(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_written_when_it_changes_and_apart_from_the_others() {
        let last = Mutex::new([const { None }; 6]);
        assert!(changed(&last, Part::Radio, "radio answers"));
        assert!(!changed(&last, Part::Radio, "radio answers"));
        assert!(changed(&last, Part::Mail, "radio answers"));
        assert!(changed(&last, Part::Radio, "radio not there"));
        assert!(changed(&last, Part::Radio, "radio answers"));
    }
}
