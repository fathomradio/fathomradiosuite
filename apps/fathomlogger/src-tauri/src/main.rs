//! FathomLogger's window. The page asks; [`desk::Desk`] answers through the
//! logbook thread. Nothing here opens a socket, a serial port or the radio.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod desk;

use std::path::PathBuf;

use fathomlogger_core::EntryLine;
use tauri::State;

use desk::{Check, Desk, Info, Logged, Row};

/// Rows the log table shows when nothing is searched.
const RECENT: usize = 200;

#[tauri::command]
fn logbook_info(desk: State<'_, Desk>) -> Result<Info, String> {
    desk.info()
}

#[tauri::command]
fn check_entry(desk: State<'_, Desk>, line: EntryLine) -> Result<Check, String> {
    desk.check(&line, desk::now())
}

#[tauri::command]
fn log_entry(desk: State<'_, Desk>, line: EntryLine, confirm_dupe: bool) -> Result<Logged, String> {
    desk.log(&line, confirm_dupe, desk::now())
}

#[tauri::command]
fn search_log(
    desk: State<'_, Desk>,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<Row>, String> {
    desk.search(&query, limit.unwrap_or(RECENT).min(5_000))
}

#[tauri::command]
fn import_adif(desk: State<'_, Desk>, path: PathBuf) -> Result<String, String> {
    desk.import(&path)
}

#[tauri::command]
fn export_adif(desk: State<'_, Desk>, path: PathBuf) -> Result<String, String> {
    desk.export(&path)
}

fn main() {
    let path = fathomlogger_db::default_logbook_path()
        .expect("no config folder for the logbook; set FATHOMLOGGER_DB");
    let desk = match Desk::open(&path) {
        Ok(desk) => desk,
        Err(err) => {
            eprintln!("cannot open the logbook: {err}");
            std::process::exit(1);
        }
    };
    tauri::Builder::default()
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_dialog::init())
        .manage(desk)
        .invoke_handler(tauri::generate_handler![
            logbook_info,
            check_entry,
            log_entry,
            search_log,
            import_adif,
            export_adif
        ])
        .run(tauri::generate_context!())
        .expect("the window failed to start");
}
