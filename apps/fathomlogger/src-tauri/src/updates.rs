//! Whether a newer version is out. Off until the operator turns it on, and held
//! back by the offline switch. A version is downloaded and installed only when the
//! operator says so.

use std::future::{poll_fn, Future};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::Poll;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fathom_update::{App, Updates, View, LISTS, MAX_ANSWER};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_updater::{Update, UpdaterExt};
use tauri_plugin_window_state::{AppHandleExt, StateFlags};

const APP: App = App {
    name: "fathomlogger",
    version: env!("CARGO_PKG_VERSION"),
};
/// How often it looks whether the daily question is due.
const LOOK: Duration = Duration::from_secs(600);
/// How long the download may stand still.
const LONGEST: Duration = Duration::from_secs(60);

fn now_ms() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// The gate of the offline switch is in the agent.
fn fetch(address: &str) -> Result<String, String> {
    let agent = crate::services::agent();
    let answer = crate::services::read_up_to(agent.get(address).call(), MAX_ANSWER as u64)
        .map_err(|why| format!("fathomradio.com {why}"))?;
    if answer.status == 404 {
        return Ok(String::new());
    }
    if answer.status != 200 {
        return Err(format!(
            "fathomradio.com answered with code {}",
            answer.status
        ));
    }
    Ok(answer.text)
}

/// Reads the operator's choices and asks once a day while they say so.
pub fn start(app: AppHandle, file: Option<std::path::PathBuf>) -> Arc<Updates> {
    // A practice, which keeps nothing, installs nothing.
    let target = file.as_ref().and_then(|_| target(&app));
    let updates = Arc::new(Updates::open(APP, file).installs(target));
    let shared = Arc::clone(&updates);
    std::thread::spawn(move || loop {
        if !crate::net::is_off() && shared.due(now_ms()) {
            let _ = app.emit("updates", shared.check(now_ms(), &fetch));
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

/// Ask the site now, because the operator pressed the button.
#[tauri::command(async)]
pub fn updates_check(updates: State<'_, Arc<Updates>>) -> View {
    updates.check(now_ms(), &fetch)
}

#[tauri::command(async)]
pub fn updates_set(updates: State<'_, Arc<Updates>>, on: bool, test: bool) -> Result<View, String> {
    updates.set(on, test)?;
    if !crate::net::is_off() && updates.due(now_ms()) {
        return Ok(updates.check(now_ms(), &fetch));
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
pub fn updates_open(app: AppHandle, page: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let page = fathom_update::page(&page).ok_or("that is not the page of a version")?;
    app.opener()
        .open_url(page, None::<&str>)
        .map_err(|e| e.to_string())
}

/// The version that was downloaded and checked, until it is installed.
#[derive(Default)]
pub struct Downloaded(Mutex<Option<(Update, Vec<u8>)>>);

impl Downloaded {
    fn held(&self) -> MutexGuard<'_, Option<(Update, Vec<u8>)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What this copy installs, by the kind of package it came in. Nothing without
/// a public key, and nothing in a build that no package manager would know.
fn target(app: &AppHandle) -> Option<String> {
    use tauri::utils::{config::BundleType, platform::bundle_type};
    let key = app.config().plugins.0.get("updater")?.get("pubkey")?;
    if key.as_str()?.is_empty() {
        return None;
    }
    let package = match bundle_type()? {
        BundleType::Deb => "deb",
        BundleType::Rpm => "rpm",
        // One that was unpacked has no file to replace.
        BundleType::AppImage if std::env::var_os("APPIMAGE").is_some() => "appimage",
        BundleType::Nsis => "nsis",
        BundleType::Msi => "msi",
        BundleType::App => "app",
        _ => return None,
    };
    Some(fathom_update::target(package))
}

/// Downloads what `signed` names and checks its signature, its version and that
/// it is this app. Gives up when the app is kept off the internet meanwhile.
async fn download(
    app: &AppHandle,
    updates: &Updates,
    signed: serde_json::Value,
    left: &Arc<AtomicBool>,
) -> Result<(Update, Vec<u8>), String> {
    let odd = |e: tauri_plugin_updater::Error| format!("The download was not kept: {e}");
    let list = LISTS.parse().map_err(|_| "The address is wrong.")?;
    let (leaving, left) = (app.clone(), Arc::clone(left));
    let update = app
        .updater_builder()
        .target(target(app).ok_or("This copy cannot install it by itself.")?)
        .configure_client(|client| {
            client
                .https_only(true)
                .connect_timeout(LONGEST)
                .read_timeout(LONGEST)
                .user_agent(concat!("FathomLogger/", env!("CARGO_PKG_VERSION")))
        })
        // Windows ends the app here, without its usual way out.
        .on_before_exit(move || {
            left.store(true, Ordering::SeqCst);
            let _ = leaving.save_window_state(StateFlags::all());
            crate::leave(&leaving);
            leaving.cleanup_before_exit();
        })
        .endpoints(vec![list])
        .and_then(tauri_plugin_updater::UpdaterBuilder::build)
        // The list was read already. This asks nobody.
        .and_then(|updater| updater.restore_update(signed))
        .map_err(odd)?
        .ok_or("There is no newer version of that number.")?;
    let mut bytes = 0;
    let count = |more: usize, all| {
        bytes += more as u64;
        updates.came(bytes, all);
    };
    let from = update.clone();
    let mut coming = pin!(from.download(count, || {}));
    let bytes = poll_fn(|cx| match crate::net::allowed() {
        Ok(()) => coming.as_mut().poll(cx).map_err(odd),
        Err(why) => Poll::Ready(Err(why)),
    })
    .await?;
    if !fathom_update::signed_for(&update.signature, &app.package_info().name) {
        return Err("The download was not kept: it is another app.".into());
    }
    Ok((update, bytes))
}

/// Download a version and check it, because the operator pressed the button.
#[tauri::command]
pub async fn updates_get(
    app: AppHandle,
    updates: State<'_, Arc<Updates>>,
    downloaded: State<'_, Downloaded>,
    left: State<'_, Left>,
    version: String,
) -> Result<View, String> {
    crate::net::allowed()?;
    let signed = updates.signed(&version)?;
    updates.begin(&version)?;
    let got = download(&app, &updates, signed, &left.0).await;
    match &got {
        Ok(_) => log::info!("version {version} was downloaded"),
        Err(why) => log::warn!("version {version}: {why}"),
    }
    *downloaded.held() = None;
    let done = got.map(|got| *downloaded.held() = Some(got));
    updates.ended(done.is_ok());
    done.map(|()| updates.view())
}

/// The way out was taken, so the app cannot go on.
#[derive(Default)]
pub struct Left(Arc<AtomicBool>);

/// Install the downloaded version and start the app again. Refused while the
/// app sends.
#[tauri::command(async)]
pub fn updates_install(
    app: AppHandle,
    updates: State<'_, Arc<Updates>>,
    downloaded: State<'_, Downloaded>,
    left: State<'_, Left>,
    version: String,
) -> Result<(), String> {
    crate::may_leave(&app)?;
    // Held, so that a second press waits and then finds nothing.
    let mut held = downloaded.held();
    let (update, bytes) = held
        .as_ref()
        .filter(|(update, _)| update.version == version)
        .ok_or("Download it first.")?;
    log::info!("installing version {version}");
    // On Windows this does not come back.
    if let Err(e) = update.install(bytes) {
        log::error!("version {version} was not installed: {e}");
        if left.0.load(Ordering::SeqCst) {
            app.restart();
        }
        return Err(format!("It was not installed: {e}"));
    }
    *held = None;
    drop(held);
    updates.ended(false);
    // Sending may have begun while the system asked for the password.
    crate::may_leave(&app).map_err(|_| {
        format!("Version {version} is installed. It opens the next time you start the app.")
    })?;
    app.restart()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only the public half may be in the app. It is empty until there is one.
    #[test]
    fn the_key_in_the_app_is_a_public_one() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let updater = &conf["plugins"]["updater"];
        assert_eq!(updater["requireSignedVersion"], true);
        let key = updater["pubkey"].as_str().unwrap();
        // "untrusted comment: minisign public key", in base64.
        let public = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk";
        assert!(key.is_empty() || key.starts_with(public));
    }

    #[test]
    fn it_is_off_until_it_is_turned_on() {
        let updates = Updates::open(APP, None);
        assert!(!updates.due(now_ms()) && !updates.view().on);
    }

    #[test]
    #[ignore = "asks the site"]
    fn the_site_answers() {
        let view = Updates::open(APP, None).check(now_ms(), &fetch);
        // Until the first version is out, it says so.
        let quiet = |why: &str| why.contains("published yet");
        assert!(view.problem.as_deref().is_none_or(quiet), "{view:?}");
    }
}
