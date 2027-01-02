//! The FathomDigital window. It passes the page's requests to the crates and
//! their news to the page. No sockets are opened for others to connect to.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod hidden;
mod panels;
mod picture;
mod trail;
mod updates;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fathom_instance::Instance;
use fathomdigital_core::forms::{GeneralMessage, FIELDS};
use fathomdigital_core::macros::Macros;
use fathomdigital_core::store::Store;
use fathomdigital_files::{Ask, Worker};
use fathomdigital_modes::ft::exchange::{Contest, Reply, Station};
use fathomdigital_modes::ft::js8;
use fathomdigital_modes::ft::FtMode;
use fathomdigital_modes::{ft_mode, jt_mode};
use fathomdigital_server::compose::{Order, Sender};
use fathomdigital_server::mail;
use fathomdigital_server::radio::Radio;
use fathomdigital_server::receive::{
    audio_streams, band_streams, AudioStream, Detail, Heard, Listing, Reading, Receiver, Source,
};
use fathomdigital_server::requests::{self, Hear, Ready, Requests};
use fathomdigital_server::scope::Scope;
use fathomdigital_server::share::{OtherDial, Sharer};
use fathomdigital_server::{
    chosen_radio, identity_of, ChosenRadio, LookupAnswer, PowerAnswer, RadioChoices, StationAt,
    StationIdentity, SuitePeer,
};
use fathomdigital_winlink::desk as winlink_desk;
use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager, State};

use hidden::Hidden;
use trail::Part;

#[derive(Default)]
struct Ears(Mutex<Option<Receiver>>);

/// Gives FT8 and FT4 messages to the station, when that is turned on.
#[derive(Default)]
struct Sharing(Mutex<Option<Sharer>>);

/// The radio of the station, when the operator follows it.
#[derive(Default)]
struct Dial(Mutex<Option<Radio>>);

/// Whether the audio is that of the radio's second dial, and that dial.
#[derive(Default)]
struct Second(Mutex<(bool, OtherDial)>);

impl Second {
    fn on(&self) -> bool {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).0
    }

    /// Change what is known, and tell it to who shares.
    fn put(&self, sharing: &Sharing, change: impl FnOnce(&mut (bool, OtherDial))) {
        let mut now = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let old = *now;
        change(&mut now);
        if *now != old {
            let sharer = sharing.0.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(sharer) = &*sharer {
                sharer.second(now.0.then_some(now.1));
            }
        }
    }
}

/// The scope of the band, while it is shown.
#[derive(Default)]
struct Band(Mutex<Option<Scope>>);

/// The transmission under way, if there is one.
#[derive(Default)]
struct Mouth(Mutex<Option<Sender>>);

/// Takes texts that other apps of the station ask for, while the operator
/// turned that on.
#[derive(Default)]
struct Taking(Mutex<Option<Requests>>);

/// The APRS messages, or why they cannot be used.
struct Mail(Mutex<Result<mail::Worker, String>>);

/// The Winlink messages, or why they cannot be used.
struct Winlink(Mutex<Result<winlink_desk::Worker, String>>);

/// The transfers, or why they cannot be used.
struct Transfers(Mutex<Result<Worker, String>>);

#[derive(Serialize)]
struct Input {
    label: String,
    default: bool,
}

#[derive(Serialize)]
struct Devices {
    inputs: Vec<Input>,
    outputs: Vec<Input>,
    streams: Vec<AudioStream>,
}

/// The sound devices of this computer.
#[tauri::command(async)]
fn sound_devices() -> Result<Devices, String> {
    macro_rules! list {
        ($devices:expr) => {
            $devices
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|d| Input {
                    label: d.label,
                    default: d.is_default,
                })
                .collect()
        };
    }
    Ok(Devices {
        inputs: list!(fathomdigital_audio::input_devices()),
        outputs: list!(fathomdigital_audio::output_devices()),
        streams: audio_streams(),
    })
}

/// How the input is taken, apart from what is read in it.
#[derive(serde::Deserialize)]
struct Look {
    gain_db: f32,
    detail: Detail,
}

/// Receive from `source`. The one before is closed first.
#[tauri::command(async)]
fn listen(
    app: tauri::AppHandle,
    ears: State<'_, Ears>,
    sharing: State<'_, Sharing>,
    hidden: State<'_, Hidden>,
    source: Source,
    reading: Reading,
    look: Look,
) -> Result<(), String> {
    let reading = with_own_call(reading);
    let mut ears = ears.0.lock().unwrap_or_else(PoisonError::into_inner);
    *ears = None;
    if let Some(sharer) = &*sharing.0.lock().unwrap_or_else(PoisonError::into_inner) {
        sharer.new_source();
    }
    // Test signals and recordings stay in this window.
    let live = matches!(
        source,
        Source::Device { .. } | Source::Stream { .. } | Source::Named { .. }
    );
    hidden.listening.store(true, Ordering::SeqCst);
    let started = Receiver::start(source, &reading, move |heard| {
        trail::heard(&heard);
        if live {
            let sharing = app.state::<Sharing>();
            let sharer = sharing.0.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(sharer) = &*sharer {
                sharer.hear(&heard);
            }
        }
        // The operator should know when it stopped or waits by itself. A window
        // that is open says so without coming to the front.
        let failed = matches!(&heard, Heard::Ended { why: Some(_) } | Heard::Away { .. });
        let failed = failed && app.state::<Hidden>().now();
        if matches!(&heard, Heard::Ended { .. }) {
            let hidden = app.state::<Hidden>();
            hidden.listening.store(false, Ordering::SeqCst);
        }
        let _ = app.emit("heard", heard);
        if failed {
            show(&app);
        }
    });
    if started.is_err() {
        hidden.listening.store(false, Ordering::SeqCst);
    }
    let receiver =
        started.inspect_err(|why| log::warn!(target: trail::APP, "cannot receive: {why}"))?;
    receiver.gain(look.gain_db);
    receiver.detail(look.detail);
    *ears = Some(receiver);
    Ok(())
}

/// Make what the decoders hear louder or quieter.
#[tauri::command(async)]
fn input_gain(ears: State<'_, Ears>, db: f32) {
    let ears = ears.0.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(ear) = &*ears {
        ear.gain(db);
    }
}

/// What the lines of the waterfall tell apart.
#[tauri::command(async)]
fn waterfall_detail(ears: State<'_, Ears>, detail: Detail) {
    let ears = ears.0.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(ear) = &*ears {
        ear.detail(detail);
    }
}

/// Give the messages of FT8 and FT4 to the station of this computer, or stop.
#[tauri::command(async)]
fn share(
    app: tauri::AppHandle,
    sharing: State<'_, Sharing>,
    chosen: State<'_, Arc<ChosenRadio>>,
    second: State<'_, Second>,
    on: bool,
) {
    let addr = Arc::clone(&chosen);
    let sharer = on.then(|| {
        Sharer::start(addr, move |why| {
            trail::problem(Part::Sharing, why.as_deref());
            let _ = app.emit("sharing", why);
        })
    });
    // Held until the new one is there, so it misses no change.
    let second = second.0.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(sharer) = &sharer {
        sharer.second(second.0.then_some(second.1));
    }
    *sharing.0.lock().unwrap_or_else(PoisonError::into_inner) = sharer;
}

/// The streams that the scope can show.
#[tauri::command(async)]
fn scope_streams() -> Vec<AudioStream> {
    band_streams()
}

/// Show the band of the stream with this name, or nothing.
#[tauri::command(async)]
fn scope(app: tauri::AppHandle, band: State<'_, Band>, name: Option<String>) {
    let mut band = band.0.lock().unwrap_or_else(PoisonError::into_inner);
    // The old one ends first.
    *band = None;
    *band = name.map(|name| {
        Scope::start(name, move |seen| {
            let _ = app.emit("scope", seen);
        })
    });
}

/// Follow the radio of this computer's station, or stop.
#[tauri::command(async)]
fn follow_radio(
    app: tauri::AppHandle,
    dial: State<'_, Dial>,
    second: State<'_, Second>,
    sharing: State<'_, Sharing>,
    chosen: State<'_, Arc<ChosenRadio>>,
    on: bool,
) {
    let addr = Arc::clone(&chosen);
    let radio = on.then(|| {
        Radio::start(addr, move |view| {
            trail::radio(&view);
            let other = view.second.as_ref().filter(|s| s.problem.is_none());
            let other = other.map_or_else(OtherDial::default, |s| OtherDial {
                hz: s.hz,
                lower: s.mode.to_uppercase().contains("LSB"),
            });
            app.state::<Second>()
                .put(&app.state::<Sharing>(), |now| now.1 = other);
            let _ = app.emit("radio", view);
        })
    });
    let followed = radio.is_some();
    *dial.0.lock().unwrap_or_else(PoisonError::into_inner) = radio;
    if !followed {
        second.put(&sharing, |now| now.1 = OtherDial::default());
    }
}

/// The audio is that of the radio's second dial, or of the first. It decides
/// which one is tuned and what is shared. Nothing is sent on the second.
#[tauri::command(async)]
fn use_second_dial(second: State<'_, Second>, sharing: State<'_, Sharing>, on: bool) {
    second.put(&sharing, |now| now.0 = on);
}

/// Move the radio's dial, from a press of the operator. Never while sending.
#[tauri::command(async)]
fn tune(
    dial: State<'_, Dial>,
    second: State<'_, Second>,
    mouth: State<'_, Mouth>,
    hz: u64,
    mode: Option<String>,
) -> Result<(), String> {
    let mouth = mouth.0.lock().unwrap_or_else(PoisonError::into_inner);
    if mouth.as_ref().is_some_and(|sender| !sender.is_over()) {
        return Err("a message is being sent".into());
    }
    match &*dial.0.lock().unwrap_or_else(PoisonError::into_inner) {
        Some(radio) => radio.tune(hz, mode, second.on()),
        None => Err("the radio is not followed".into()),
    }
}

/// `reading`, told whom an answer would name. Without a saved call it goes on
/// as it is.
fn with_own_call(reading: Reading) -> Reading {
    let macros = macro_store().and_then(|store| store.read().map_err(|e| e.to_string()));
    let station = macros.map(|macros| macros.station).unwrap_or_default();
    reading.for_call(station.get("mycall").map(String::as_str))
}

/// Read something else in the same audio.
#[tauri::command(async)]
fn read_as(ears: State<'_, Ears>, reading: Reading) -> Result<(), String> {
    let reading = with_own_call(reading);
    match &*ears.0.lock().unwrap_or_else(PoisonError::into_inner) {
        Some(receiver) => receiver.read(reading),
        None => Ok(()),
    }
}

/// Write what is received from now on to a WAV file the operator chose. None
/// ends the recording.
#[tauri::command(async)]
fn record(
    ears: State<'_, Ears>,
    path: Option<PathBuf>,
    longest_s: u64,
    freq_hz: Option<u64>,
    mode: String,
) -> Result<(), String> {
    let list = fathom_recordings::library_dir().map(|library| Listing {
        library,
        freq_hz,
        mode,
    });
    let ears = ears.0.lock().unwrap_or_else(PoisonError::into_inner);
    let receiver = ears.as_ref().ok_or("nothing is being received")?;
    match path {
        Some(path) => receiver.record(path, Duration::from_secs(longest_s), list),
        None => receiver.stop_recording(),
    }
    Ok(())
}

/// The recordings that the apps of the suite made on this computer.
#[tauri::command(async)]
fn recordings() -> Result<Vec<fathom_recordings::Found>, String> {
    fathom_recordings::list(&recordings_dir()?).map_err(|e| e.to_string())
}

fn recordings_dir() -> Result<PathBuf, String> {
    fathom_recordings::library_dir().ok_or_else(|| "this computer has no data folder".into())
}

/// Take one off the list. Its file stays.
#[tauri::command(async)]
fn forget_recording(id: String) -> Result<(), String> {
    fathom_recordings::forget(&recordings_dir()?, &id).map_err(|e| e.to_string())
}

/// Say to the other apps which station the operator picked.
#[tauri::command]
fn station_picked(dial: State<'_, Dial>, call: String, freq_hz: Option<u64>, mode: String) {
    if let Some(radio) = &*dial.0.lock().unwrap_or_else(PoisonError::into_inner) {
        radio.say_picked(&call, freq_hz, &mode);
    }
}

/// Write text that is shown to a file the operator named.
#[tauri::command(async)]
fn save_text(path: PathBuf, text: String) -> Result<(), String> {
    if path.extension() != Some("txt".as_ref()) {
        return Err("end the name with .txt".into());
    }
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Write a picture that is shown to a file the operator named.
#[tauri::command(async)]
fn save_picture(path: PathBuf, png: String) -> Result<(), String> {
    let is = |kind: &str| path.extension() == Some(kind.as_ref());
    let bytes = if is("jpg") {
        // SSDV pictures are kept as they came.
        fathomdigital_server::base64::decode(&png)
            .filter(|jpeg| jpeg.starts_with(&[0xFF, 0xD8, 0xFF]))
            .ok_or("end the name with .png")?
    } else if is("png") {
        picture(&png)?
    } else {
        return Err("end the name with .png or .jpg".into());
    };
    std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Write a picture into the folder for received ones, and say where. It never
/// writes over a file.
#[tauri::command(async)]
fn keep_picture(folder: PathBuf, name: String, png: String) -> Result<PathBuf, String> {
    fathomdigital_server::pictures::keep(&folder, &name, &picture(&png)?)
}

/// Show a file this window saved in the system's own file window. It does not
/// open the file.
#[tauri::command(async)]
fn show_file(app: tauri::AppHandle, path: PathBuf) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let path = saved(&path)?;
    app.opener()
        .reveal_item_in_dir(path)
        .map_err(|e| e.to_string())
}

/// `path` when it is a file of a kind that is saved here.
fn saved(path: &Path) -> Result<&Path, String> {
    let known = path.extension().is_some_and(|kind| {
        ["png", "jpg", "txt", "wav", "opus"]
            .iter()
            .any(|k| kind == *k)
    });
    if !known {
        return Err("only a saved picture, text or recording is shown".into());
    }
    if !path.is_file() {
        return Err(format!("{} is no longer there", path.display()));
    }
    Ok(path)
}

/// Open a contact in the logger, for the operator to review there.
#[tauri::command(async)]
fn draft(
    chosen: State<'_, Arc<ChosenRadio>>,
    contact: fathomdigital_server::draft::Contact,
) -> Result<(), String> {
    fathomdigital_server::draft::offer(Arc::clone(&chosen), contact)
}

fn picture(png: &str) -> Result<Vec<u8>, String> {
    fathomdigital_server::base64::decode(png)
        .filter(|png| png.starts_with(b"\x89PNG\r\n\x1a\n"))
        .ok_or_else(|| "this is no picture".into())
}

/// What the window shows now, as a PNG. Only this window is in it.
#[tauri::command]
async fn window_picture(window: tauri::WebviewWindow) -> Result<tauri::ipc::Response, String> {
    tauri::async_runtime::spawn_blocking(move || picture::of(&window))
        .await
        .map_err(|e| e.to_string())?
        .map(tauri::ipc::Response::new)
}

/// Go on listening after the window is closed, or not.
#[tauri::command]
fn keep_listening(hidden: State<'_, Hidden>, on: bool) {
    hidden.keep.store(on, Ordering::SeqCst);
}

/// Hide the window instead of ending, when the operator wants that and
/// something is listened to. What sends ends first, as when the app ends.
fn hide(window: &tauri::Window) -> bool {
    let app = window.app_handle().clone();
    let hidden = app.state::<Hidden>();
    // Without a claim no other start could bring it back.
    if !hidden.can_return() || !hidden.should() || window.hide().is_err() {
        return false;
    }
    if !hidden.set(true) {
        return true;
    }
    let _ = app.emit("hidden", true);
    // The panels in windows of their own go and come back with it.
    for (_, panel) in app.webview_windows() {
        let _ = panel.hide();
    }
    let app = app.clone();
    std::thread::spawn(move || {
        *app.state::<Mouth>()
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        let _ = transfers(app.state(), app.state(), Ask::Modem { addr: None });
        let none = mail::Ask::Tnc {
            addr: None,
            call: String::new(),
        };
        let _ = mail(app.state(), app.state(), none);
        let _ = winlink(app.state(), app.state(), winlink_desk::Ask::Stop);
    });
    true
}

/// Bring the window to the front, hidden or not.
fn show(app: &tauri::AppHandle) {
    let was_hidden = app.state::<Hidden>().set(false);
    for (_, window) in app.webview_windows() {
        let _ = window.show();
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    if was_hidden {
        let _ = app.emit("hidden", false);
    }
}

/// The window that the configuration names. A named instance keeps what its
/// window stores in its own folder.
fn open_window(app: &tauri::App) -> tauri::Result<()> {
    let config = app.config().app.windows[0].clone();
    let handle = app.handle().clone();
    let instance = fathomdigital_core::instance();
    let mut window = tauri::WebviewWindowBuilder::from_config(app, &config)?
        .on_new_window(move |url, features| panels::open(&handle, &url, features));
    if instance.name().is_some() {
        window = window.title(instance.title(&config.title));
        if let Some(folder) = fathomdigital_core::data_dir() {
            window = window.data_directory(folder.join("window"));
        }
    }
    panels::close_with(&window.build()?);
    Ok(())
}

#[tauri::command(async)]
fn stop_listening(ears: State<'_, Ears>) {
    *ears.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// Send one message, once.
#[tauri::command(async)]
fn send(app: tauri::AppHandle, order: Order) -> Result<(), String> {
    begin(&app, order, None)
}

/// The only place here that keys a radio: for the Send button, Talk, and a text
/// of another app while the operator takes those. `hear` hears how it goes.
fn begin(app: &tauri::AppHandle, order: Order, mut hear: Option<Hear>) -> Result<(), String> {
    app.state::<Hidden>().may_send()?;
    if app.state::<Second>().on() {
        return Err(
            "the radio sends on its first dial, and this mode listens on the second".into(),
        );
    }
    let mouth = app.state::<Mouth>();
    let mut mouth = mouth.0.lock().unwrap_or_else(PoisonError::into_inner);
    if mouth.as_ref().is_some_and(|sender| !sender.is_over()) {
        return Err("a message is being sent".into());
    }
    if hear.is_some() {
        let _ = app.emit("asked", &order.text);
    }
    let chosen = Arc::clone(&app.state::<Arc<ChosenRadio>>());
    let app = app.clone();
    *mouth = Some(Sender::start(order, chosen, move |news| {
        trail::sending(&news);
        if let Some(hear) = &mut hear {
            hear(&news);
        }
        let _ = app.emit("sending", news);
    }));
    Ok(())
}

struct Voice(tauri::AppHandle);

impl requests::Mouth for Voice {
    fn send(&mut self, order: Order, hear: Hear) -> Result<(), String> {
        begin(&self.0, order, Some(hear))
    }

    fn stop(&mut self) {
        stop_sending(self.0.state::<Mouth>());
    }
}

/// Take texts of other apps, in the mode and place of `ready`, or no more. It
/// is off until the operator turns it on, and "taking" says when it ended by
/// itself.
#[tauri::command(async)]
fn take_requests(
    app: tauri::AppHandle,
    taking: State<'_, Taking>,
    chosen: State<'_, Arc<ChosenRadio>>,
    ready: Option<Ready>,
    on: bool,
) -> Result<(), String> {
    let mut taking = taking.0.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(ready) = ready else {
        *taking = None;
        return Ok(());
    };
    if let Some(requests) = taking.as_ref().filter(|r| !r.is_over()) {
        requests.set(ready);
    } else if on {
        *taking = None;
        let voice = Voice(app.clone());
        let started = Requests::start(Arc::clone(&chosen), ready, voice, move |why| {
            let _ = app.emit("taking", why);
        })?;
        *taking = Some(started);
    }
    Ok(())
}

/// Which radios this computer has, and the one FathomDigital uses.
#[tauri::command(async)]
fn radios_look(chosen: State<'_, Arc<ChosenRadio>>) -> RadioChoices {
    chosen.look()
}

/// The callsign and grid that the operator wrote on the station panel. None
/// without a station.
#[tauri::command(async)]
fn station_identity(chosen: State<'_, Arc<ChosenRadio>>) -> Option<StationIdentity> {
    identity_of(chosen.station().ok()?, SuitePeer::FathomDigital).ok()?
}

/// Ask FathomLogger who a station is, on a press of the operator.
#[tauri::command(async)]
fn look_up(chosen: State<'_, Arc<ChosenRadio>>, call: String) -> Result<LookupAnswer, String> {
    // It may ask two services on the internet, one after the other.
    let patience = std::time::Duration::from_secs(25);
    let at = chosen.station().map_err(|e| e.to_string())?;
    fathomdigital_server::look_up(at, SuitePeer::FathomDigital, &call, patience)
}

/// Read the radio's power and how the station keys it, or set the power from a
/// press of the operator. It never keys. Not set while sending.
#[tauri::command(async)]
fn radio_power(
    chosen: State<'_, Arc<ChosenRadio>>,
    mouth: State<'_, Mouth>,
    percent: Option<u8>,
) -> Result<PowerAnswer, String> {
    let mouth = mouth.0.lock().unwrap_or_else(PoisonError::into_inner);
    if percent.is_some() && mouth.as_ref().is_some_and(|sender| !sender.is_over()) {
        return Err("a message is being sent".into());
    }
    drop(mouth);
    let at = chosen.station().map_err(|e| e.to_string())?;
    fathomdigital_server::radio_power(at, SuitePeer::FathomDigital, percent)
}

/// The gain a sound input has itself.
#[derive(Serialize)]
struct CardGain {
    control: String,
    percent: u8,
    db: Option<f32>,
}

/// Read the gain that the input with this label has itself, or set it.
#[tauri::command(async)]
fn card_gain(device: Option<String>, percent: Option<u8>) -> Result<CardGain, String> {
    let id = match device {
        Some(label) => {
            let inputs = fathomdigital_audio::input_devices().map_err(|e| e.to_string())?;
            let found = inputs.into_iter().find(|d| d.label == label);
            Some(found.ok_or("this input is not there")?.id)
        }
        None => None,
    };
    let id = id.as_deref();
    let gain = match percent {
        Some(percent) => fathomdigital_audio::set_input_gain(id, percent),
        None => fathomdigital_audio::input_gain(id),
    }?;
    Ok(CardGain {
        control: gain.control,
        percent: gain.percent,
        db: gain.db.filter(|db| db.is_finite()),
    })
}

/// Use this radio from now on, or the usual station. Never while sending.
#[tauri::command(async)]
fn radios_choose(
    mouth: State<'_, Mouth>,
    chosen: State<'_, Arc<ChosenRadio>>,
    name: Option<String>,
) -> Result<(), String> {
    let mouth = mouth.0.lock().unwrap_or_else(PoisonError::into_inner);
    if mouth.as_ref().is_some_and(|sender| !sender.is_over()) {
        return Err("a message is being sent".into());
    }
    chosen.choose(name.as_deref())
}

#[tauri::command(async)]
fn stop_sending(mouth: State<'_, Mouth>) {
    if let Some(sender) = &*mouth.0.lock().unwrap_or_else(PoisonError::into_inner) {
        sender.stop();
    }
}

/// The operator said everything, in digital voice.
#[tauri::command(async)]
fn end_speech(mouth: State<'_, Mouth>) {
    if let Some(sender) = &*mouth.0.lock().unwrap_or_else(PoisonError::into_inner) {
        sender.done();
    }
}

/// The same file as `fathomdigital macro`.
fn macro_store() -> Result<Store<Macros>, String> {
    Store::new(None, "macros.json")
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum MacroChange {
    Save { name: String, text: String },
    Remove { name: String },
    Station { field: String, value: String },
}

/// The saved messages, after `change` if there is one.
#[tauri::command(async)]
fn macros(change: Option<MacroChange>) -> Result<Macros, String> {
    let store = macro_store()?;
    let Some(change) = change else {
        return store.read();
    };
    store.change(|macros| {
        match change {
            MacroChange::Save { name, text } => macros.save(name.trim(), &text)?,
            MacroChange::Remove { name } => {
                macros.texts.remove(&name);
            }
            MacroChange::Station { field, value } if value.trim().is_empty() => {
                macros.station.remove(&field);
            }
            MacroChange::Station { field, value } => macros.set(&field, &value)?,
        }
        Ok::<_, fathomdigital_core::macros::MacroError>(macros.clone())
    })
}

/// Message `name` with its fields filled in. This only makes text.
#[tauri::command(async)]
fn fill_macro(name: &str, given: BTreeMap<String, String>) -> Result<String, String> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let minutes = now.map_or(0, |d| d.as_secs() / 60 % (24 * 60)) as u32;
    let macros = macro_store()?.read()?;
    macros
        .fill(name, &given, minutes)
        .map_err(|e| e.to_string())
}

/// The message of `mode` that usually comes next: the answer to `heard`, or a
/// CQ. This only makes text.
#[tauri::command(async)]
fn period_text(
    mode: String,
    heard: Option<String>,
    snr_db: Option<f32>,
    contest: Option<Contest>,
    exchange: Option<String>,
) -> Result<Reply, String> {
    let macros = macro_store()?.read()?;
    let mine = |field: &str| macros.station.get(field).map_or("", String::as_str);
    if ft_mode(&mode).is_some_and(FtMode::is_js8) {
        let (call, grid) = (mine("mycall"), mine("mygrid"));
        return match heard {
            Some(heard) => js8::reply(call, grid, &heard, snr_db.unwrap_or(0.0)),
            None => js8::cq(call, grid).map(|text| Reply {
                to: String::new(),
                text,
            }),
        };
    }
    let exchange = exchange.as_deref().unwrap_or_else(|| mine("myexchange"));
    let mut station = Station::new(mine("mycall"), mine("mygrid"))?.in_contest(contest, exchange);
    if jt_mode(&mode).is_some() {
        station = station.slow();
    }
    match heard {
        Some(heard) => station.reply(&heard, snr_db.unwrap_or(0.0)),
        None => station.cq().map(|text| Reply {
            to: String::new(),
            text,
        }),
    }
}

/// What a receiver makes of a picture through noise. Nothing is sent.
#[tauri::command(async)]
fn rehearse(mode: String, rgb: String) -> Result<String, String> {
    fathomdigital_server::pictures::rehearse(&mode, &rgb)
}

/// Seconds to send a digital picture of so many bytes. Nothing is sent.
#[tauri::command(async)]
fn parcel_seconds(
    parcel: fathomdigital_server::hamdrm::Parcel,
    bytes: usize,
) -> Result<f64, String> {
    parcel.seconds(bytes)
}

/// An ICS 213 general message as text, from its fields and `message`.
#[tauri::command(async)]
fn form_text(fields: BTreeMap<String, String>) -> Result<String, String> {
    let mut form = GeneralMessage::default();
    for (name, value) in fields {
        if name == "message" {
            form.message = value;
        } else {
            form.set(&name, &value).map_err(|e| e.to_string())?;
        }
    }
    form.to_text().map_err(|e| e.to_string())
}

/// A form that was read from received text.
#[derive(serde::Serialize)]
struct ReceivedForm {
    /// What each field is called on the form, and what it says. Empty ones
    /// are left out.
    fields: Vec<(&'static str, String)>,
    message: String,
    words: usize,
    /// The sender's count, when it does not match.
    expected: Option<usize>,
}

/// Read the first ICS 213 general message in `text`.
#[tauri::command(async)]
fn read_form(text: String) -> Result<ReceivedForm, String> {
    let read = GeneralMessage::read(&text).map_err(|e| e.to_string())?;
    let fields = FIELDS
        .iter()
        .map(|(name, label)| (*label, read.form.get(name).to_string()))
        .filter(|(_, value)| !value.is_empty())
        .collect();
    Ok(ReceivedForm {
        fields,
        words: read.form.words(),
        expected: read.words_expected,
        message: read.form.message,
    })
}

#[tauri::command(async)]
fn mail(mail: State<'_, Mail>, hidden: State<'_, Hidden>, ask: mail::Ask) -> Result<(), String> {
    if !matches!(ask, mail::Ask::Tnc { addr: None, .. }) {
        hidden.may_send()?;
    }
    match &*mail.0.lock().unwrap_or_else(PoisonError::into_inner) {
        Ok(worker) => worker.ask(ask),
        Err(why) => Err(why.clone()),
    }
}

#[tauri::command(async)]
fn transfers(
    files: State<'_, Transfers>,
    hidden: State<'_, Hidden>,
    ask: Ask,
) -> Result<(), String> {
    if !matches!(ask, Ask::Modem { addr: None }) {
        hidden.may_send()?;
    }
    match &*files.0.lock().unwrap_or_else(PoisonError::into_inner) {
        Ok(worker) => worker.ask(ask),
        Err(why) => Err(why.clone()),
    }
}

/// Winlink messages. Only `connect` and `wait` connect or key here, from a
/// press of the operator and for one session each.
#[tauri::command(async)]
fn winlink(
    state: State<'_, Winlink>,
    hidden: State<'_, Hidden>,
    ask: winlink_desk::Ask,
) -> Result<(), String> {
    if matches!(
        ask,
        winlink_desk::Ask::Connect(_) | winlink_desk::Ask::Wait { .. }
    ) {
        hidden.may_send()?;
    }
    match &*state.0.lock().unwrap_or_else(PoisonError::into_inner) {
        Ok(worker) => worker.ask(ask),
        Err(why) => Err(why.clone()),
    }
}

/// The text of a Winlink message.
#[tauri::command(async)]
fn winlink_read(state: State<'_, Winlink>, number: u32) -> Result<String, String> {
    match &*state.0.lock().unwrap_or_else(PoisonError::into_inner) {
        Ok(worker) => worker.read(number).map(|message| message.body),
        Err(why) => Err(why.clone()),
    }
}

/// End a Winlink session, and give it a moment to tell the modem.
fn end_winlink(app: &tauri::AppHandle) {
    let Some(state) = app.try_state::<Winlink>() else {
        return;
    };
    let worker = state.0.lock().unwrap_or_else(PoisonError::into_inner);
    if let Ok(worker) = &*worker {
        if worker.is_over() || worker.ask(winlink_desk::Ask::Stop).is_err() {
            return;
        }
        for _ in 0..30 {
            if worker.is_over() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Unkeys before the process ends.
fn leave(app: &tauri::AppHandle) {
    let mouth = app.state::<Mouth>();
    *mouth.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
    end_winlink(app);
}

/// Whether an update may close the app now.
fn may_leave(app: &tauri::AppHandle) -> Result<(), String> {
    let mouth = app.state::<Mouth>();
    let mouth = mouth.0.lock().unwrap_or_else(PoisonError::into_inner);
    if mouth.as_ref().is_some_and(|sender| !sender.is_over()) {
        return Err("A message is being sent. Stop it first.".into());
    }
    Ok(())
}

fn main() {
    let chosen = Instance::from_args(std::env::args().skip(1))
        .and_then(|(instance, _)| fathomdigital_core::be_instance(instance));
    if let Err(why) = chosen {
        eprintln!("fathomdigital: {why}");
        std::process::exit(2);
    }
    let instance = fathomdigital_core::instance();
    // One that runs already shows its window instead.
    let mut unclaimed = None;
    let only = match fathomdigital_core::data_dir()
        .map(|folder| hidden::first(instance, &folder))
        .transpose()
    {
        Ok(Some(None)) => return,
        Ok(only) => only.flatten(),
        Err(why) => {
            eprintln!("fathomdigital: {why}");
            unclaimed = Some(why);
            None
        }
    };
    // The copy that runs already has the log to itself until here.
    trail::start();
    if let Some(why) = unclaimed {
        trail::problem(Part::Setup, Some(&why));
    }
    let states = match instance.name() {
        Some(name) => format!(".window-state-{}.json", name.to_lowercase()),
        None => tauri_plugin_window_state::DEFAULT_FILENAME.into(),
    };
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Downloaded::default())
        .manage(updates::Left::default())
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_filename(states)
                // A panel's window has its place from the page.
                .with_filter(|label| label == "main")
                .build(),
        )
        .manage(Ears::default())
        .manage(Sharing::default())
        .manage(Mouth::default())
        .manage(Taking::default())
        .manage(Dial::default())
        .manage(Second::default())
        .manage(Band::default())
        .manage(Hidden::default())
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" && hide(window) {
                    api.prevent_close();
                }
            }
        })
        .setup(|app| {
            open_window(app)?;
            if let Some(only) = only {
                app.state::<Hidden>().returns();
                let app = app.handle().clone();
                hidden::answer(only, move || show(&app));
            }
            let radio = Arc::new(chosen_radio(
                fathomdigital_core::data_dir().map(|dir| dir.join("radio.json")),
            ));
            app.manage(Arc::clone(&radio));
            app.manage(updates::start(
                app.handle().clone(),
                fathomdigital_core::data_dir().map(|dir| dir.join("updates.json")),
            ));
            let handle = app.handle().clone();
            // The same folder as `fathomdigital files`.
            let worker = fathomdigital_core::data_dir()
                .ok_or_else(|| "no home directory for the transfers".to_string())
                .and_then(|dir| {
                    let station = StationAt::from(Arc::clone(&radio));
                    Worker::start(dir.join("files"), Some(station), move |view| {
                        trail::problem(Part::Transfers, view.problem.as_deref());
                        let _ = handle.emit("transfers", view);
                    })
                });
            app.manage(Transfers(Mutex::new(worker)));
            let handle = app.handle().clone();
            // The same file as `fathomdigital mail`.
            let desk = Store::new(None, "mail.json").map(|store| {
                let window = app.handle().clone();
                mail::Worker::start(
                    store,
                    Some(StationAt::from(Arc::clone(&radio))),
                    move |view| {
                        trail::problem(Part::Mail, view.problem.as_deref());
                        let _ = handle.emit("mail", view);
                    },
                    move |news| {
                        let heard = Heard::Station(news);
                        let sharing = window.state::<Sharing>();
                        let sharer = sharing.0.lock().unwrap_or_else(PoisonError::into_inner);
                        if let Some(sharer) = &*sharer {
                            sharer.hear(&heard);
                        }
                        drop(sharer);
                        // The same news whether a TNC or a sound device heard it.
                        let _ = window.emit("heard", heard);
                    },
                )
            });
            app.manage(Mail(Mutex::new(desk)));
            let handle = app.handle().clone();
            // The same folder as `fathomdigital winlink`.
            let desk = fathomdigital_core::data_dir()
                .ok_or_else(|| "no home directory for the Winlink messages".to_string())
                .and_then(|dir| {
                    winlink_desk::Worker::start(&dir.join("winlink"), move |view| {
                        trail::winlink(&view);
                        let _ = handle.emit("winlink", view);
                    })
                });
            app.manage(Winlink(Mutex::new(desk)));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            sound_devices,
            send,
            stop_sending,
            end_speech,
            take_requests,
            radios_look,
            station_identity,
            look_up,
            radio_power,
            card_gain,
            radios_choose,
            macros,
            fill_macro,
            period_text,
            form_text,
            read_form,
            rehearse,
            parcel_seconds,
            mail,
            winlink,
            winlink_read,
            listen,
            input_gain,
            waterfall_detail,
            read_as,
            stop_listening,
            keep_listening,
            record,
            recordings,
            forget_recording,
            station_picked,
            save_text,
            save_picture,
            keep_picture,
            show_file,
            trail::log_look,
            trail::log_note,
            trail::show_data_folder,
            draft,
            share,
            window_picture,
            follow_radio,
            scope_streams,
            scope,
            tune,
            use_second_dial,
            transfers,
            updates::updates_look,
            updates::updates_check,
            updates::updates_set,
            updates::updates_skip,
            updates::updates_get,
            updates::updates_install,
            updates::updates_open
        ])
        .build(tauri::generate_context!())
        .expect("the FathomDigital window could not start")
        .run(|app, event| {
            // macOS does not start an app twice. It asks the one that runs.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = &event {
                show(app);
            }
            if let tauri::RunEvent::Exit = event {
                leave(app);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_saved_file_that_is_there_is_shown() {
        let folder =
            std::env::temp_dir().join(format!("fathomdigital-show-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (picture, program) = (folder.join("a.png"), folder.join("a.sh"));
        std::fs::write(&picture, "").unwrap();
        std::fs::write(&program, "").unwrap();
        assert_eq!(saved(&picture), Ok(picture.as_path()));
        assert!(saved(&program).unwrap_err().contains("only a saved"));
        assert!(saved(&folder).is_err());
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(saved(&picture).unwrap_err().contains("no longer there"));
    }
}
