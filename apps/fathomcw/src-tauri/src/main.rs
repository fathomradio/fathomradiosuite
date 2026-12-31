//! Desktop window around the shared UI, plus CAT the page can call.
//!
//! `FATHOM_CAT` overrides the link saved from the Radio panel
//! (`~/.config/fathom/cat.toml`). The link is the same string the listener
//! accepts (`rigctld:host:port`, `kenwood:host:port`, `kenwood:/dev/ttyUSB0,9600`,
//! `hamlib:MODEL@port`, or `flrig:127.0.0.1:12345`). Hamlib model 2036 is the
//! Flex 6xxx definition. flrig is its XML-RPC server, port 12345 by default.
//! With no link, the page copies the frequency instead.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod applog;
mod contact_log;
mod managed_rig;
mod native_audio;
mod native_decode;
mod net;
mod recordings;
mod sending;
mod spots;
mod theme;
mod updates;
mod window;

use std::path::PathBuf;
use std::sync::Arc;

use fathom_client::{ChosenRadio, SuitePeer};
use fathom_core::round_spot_khz;
use fathomcw_rig::{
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
    /// A station on the air, put on the sidetone.
    #[serde(default)]
    rf_hz: Option<f64>,
    /// A dial to set as is (a band button). Wins over `rf_hz`.
    #[serde(default)]
    dial_hz: Option<f64>,
    pitch_hz: f64,
    sideband: String,
    dial_reference: String,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct QsyResponse {
    ok: bool,
    frequency_hz: f64,
    rf_hz: Option<f64>,
    spot_khz: Option<f64>,
    /// The radio's mode after the move.
    mode: Option<String>,
}

#[tauri::command]
async fn tune_qsy(state: State<'_, ShellRadio>, body: QsyRequest) -> Result<QsyResponse, String> {
    let choice = spots::TuneChoice {
        pitch_hz: body.pitch_hz,
        sideband: body.sideband.clone(),
        dial_reference: body.dial_reference.clone(),
    };
    choice.resolve(None)?;
    let watch = state.watch.clone();
    // The mode is read fresh before the move (a click right after PKTLSB ->
    // CW used the LSB offset) and again after it, for a radio whose band
    // memory changes the mode. The window thread must not wait on CAT.
    let target = match (body.dial_hz, body.rf_hz) {
        (Some(hz), _) if hz.is_finite() && hz > 0.0 => spots::QsyTarget::Dial(hz),
        (None, Some(hz)) if hz.is_finite() && hz > 0.0 => spots::QsyTarget::Station(hz),
        _ => return Err("No frequency to tune to".into()),
    };
    let done = tauri::async_runtime::spawn_blocking(move || {
        spots::qsy_to(&watch, &choice, target, spots::BAND_MEMORY_SETTLE)
    })
    .await
    .map_err(|err| err.to_string())?;
    let khz = target.hz() / 1000.0;
    match &done {
        Ok(done) => log::info!(
            "QSY to {khz:.1} kHz ({}): dial {:.0} Hz, mode {}",
            target.kind(),
            done.dial_hz,
            done.mode.as_deref().unwrap_or("unknown")
        ),
        Err(err) => log::warn!("QSY to {khz:.1} kHz failed: {err}"),
    }
    let done = done?;
    let rf_hz = match target {
        spots::QsyTarget::Station(hz) => Some(hz),
        spots::QsyTarget::Dial(_) => None,
    };
    Ok(QsyResponse {
        ok: true,
        frequency_hz: done.dial_hz,
        rf_hz,
        spot_khz: rf_hz.map(round_spot_khz),
        mode: done.mode,
    })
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
            cw_pitch_hz: None,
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
    // Another radio, or none: a rigctld FathomCW started is no longer needed.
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

fn status_from(snap: &fathomcw_rig::CatSnapshot, overridden: bool) -> CatStatus {
    let band = snap
        .frequency_hz
        .map(|hz| band_name(hz / 1000.0).to_string());
    CatStatus {
        state: snap.state.clone(),
        link: snap.link.clone(),
        frequency_hz: snap.frequency_hz,
        mode: snap.mode.clone(),
        cw_pitch_hz: snap.cw_pitch_hz,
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
    /// The radio's CW pitch in hertz, when the link can read it.
    cw_pitch_hz: Option<f64>,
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
            cw_pitch_hz: None,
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
fn spot_set_port(
    desk: State<'_, SpotDesk>,
    address: String,
    password: Option<String>,
) -> Result<SpotStatus, String> {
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
    let map = spots::DialMap {
        transverter_khz: tune.transverter_khz,
        ppm: tune.ppm,
    };
    desk.set_tune(
        spots::TuneChoice {
            pitch_hz: tune.pitch_hz,
            sideband: tune.sideband,
            dial_reference: tune.dial_reference,
        },
        map,
    )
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
fn psk_configure(
    desk: State<'_, SpotDesk>,
    net: State<'_, Arc<net::Net>>,
    request: PskRequest,
) -> Result<fathomcw_pskreporter::PskStatus, String> {
    let call = desk.status().call;
    // The page keeps the choice, and asks again when the app may go online.
    let enabled = request.enabled && !net.is_off();
    let status = desk
        .psk
        .configure(enabled, &call, &request.grid, &request.antenna)?;
    if enabled && net.is_off() {
        // The switch moved meanwhile.
        return desk.psk.configure(false, &call, "", "");
    }
    Ok(status)
}

#[tauri::command]
fn psk_status(desk: State<'_, SpotDesk>) -> fathomcw_pskreporter::PskStatus {
    desk.psk.status()
}

/// The logger's contest, and whether spots and copied text have to be hidden.
#[tauri::command]
fn contest_view(desk: State<'_, SpotDesk>) -> fathomcw_station::ContestView {
    desk.station.contest()
}

/// The stations the logger lists, to mark on the waterfall.
#[tauri::command]
fn band_markers(desk: State<'_, SpotDesk>) -> Vec<fathomcw_station::BandMarker> {
    desk.station.markers()
}

/// Tell the other apps which station the operator picked.
#[tauri::command]
fn station_picked(desk: State<'_, SpotDesk>, call: String, freq_hz: Option<u64>) {
    desk.station.say_picked(&call, freq_hz);
}

/// Add a line to the station's list of what happened.
#[tauri::command]
fn tell_station(
    desk: State<'_, SpotDesk>,
    kind: String,
    state: String,
    text: String,
    call: Option<String>,
    freq_hz: Option<u64>,
) {
    let call = call.unwrap_or_default();
    desk.station
        .say_activity(&kind, &state, &text, &call, freq_hz);
}

/// The station picked last in another app.
#[tauri::command]
fn station_picked_elsewhere(desk: State<'_, SpotDesk>) -> Option<fathomcw_station::Picked> {
    desk.station.picked_elsewhere()
}

/// Show spots again after the logger went away in an unassisted entry.
#[tauri::command]
fn contest_show_again(desk: State<'_, SpotDesk>) -> Result<(), String> {
    desk.station.show_again()
}

/// The page hands over every spot it has; only new confirmed stations go out.
#[tauri::command]
fn publish_spots(desk: State<'_, SpotDesk>, spots: Vec<fathom_core::Spot>) -> usize {
    desk.publish(&spots)
}

/// Ask FathomLogger to open a station the operator picked. Logs nothing.
#[tauri::command]
async fn send_pick(
    radio: tauri::State<'_, Arc<ChosenRadio>>,
    pick: fathomcw_station::Pick,
) -> Result<(), String> {
    let radio = Arc::clone(&radio);
    tauri::async_runtime::spawn_blocking(move || fathomcw_station::send_pick(radio, &pick))
        .await
        .map_err(|err| err.to_string())?
}

/// The page's live decode counters, for `SKIMMER/SETT` and diagnostics.
#[tauri::command]
fn report_decode_stats(desk: State<'_, SpotDesk>, stats: spots::DecodeStats) {
    desk.set_decode_stats(stats);
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Diagnostics {
    version: &'static str,
    os: &'static str,
    log_file: Option<String>,
    log: Vec<String>,
    cat: CatStatus,
    rigctld: fathomcw_rig::RigctldStatus,
    spots: spots::SpotCounters,
    clients: usize,
}

/// Everything Settings → Diagnostics shows and copies.
#[tauri::command]
fn diagnostics(
    state: State<'_, ShellRadio>,
    desk: State<'_, SpotDesk>,
    rig: State<'_, managed_rig::ManagedRig>,
) -> Diagnostics {
    let overridden = std::env::var("FATHOM_CAT").is_ok_and(|text| !text.trim().is_empty());
    Diagnostics {
        version: env!("CARGO_PKG_VERSION"),
        os: std::env::consts::OS,
        log_file: applog::file_path().map(|path| path.display().to_string()),
        log: applog::recent(),
        cat: status_from(&state.watch.snapshot(), overridden),
        rigctld: rig.status(),
        spots: desk.counters(),
        clients: desk.status().clients,
    }
}

/// The parts of a CAT snapshot whose change is worth a log line.
type CatLogKey = (String, Option<String>, Option<String>, Option<f64>);

/// Writes CAT connects, drops and mode changes to the log.
fn log_cat_changes(watch: CatWatch) {
    let _ = std::thread::Builder::new()
        .name("fathom-cat-log".into())
        .spawn(move || {
            let mut last: Option<CatLogKey> = None;
            loop {
                let snap = watch.snapshot();
                let now = (
                    snap.state.clone(),
                    snap.mode.clone(),
                    snap.error.clone(),
                    snap.cw_pitch_hz,
                );
                if last.as_ref() != Some(&now) {
                    match snap.state.as_str() {
                        "connected" => log::info!(
                            "CAT connected ({}): {} Hz, mode {}, CW pitch {}",
                            snap.detail.as_deref().unwrap_or("radio"),
                            snap.frequency_hz
                                .map_or("?".into(), |hz| format!("{hz:.0}")),
                            snap.mode.as_deref().unwrap_or("?"),
                            snap.cw_pitch_hz
                                .map_or("not read".into(), |hz| format!("{hz:.0} Hz"))
                        ),
                        "off" => log::info!("CAT off"),
                        other => log::warn!(
                            "CAT {other}: {}",
                            snap.error.as_deref().unwrap_or("no answer yet")
                        ),
                    }
                    last = Some(now);
                }
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        });
}

/// The operator clicked a call: loggers on the spot port get the skimmer
/// "Clicked on" line. Returns how many loggers were connected.
#[tauri::command]
fn spot_click(desk: State<'_, SpotDesk>, call: String, khz: f64) -> usize {
    desk.announce_click(&call, khz)
}

/// Listen for a logger's UDP contact broadcasts on `address`, or stop with none.
#[tauri::command]
fn log_listen(
    log: State<'_, contact_log::ContactLog>,
    address: Option<String>,
) -> contact_log::LogStatus {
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

/// Decode the running capture on native threads. The page's own decoder has one.
#[tauri::command]
async fn native_decode_start(
    app: tauri::AppHandle,
    token: u64,
    settings: native_decode::DecodeStart,
    on_update: tauri::ipc::Channel<native_decode::DecodeUpdate>,
) -> Result<(), String> {
    use tauri::Manager;
    // A capture that is opening holds the lock, so not on the window thread.
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<native_audio::NativeCapture>()
            .decode(token, settings, on_update)
    })
    .await
    .map_err(|err| err.to_string())?
}

/// Change a decoder setting. On the window thread, so that changes stay in
/// order. It only leaves a note for the decoder.
#[tauri::command]
fn native_decode_change(
    capture: State<'_, native_audio::NativeCapture>,
    token: u64,
    change: native_decode::DecodeChange,
) {
    capture.change_decode(token, change);
}

#[tauri::command]
async fn system_theme() -> theme::SystemTheme {
    tauri::async_runtime::spawn_blocking(theme::detect)
        .await
        .unwrap_or_default()
}

/// The settings of this instance.
fn config_dir() -> PathBuf {
    window::instance().folder(&shared_config_dir())
}

/// The folders the operator can open.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
enum Kept {
    Settings,
    Log,
}

/// Show one of this window's own folders in the system's file manager.
#[tauri::command(async)]
fn open_folder(app: tauri::AppHandle, kept: Kept) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let folder = match kept {
        Kept::Settings => config_dir(),
        Kept::Log => applog::file_path()
            .and_then(|file| file.parent().map(PathBuf::from))
            .ok_or("this window writes no log")?,
    };
    // The settings folder is made with the first setting.
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    app.opener()
        .open_path(folder.display().to_string(), None::<&str>)
        .map_err(|e| e.to_string())
}

/// The settings of the usual instance. The others are in folders below it.
fn shared_config_dir() -> PathBuf {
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

/// The window's application name on Linux. Wayland desktops look up the
/// installed `FathomCW.desktop` (and its icon) by this name, and X11 desktops
/// match it against `StartupWMClass` in that file.
#[cfg(target_os = "linux")]
const LINUX_APP_NAME: &str = "FathomCW";

fn main() {
    // Before GTK starts, which would otherwise name the window after the
    // executable (fathom-desktop) and leave it without an icon on Wayland.
    #[cfg(target_os = "linux")]
    glib::set_prgname(Some(LINUX_APP_NAME));
    window::choose_instance();
    let only = window::claim(&config_dir());
    applog::init(window::instance().folder(&applog::log_dir()));
    log::info!(
        "FathomCW {} starting on {} ({})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let saved = read_cat_setting(&cat_file());
    let link = choose_cat_link(
        std::env::var("FATHOM_CAT").ok().as_deref(),
        saved.as_deref(),
    );
    let watch = CatWatch::start(link);
    log_cat_changes(watch.clone());
    let radio = Arc::new(ChosenRadio::open(
        Some(config_dir().join("radio.json")),
        SuitePeer::FathomCw,
    ));
    let desk = SpotDesk::start(
        config_dir().join("spots.toml"),
        watch.clone(),
        Arc::clone(&radio),
    );
    let net = Arc::new(net::Net::open(&config_dir()));
    let managed = managed_rig::ManagedRig::new(config_dir().join("rigctld.json"));
    managed.resume_saved();
    let sending = fathomcw_keyer::Sending::default();
    let reloaded = sending.clone();
    let app = tauri::Builder::default()
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_filename(window::state_file())
                // A panel's window has its place from the page.
                .with_filter(|label| label == "main")
                .build(),
        )
        .manage(window::Taken::default())
        // Used only from the shell (the rigctld program picker); the page has
        // no dialog permission.
        .plugin(tauri_plugin_dialog::init())
        // The same: it opens only the page of a version.
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Downloaded::default())
        .manage(updates::Left::default())
        .manage(ShellRadio { watch })
        .manage(managed.clone())
        .manage(desk)
        .manage(Arc::clone(&net))
        .manage(contact_log::ContactLog::default())
        .manage(native_audio::NativeCapture::default())
        .manage(sending.clone())
        .manage(radio)
        // A page that reloads has lost its Stop button. A panel's window is
        // drawn by the page, so its load is no reload.
        .on_page_load(move |view, payload| {
            if view.label() == "main" && payload.event() == tauri::webview::PageLoadEvent::Started {
                reloaded.close();
            }
        })
        .setup(move |app| {
            use tauri::Manager;
            window::open(app, config_dir(), only)?;
            app.manage(updates::start(
                app.handle().clone(),
                Arc::clone(&net),
                Some(config_dir().join("updates.json")),
            ));
            #[cfg(target_os = "linux")]
            {
                if let Some(window) = app.get_webview_window("main") {
                    window.with_webview(|webview| allow_linux_microphone(&webview.inner()))?;
                }
            }
            Ok(())
        })
        .manage(recordings::Keeping::default())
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
            contest_view,
            band_markers,
            station_picked,
            tell_station,
            station_picked_elsewhere,
            recordings::recording_start,
            recordings::recording_add,
            recordings::recording_end,
            recordings::recordings,
            recordings::recording_forget,
            recordings::recording_read,
            contest_show_again,
            send_pick,
            sending::radios_look,
            sending::radios_choose,
            sending::station_identity,
            spot_click,
            report_decode_stats,
            diagnostics,
            log_listen,
            log_poll,
            native_inputs,
            native_capture_start,
            native_capture_stop,
            native_decode_start,
            native_decode_change,
            system_theme,
            managed_rig::rig_models,
            managed_rig::rigctld_find,
            managed_rig::rigctld_choose_program,
            managed_rig::rigctld_status,
            managed_rig::rigctld_apply,
            managed_rig::rigctld_stop,
            sending::send_outputs,
            sending::send_key_ports,
            sending::send_open,
            sending::send_close,
            sending::send_arm,
            sending::send_text,
            sending::send_stop,
            sending::send_speed,
            sending::send_status,
            open_folder,
            net::net_offline,
            net::net_set_offline,
            updates::updates_look,
            updates::updates_check,
            updates::updates_set,
            updates::updates_skip,
            updates::updates_get,
            updates::updates_install,
            updates::updates_open,
            window::window_picture,
            window::window_picture_save
        ])
        .build(tauri::generate_context!())
        .expect("error while building FathomCW");
    app.run(|app, event| {
        if let tauri::RunEvent::Exit = event {
            log::info!("FathomCW closing");
            leave(app);
        }
    });
}

/// Lets go of the radio before the process ends. A rigctld FathomCW started
/// goes when FathomCW does; one it found running stays.
fn leave(app: &tauri::AppHandle) {
    use tauri::Manager;
    app.state::<fathomcw_keyer::Sending>().close();
    app.state::<managed_rig::ManagedRig>().stop();
}

/// Whether an update may close the app now.
fn may_leave(app: &tauri::AppHandle) -> Result<(), String> {
    use tauri::Manager;
    let status = app.state::<fathomcw_keyer::Sending>().status();
    if status.armed || status.sending.is_some() {
        return Err("Sending is on. Turn it off first.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A command that no permission names is refused in the app, and nowhere
    /// else.
    #[test]
    fn the_window_may_use_every_command() {
        let source = include_str!("main.rs");
        let list = source.split("generate_handler![").nth(1).unwrap();
        let list = list.split(']').next().unwrap();
        let allowed = include_str!("../permissions/fathom.toml");
        for command in list.split(',').map(str::trim).filter(|c| !c.is_empty()) {
            let name = command.rsplit("::").next().unwrap();
            assert!(allowed.contains(&format!("\"{name}\"")), "{name}");
        }
        let window = include_str!("../capabilities/default.json");
        for line in allowed.lines() {
            if let Some(id) = line.strip_prefix("identifier = ") {
                assert!(window.contains(id), "{id}");
            }
        }
    }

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
        use fathom_core::{Sideband, Tune};
        let side = |mode: Option<&str>| {
            Tune::for_radio(600.0, "auto", "auto", mode)
                .unwrap()
                .sideband
        };
        assert_eq!(side(Some("CW")), Sideband::Cw);
        assert_eq!(side(Some("CWR")), Sideband::CwR);
        assert_eq!(side(Some("USB")), Sideband::Usb);
        assert_eq!(side(Some("PKTUSB")), Sideband::Usb);
        assert_eq!(side(Some("PKTLSB")), Sideband::Lsb);
        assert_eq!(side(Some("FM")), Sideband::Usb);
        assert_eq!(side(Some("RTTY")), Sideband::Lsb);
        assert_eq!(side(Some("SOMETHING-NEW")), Sideband::Usb);
        assert_eq!(side(None), Sideband::Cw);
        // A USB-D dial at 7025.4 kHz hears a 600 Hz tone from 7026.0 kHz, and
        // a click on that station puts the dial back there.
        let tune = Tune::for_radio(600.0, "auto", "auto", Some("PKTUSB")).unwrap();
        assert!((tune.qsy_hz(7_026_000.0) - 7_025_400.0).abs() < 1e-6);
        let tune = Tune::for_radio(600.0, "auto", "auto", Some("PKTLSB")).unwrap();
        assert!((tune.qsy_hz(7_026_000.0) - 7_026_600.0).abs() < 1e-6);
    }
}
