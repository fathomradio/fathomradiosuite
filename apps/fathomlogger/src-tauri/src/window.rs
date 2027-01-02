//! The window: which instance of the app it belongs to, and a picture of it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use fathom_instance::{Claim, Instance, Only};
use tauri::webview::{NewWindowFeatures, NewWindowResponse, WebviewWindowBuilder};
use tauri::{AppHandle, Manager, State, Url, WebviewUrl, WebviewWindow, WindowEvent, Wry};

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
    if crate::practice::folder().is_some() {
        // No instance can have a name with a point in it.
        return ".window-state.practice.json".into();
    }
    match instance().name() {
        Some(name) => format!(".window-state-{}.json", name.to_lowercase()),
        None => tauri_plugin_window_state::DEFAULT_FILENAME.into(),
    }
}

/// Where a panel's window goes, in logical pixels.
#[derive(Debug, PartialEq)]
struct Place {
    at: Option<(f64, f64)>,
    size: (f64, f64),
}

/// What the page says after `about:blank#`: `x,y,width,height`, the first two
/// empty for a window that was nowhere yet. None for any other address.
fn place_of(address: &str) -> Option<Place> {
    let numbers: Vec<Option<f64>> = address
        .strip_prefix("about:blank#")?
        .split(',')
        .map(|n| n.parse().ok().filter(|n: &f64| n.abs() < 100_000.0))
        .collect();
    let [x, y, Some(w), Some(h)] = numbers[..] else {
        return None;
    };
    Some(Place {
        at: x.zip(y),
        size: (w.max(200.0), h.max(120.0)),
    })
}

/// A panel of the workspace in a window of its own, for another screen. The
/// page draws in it, and it may ask this program for nothing. A page of
/// another address never opens here.
fn own_window(app: &AppHandle, url: &Url, features: NewWindowFeatures) -> NewWindowResponse<Wry> {
    static OPENED: AtomicUsize = AtomicUsize::new(0);
    let Some(place) = place_of(url.as_str()) else {
        return NewWindowResponse::Deny;
    };
    // Without the ending, which would load the page anew under what is drawn.
    let mut blank = url.clone();
    blank.set_fragment(None);
    let label = format!("panel-{}", OPENED.fetch_add(1, Ordering::Relaxed));
    let mut window = WebviewWindowBuilder::new(app, label, WebviewUrl::External(blank))
        .window_features(features)
        .inner_size(place.size.0, place.size.1);
    if let Some((x, y)) = place.at {
        window = window.position(x, y);
    }
    let window = window
        .title("Fathom Logger")
        .on_document_title_changed(|window, title| {
            let _ = window.set_title(&title);
        })
        .build();
    match window {
        Ok(window) => NewWindowResponse::Create { window },
        Err(e) => {
            eprintln!("a panel's window: {e}");
            NewWindowResponse::Deny
        }
    }
}

/// Open the window that the configuration names. A named instance keeps what
/// its page stores in `folder`. Another start brings the window to the front.
pub fn open(app: &tauri::App, folder: PathBuf, only: Option<Only>) -> tauri::Result<()> {
    let config = app.config().app.windows[0].clone();
    let mut window = WebviewWindowBuilder::from_config(app, &config)?;
    if crate::practice::folder().is_some() {
        window = window
            .title(format!("Practice, {}", config.title))
            .data_directory(folder.join("window"));
    }
    if instance().name().is_some() {
        window = window
            .title(instance().title(&config.title))
            .data_directory(folder.join("window"));
    }
    let handle = app.handle().clone();
    let window = window
        .on_new_window(move |url, features| own_window(&handle, &url, features))
        .build()?;
    // The page draws in the panels' windows, so they go with it.
    let handle = app.handle().clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            for (_, other) in handle.webview_windows() {
                let _ = other.destroy();
            }
        }
    });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panels_window_is_an_empty_page_with_a_place() {
        let place = |a: &str| place_of(a).map(|p| (p.at, p.size));
        assert_eq!(
            place("about:blank#-900,20,560,420"),
            Some((Some((-900.0, 20.0)), (560.0, 420.0)))
        );
        assert_eq!(place("about:blank#,,640,1"), Some((None, (640.0, 120.0))));
        for other in [
            "about:blank",
            "https://example.org/#1,2,3,4",
            "about:blank#1,2,x,4",
        ] {
            assert_eq!(place(other), None, "{other}");
        }
    }
}
