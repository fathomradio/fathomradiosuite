//! Whether a newer version is out. Off until the operator turns it on. Nothing
//! is downloaded or installed. This is the only thing here that asks the
//! internet except PSK Reporter uploads, which are off until chosen, too.

use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fathom_update::{App, Updates, View, MAX_ANSWER};
use tauri::{Emitter, State};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::Agent;

use crate::net::Net;

const APP: App = App {
    repo: "fathomcw",
    version: env!("CARGO_PKG_VERSION"),
};
/// How often it looks whether the daily question is due.
const LOOK: Duration = Duration::from_secs(600);
const LONGEST: Duration = Duration::from_secs(30);

fn now_ms() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        Agent::config_builder()
            .https_only(true)
            .max_redirects(0)
            .timeout_global(Some(LONGEST))
            .user_agent(concat!("FathomCW/", env!("CARGO_PKG_VERSION")))
            .tls_config(tls)
            .build()
            .into()
    })
}

fn fetch(address: &str) -> Result<String, String> {
    let odd = |e: ureq::Error| format!("GitHub could not be asked: {e}");
    let mut answer = agent().get(address).call().map_err(odd)?;
    let body = answer.body_mut().with_config();
    body.limit(MAX_ANSWER as u64).read_to_string().map_err(odd)
}

/// The same, while the app may use the internet.
fn gated(net: &Net) -> impl Fn(&str) -> Result<String, String> + '_ {
    |address| net.when_on(|| fetch(address))
}

/// Reads the operator's choices and asks once a day while they say so.
pub fn start(
    app: tauri::AppHandle,
    net: Arc<Net>,
    file: Option<std::path::PathBuf>,
) -> Arc<Updates> {
    let updates = Arc::new(Updates::open(APP, file));
    let shared = Arc::clone(&updates);
    std::thread::spawn(move || loop {
        if !net.is_off() && shared.due(now_ms()) {
            let _ = app.emit("updates", shared.check(now_ms(), &gated(&net)));
        }
        std::thread::sleep(LOOK);
    });
    updates
}

/// What is known now. Nobody is asked.
#[tauri::command]
pub fn updates_look(updates: State<'_, Arc<Updates>>) -> View {
    updates.view()
}

/// Ask GitHub now, because the operator pressed the button.
#[tauri::command(async)]
pub fn updates_check(updates: State<'_, Arc<Updates>>, net: State<'_, Arc<Net>>) -> View {
    updates.check(now_ms(), &gated(&net))
}

#[tauri::command(async)]
pub fn updates_set(
    updates: State<'_, Arc<Updates>>,
    net: State<'_, Arc<Net>>,
    on: bool,
    test: bool,
) -> Result<View, String> {
    updates.set(on, test)?;
    if !net.is_off() && updates.due(now_ms()) {
        return Ok(updates.check(now_ms(), &gated(&net)));
    }
    Ok(updates.view())
}

#[tauri::command(async)]
pub fn updates_skip(updates: State<'_, Arc<Updates>>, version: String) -> Result<View, String> {
    updates.skip(&version)?;
    Ok(updates.view())
}

/// Open the page of a version in the operator's browser.
#[tauri::command(async)]
pub fn updates_open(app: tauri::AppHandle, page: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let page = page_of(&page).ok_or("that is not the page of a version")?;
    app.opener()
        .open_url(page, None::<&str>)
        .map_err(|e| e.to_string())
}

/// `page` when it is one of this app's own versions.
fn page_of(page: &str) -> Option<&str> {
    let tag = page.strip_prefix("https://github.com/fathomradio/fathomcw/releases/tag/")?;
    let plain = |c: char| c.is_ascii_alphanumeric() || "._-+".contains(c);
    (!tag.is_empty() && tag.chars().all(plain)).then_some(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_page_of_a_version_is_opened() {
        let page = "https://github.com/fathomradio/fathomcw/releases/tag/v0.2.0-beta.1";
        assert_eq!(page_of(page), Some(page));
        for other in [
            "https://github.com/fathomradio/fathomcw/releases/tag/",
            "https://github.com/fathomradio/fathomcw/releases/tag/v1/../../x",
            "https://example.com/v0.2.0",
            "file:///etc/hosts",
        ] {
            assert_eq!(page_of(other), None, "{other}");
        }
    }

    #[test]
    fn it_is_off_until_it_is_turned_on() {
        let updates = Updates::open(APP, None);
        assert!(!updates.due(now_ms()) && !updates.view().on);
    }

    #[test]
    #[ignore = "asks GitHub"]
    fn github_answers() {
        let view = Updates::open(APP, None).check(now_ms(), &fetch);
        assert_eq!(view.problem, None);
    }
}
