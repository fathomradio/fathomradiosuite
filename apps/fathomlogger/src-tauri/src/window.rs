//! The window: which instance of the app it belongs to, and a picture of it.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use fathom_instance::{Claim, Instance, Only};
use tauri::{Manager, State, WebviewWindow};

static INSTANCE: OnceLock<Instance> = OnceLock::new();

/// Which instance of the app this is. The usual one until `main` read the
/// command line.
pub fn instance() -> &'static Instance {
    INSTANCE.get_or_init(Instance::default)
}

/// Read `--instance NAME`. Ends the program when the name cannot be used.
pub fn choose_instance() {
    match Instance::from_args(std::env::args().skip(1)) {
        Ok((chosen, _)) => {
            let _ = INSTANCE.set(chosen);
        }
        Err(why) => {
            eprintln!("fathomlogger: {why}");
            std::process::exit(2);
        }
    }
}

/// Take the claim on `folder`. Ends the program when the instance runs
/// already, which then shows its window.
pub fn claim(folder: &Path) -> Option<Only> {
    match instance().claim(folder) {
        Ok(Claim::First(only)) => Some(only),
        Ok(Claim::Second) => std::process::exit(0),
        Err(why) => {
            eprintln!("fathomlogger: {why}");
            None
        }
    }
}

/// The logbook of this instance, and its claim, when `usual` is the logbook of
/// the usual one. A logbook that the operator named is not claimed: another may
/// be open from the same folder.
pub fn logbook(usual: PathBuf) -> (PathBuf, Option<Only>) {
    let named = std::env::var_os("FATHOMLOGGER_DB").is_some_and(|v| !v.is_empty());
    if instance().name().is_none() && named {
        return (usual, None);
    }
    let folder = instance().folder(usual.parent().unwrap_or(Path::new("")));
    let only = claim(&folder);
    let path = match instance().name() {
        Some(_) => folder.join("logbook.sqlite"),
        None => usual,
    };
    (path, only)
}

/// Where the size and place of this instance's window are kept.
pub fn state_file() -> String {
    match instance().name() {
        Some(name) => format!(".window-state-{}.json", name.to_lowercase()),
        None => tauri_plugin_window_state::DEFAULT_FILENAME.into(),
    }
}

/// Open the window that the configuration names. A named instance keeps what
/// its page stores in `folder`. Another start brings the window to the front.
pub fn open(app: &tauri::App, folder: PathBuf, only: Option<Only>) -> tauri::Result<()> {
    let config = app.config().app.windows[0].clone();
    let mut window = tauri::WebviewWindowBuilder::from_config(app, &config)?;
    if instance().name().is_some() {
        window = window
            .title(instance().title(&config.title))
            .data_directory(folder.join("window"));
    }
    window.build()?;
    if let Some(only) = only {
        let app = app.handle().clone();
        thread::spawn(move || loop {
            if only.asked() {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.unminimize();
                    let _ = window.set_focus();
                }
            }
            thread::sleep(Duration::from_millis(300));
        });
    }
    Ok(())
}

/// The last picture taken. The page can save this one and nothing else.
#[derive(Default)]
pub struct Taken(Mutex<Vec<u8>>);

/// What the window shows now, as a PNG. Only this window is in it.
#[tauri::command]
pub async fn window_picture(window: WebviewWindow) -> Result<tauri::ipc::Response, String> {
    let app = window.app_handle().clone();
    let png = tauri::async_runtime::spawn_blocking(move || picture(&window))
        .await
        .map_err(|e| e.to_string())??;
    let taken = app.state::<Taken>();
    taken
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone_from(&png);
    Ok(tauri::ipc::Response::new(png))
}

/// Ask where to save the last picture, and do. False when nowhere was chosen.
#[tauri::command(async)]
pub fn window_picture_save(
    app: tauri::AppHandle,
    taken: State<'_, Taken>,
    name: String,
) -> Result<bool, String> {
    use tauri_plugin_dialog::DialogExt;
    let png = std::mem::take(&mut *taken.0.lock().unwrap_or_else(PoisonError::into_inner));
    if png.is_empty() {
        return Err("there is no picture to save".into());
    }
    let chosen = app.dialog().file().set_file_name(name).blocking_save_file();
    let Some(file) = chosen else {
        return Ok(false);
    };
    let file = file.into_path().map_err(|e| e.to_string())?;
    std::fs::write(&file, png).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(true)
}

#[cfg(target_os = "linux")]
fn picture(window: &WebviewWindow) -> Result<Vec<u8>, String> {
    use webkit2gtk::{gio, SnapshotOptions, SnapshotRegion, WebViewExt};

    let (tell, told) = std::sync::mpsc::channel();
    window
        .with_webview(move |view| {
            view.inner().snapshot(
                SnapshotRegion::Visible,
                SnapshotOptions::NONE,
                None::<&gio::Cancellable>,
                move |taken| {
                    let png = taken.map_err(|e| e.to_string()).and_then(|surface| {
                        let mut png = Vec::new();
                        surface
                            .write_to_png(&mut png)
                            .map_err(|e| e.to_string())
                            .map(|()| png)
                    });
                    let _ = tell.send(png);
                },
            );
        })
        .map_err(|e| e.to_string())?;
    told.recv_timeout(Duration::from_secs(10))
        .map_err(|_| "the window gave no picture".to_string())?
}

#[cfg(not(target_os = "linux"))]
fn picture(_: &WebviewWindow) -> Result<Vec<u8>, String> {
    Err("this system cannot take a picture of the window yet".into())
}
