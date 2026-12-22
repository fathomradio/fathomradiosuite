//! The FathomDigital window. It passes the page's requests to the crates and
//! their news to the page. No sockets are opened for others to connect to.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::{Mutex, PoisonError};

use fathomdigital_files::{Ask, Worker};
use fathomdigital_server::receive::{Reading, Receiver, Source};
use serde::Serialize;
use tauri::{Emitter, Manager, State};

#[derive(Default)]
struct Ears(Mutex<Option<Receiver>>);

/// The transfers, or why they cannot be used.
struct Transfers(Mutex<Result<Worker, String>>);

#[derive(Serialize)]
struct Input {
    label: String,
    default: bool,
}

/// The sound devices that can be listened to.
#[tauri::command(async)]
fn sound_inputs() -> Result<Vec<Input>, String> {
    let devices = fathomdigital_audio::input_devices().map_err(|e| e.to_string())?;
    let inputs = devices.into_iter().map(|d| Input {
        label: d.label,
        default: d.is_default,
    });
    Ok(inputs.collect())
}

/// Receive from `source`. The one before is closed first.
#[tauri::command(async)]
fn listen(
    app: tauri::AppHandle,
    ears: State<'_, Ears>,
    source: Source,
    reading: Reading,
) -> Result<(), String> {
    let mut ears = ears.0.lock().unwrap_or_else(PoisonError::into_inner);
    *ears = None;
    *ears = Some(Receiver::start(source, &reading, move |heard| {
        let _ = app.emit("heard", heard);
    })?);
    Ok(())
}

/// Read something else in the same audio.
#[tauri::command(async)]
fn read_as(ears: State<'_, Ears>, reading: Reading) -> Result<(), String> {
    match &*ears.0.lock().unwrap_or_else(PoisonError::into_inner) {
        Some(receiver) => receiver.read(reading),
        None => Ok(()),
    }
}

#[tauri::command(async)]
fn stop_listening(ears: State<'_, Ears>) {
    *ears.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

#[tauri::command(async)]
fn transfers(files: State<'_, Transfers>, ask: Ask) -> Result<(), String> {
    match &*files.0.lock().unwrap_or_else(PoisonError::into_inner) {
        Ok(worker) => worker.ask(ask),
        Err(why) => Err(why.clone()),
    }
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .manage(Ears::default())
        .setup(|app| {
            let handle = app.handle().clone();
            // The same folder as `fathomdigital files`.
            let worker = fathomdigital_core::data_dir()
                .ok_or_else(|| "no home directory for the transfers".to_string())
                .and_then(|dir| {
                    Worker::start(dir.join("files"), move |view| {
                        let _ = handle.emit("transfers", view);
                    })
                });
            app.manage(Transfers(Mutex::new(worker)));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            sound_inputs,
            listen,
            read_as,
            stop_listening,
            transfers
        ])
        .run(tauri::generate_context!())
        .expect("the FathomDigital window could not start");
}
