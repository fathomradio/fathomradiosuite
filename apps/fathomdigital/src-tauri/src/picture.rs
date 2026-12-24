//! A picture of what the window shows, from the web view itself. Nothing else
//! on the screen is in it.

/// The window as a PNG.
///
/// # Errors
///
/// The web view gave no picture, or this system has no way for it yet.
#[cfg(target_os = "linux")]
pub fn of(window: &tauri::WebviewWindow) -> Result<Vec<u8>, String> {
    use std::sync::mpsc::channel;
    use std::time::Duration;
    use webkit2gtk::{gio, SnapshotOptions, SnapshotRegion, WebViewExt};

    let (tell, told) = channel();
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

/// The same.
#[cfg(not(target_os = "linux"))]
pub fn of(_: &tauri::WebviewWindow) -> Result<Vec<u8>, String> {
    Err("this system cannot take a picture of the window yet".into())
}
