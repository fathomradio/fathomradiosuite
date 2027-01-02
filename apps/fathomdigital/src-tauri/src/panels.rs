//! The windows of the workspace's panels. What the page has to do with them is
//! in docs/workspace.md of the shared foundation.

use std::sync::atomic::{AtomicUsize, Ordering};

use tauri::webview::{NewWindowFeatures, NewWindowResponse, WebviewWindowBuilder};
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindow, WindowEvent, Wry};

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
pub fn open(app: &AppHandle, url: &Url, features: NewWindowFeatures) -> NewWindowResponse<Wry> {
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
        .title("FathomDigital")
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

/// The page draws in the panels' windows, so they go with it.
pub fn close_with(window: &WebviewWindow) {
    let app = window.app_handle().clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            for (_, other) in app.webview_windows() {
                let _ = other.destroy();
            }
        }
    });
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
