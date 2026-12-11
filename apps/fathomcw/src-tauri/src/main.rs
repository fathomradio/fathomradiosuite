//! Desktop window around the shared UI, plus CAT the page can call.
//!
//! `FATHOM_CAT` overrides the link saved from the Radio panel
//! (`~/.config/fathom/cat.toml`). The link is the same string the listener
//! accepts (`rigctld:host:port`, `kenwood:host:port`, `kenwood:/dev/ttyUSB0,9600`,
//! `hamlib:MODEL@port`, or `flrig:127.0.0.1:12345`). Hamlib model 2036 is the
//! Flex 6xxx definition. flrig is its XML-RPC server, port 12345 by default.
//! With no link, the page copies the frequency instead.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod capture_loop;
mod contact_log;
mod managed_rig;
mod native_audio;
mod spots;
mod theme;

use std::path::PathBuf;

use fathom_core::{round_spot_khz, BandSource, Sideband, Tune};
use fathom_rig::{
    cat_presets as preset_list, choose_cat_link, read_cat_setting, serial_ports, write_cat_setting,
    CatWatch, Radio, RadioLink,
};
use serde::Deserialize;
use spots::{SpotDesk, SpotStatus};
use tauri::State;

struct ShellRadio {
    /// Owns the radio on a background thread. Commands only read this snapshot.
    watch: CatWatch,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QsyRequest {
    rf_hz: f64,
    pitch_hz: f64,
    sideband: String,
    dial_reference: String,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct QsyResponse {
    ok: bool,
    frequency_hz: f64,
    rf_hz: f64,
    spot_khz: f64,
}

#[tauri::command]
async fn tune_qsy(state: State<'_, ShellRadio>, body: QsyRequest) -> Result<QsyResponse, String> {
    // "Auto" follows the radio's mode, so USB, LSB and their data modes get
    // the pitch offset a CW dial does not.
    let sideband = if body.sideband.trim().eq_ignore_ascii_case("auto") {
        // Read the mode now: the poll can be a second old, and a click right
        // after PKTLSB -> CW used the LSB offset.
        let watch = state.watch.clone();
        let fresh = tauri::async_runtime::spawn_blocking(move || watch.mode_now())
            .await
            .ok()
            .flatten();
        auto_sideband(fresh.or_else(|| state.watch.snapshot().mode).as_deref())
    } else {
        body.sideband.clone()
    };
    let mut tune = Tune::from_labels(body.pitch_hz, &sideband, &body.dial_reference, false)?;
    // A CAT radio is a dial, even when the spot was measured on an IQ file.
    tune.source = BandSource::Audio;
    let dial = tune.qsy_hz(body.rf_hz);
    let watch = state.watch.clone();
    // The window thread must not wait on a SYN retry. The CAT thread does.
    tauri::async_runtime::spawn_blocking(move || watch.qsy(dial))
        .await
        .map_err(|err| err.to_string())??;
    Ok(QsyResponse {
        ok: true,
        frequency_hz: dial,
        rf_hz: body.rf_hz,
        spot_khz: round_spot_khz(body.rf_hz),
    })
}

/// The sideband label "Auto" stands for with the radio in `mode`.
fn auto_sideband(mode: Option<&str>) -> String {
    match Sideband::auto_for_rig(mode) {
        Sideband::Cw => "cw",
        Sideband::CwR => "cw-r",
        Sideband::Usb => "usb",
        Sideband::Lsb => "lsb",
    }
    .to_string()
}

#[tauri::command]
fn cat_presets() -> Vec<PresetRow> {
    preset_list()
        .iter()
        .map(|preset| PresetRow {
            name: preset.name,
            detail: preset.detail,
            example: preset.example,
            kind: preset.kind,
        })
        .collect()
}

#[tauri::command]
async fn cat_ports() -> Vec<String> {
    tauri::async_runtime::spawn_blocking(serial_ports)
        .await
        .unwrap_or_default()
}

#[tauri::command]
fn cat_status(state: State<'_, ShellRadio>) -> CatStatus {
    let env = std::env::var("FATHOM_CAT").ok();
    let saved = read_cat_setting(&cat_file());
    let overridden = env
        .as_deref()
        .map(str::trim)
        .is_some_and(|text| !text.is_empty());
    let link = choose_cat_link(env.as_deref(), saved.as_deref());
    state.watch.set_link(link);
    status_from(&state.watch.snapshot(), overridden)
}

#[tauri::command]
async fn cat_test(cat: String) -> CatStatus {
    let cat = cat.trim().to_string();
    if cat.is_empty() {
        return CatStatus::failed("Choose a radio first");
    }
    let parsed = match RadioLink::parse(&cat) {
        Ok(link) => link,
        Err(err) => return CatStatus::failed(err),
    };
    let probed = tauri::async_runtime::spawn_blocking(move || probe(parsed)).await;
    match probed {
        Ok(Ok((hz, mode))) => CatStatus {
            state: "connected".into(),
            frequency_hz: Some(hz),
            mode_note: fathom_core::rig_mode_note(Some(&mode)),
            mode: Some(mode),
            band: Some(band_name(hz / 1000.0).into()),
            error: None,
            link: Some(cat),
            overridden: false,
            ok: true,
            reason: None,
        },
        Ok(Err(err)) => CatStatus::failed(err),
        Err(err) => CatStatus::failed(err.to_string()),
    }
}

#[tauri::command]
async fn cat_apply(
    state: State<'_, ShellRadio>,
    rig: State<'_, managed_rig::ManagedRig>,
    cat: String,
) -> Result<CatStatus, String> {
    let cat = cat.trim().to_string();
    // Another radio, or none: a rigctld Fathom started is no longer needed.
    let manager = rig.inner().clone();
    let link = cat.clone();
    tauri::async_runtime::spawn_blocking(move || manager.release_unless(&link))
        .await
        .map_err(|err| err.to_string())?;
    let saved = if cat.is_empty() {
        None
    } else {
        Some(cat.clone())
    };
    write_cat_setting(&cat_file(), saved.as_deref())?;
    let env = std::env::var("FATHOM_CAT").ok();
    let overridden = env
        .as_deref()
        .map(str::trim)
        .is_some_and(|text| !text.is_empty());
    let link = choose_cat_link(env.as_deref(), saved.as_deref());
    state.watch.set_link(link);
    state.watch.reconnect();
    let mut status = status_from(&state.watch.snapshot(), overridden);
    status.ok = true;
    Ok(status)
}

fn probe(link: RadioLink) -> Result<(f64, String), String> {
    let mut radio = Radio::open(link)?;
    let hz = radio.frequency_hz()?;
    let mode = radio.mode()?;
    Ok((hz, mode))
}

fn status_from(snap: &fathom_rig::CatSnapshot, overridden: bool) -> CatStatus {
    let band = snap
        .frequency_hz
        .map(|hz| band_name(hz / 1000.0).to_string());
    CatStatus {
        state: snap.state.clone(),
        link: snap.link.clone(),
        frequency_hz: snap.frequency_hz,
        mode: snap.mode.clone(),
        mode_note: fathom_core::rig_mode_note(snap.mode.as_deref()),
        band,
        error: snap.error.clone(),
        overridden,
        ok: snap.state != "reconnecting",
        reason: None,
    }
}

#[derive(serde::Serialize)]
struct PresetRow {
    name: &'static str,
    detail: &'static str,
    example: &'static str,
    kind: &'static str,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct CatStatus {
    state: String,
    link: Option<String>,
    frequency_hz: Option<f64>,
    mode: Option<String>,
    /// Set when the radio's mode has no sideband rule and spots assume USB.
    mode_note: Option<String>,
    band: Option<String>,
    error: Option<String>,
    overridden: bool,
    ok: bool,
    reason: Option<String>,
}

impl CatStatus {
    fn failed(reason: impl Into<String>) -> Self {
        let reason = reason.into();
        Self {
            state: "reconnecting".into(),
            link: None,
            frequency_hz: None,
            mode: None,
            mode_note: None,
            band: None,
            error: Some(reason.clone()),
            overridden: false,
            ok: false,
            reason: Some(reason),
        }
    }
}

#[tauri::command]
fn spot_logger(desk: State<'_, SpotDesk>) -> spots::LoggerState {
    desk.logger()
}

#[tauri::command]
fn spot_status(desk: State<'_, SpotDesk>) -> SpotStatus {
    desk.status()
}

#[tauri::command]
fn spot_set_port(desk: State<'_, SpotDesk>, address: String, password: Option<String>) -> Result<SpotStatus, String> {
    desk.set_port(&address, password.as_deref())
}

#[tauri::command]
fn spot_set_call(desk: State<'_, SpotDesk>, call: String) -> Result<SpotStatus, String> {
    desk.set_call(&call)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TuneRequest {
    pitch_hz: f64,
    sideband: String,
    dial_reference: String,
    #[serde(default)]
    transverter_khz: f64,
    #[serde(default)]
    ppm: f64,
}

/// Keeps `SKIMMER/QSY` from the logger on the page's pitch and sideband, and
/// on its transverter offset and calibration.
#[tauri::command]
fn spot_set_tune(desk: State<'_, SpotDesk>, tune: TuneRequest) -> Result<(), String> {
    let map = spots::DialMap { transverter_khz: tune.transverter_khz, ppm: tune.ppm };
    let tune = Tune::from_labels(tune.pitch_hz, &tune.sideband, &tune.dial_reference, false)?;
    desk.set_tune(tune, map);
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PskRequest {
    enabled: bool,
    #[serde(default)]
    grid: String,
    #[serde(default)]
    antenna: String,
}

/// PSK Reporter on or off. It reports as the spot port's callsign.
#[tauri::command]
fn psk_configure(desk: State<'_, SpotDesk>, request: PskRequest) -> Result<fathom_pskreporter::PskStatus, String> {
    let call = desk.status().call;
    desk.psk.configure(request.enabled, &call, &request.grid, &request.antenna)
}

#[tauri::command]
fn psk_status(desk: State<'_, SpotDesk>) -> fathom_pskreporter::PskStatus {
    desk.psk.status()
}

/// The page hands over every spot it has; only new confirmed stations go out.
#[tauri::command]
fn publish_spots(desk: State<'_, SpotDesk>, spots: Vec<fathom_core::Spot>) -> usize {
    desk.publish(&spots)
}

/// The operator clicked a call: loggers on the spot port get the skimmer
/// "Clicked on" line. Returns how many loggers were connected.
#[tauri::command]
fn spot_click(desk: State<'_, SpotDesk>, call: String, khz: f64) -> usize {
    desk.announce_click(&call, khz)
}

/// Listen for a logger's UDP contact broadcasts on `address`, or stop with none.
#[tauri::command]
fn log_listen(log: State<'_, contact_log::ContactLog>, address: Option<String>) -> contact_log::LogStatus {
    log.listen(address.as_deref())
}

/// Contacts the logger logged (or deleted) since `since`.
#[tauri::command]
fn log_poll(log: State<'_, contact_log::ContactLog>, since: u64) -> contact_log::LogStatus {
    log.poll(since)
}

/// The desktop's Qt or GTK colours (Linux). Elsewhere the page uses the OS light/dark setting.
/// Sound cards the shell can open itself (Linux). Empty elsewhere.
#[tauri::command]
async fn native_inputs() -> Vec<native_audio::NativeInput> {
    tauri::async_runtime::spawn_blocking(native_audio::list_inputs)
        .await
        .unwrap_or_default()
}

/// Open a card at an exact rate and stream interleaved f32 frames to the page.
#[tauri::command]
async fn native_capture_start(
    app: tauri::AppHandle,
    device: String,
    rate: u32,
    channels: u32,
    on_samples: tauri::ipc::Channel<tauri::ipc::InvokeResponseBody>,
    on_status: tauri::ipc::Channel<native_audio::NativeStatus>,
) -> Result<native_audio::NativeStarted, String> {
    use tauri::Manager;
    // Opening can wait for PipeWire to let go of the card, so not on the window thread.
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<native_audio::NativeCapture>()
            .start(&device, rate, channels, on_samples, on_status)
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
async fn native_capture_stop(app: tauri::AppHandle, token: Option<u64>) {
    use tauri::Manager;
    let _ = tauri::async_runtime::spawn_blocking(move || {
        app.state::<native_audio::NativeCapture>().stop(token);
    })
    .await;
}

#[tauri::command]
async fn system_theme() -> theme::SystemTheme {
    tauri::async_runtime::spawn_blocking(theme::detect)
        .await
        .unwrap_or_default()
}

fn config_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("FATHOM_CONFIG_DIR") {
        return PathBuf::from(dir);
    }
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".config").join("fathom")
}

fn cat_file() -> PathBuf {
    config_dir().join("cat.toml")
}

/// Point the CAT poller at `link` (saved as the radio), unless `FATHOM_CAT` overrides it.
fn use_cat_link(watch: &CatWatch, link: Option<&str>) -> Result<(), String> {
    write_cat_setting(&cat_file(), link)?;
    let env = std::env::var("FATHOM_CAT").ok();
    watch.set_link(choose_cat_link(env.as_deref(), link));
    watch.reconnect();
    Ok(())
}

fn band_name(khz: f64) -> &'static str {
    match khz {
        1_800.0..=2_000.0 => "160",
        3_500.0..=4_000.0 => "80",
        5_330.0..=5_407.0 => "60",
        7_000.0..=7_300.0 => "40",
        10_100.0..=10_150.0 => "30",
        14_000.0..=14_350.0 => "20",
        18_068.0..=18_168.0 => "17",
        21_000.0..=21_450.0 => "15",
        24_890.0..=24_990.0 => "12",
        28_000.0..=29_700.0 => "10",
        50_000.0..=54_000.0 => "6",
        144_000.0..=148_000.0 => "2",
        _ => "CW",
    }
}

/// WebKitGTK ships with getUserMedia off and denies every permission request the
/// app does not answer. Turn media streams on and grant microphone access so the
/// audio input list and capture work in the Linux window, but only to the app's
/// own page: anything else the window may show is refused.
#[cfg(target_os = "linux")]
fn allow_linux_microphone(webview: &webkit2gtk::WebView) {
    use webkit2gtk::glib::prelude::*;
    use webkit2gtk::{PermissionRequestExt, SettingsExt, UserMediaPermissionRequest, WebViewExt};
    if let Some(settings) = WebViewExt::settings(webview) {
        settings.set_enable_media_stream(true);
    }
    webview.connect_permission_request(|view, request| {
        if !request.is::<UserMediaPermissionRequest>() {
            return false;
        }
        let uri = view.uri().map(|uri| uri.to_string()).unwrap_or_default();
        if is_app_origin(&uri) {
            request.allow();
        } else {
            request.deny();
        }
        true
    });
}

/// The app's own page: the bundled files, or the dev server in a debug build.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn is_app_origin(uri: &str) -> bool {
    let origin = match uri.find("://") {
        Some(at) => {
            let rest = &uri[at + 3..];
            let end = rest.find('/').unwrap_or(rest.len());
            &uri[..at + 3 + end]
        }
        None => return false,
    };
    if origin == "tauri://localhost" || origin == "http://tauri.localhost" {
        return true;
    }
    cfg!(debug_assertions) && origin == "http://127.0.0.1:43117"
}

fn main() {
    let saved = read_cat_setting(&cat_file());
    let link = choose_cat_link(
        std::env::var("FATHOM_CAT").ok().as_deref(),
        saved.as_deref(),
    );
    let watch = CatWatch::start(link);
    let desk = SpotDesk::start(config_dir().join("spots.toml"), watch.clone());
    let managed = managed_rig::ManagedRig::new(config_dir().join("rigctld.json"));
    managed.resume_saved();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_window_state::Builder::default().build())
        // Used only from the shell (the rigctld program picker); the page has
        // no dialog permission.
        .plugin(tauri_plugin_dialog::init())
        .manage(ShellRadio { watch })
        .manage(managed.clone())
        .manage(desk)
        .manage(contact_log::ContactLog::default())
        .manage(native_audio::NativeCapture::default())
        .setup(|app| {
            #[cfg(target_os = "linux")]
            {
                use tauri::Manager;
                if let Some(window) = app.get_webview_window("main") {
                    window.with_webview(|webview| allow_linux_microphone(&webview.inner()))?;
                }
            }
            #[cfg(not(target_os = "linux"))]
            let _ = app;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            tune_qsy,
            cat_presets,
            cat_ports,
            cat_status,
            cat_test,
            cat_apply,
            spot_status,
            spot_logger,
            spot_set_port,
            psk_configure,
            psk_status,
            spot_set_call,
            spot_set_tune,
            publish_spots,
            spot_click,
            log_listen,
            log_poll,
            native_inputs,
            native_capture_start,
            native_capture_stop,
            system_theme,
            managed_rig::rig_models,
            managed_rig::rigctld_find,
            managed_rig::rigctld_choose_program,
            managed_rig::rigctld_status,
            managed_rig::rigctld_apply,
            managed_rig::rigctld_stop
        ])
        .build(tauri::generate_context!())
        .expect("error while building Fathom");
    app.run(move |_, event| {
        // A rigctld Fathom started goes when Fathom does; one it found running stays.
        if let tauri::RunEvent::Exit = event {
            managed.stop();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_app_page_gets_the_microphone() {
        assert!(is_app_origin("tauri://localhost/index.html"));
        assert!(is_app_origin("http://tauri.localhost/"));
        assert!(!is_app_origin("https://example.com/"));
        assert!(!is_app_origin("tauri://localhost.example.com/"));
        assert!(!is_app_origin("http://tauri.localhost.example.com/"));
        assert!(!is_app_origin("http://127.0.0.1:7300/"));
        assert!(!is_app_origin(""));
    }

    #[test]
    fn auto_follows_the_radio_mode_including_data_modes() {
        assert_eq!(auto_sideband(Some("CW")), "cw");
        assert_eq!(auto_sideband(Some("CWR")), "cw-r");
        assert_eq!(auto_sideband(Some("USB")), "usb");
        assert_eq!(auto_sideband(Some("PKTUSB")), "usb");
        assert_eq!(auto_sideband(Some("PKTLSB")), "lsb");
        assert_eq!(auto_sideband(Some("FM")), "usb");
        assert_eq!(auto_sideband(Some("RTTY")), "lsb");
        assert_eq!(auto_sideband(Some("SOMETHING-NEW")), "usb");
        assert_eq!(auto_sideband(None), "cw");
        // A USB-D dial at 7025.4 kHz hears a 600 Hz tone from 7026.0 kHz, and
        // a click on that station puts the dial back there.
        let tune = Tune::from_labels(600.0, &auto_sideband(Some("PKTUSB")), "auto", false).unwrap();
        assert!((tune.qsy_hz(7_026_000.0) - 7_025_400.0).abs() < 1e-6);
        let tune = Tune::from_labels(600.0, &auto_sideband(Some("PKTLSB")), "auto", false).unwrap();
        assert!((tune.qsy_hz(7_026_000.0) - 7_026_600.0).abs() < 1e-6);
    }
}
