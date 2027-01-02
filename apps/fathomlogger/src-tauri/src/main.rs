//! FathomLogger's window. The page asks; [`desk::Desk`] answers through the
//! logbook thread. [`bus`] keeps a read-mostly link to the station on
//! loopback. Nothing here opens a serial port or keys the radio.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod antennas;
mod bus;
mod chances;
mod cluster;
mod contestlog;
mod desk;
mod diary;
mod flora;
mod holder;
mod keep;
mod lists;
mod live;
mod logfiles;
mod lookup;
mod muf;
mod net;
mod parks;
mod phone;
mod phonesender;
mod practice;
mod radar;
mod reception;
mod recovery;
mod relay;
mod scoreboard;
mod screens;
mod script;
mod sending;
mod services;
mod share;
mod sky;
mod sound;
mod speaker;
mod stationpage;
mod streets;
mod trail;
mod updates;
mod uploads;
mod voice;
mod window;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use fathomlogger_core::{
    BulkFix, ContactEdit, ContestDefinition, EntryLine, ProfileEdit, QslRoute, QslSource,
    SyncTarget,
};
use fathomlogger_ipc::ChosenRadio;
use fathomlogger_spots::{Hunt, OwnHunt, SpotSource};
use serde::Serialize;
use tauri::{Emitter, Manager, RunEvent, State};

use bus::{Bus, BusView, MessageSent, Note, Request};
use desk::{
    ActivityRow, AwardBoard, AwardSlots, CabrilloHeader, CallAids, CallFiles, CardView, Check,
    ContactView, ContestSetup, ContestView, Corrected, CountryFile, Desk, EdiHeader, Edited,
    HeardDay, Info, Logged, MarathonYear, OperatorTotal, QslAction, Row, Seat, SharedView,
    ShiftRow, TargetView,
};

/// Rows the log table shows when nothing is searched.
const RECENT: usize = 200;

struct Link {
    bus: Arc<Mutex<Bus>>,
    requests: Mutex<Sender<Request>>,
    stop: Arc<AtomicBool>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Link {
    fn bus(&self) -> std::sync::MutexGuard<'_, Bus> {
        self.bus.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// The dial and mode for the station's radio, which differ from the spot's for
/// a decoded signal: that one is where the dial was plus its audio frequency.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Target {
    freq_hz: u64,
    mode: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Qsy {
    /// Sent to the station, which tunes the radio.
    Sent,
    /// Handed to the other program that holds the radio.
    Program,
    /// No radio to tune: the page copies the frequency into the entry line.
    Copied,
}

#[tauri::command(async)]
fn logbook_info(desk: State<'_, Arc<Desk>>) -> Result<Info, String> {
    desk.info()
}

#[tauri::command]
fn save_profile(desk: State<'_, Arc<Desk>>, edit: ProfileEdit) -> Result<Info, String> {
    desk.save_profile(&edit)
}

#[tauri::command(async)]
fn operators(desk: State<'_, Arc<Desk>>) -> Result<Vec<OperatorTotal>, String> {
    desk.operators(desk::now().0)
}

#[tauri::command(async)]
fn log_totals(desk: State<'_, Arc<Desk>>) -> Result<desk::LogTotals, String> {
    desk.log_totals(desk::now().0)
}

#[tauri::command(async)]
fn positions(desk: State<'_, Arc<Desk>>) -> Result<Vec<OperatorTotal>, String> {
    desk.positions(desk::now().0)
}

#[tauri::command(async)]
fn shifts(desk: State<'_, Arc<Desk>>) -> Result<Vec<ShiftRow>, String> {
    desk.shifts()
}

#[tauri::command]
fn sit(desk: State<'_, Arc<Desk>>, seat: Seat) -> Result<Info, String> {
    desk.sit(&seat, desk::now_ms())
}

#[tauri::command(async)]
fn awards(desk: State<'_, Arc<Desk>>, sources: Vec<QslSource>) -> Result<AwardBoard, String> {
    desk.awards(&sources)
}

#[tauri::command(async)]
fn scorecard(
    desk: State<'_, Arc<Desk>>,
    sources: Vec<QslSource>,
) -> Result<desk::ScorecardView, String> {
    desk.scorecard(&sources)
}

#[tauri::command(async)]
fn award_slots(
    desk: State<'_, Arc<Desk>>,
    award: String,
    mode: Option<fathomlogger_core::ModeFamily>,
    sources: Vec<QslSource>,
) -> Result<AwardSlots, String> {
    desk.award_slots(&award, mode, &sources)
}

#[tauri::command(async)]
fn check_entry(
    desk: State<'_, Arc<Desk>>,
    line: EntryLine,
    contest: Option<ContestSetup>,
) -> Result<Check, String> {
    desk.check_in(&line, desk::now(), contest.as_ref())
}

#[tauri::command(async)]
fn contest_score(desk: State<'_, Arc<Desk>>, setup: ContestSetup) -> Result<ContestView, String> {
    desk.contest(&setup, desk::now())
}

/// Where the entry stands with QTCs, and with one station.
#[tauri::command(async)]
fn contest_qtcs(
    desk: State<'_, Arc<Desk>>,
    setup: ContestSetup,
    call: String,
) -> Result<desk::QtcView, String> {
    desk.qtcs(&setup, &call)
}

#[tauri::command(async)]
fn save_qtc(
    desk: State<'_, Arc<Desk>>,
    setup: ContestSetup,
    entry: desk::QtcEntry,
) -> Result<String, String> {
    let _turn = desk.turn();
    desk.save_qtc(&setup, &entry, desk::now())
}

#[tauri::command(async)]
fn delete_qtc(desk: State<'_, Arc<Desk>>, id: i64) -> Result<(), String> {
    let _turn = desk.turn();
    desk.delete_qtc(id)
}

/// The serial number to send next, reserved with the computer that hands them
/// out. None while the log is not shared over the network.
#[tauri::command(async)]
fn contest_serial(
    desk: State<'_, Arc<Desk>>,
    live: State<'_, live::Live>,
    setup: ContestSetup,
    band: Option<String>,
) -> Result<Option<u32>, String> {
    let Some(numbers) = live.numbers() else {
        return Ok(None);
    };
    let Some((series, least)) = desk.contest_series(&setup, band.as_deref())? else {
        return Ok(None);
    };
    numbers?.next(&series, least).map(Some)
}

/// What each spot in the list would bring to the contest.
#[tauri::command(async)]
fn contest_spots(
    desk: State<'_, Arc<Desk>>,
    setup: ContestSetup,
    spots: Vec<desk::SpotAsked>,
) -> Result<Vec<fathomlogger_core::SpotStanding>, String> {
    desk.contest_spots(&setup, &spots, desk::now())
}

#[tauri::command(async)]
fn export_cabrillo(
    desk: State<'_, Arc<Desk>>,
    setup: ContestSetup,
    header: CabrilloHeader,
    path: PathBuf,
) -> Result<String, String> {
    desk.export_cabrillo(&setup, &header, &path)
}

/// Keep the scoreboard's password in the system's store, or forget it when
/// there is none.
#[tauri::command(async)]
fn set_scoreboard_password(password: Option<String>) -> Result<(), String> {
    scoreboard::set_password(password.as_deref())
}

/// Tell the scoreboard the score as it is now.
#[tauri::command(async)]
fn post_score(
    desk: State<'_, Arc<Desk>>,
    setup: ContestSetup,
    header: CabrilloHeader,
    name: String,
    user: String,
) -> Result<scoreboard::Posted, String> {
    let user = fathomlogger_core::Callsign::parse(user.trim()).map_err(|e| e.to_string())?;
    let report = desk.board_report(&setup, &header, &name, desk::now())?;
    Ok(scoreboard::post(user.as_str(), &report))
}

#[tauri::command(async)]
fn export_edi(
    desk: State<'_, Arc<Desk>>,
    setup: ContestSetup,
    header: EdiHeader,
    path: PathBuf,
) -> Result<String, String> {
    desk.export_edi(&setup, &header, &path)
}

#[tauri::command(async)]
fn log_entry(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    line: EntryLine,
    confirm_dupe: bool,
    contest: Option<ContestSetup>,
) -> Result<Logged, String> {
    let _turn = desk.turn();
    let logged = desk.log_in(&line, confirm_dupe, desk::now(), contest.as_ref());
    renew_needs(&app);
    logged
}

#[tauri::command(async)]
fn open_contact(desk: State<'_, Arc<Desk>>, id: i64) -> Result<ContactView, String> {
    desk.contact(id)
}

#[tauri::command(async)]
fn edit_contact(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    id: i64,
    edit: ContactEdit,
) -> Result<Edited, String> {
    let _turn = desk.turn();
    let edited = desk.edit_contact(id, &edit);
    renew_needs(&app);
    edited
}

#[tauri::command(async)]
fn delete_contact(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    id: i64,
) -> Result<Row, String> {
    let _turn = desk.turn();
    let row = desk.delete_contact(id);
    renew_needs(&app);
    row
}

#[tauri::command(async)]
fn shared_contacts(desk: State<'_, Arc<Desk>>, key_file: PathBuf) -> Result<SharedView, String> {
    desk.shared_contacts(&key_file)
}

/// Off the main thread: the folder may be a slow or absent drive.
#[tauri::command(async)]
fn share_log(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    setup: desk::ShareSetup,
) -> Result<desk::ShareView, String> {
    let view = desk.share(&setup)?;
    if view.added + view.updated > 0 {
        renew_needs(&app);
    }
    Ok(view)
}

/// These wait for a network or for connections to end, so none runs on the
/// main thread.
#[tauri::command(async)]
fn live_start(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    live: State<'_, live::Live>,
    setup: live::Setup,
) -> Result<(), String> {
    if practice::folder().is_some() {
        return Err("Not in a practice".into());
    }
    let handle = app.clone();
    let stored = move || {
        renew_needs(&handle);
    };
    live.start(&desk, &setup, stored)
}

#[tauri::command(async)]
fn live_stop(live: State<'_, live::Live>) {
    live.stop();
}

/// Null while sharing is off.
#[tauri::command(async)]
fn live_view(live: State<'_, live::Live>) -> Option<live::LiveView> {
    live.view()
}

#[tauri::command]
fn live_nudge(live: State<'_, live::Live>) {
    live.nudge();
}

#[tauri::command]
fn live_addresses() -> Vec<String> {
    live::addresses()
}

#[tauri::command(async)]
fn live_invite(live: State<'_, live::Live>, open: bool) -> Result<(), String> {
    live.invite(open)
}

#[tauri::command(async)]
fn live_decide(live: State<'_, live::Live>, id: String, accept: bool) -> Result<(), String> {
    live.decide(&id, accept)
}

#[tauri::command(async)]
fn live_remove(live: State<'_, live::Live>, id: String) -> Result<(), String> {
    live.remove(&id)
}

#[tauri::command(async)]
fn live_pass(
    live: State<'_, live::Live>,
    to: Option<String>,
    spot: fathomlogger_live::Spot,
) -> Result<(), String> {
    live.pass(to.as_deref(), spot)
}

#[tauri::command(async)]
fn live_put_away(live: State<'_, live::Live>, id: String) {
    live.put_away(&id);
}

#[tauri::command(async)]
fn live_look(address: String) -> Result<String, String> {
    live::look(&address)
}

#[tauri::command(async)]
fn live_join(
    desk: State<'_, Arc<Desk>>,
    live: State<'_, live::Live>,
    join: live::Join,
) -> Result<(), String> {
    live.join(&desk, &join)
}

#[tauri::command(async)]
fn live_leave(
    desk: State<'_, Arc<Desk>>,
    live: State<'_, live::Live>,
    direct: bool,
) -> Result<(), String> {
    live.leave(&desk, direct)
}

/// Which radios this computer has, and the one the logger uses.
#[tauri::command(async)]
fn radios_look(radio: State<'_, Arc<ChosenRadio>>) -> fathomlogger_ipc::RadioChoices {
    radio.look()
}

/// The callsign and grid that the operator wrote on the station panel. None
/// without a station.
#[tauri::command(async)]
fn station_identity(
    radio: State<'_, Arc<ChosenRadio>>,
) -> Option<fathomlogger_ipc::StationIdentity> {
    fathomlogger_ipc::identity_of(
        radio.station().ok()?,
        fathomlogger_ipc::SuitePeer::FathomLogger,
    )
    .ok()?
}

/// Use this radio from now on, or the usual station.
#[tauri::command(async)]
fn radios_choose(radio: State<'_, Arc<ChosenRadio>>, name: Option<String>) -> Result<(), String> {
    radio.choose(name.as_deref())
}

#[tauri::command(async)]
fn screens_start(
    app: tauri::AppHandle,
    wall: State<'_, screens::Wall>,
    desk: State<'_, Arc<Desk>>,
    address: String,
) -> Result<(), String> {
    let (write, dial) = (app.clone(), app);
    let book = fathomlogger_screens::Book {
        log: screens::log_of(Arc::clone(&desk)),
        write: Box::new(move |entry| {
            let desk = write.state::<Arc<Desk>>();
            let link = write.state::<Link>();
            let contest = link.bus().in_contest();
            let said = screens::write(&desk, contest, entry);
            if let fathomlogger_screens::Written::Saved(text) = &said {
                renew_needs(&write);
                let _ = write.emit("logged", format!("Logged from another screen: {text}"));
            }
            said
        }),
        dial: Box::new(move || dial.state::<Link>().bus().dial().and_then(screens::dial_of)),
    };
    wall.start(&address, book)
}

/// What the station's page may do with the log.
#[tauri::command(async)]
fn page_log(desk: State<'_, Arc<Desk>>) -> stationpage::PageLog {
    desk.page.may()
}

#[tauri::command(async)]
fn page_log_allow(desk: State<'_, Arc<Desk>>, may: stationpage::PageLog) -> Result<(), String> {
    desk.page.allow(may)
}

#[tauri::command(async)]
fn screens_stop(wall: State<'_, screens::Wall>) {
    wall.stop();
}

/// Null while it is off.
#[tauri::command(async)]
fn screens_view(wall: State<'_, screens::Wall>) -> Option<fathomlogger_screens::View> {
    wall.view()
}

#[tauri::command(async)]
fn screens_addresses() -> Vec<String> {
    screens::addresses()
}

#[tauri::command(async)]
fn screens_show(
    wall: State<'_, screens::Wall>,
    map: Option<String>,
    spots: Vec<fathomlogger_screens::Line>,
) -> Result<(), String> {
    wall.show(map, spots)
}

#[tauri::command(async)]
fn screens_invite(wall: State<'_, screens::Wall>, open: bool) -> Result<(), String> {
    wall.invite(open)
}

#[tauri::command(async)]
fn screens_decide(wall: State<'_, screens::Wall>, id: String, accept: bool) -> Result<(), String> {
    wall.decide(&id, accept)
}

#[tauri::command(async)]
fn screens_choose(
    wall: State<'_, screens::Wall>,
    id: String,
    show: fathomlogger_screens::Show,
) -> Result<(), String> {
    wall.choose(&id, show)
}

#[tauri::command(async)]
fn screens_remove(wall: State<'_, screens::Wall>, id: String) -> Result<(), String> {
    wall.remove(&id)
}

#[tauri::command]
fn new_activation_key(path: PathBuf) -> Result<(), String> {
    share::new_key(&path)
}

#[tauri::command(async)]
fn resolve_conflict(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    key_file: PathBuf,
    contact: String,
    version: String,
) -> Result<SharedView, String> {
    let _turn = desk.turn();
    let left = desk.resolve_conflict(&key_file, &contact, &version);
    renew_needs(&app);
    left
}

#[tauri::command(async)]
fn restore_contact(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    id: i64,
) -> Result<Row, String> {
    let _turn = desk.turn();
    let row = desk.restore_contact(id);
    renew_needs(&app);
    row
}

#[tauri::command(async)]
fn correct_contacts(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    ids: Vec<i64>,
    fix: BulkFix,
) -> Result<Corrected, String> {
    let _turn = desk.turn();
    let done = desk.correct(&ids, &fix);
    renew_needs(&app);
    done
}

#[tauri::command(async)]
fn fill_contacts(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    ids: Vec<i64>,
    place: bool,
    grid: bool,
) -> Result<Corrected, String> {
    let done = desk.fill_contacts(&ids, place, grid);
    renew_needs(&app);
    done
}

#[tauri::command(async)]
fn find_duplicates(desk: State<'_, Arc<Desk>>, minutes: u32) -> Result<Vec<Vec<Row>>, String> {
    desk.duplicates(minutes)
}

#[tauri::command(async)]
fn call_aids(desk: State<'_, Arc<Desk>>, typed: String) -> Result<CallAids, String> {
    desk.call_aids(&typed)
}

#[tauri::command(async)]
fn sync_status(desk: State<'_, Arc<Desk>>) -> Result<Vec<TargetView>, String> {
    desk.sync_status()
}

#[tauri::command]
fn set_sync_target(
    desk: State<'_, Arc<Desk>>,
    target: SyncTarget,
    on: bool,
) -> Result<Vec<TargetView>, String> {
    desk.set_sync_target(target, on)
}

#[tauri::command(async)]
fn queue_earlier(desk: State<'_, Arc<Desk>>, target: SyncTarget) -> Result<String, String> {
    desk.queue_earlier(target)
}

#[tauri::command(async)]
fn retry_failed(desk: State<'_, Arc<Desk>>, target: SyncTarget) -> Result<Vec<TargetView>, String> {
    desk.retry_failed(target)
}

/// The contest definitions that come with the logbook.
#[tauri::command]
fn builtin_contests() -> Vec<ContestDefinition> {
    fathomlogger_core::builtin_contests()
}

#[tauri::command(async)]
fn load_contest_definition(
    desk: State<'_, Arc<Desk>>,
    file: PathBuf,
) -> Result<ContestDefinition, String> {
    desk.load_contest_definition(&file)
}

#[tauri::command(async)]
fn load_call_files(
    desk: State<'_, Arc<Desk>>,
    check_partial: Option<PathBuf>,
    call_history: Option<PathBuf>,
) -> Result<CallFiles, String> {
    desk.load_call_files(check_partial.as_deref(), call_history.as_deref())
}

#[tauri::command(async)]
fn load_country_file(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    link: State<'_, Link>,
    file: Option<PathBuf>,
) -> Result<Option<CountryFile>, String> {
    let loaded = desk.load_country_file(file.as_deref())?;
    if link.bus().set_countries(desk.countries(), desk::now_ms()) {
        let _ = app.emit("bus", link.bus().view());
    }
    renew_needs(&app);
    Ok(loaded)
}

#[tauri::command(async)]
fn marathon(desk: State<'_, Arc<Desk>>) -> Result<Vec<MarathonYear>, String> {
    desk.marathon(desk::now().0)
}

#[tauri::command(async)]
fn import_cabrillo(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    path: PathBuf,
    digital: Option<String>,
) -> Result<String, String> {
    let said = desk.import_cabrillo(&path, digital.as_deref());
    renew_needs(&app);
    said
}

#[tauri::command(async)]
fn qsl_queue(
    desk: State<'_, Arc<Desk>>,
    route: Option<QslRoute>,
    per_card: usize,
) -> Result<Vec<CardView>, String> {
    desk.qsl_queue(route, per_card)
}

#[tauri::command(async)]
fn contacts_with(
    desk: State<'_, Arc<Desk>>,
    call: String,
    from: Option<String>,
    to: Option<String>,
) -> Result<Vec<Row>, String> {
    desk.contacts_with(&call, from.as_deref(), to.as_deref())
}

#[tauri::command(async)]
fn mark_qsl(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    ids: Vec<i64>,
    action: QslAction,
) -> Result<usize, String> {
    let _turn = desk.turn();
    let done = desk.mark_qsl(&ids, &action, desk::now().0);
    renew_needs(&app);
    done
}

#[tauri::command(async)]
fn deleted_contacts(desk: State<'_, Arc<Desk>>) -> Result<Vec<Row>, String> {
    desk.deleted_contacts(RECENT)
}

/// After the log changed, recompute what each spot would add and show it. It
/// reads the whole log, so the caller does not wait for it.
fn renew_needs(app: &tauri::AppHandle) {
    use tauri::Manager;
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        // One at a time, so what was read last is what shows.
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|p| p.into_inner());
        let Ok(hunted) = app.state::<Arc<Desk>>().hunted() else {
            return;
        };
        let view = {
            let link = app.state::<Link>();
            let mut bus = link.bus();
            if !bus.set_hunted(hunted, desk::now_ms()) {
                return;
            }
            bus.view().clone()
        };
        let _ = app.emit("bus", view);
    });
}

#[tauri::command(async)]
fn search_log(
    desk: State<'_, Arc<Desk>>,
    query: String,
    limit: Option<usize>,
    sort: Option<desk::LogSort>,
) -> Result<Vec<Row>, String> {
    desk.find(&query, sort, limit.unwrap_or(RECENT).min(5_000))
}

#[tauri::command(async)]
fn import_adif(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    path: PathBuf,
) -> Result<String, String> {
    let imported = desk.import(&path);
    renew_needs(&app);
    imported
}

#[tauri::command(async)]
fn read_confirmations(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    path: PathBuf,
    source: QslSource,
) -> Result<desk::ConfirmedView, String> {
    let read = desk.read_confirmations(&path, source);
    renew_needs(&app);
    read
}

/// Fetch new confirmations from LoTW or eQSL, or `all` of them, and read them
/// like a downloaded report.
#[tauri::command(async)]
fn fetch_confirmations(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    uploads: State<'_, uploads::Uploads>,
    source: QslSource,
    all: bool,
) -> Result<desk::ConfirmedView, String> {
    let target = match source {
        QslSource::Lotw => SyncTarget::Lotw,
        QslSource::Eqsl => SyncTarget::Eqsl,
        QslSource::Card => return Err("cards come by post".into()),
    };
    let Ok(_one) = uploads.sending.try_lock() else {
        return Err("another transfer is running".into());
    };
    let (account, secret) = uploads.login(target)?;
    let now = desk::now_ms();
    let since = if all { "" } else { account.since.as_str() };
    let done = fathomlogger_core::utc_from_ms(now - 86_400_000)
        .map_err(|e| e.to_string())
        .and_then(|(day, _)| {
            services::fetch(target, &login(&account, &secret), since, &day.to_adif())
        })
        .and_then(|report| {
            let view = desk.take_confirmations(&report.adif, source)?;
            Ok((view, report.since))
        });
    renew_needs(&app);
    // The next fetch starts later only once these are in the log.
    match done {
        Ok((view, since)) => {
            uploads.fetched(target, now, Ok(&since))?;
            Ok(view)
        }
        Err(why) => {
            uploads.fetched(target, now, Err(&why))?;
            Err(why)
        }
    }
}

#[tauri::command(async)]
fn export_adif(desk: State<'_, Arc<Desk>>, path: PathBuf) -> Result<String, String> {
    desk.export(&path)
}

#[tauri::command(async)]
fn near_places(
    desk: State<'_, Arc<Desk>>,
    grid: String,
    km: f64,
) -> Result<desk::NearView, String> {
    desk.near_places(&grid, km)
}

/// How often the log has each part of the world at this hour.
#[tauri::command(async)]
fn chance_map(desk: State<'_, Arc<Desk>>, season: bool) -> Result<chances::ChanceMap, String> {
    desk.chance_map(season, desk::now_ms())
}

/// Say which antenna is in use. It switches nothing.
#[tauri::command(async)]
fn use_antenna(desk: State<'_, Arc<Desk>>, name: String) -> Result<(), String> {
    desk.use_antenna(&name, desk::now_ms())
}

#[tauri::command(async)]
fn antenna_in_use(desk: State<'_, Arc<Desk>>) -> Result<Option<String>, String> {
    desk.antenna(desk::now_ms())
}

/// Two antennas, by how strongly the same stations received each.
#[tauri::command(async)]
fn compare_antennas(
    desk: State<'_, Arc<Desk>>,
    first: String,
    second: String,
) -> Result<antennas::AntennasView, String> {
    desk.compare_antennas(&first, &second, desk::now_ms())
}

#[tauri::command(async)]
fn forget_antennas(desk: State<'_, Arc<Desk>>) -> Result<(), String> {
    desk.forget_antennas()
}

/// Which band to try for a place, from this log and the kept reports.
#[tauri::command(async)]
fn best_bands(
    desk: State<'_, Arc<Desk>>,
    to: String,
    season: bool,
) -> Result<chances::ChancesView, String> {
    desk.best_bands(&to, season, desk::now_ms())
}

#[tauri::command(async)]
fn outings(desk: State<'_, Arc<Desk>>) -> Result<Vec<desk::OutingRow>, String> {
    desk.outings()
}

#[tauri::command(async)]
fn export_outings(
    desk: State<'_, Arc<Desk>>,
    chosen: Vec<desk::OutingId>,
    folder: PathBuf,
) -> Result<String, String> {
    desk.export_outings(&chosen, &folder)
}

#[tauri::command(async)]
fn summit_chases(
    desk: State<'_, Arc<Desk>>,
    from: i64,
    to: i64,
) -> Result<Vec<desk::ChaseRow>, String> {
    desk.summit_chases(from, to)
}

#[tauri::command(async)]
fn export_chases(
    desk: State<'_, Arc<Desk>>,
    lines: Vec<desk::ChaseLine>,
    path: PathBuf,
) -> Result<String, String> {
    desk.export_chases(&lines, &path)
}

#[tauri::command(async)]
fn export_final(
    desk: State<'_, Arc<Desk>>,
    live: State<'_, live::Live>,
    key_file: PathBuf,
    path: PathBuf,
) -> Result<String, String> {
    live.export_final(&desk, &key_file, &path)
}

#[tauri::command]
fn bus_view(link: State<'_, Link>) -> BusView {
    link.bus().view().clone()
}

/// What the spot list marks as needed.
#[tauri::command]
fn set_hunt(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    hunt: Hunt,
    own: Vec<OwnHunt>,
    sources: Vec<QslSource>,
) {
    desk.set_hunt(hunt, own, sources);
    renew_needs(&app);
}

/// Count only some contacts in awards, the scorecard and needed spots.
#[tauri::command(async)]
fn set_counted(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    counted: fathomlogger_core::Counted,
) -> Result<desk::CountedView, String> {
    let view = desk.set_counted(&counted)?;
    renew_needs(&app);
    Ok(view)
}

#[tauri::command]
fn set_bus_spots(app: tauri::AppHandle, link: State<'_, Link>, on: bool) {
    let view = {
        let mut bus = link.bus();
        bus.set_spots(on);
        bus.view().clone()
    };
    let _ = app.emit("bus", view);
}

#[tauri::command]
fn drop_draft(app: tauri::AppHandle, link: State<'_, Link>, id: String) {
    let mut bus = link.bus();
    bus.drop_draft(&id);
    let _ = app.emit("bus", bus.view());
}

#[tauri::command]
fn set_history(app: tauri::AppHandle, link: State<'_, Link>, on: bool) {
    let mut bus = link.bus();
    bus.set_history(on, desk::now_ms());
    let _ = app.emit("bus", bus.view());
}

#[tauri::command(async)]
fn activity(
    desk: State<'_, Arc<Desk>>,
    query: String,
    kind: String,
) -> Result<Vec<ActivityRow>, String> {
    desk.activity(&query, &kind, RECENT)
}

/// The heard stations of one day, to play back.
#[tauri::command(async)]
fn heard_day(desk: State<'_, Arc<Desk>>, from_ms: i64) -> Result<HeardDay, String> {
    desk.heard_day(from_ms)
}

#[tauri::command(async)]
fn forget_heard(desk: State<'_, Arc<Desk>>, query: String, kind: String) -> Result<usize, String> {
    desk.forget_heard(&query, &kind)
}

/// Ctrl+Enter on a spot. Asks the station to tune when a radio is open;
/// otherwise the page copies the frequency and nothing is sent.
#[tauri::command]
fn qsy(
    link: State<'_, Link>,
    holder: State<'_, Arc<holder::RadioHolder>>,
    freq_hz: u64,
    mode: Option<String>,
    call: String,
    target: Target,
) -> Qsy {
    if !link.bus().can_qsy() {
        if holder.tune(freq_hz, mode.as_deref().unwrap_or_default(), &call) {
            return Qsy::Program;
        }
        return Qsy::Copied;
    }
    let sent = link
        .requests
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .send(Request::Qsy {
            freq_hz: target.freq_hz,
            mode: target.mode,
            call,
        });
    if sent.is_ok() {
        Qsy::Sent
    } else {
        Qsy::Copied
    }
}

/// Tune a radio beside the one that the logger uses, for a scan on it.
#[tauri::command]
fn tune_other(link: State<'_, Link>, radio: String, call: String, target: Target) -> bool {
    if !link.bus().view().radios.iter().any(|r| r.name == radio) {
        return false;
    }
    let requests = link.requests.lock().unwrap_or_else(|p| p.into_inner());
    let asked = Request::TuneOther {
        radio,
        freq_hz: target.freq_hz,
        mode: target.mode,
        call,
    };
    requests.send(asked).is_ok()
}

/// Put a spot's station into a decoder program, after the operator chose to.
/// The program sends nothing by itself.
#[tauri::command]
fn fill_decoder(
    link: State<'_, Link>,
    program: String,
    call: String,
    grid: String,
) -> Result<(), String> {
    let id = fathomlogger_ipc::new_event_id();
    let request = link.bus().decoder_setup(id, &program, &call, &grid)?;
    link.requests
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .send(Request::Setup {
            request,
            asked: std::time::Instant::now(),
        })
        .map_err(|_| "the station link has ended".to_string())
}

/// Ask the station to point an antenna, after the operator chose to. The
/// logger moves nothing.
#[tauri::command]
fn point_antenna(
    link: State<'_, Link>,
    target: String,
    azimuth: f64,
    long_path: bool,
) -> Result<(), String> {
    let id = format!("fathomlogger-point-{}", desk::now_ms());
    let request = link.bus().point_request(id, &target, azimuth, long_path)?;
    link.requests
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .send(Request::Point {
            request,
            asked: std::time::Instant::now(),
        })
        .map_err(|_| "No station is running that could point an antenna".into())
}

/// Say to the other apps which station the operator picked. Without a station
/// nobody hears it.
#[tauri::command]
fn station_picked(link: State<'_, Link>, call: String, grid: String, freq_hz: Option<u64>) {
    let selection = fathomlogger_ipc::Selection {
        call,
        grid,
        freq_hz,
        ..Default::default()
    };
    let requests = link.requests.lock().unwrap_or_else(|p| p.into_inner());
    let _ = requests.send(Request::Picked { selection });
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

/// Show one in the file manager. The page can only name an entry of the list.
#[tauri::command(async)]
fn show_recording(app: tauri::AppHandle, id: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let found = fathom_recordings::find(&recordings_dir()?, &id).map_err(|e| e.to_string())?;
    app.opener()
        .reveal_item_in_dir(found.recording.file)
        .map_err(|e| e.to_string())
}

/// Keep the window above the others, or not.
#[tauri::command]
fn set_on_top(window: tauri::WebviewWindow, on: bool) -> Result<(), String> {
    window.set_always_on_top(on).map_err(|e| e.to_string())
}

/// Bring the window to the front, for a station that was picked in another app.
#[tauri::command]
fn come_forward(window: tauri::WebviewWindow) -> Result<(), String> {
    window.set_focus().map_err(|e| e.to_string())
}

/// A function key: ask the station to send a CW or digital message or play a
/// recorded one. `mode` is the one a digital message is meant for. The logger keys nothing; the app that sends for the station owner
/// takes the lease.
#[tauri::command]
fn send_message(
    link: State<'_, Link>,
    radio: Option<String>,
    kind: fathomlogger_ipc::MessageKind,
    text: String,
    label: String,
    wpm: Option<u16>,
    mode: Option<String>,
) -> MessageSent {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let id = format!(
        "fathomlogger-{}-{}",
        desk::now_ms(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let request = link
        .bus()
        .message_request(radio.as_deref(), id, kind, &text, &label, wpm);
    let request = match request {
        Ok(request) => fathomlogger_ipc::MessageRequest {
            mode: mode.unwrap_or_default().trim().to_string(),
            ..request
        },
        Err(why) => return why,
    };
    if let Some(problem) = request.problem() {
        let problem = problem.to_string();
        return MessageSent::Refused { problem };
    }
    let request_id = request.request_id.clone();
    link.bus().asked(&request_id);
    let sent = link
        .requests
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .send(Request::Message {
            radio,
            request,
            asked: std::time::Instant::now(),
        });
    match sent {
        Ok(()) => MessageSent::Sent { request_id },
        Err(_) => MessageSent::NoStation,
    }
}

/// Tell the other apps which contest this is. It keys and tunes nothing.
#[tauri::command]
fn tell_contest(
    link: State<'_, Link>,
    contest: String,
    exchange: String,
    unassisted: bool,
) -> Result<(), String> {
    link.bus().set_contest(fathomlogger_ipc::ContestState {
        contest,
        exchange,
        unassisted,
        client: String::new(),
    })
}

/// The stations of the window's list, for the waterfalls of the other apps.
#[tauri::command]
fn set_markers(
    link: State<'_, Link>,
    markers: Vec<fathomlogger_ipc::BandMarker>,
) -> Result<(), String> {
    link.bus().set_markers(fathomlogger_ipc::BandMarkers {
        markers,
        client: String::new(),
    })
}

/// Arm voice keying at the program that sends the operator's voice, keep it
/// armed, or switch it off. The logger keys nothing.
#[tauri::command(async)]
fn arm_vox(
    link: State<'_, Link>,
    voice: State<'_, Arc<voice::Voice>>,
    on: bool,
    renew: bool,
    operator: String,
    by_hand: bool,
    talk: bool,
) -> Result<(), String> {
    if talk && !link.bus().vox_on() {
        // The speaker is silent before the microphone is on the air.
        voice.hush(std::time::Duration::from_secs(1));
        thread::sleep(std::time::Duration::from_millis(80));
    }
    let how = if on && !renew {
        // This computer is silent first, or the microphone would send it.
        voice.hush(std::time::Duration::from_secs(3));
        thread::sleep(std::time::Duration::from_millis(150));
        let arm = voice.vox(&operator)?;
        Some(fathomlogger_ipc::VoxArm { by_hand, ..arm })
    } else {
        None
    };
    let Some(arm) = link.bus().vox(on, how, talk)? else {
        return Ok(());
    };
    link.requests
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .send(Request::Vox {
            arm,
            asked: std::time::Instant::now(),
        })
        .map_err(|_| "no station on this computer".to_string())
}

/// Give the message `request_id` another text while it waits or is on the
/// air. It never starts one: the app that sends decides, and tells what goes
/// out. False when it was not handed to the station.
#[tauri::command]
fn change_message(
    link: State<'_, Link>,
    radio: Option<String>,
    request_id: String,
    text: String,
) -> Result<bool, String> {
    let change = fathomlogger_ipc::MessageChange {
        request_id,
        text,
        client: String::new(),
    };
    if let Some(problem) = change.problem() {
        return Err(problem.into());
    }
    if !link.bus().can_message() {
        return Ok(false);
    }
    Ok(link
        .requests
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .send(Request::ChangeMessage { radio, change })
        .is_ok())
}

/// Esc while a message may be playing: stop it, or with no id every message
/// the logger asked for. True when the stop was handed to the station.
#[tauri::command]
fn stop_messages(link: State<'_, Link>, request_id: Option<String>) -> bool {
    if !link.bus().can_message() {
        return false;
    }
    link.requests
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .send(Request::StopMessage {
            request_id: request_id.unwrap_or_default(),
        })
        .is_ok()
}

#[tauri::command]
async fn connect_cluster(
    app: tauri::AppHandle,
    endpoint: String,
    login: String,
    kind: cluster::Kind,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let link = app.state::<Link>();
        let desk = app.state::<Arc<Desk>>().inner().clone();
        let handle = app.clone();
        app.state::<cluster::Cluster>().connect(
            &endpoint,
            &login,
            kind,
            link.bus.clone(),
            move |b| {
                bus::keep_heard(b, &desk);
                bus::mark_dupes(b, &desk);
                let _ = handle.emit("bus", b.view());
            },
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn disconnect_cluster(
    app: tauri::AppHandle,
    link: State<'_, Link>,
    cluster: State<'_, cluster::Cluster>,
    session: u32,
) {
    cluster.disconnect(Some(session), &link.bus, |b| {
        let _ = app.emit("bus", b.view());
    });
}

/// Send the operator's own spots to this cluster from now on.
#[tauri::command]
fn post_to_cluster(
    app: tauri::AppHandle,
    link: State<'_, Link>,
    cluster: State<'_, cluster::Cluster>,
    session: u32,
) -> Result<(), String> {
    cluster.post_to(session, &link.bus, |b| {
        let _ = app.emit("bus", b.view());
    })
}

#[tauri::command]
async fn post_spot(
    session: u32,
    app: tauri::AppHandle,
    call: String,
    freq_hz: u64,
    note: String,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<cluster::Cluster>()
            .post(session, &call, freq_hz, &note)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn clear_spots(app: tauri::AppHandle, link: State<'_, Link>) {
    let mut b = link.bus();
    b.clear_spots();
    let _ = app.emit("bus", b.view());
}

#[tauri::command]
fn script_status(script: State<'_, script::Script>) -> script::ScriptView {
    script.view()
}

/// Ask the operator for the script in the system's own dialog. The page
/// cannot name a file.
#[tauri::command(async)]
fn log_files(desk: State<'_, Arc<Desk>>) -> Result<logfiles::FilesView, String> {
    desk.log_files_view(String::new())
}

/// Read, unload, forget or add from a log file, or change when it is read.
#[tauri::command(async)]
fn change_log_file(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    file: logfiles::LogFile,
    act: String,
) -> Result<logfiles::FilesView, String> {
    let said = match act.as_str() {
        "keep" => desk.keep_log_file(file).map(|()| String::new()),
        "load" => desk.load_log_file(&file.path),
        "unload" => desk
            .unload_log_file(&file.path, false)
            .map(|()| String::new()),
        "forget" => desk
            .unload_log_file(&file.path, true)
            .map(|()| String::new()),
        "add" => desk.add_from_log_file(&file.path),
        _ => Err("unknown action".into()),
    }?;
    renew_needs(&app);
    desk.log_files_view(said)
}

/// Fetch the whole logbook that QRZ or Club Log keeps, as a copy beside the log.
#[tauri::command(async)]
fn fetch_logbook(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    uploads: State<'_, uploads::Uploads>,
    service: SyncTarget,
) -> Result<logfiles::FilesView, String> {
    let Ok(_one) = uploads.sending.try_lock() else {
        return Err("another transfer is running".into());
    };
    let (account, secret) = uploads.login(service)?;
    let got = services::logbook(service, &login(&account, &secret));
    let said = desk.take_logbook(service, got)?;
    renew_needs(&app);
    desk.log_files_view(said)
}

/// Read the log files due at a moment. Null when none was.
#[tauri::command(async)]
fn read_log_files(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    moment: logfiles::Moment,
) -> Result<Option<logfiles::FilesView>, String> {
    let (any, said) = desk.read_due_log_files(moment);
    if !any {
        return Ok(None);
    }
    renew_needs(&app);
    desk.log_files_view(said.join(". ")).map(Some)
}

#[tauri::command(async)]
fn set_backup(
    desk: State<'_, Arc<Desk>>,
    on: bool,
    folder: Option<PathBuf>,
) -> Result<logfiles::FilesView, String> {
    desk.set_backup(on, folder)?;
    desk.log_files_view(String::new())
}

/// Who heard `call` in the last hour, each with the band.
#[tauri::command(async)]
fn heard_me(
    desk: State<'_, Arc<Desk>>,
    call: String,
) -> Result<std::collections::BTreeSet<(String, String)>, String> {
    desk.heard_me(&call, desk::now_ms() - 3_600_000)
}

/// The DXCC entities in which `call` was heard in the last hour, with the band
/// and the number of stations.
#[tauri::command(async)]
fn heard_in(desk: State<'_, Arc<Desk>>, call: String) -> Result<Vec<(u16, String, usize)>, String> {
    desk.heard_in(&call, desk::now_ms() - 3_600_000)
}

/// Who heard `call` in the last so many minutes, a day at most, from the kept
/// reports.
#[tauri::command(async)]
fn heard_where(
    desk: State<'_, Arc<Desk>>,
    call: String,
    minutes: u32,
) -> Result<Vec<reception::HeardWhere>, String> {
    let since = desk::now_ms() - i64::from(minutes.min(1_440)) * 60_000;
    desk.heard_where(&call, since)
}

/// The names the operator's own lists have for parks and summits.
#[tauri::command(async)]
fn place_names(
    desk: State<'_, Arc<Desk>>,
    references: std::collections::BTreeSet<String>,
) -> std::collections::BTreeMap<String, String> {
    let named = desk.place_names(references);
    named.into_iter().map(|(r, (name, _))| (r, name)).collect()
}

/// Ask the park site, and show what it has.
fn fetch_parks(app: &tauri::AppHandle) {
    if net::is_off() {
        return;
    }
    let now = desk::now_ms();
    if let Some(update) = app.state::<Arc<parks::Parks>>().fetch(now) {
        show_site(app, SpotSource::Pota, update, now);
    }
}

/// Ask the WWFF site, and show what it has.
fn fetch_flora(app: &tauri::AppHandle) {
    if net::is_off() {
        return;
    }
    let now = desk::now_ms();
    if let Some(update) = app.state::<Arc<flora::Flora>>().fetch(now) {
        show_site(app, SpotSource::Wwff, update, now);
    }
}

fn show_site(app: &tauri::AppHandle, source: SpotSource, update: parks::Update, now: i64) {
    let desk = app.state::<Arc<Desk>>();
    let link = app.state::<Link>();
    let mut bus = link.bus();
    if bus.site_spots(source, update, now) {
        bus::keep_heard(&mut bus, &desk);
        bus::mark_dupes(&mut bus, &desk);
        let _ = app.emit("bus", bus.view());
    }
}

/// Switch the park site on or off. The first answer comes in its own time.
#[tauri::command]
fn set_parks(
    app: tauri::AppHandle,
    link: State<'_, Link>,
    parks: State<'_, Arc<parks::Parks>>,
    on: bool,
) {
    let was = parks.is_on();
    parks.set(on);
    {
        let mut bus = link.bus();
        bus.set_parks(on);
        let _ = app.emit("bus", bus.view());
    }
    if on && !was {
        thread::spawn(move || fetch_parks(&app));
    }
}

/// Switch the WWFF site on or off. The first answer comes in its own time.
#[tauri::command]
fn set_flora(
    app: tauri::AppHandle,
    link: State<'_, Link>,
    flora: State<'_, Arc<flora::Flora>>,
    on: bool,
) {
    let was = flora.is_on();
    flora.set(on);
    {
        let mut bus = link.bus();
        bus.set_flora(on);
        let _ = app.emit("bus", bus.view());
    }
    if on && !was {
        thread::spawn(move || fetch_flora(&app));
    }
}

#[tauri::command]
fn flora_feed(flora: State<'_, Arc<flora::Flora>>) -> flora::FloraView {
    flora.view()
}

#[tauri::command]
fn parks_feed(parks: State<'_, Arc<parks::Parks>>) -> parks::ParksView {
    parks.view(desk::now_ms())
}

/// The latest messages from decoder programs, for a page that has just opened.
#[tauri::command]
fn recent_decodes(link: State<'_, Link>) -> Vec<bus::DecodeRow> {
    link.bus().recent_decodes()
}

type Phones<'a> = State<'a, Arc<phone::Phone>>;

#[tauri::command]
fn phones(phone: Phones<'_>) -> Vec<phone::PhoneView> {
    phone.view()
}

#[tauri::command]
fn set_phone(
    phone: Phones<'_>,
    service: phone::Service,
    on: bool,
    feeds: phone::Feeds,
) -> Result<Vec<phone::PhoneView>, String> {
    phone.set(service, on, feeds)?;
    Ok(phone.view())
}

#[tauri::command(async)]
fn set_phone_account(
    phone: Phones<'_>,
    service: phone::Service,
    account: phone::Account,
) -> Result<Vec<phone::PhoneView>, String> {
    phone.set_account(service, account)?;
    Ok(phone.view())
}

#[tauri::command(async)]
fn forget_phone(
    phone: Phones<'_>,
    service: phone::Service,
) -> Result<Vec<phone::PhoneView>, String> {
    phone.forget(service)?;
    Ok(phone.view())
}

#[tauri::command(async)]
fn test_phone(phone: Phones<'_>, service: phone::Service) -> Result<Vec<phone::PhoneView>, String> {
    phone.test(service)?;
    Ok(phone.view())
}

/// Tell the phones and the station's list of changes about spots that
/// alerted. The page does not wait.
#[tauri::command]
fn alert_phones(phone: Phones<'_>, link: State<'_, Link>, text: String, lines: Vec<phone::Line>) {
    let phone = Arc::clone(&phone);
    let now = desk::now_ms();
    // Only while there is a station: what waits for one would be old news.
    if link.bus().view().connected && !text.trim().is_empty() {
        let activity = bus::line_for_station("alert", "spotted", &text, now);
        let requests = link.requests.lock().unwrap_or_else(|p| p.into_inner());
        let _ = requests.send(Request::Tell { activity });
    }
    phone.alert(&lines, now);
    thread::spawn(move || phone.flush(now));
}

#[tauri::command]
fn lists(desk: State<'_, Arc<Desk>>) -> Vec<lists::ListView> {
    desk.lists.view()
}

/// Look again at where spotted stations are at home.
fn renew_homes(app: &tauri::AppHandle, link: &Link, call: Option<&str>) {
    let view = {
        let mut bus = link.bus();
        if !bus.renew_homes(call, desk::now_ms()) {
            return;
        }
        bus.view().clone()
    };
    let _ = app.emit("bus", view);
}

#[tauri::command(async)]
fn fetch_list(
    app: tauri::AppHandle,
    link: State<'_, Link>,
    desk: State<'_, Arc<Desk>>,
    kind: lists::Kind,
) -> Result<Vec<lists::ListView>, String> {
    desk.lists.fetch(kind, desk::now_ms())?;
    renew_homes(&app, &link, None);
    Ok(desk.lists.view())
}

/// Take a list from a file the operator picks.
#[tauri::command(async)]
fn read_list(
    app: tauri::AppHandle,
    link: State<'_, Link>,
    desk: State<'_, Arc<Desk>>,
    kind: lists::Kind,
) -> Result<Vec<lists::ListView>, String> {
    use tauri_plugin_dialog::DialogExt;
    let picked = app
        .dialog()
        .file()
        .set_title("The list, as its site gives it")
        .blocking_pick_file();
    if let Some(file) = picked {
        let file = file.into_path().map_err(|e| e.to_string())?;
        desk.lists.read(kind, &file, desk::now_ms())?;
        desk.lists_changed();
        renew_needs(&app);
        renew_homes(&app, &link, None);
    }
    Ok(desk.lists.view())
}

#[tauri::command(async)]
fn forget_list(
    app: tauri::AppHandle,
    link: State<'_, Link>,
    desk: State<'_, Arc<Desk>>,
    kind: lists::Kind,
) -> Result<Vec<lists::ListView>, String> {
    desk.lists.forget(kind)?;
    desk.lists_changed();
    renew_needs(&app);
    renew_homes(&app, &link, None);
    Ok(desk.lists.view())
}

#[tauri::command]
fn keep_list_fresh(
    desk: State<'_, Arc<Desk>>,
    kind: lists::Kind,
    on: bool,
) -> Result<Vec<lists::ListView>, String> {
    desk.lists.set_fresh(kind, on)?;
    Ok(desk.lists.view())
}

/// Open Club Log's page for card requests in the browser. The page can name
/// only a call, never an address.
#[tauri::command]
fn ask_for_card(app: tauri::AppHandle, call: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let call = fathomlogger_core::Callsign::parse(&call).map_err(|e| e.to_string())?;
    let page = format!(
        "https://clublog.org/logsearch/{}",
        call.as_str().replace('/', "%2F")
    );
    app.opener()
        .open_url(page, None::<&str>)
        .map_err(|e| e.to_string())
}

/// What the lists say of each call.
#[tauri::command]
fn members(
    desk: State<'_, Arc<Desk>>,
    calls: Vec<String>,
) -> std::collections::HashMap<String, lists::Member> {
    desk.lists.members(&calls)
}

#[tauri::command]
fn place(desk: State<'_, Arc<Desk>>, reference: String) -> Option<lists::Place> {
    desk.lists.place(&reference, &desk::now().0.to_adif())
}

#[tauri::command(async)]
fn fetch_reception(
    desk: State<'_, Arc<Desk>>,
    reception: State<'_, reception::Reception>,
    call: String,
    side: reception::Side,
) -> Result<reception::Fetched, String> {
    reception.fetch(&desk, &call, side)
}

#[tauri::command(async)]
fn heard_around(
    reception: State<'_, reception::Reception>,
    grid: String,
) -> Result<reception::Around, String> {
    reception.around(&grid)
}

/// What the help page says about this app.
#[derive(serde::Serialize)]
struct Facts {
    version: &'static str,
    os: &'static str,
    arch: &'static str,
    contacts: usize,
    path: String,
}

#[tauri::command(async)]
fn facts(desk: State<'_, Arc<Desk>>) -> Result<Facts, String> {
    Ok(Facts {
        version: env!("CARGO_PKG_VERSION"),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        contacts: desk.size()?,
        path: desk.info()?.path,
    })
}

#[tauri::command(async)]
fn show_log_file(app: tauri::AppHandle, desk: State<'_, Arc<Desk>>) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .reveal_item_in_dir(desk.info()?.path)
        .map_err(|e| e.to_string())
}

/// Save the support report that the operator has read, where they chose.
#[tauri::command(async)]
fn save_report(text: String, path: PathBuf) -> Result<String, String> {
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path.display().to_string())
}

#[tauri::command]
fn is_offline() -> bool {
    net::is_off()
}

/// Keep off the internet, or go back to it. Every window hears of it.
#[tauri::command(async)]
fn set_offline(
    app: tauri::AppHandle,
    switch: State<'_, net::Switch>,
    link: State<'_, Link>,
    cluster: State<'_, cluster::Cluster>,
    off: bool,
) -> Result<(), String> {
    let done = switch.set(off);
    if net::is_off() {
        cluster.disconnect(None, &link.bus, |b| {
            let _ = app.emit("bus", b.view());
        });
    } else {
        // Each does nothing while it is off.
        let app = app.clone();
        thread::spawn(move || {
            fetch_parks(&app);
            fetch_flora(&app);
        });
    }
    let _ = app.emit("offline", net::is_off());
    done
}

#[tauri::command(async)]
fn space_weather(sky: State<'_, sky::Sky>) -> Result<sky::Weather, String> {
    sky.weather()
}

#[tauri::command(async)]
fn aurora(sky: State<'_, sky::Sky>) -> Result<sky::Aurora, String> {
    sky.aurora()
}

#[tauri::command(async)]
fn radar(sky: State<'_, sky::Sky>) -> Result<radar::Radar, String> {
    sky.radar()
}

#[tauri::command(async)]
fn usable_frequency(sky: State<'_, sky::Sky>) -> Result<muf::Usable, String> {
    sky.usable()
}

#[tauri::command(async)]
fn sun(sky: State<'_, sky::Sky>, view: String) -> Result<sky::Sun, String> {
    sky.sun(&view)
}

/// A piece of the street map. None while it is not here and may not be asked for.
#[tauri::command(async)]
fn street_tile(
    streets: State<'_, streets::Streets>,
    z: u8,
    x: u32,
    y: u32,
) -> Result<tauri::ipc::Response, String> {
    let ask = !net::is_off();
    streets
        .tile(
            services::agent(),
            streets::FROM,
            ask,
            (z, x, y),
            desk::now_ms(),
        )
        .map(tauri::ipc::Response::new)
}

#[tauri::command(async)]
fn streets(streets: State<'_, streets::Streets>) -> Result<streets::View, String> {
    streets.view()
}

#[tauri::command(async)]
fn keep_streets(
    streets: State<'_, streets::Streets>,
    name: String,
    bounds: streets::Bounds,
) -> Result<streets::Ended, String> {
    net::allowed()?;
    streets.keep(
        services::agent(),
        streets::FROM,
        &name,
        bounds,
        desk::now_ms(),
    )
}

#[tauri::command(async)]
fn complete_streets(
    streets: State<'_, streets::Streets>,
    id: i64,
) -> Result<streets::Ended, String> {
    net::allowed()?;
    streets.complete(services::agent(), streets::FROM, id, desk::now_ms())
}

#[tauri::command]
fn stop_streets(streets: State<'_, streets::Streets>) {
    streets.stop();
}

#[tauri::command(async)]
fn forget_streets(streets: State<'_, streets::Streets>, id: Option<i64>) -> Result<(), String> {
    streets.forget(id)
}

#[tauri::command]
fn contest_log(log: State<'_, Arc<contestlog::ContestLog>>) -> contestlog::View {
    log.view()
}

#[tauri::command]
fn set_contest_log(
    log: State<'_, Arc<contestlog::ContestLog>>,
    settings: contestlog::Settings,
) -> Result<contestlog::View, String> {
    log.set(settings)?;
    Ok(log.view())
}

#[tauri::command]
fn radio_holder(holder: State<'_, Arc<holder::RadioHolder>>) -> holder::View {
    holder.view()
}

#[tauri::command]
fn set_radio_holder(
    app: tauri::AppHandle,
    link: State<'_, Link>,
    holder: State<'_, Arc<holder::RadioHolder>>,
    settings: holder::Settings,
) -> Result<holder::View, String> {
    holder.set(settings)?;
    let mut bus = link.bus();
    if bus.set_holder(holder.holder(), None) {
        let _ = app.emit("bus", bus.view().clone());
    }
    Ok(holder.view())
}

#[tauri::command]
fn programs(desk: State<'_, Arc<Desk>>) -> Vec<relay::ProgramView> {
    desk.relay.view()
}

#[tauri::command]
fn set_programs(
    desk: State<'_, Arc<Desk>>,
    programs: Vec<relay::Program>,
) -> Result<Vec<relay::ProgramView>, String> {
    desk.relay.set(programs)?;
    Ok(desk.relay.view())
}

#[tauri::command(async)]
fn tell_again(desk: State<'_, Arc<Desk>>, address: String) -> Result<String, String> {
    desk.tell_again(&address)
}

#[tauri::command(async)]
fn backup_problem(desk: State<'_, Arc<Desk>>) -> Option<String> {
    desk.backup_problem()
}

#[tauri::command(async)]
fn restore_backup(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
) -> Result<logfiles::FilesView, String> {
    let said = desk.restore_backup()?;
    renew_needs(&app);
    desk.log_files_view(said)
}

/// Put the log and what goes with it on a stick, for a spare computer.
#[tauri::command(async)]
fn make_recovery(
    desk: State<'_, Arc<Desk>>,
    wish: recovery::Wish,
) -> Result<recovery::Recovery, String> {
    recovery::make(&desk, &wish, desk::now_ms())
}

#[tauri::command(async)]
fn check_recovery(
    desk: State<'_, Arc<Desk>>,
    folder: PathBuf,
) -> Result<recovery::Recovery, String> {
    recovery::check(&desk, &folder)
}

#[tauri::command(async)]
fn take_recovery(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    folder: PathBuf,
    countries: bool,
) -> Result<recovery::Taken, String> {
    let taken = recovery::take(&desk, &folder, countries)?;
    renew_needs(&app);
    Ok(taken)
}

/// What is known about a call without asking anybody.
#[tauri::command(async)]
fn known_station(desk: State<'_, Arc<Desk>>, call: String) -> Option<lookup::Found> {
    desk.lookups.known(&call, desk.sent_before(&call).as_ref())
}

/// Ask the lookup services the operator switched on.
#[tauri::command(async)]
fn look_up(
    app: tauri::AppHandle,
    desk: State<'_, Arc<Desk>>,
    link: State<'_, Link>,
    call: String,
    again: bool,
) -> Result<lookup::Found, String> {
    let history = desk.sent_before(&call);
    let found = desk
        .lookups
        .look_up(&call, history.as_ref(), again, desk::now_ms());
    // The answer may settle which county a spotted station lives in.
    renew_homes(&app, &link, Some(&call));
    found
}

#[tauri::command]
fn lookup_settings(desk: State<'_, Arc<Desk>>) -> lookup::SettingsView {
    desk.lookups.settings()
}

#[tauri::command]
fn set_lookup(
    desk: State<'_, Arc<Desk>>,
    settings: lookup::Settings,
) -> Result<lookup::SettingsView, String> {
    desk.lookups.choose(settings)?;
    Ok(desk.lookups.settings())
}

/// Save an account, or forget it when there is no secret. The secret is never
/// handed back to the page.
#[tauri::command(async)]
fn set_lookup_account(
    desk: State<'_, Arc<Desk>>,
    source: lookup::Source,
    user: String,
    secret: Option<String>,
) -> Result<lookup::SettingsView, String> {
    match secret {
        Some(secret) => desk.lookups.set_account(source, &user, &secret)?,
        None => desk.lookups.forget_account(source)?,
    }
    Ok(desk.lookups.settings())
}

#[tauri::command(async)]
fn check_lookup(desk: State<'_, Arc<Desk>>, source: lookup::Source) -> Result<String, String> {
    let own = desk.info()?.profile.map(|p| p.call).unwrap_or_default();
    if own.is_empty() {
        return Err("set your callsign first".into());
    }
    desk.lookups.check(source, &own)
}

#[tauri::command(async)]
fn clear_lookups(desk: State<'_, Arc<Desk>>) -> Result<lookup::SettingsView, String> {
    desk.lookups.clear()?;
    Ok(desk.lookups.settings())
}

#[tauri::command]
fn lotw_settings(uploads: State<'_, uploads::Uploads>) -> uploads::LotwView {
    uploads.lotw()
}

#[tauri::command]
fn set_lotw(
    uploads: State<'_, uploads::Uploads>,
    location: String,
    call: String,
) -> Result<uploads::LotwView, String> {
    uploads.set_lotw(&location, &call)?;
    Ok(uploads.lotw())
}

/// Name the TQSL station location for another call. An empty one drops it.
#[tauri::command]
fn set_lotw_place(
    uploads: State<'_, uploads::Uploads>,
    location: String,
    call: String,
) -> Result<uploads::LotwView, String> {
    uploads.set_place(&location, &call)?;
    Ok(uploads.lotw())
}

#[tauri::command(async)]
fn choose_tqsl(
    app: tauri::AppHandle,
    uploads: State<'_, uploads::Uploads>,
) -> Result<uploads::LotwView, String> {
    use tauri_plugin_dialog::DialogExt;
    let picked = app
        .dialog()
        .file()
        .set_title("The TQSL program")
        .blocking_pick_file();
    if let Some(file) = picked {
        uploads.choose_tqsl(file.into_path().map_err(|e| e.to_string())?)?;
    }
    Ok(uploads.lotw())
}

/// Send what waits for LoTW, when the operator asks.
#[tauri::command(async)]
fn send_lotw(
    desk: State<'_, Arc<Desk>>,
    uploads: State<'_, uploads::Uploads>,
) -> Result<String, String> {
    sending::send_now(&desk, &uploads, SyncTarget::Lotw)
}

#[tauri::command]
fn auto_send(uploads: State<'_, uploads::Uploads>) -> Vec<uploads::AutoView> {
    uploads.auto()
}

#[tauri::command]
fn set_auto_send(
    uploads: State<'_, uploads::Uploads>,
    target: SyncTarget,
    on: bool,
) -> Result<Vec<uploads::AutoView>, String> {
    uploads.set_auto(target, on)?;
    Ok(uploads.auto())
}

#[tauri::command(async)]
fn unsent(desk: State<'_, Arc<Desk>>, target: SyncTarget) -> Result<Vec<desk::Unsent>, String> {
    desk.unsent(target, 500)
}

#[tauri::command(async)]
fn export_unsent(
    desk: State<'_, Arc<Desk>>,
    target: SyncTarget,
    path: PathBuf,
) -> Result<desk::Exported, String> {
    desk.export_unsent(target, &path)
}

#[tauri::command(async)]
fn mark_sent(
    desk: State<'_, Arc<Desk>>,
    target: SyncTarget,
    ids: Vec<i64>,
) -> Result<Vec<TargetView>, String> {
    desk.mark_sent(target, &ids)
}

#[tauri::command]
fn service_accounts(uploads: State<'_, uploads::Uploads>) -> Vec<uploads::AccountView> {
    uploads.accounts()
}

/// Save an account. The secret goes to the system's password store and is
/// never handed back to the page.
#[tauri::command(async)]
fn set_account(
    uploads: State<'_, uploads::Uploads>,
    target: SyncTarget,
    call: String,
    nickname: String,
    secret: String,
) -> Result<Vec<uploads::AccountView>, String> {
    uploads.set_account(target, &call, &nickname, &secret)?;
    Ok(uploads.accounts())
}

/// Save the account of another call, or drop it when `secret` is null.
#[tauri::command(async)]
fn set_other_account(
    uploads: State<'_, uploads::Uploads>,
    target: SyncTarget,
    call: String,
    secret: Option<String>,
) -> Result<Vec<uploads::AccountView>, String> {
    match secret {
        Some(secret) => uploads.add_account(target, &call, &secret)?,
        None => uploads.drop_account(target, &call)?,
    }
    Ok(uploads.accounts())
}

#[tauri::command(async)]
fn forget_account(
    uploads: State<'_, uploads::Uploads>,
    target: SyncTarget,
) -> Result<Vec<uploads::AccountView>, String> {
    uploads.forget(target)?;
    Ok(uploads.accounts())
}

/// Ask a service whether it knows the account, sending no contact.
#[tauri::command(async)]
fn check_account(
    uploads: State<'_, uploads::Uploads>,
    target: SyncTarget,
) -> Result<String, String> {
    let (account, secret) = uploads.login(target)?;
    services::check(target, &login(&account, &secret))
}

fn login<'a>(account: &'a uploads::Account, secret: &'a str) -> services::Login<'a> {
    services::Login {
        call: &account.call,
        secret,
        nickname: &account.nickname,
    }
}

/// Send what waits for a service, when the operator asks.
#[tauri::command(async)]
fn send_service(
    desk: State<'_, Arc<Desk>>,
    uploads: State<'_, uploads::Uploads>,
    target: SyncTarget,
) -> Result<String, String> {
    sending::send_now(&desk, &uploads, target)
}

#[tauri::command(async)]
fn choose_script(
    app: tauri::AppHandle,
    script: State<'_, script::Script>,
) -> Result<script::ScriptView, String> {
    use tauri_plugin_dialog::DialogExt;
    let picked = app
        .dialog()
        .file()
        .set_title("Script to start for alerts")
        .blocking_pick_file();
    match picked {
        Some(file) => script.choose(file.into_path().map_err(|e| e.to_string())?),
        None => Ok(script.view()),
    }
}

#[tauri::command]
fn forget_script(script: State<'_, script::Script>) -> Result<script::ScriptView, String> {
    script.forget()
}

#[tauri::command]
fn set_script(
    script: State<'_, script::Script>,
    on: bool,
    feeds: phone::Feeds,
) -> Result<script::ScriptView, String> {
    script.set(on, feeds)
}

#[tauri::command]
fn run_script(
    script: State<'_, script::Script>,
    roster: serde_json::Value,
    test: bool,
) -> Result<(), String> {
    script.run(&roster, test)
}

#[tauri::command]
fn voice_view(voice: State<'_, Arc<voice::Voice>>) -> voice::VoiceView {
    voice.view()
}

/// The voice sender that this window started, if it did.
#[tauri::command]
fn phone_sender(sender: State<'_, phonesender::PhoneSender>) -> phonesender::SenderView {
    sender.view()
}

/// Start the station's voice sender. It keys the radio when a message is asked for.
#[tauri::command(async)]
fn start_phone_sender(
    sender: State<'_, phonesender::PhoneSender>,
    voice: State<'_, Arc<voice::Voice>>,
    radio: State<'_, Arc<ChosenRadio>>,
    cards: phonesender::Cards,
) -> Result<phonesender::SenderView, String> {
    let messages = std::path::PathBuf::from(voice.view().messages);
    sender.start(&cards, &messages, radio.station()?)
}

#[tauri::command(async)]
fn stop_phone_sender(sender: State<'_, phonesender::PhoneSender>) -> phonesender::SenderView {
    sender.stop();
    sender.view()
}

#[tauri::command(async)]
fn voice_devices() -> Result<voice::Devices, String> {
    voice::devices()
}

/// Play an alert sound on the output that the operator chose.
#[tauri::command(async)]
fn play_sound(
    window: tauri::WebviewWindow,
    speaker: State<'_, speaker::Speaker>,
    voice: State<'_, Arc<voice::Voice>>,
    link: State<'_, Link>,
    output: String,
    data: String,
) -> Result<(), String> {
    // The card that recordings come from, and those that feed the transmitter.
    let mut radios = link.bus().station_out().to_vec();
    radios.push(voice.view().settings.radio);
    speaker.play(&voice::Cards, window.label(), &output, &radios, &data)
}

/// While `on`, no sound of this window is played, and one that plays ends.
#[tauri::command]
fn quiet_sounds(window: tauri::WebviewWindow, speaker: State<'_, speaker::Speaker>, on: bool) {
    speaker.quiet(window.label(), on);
}

#[tauri::command(async)]
fn set_voice(
    voice: State<'_, Arc<voice::Voice>>,
    settings: voice::Edit,
) -> Result<voice::VoiceView, String> {
    voice.set(settings)
}

/// Which radio the operator types for and which one sends, for the ears.
#[tauri::command]
fn voice_attend(voice: State<'_, Arc<voice::Voice>>, typed: usize, sends: Option<usize>) {
    voice.attend(typed, sends);
}

/// Record everything the radio gives until it is switched off.
#[tauri::command(async)]
fn set_voice_tape(
    voice: State<'_, Arc<voice::Voice>>,
    on: bool,
) -> Result<voice::VoiceView, String> {
    voice.set_tape(on, desk::now_ms())
}

#[tauri::command(async)]
fn set_voice_profile(
    voice: State<'_, Arc<voice::Voice>>,
    operator: String,
    profile: sound::Profile,
) -> Result<voice::VoiceView, String> {
    voice.set_profile(&operator, profile)
}

/// Pick the program that writes recordings down, or its speech model.
#[tauri::command(async)]
fn choose_voice_reader(
    app: tauri::AppHandle,
    voice: State<'_, Arc<voice::Voice>>,
    model: bool,
) -> Result<voice::VoiceView, String> {
    use tauri_plugin_dialog::DialogExt;
    let title = if model {
        "The speech model"
    } else {
        "The program that writes down speech"
    };
    match app.dialog().file().set_title(title).blocking_pick_file() {
        Some(file) => {
            let path = file.into_path().map_err(|e| e.to_string())?;
            voice.choose(Some(path), model)
        }
        None => Ok(voice.view()),
    }
}

#[tauri::command(async)]
fn forget_voice_reader(voice: State<'_, Arc<voice::Voice>>) -> Result<voice::VoiceView, String> {
    voice.choose(None, false)
}

#[tauri::command(async)]
fn voice_play(voice: State<'_, Arc<voice::Voice>>, play: voice::Play) -> Result<(), String> {
    voice.play(&play)
}

/// Stop playing and recording.
#[tauri::command]
fn voice_stop(voice: State<'_, Arc<voice::Voice>>) {
    voice.stop();
}

#[tauri::command]
fn voice_record(voice: State<'_, Arc<voice::Voice>>, operator: String) -> Result<(), String> {
    voice.record(&operator)
}

#[tauri::command(async)]
fn voice_messages(
    voice: State<'_, Arc<voice::Voice>>,
    operator: String,
) -> Result<Vec<voice::Message>, String> {
    voice.messages(&operator)
}

/// Save the take as a message, or delete a message.
#[tauri::command(async)]
fn voice_message(
    voice: State<'_, Arc<voice::Voice>>,
    operator: String,
    name: String,
    save: bool,
) -> Result<Vec<voice::Message>, String> {
    if save {
        voice.save_message(&operator, &name)
    } else {
        voice.drop_message(&operator, &name)
    }
}

#[tauri::command(async)]
fn voice_clips(voice: State<'_, Arc<voice::Voice>>) -> Vec<voice::Clip> {
    voice.clips()
}

#[tauri::command(async)]
fn keep_clip(
    voice: State<'_, Arc<voice::Voice>>,
    seconds: u32,
    about: voice::About,
) -> Result<voice::Clip, String> {
    voice.keep(seconds, about)
}

/// Keep a recording whatever its age, or let it go in time. Null deletes it.
#[tauri::command(async)]
fn change_clip(
    voice: State<'_, Arc<voice::Voice>>,
    id: String,
    keep: Option<bool>,
) -> Result<Vec<voice::Clip>, String> {
    match keep {
        Some(keep) => voice.hold_clip(&id, keep)?,
        None => voice.drop_clip(&id)?,
    }
    Ok(voice.clips())
}

#[tauri::command(async)]
fn read_out_clip(voice: State<'_, Arc<voice::Voice>>, id: String) -> Result<String, String> {
    voice.read_out(&id)
}

/// Whether an update may close the app now.
fn may_leave(app: &tauri::AppHandle) -> Result<(), String> {
    if app.state::<Link>().bus().vox_on() {
        return Err("Voice keying is on. Turn it off first.".into());
    }
    Ok(())
}

fn leave(app: &tauri::AppHandle) {
    // It unkeys the radio before it ends.
    app.state::<phonesender::PhoneSender>().stop();
    // Say goodbye to the station before the process ends.
    app.state::<live::Live>().stop();
    app.state::<screens::Wall>().stop();
    let link = app.state::<Link>();
    app.state::<cluster::Cluster>()
        .disconnect(None, &link.bus, |_| {});
    link.stop.store(true, Ordering::Relaxed);
    let thread = link.thread.lock().unwrap_or_else(|p| p.into_inner()).take();
    if let Some(thread) = thread {
        let _ = thread.join();
    }
    practice::clear();
}

/// Say why there is no window, in one that waits to be read: a program started
/// from its icon has no other place for it.
fn not_opened(why: &str) -> ! {
    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
    let said = format!(
        "FathomLogger cannot open its log, so it did not start. The log was not changed.\n\n{why}"
    );
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            let handle = app.handle().clone();
            app.dialog()
                .message(said)
                .title("FathomLogger")
                .kind(MessageDialogKind::Error)
                .show(move |_| handle.exit(1));
            Ok(())
        })
        .build(context());
    if let Ok(app) = app {
        app.run(|_, _| {});
    }
    std::process::exit(1)
}

fn context() -> tauri::Context {
    tauri::generate_context!()
}

fn main() {
    practice::choose();
    if practice::folder().is_none() {
        window::choose_instance();
    }
    let (path, only) = match practice::folder() {
        Some(folder) => (folder.join("logbook.sqlite"), None),
        None => window::logbook(
            fathomlogger_db::default_logbook_path()
                .expect("no config folder for the logbook; set FATHOMLOGGER_DB"),
        ),
    };
    // A copy that runs already has the log to itself until here.
    trail::start(&path);
    let desk = match Desk::open(&path) {
        Ok(desk) => Arc::new(desk),
        Err(err) => {
            eprintln!("cannot open the logbook: {err}");
            log::error!("cannot open the logbook: {err}");
            not_opened(&err);
        }
    };
    let mut bus = Bus::new(false);
    let homes = Arc::clone(&desk);
    bus.set_homes(Arc::new(move |call| homes.lookups.home(call)));
    let (requests, asked) = mpsc::channel();
    trail::bus(bus.view());
    let link = Link {
        bus: Arc::new(Mutex::new(bus)),
        requests: Mutex::new(requests),
        stop: Arc::new(AtomicBool::new(false)),
        thread: Mutex::new(None),
    };
    let newer = path.with_file_name("updates.json");
    let folder = path.with_file_name("");
    let app = tauri::Builder::default()
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_filename(window::state_file())
                // A panel's window has its place from the page.
                .with_filter(|label| label == "main")
                .build(),
        )
        .manage(window::Taken::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Downloaded::default())
        .manage(updates::Left::default())
        .manage(desk.clone())
        .manage(link)
        .manage(Arc::new(fathomlogger_ipc::chosen_radio(
            path.with_file_name("radio.json"),
        )))
        .manage(script::Script::open(
            path.with_file_name("alert-script.json"),
        ))
        .manage(Arc::new(contestlog::ContestLog::open(&path)))
        .manage(Arc::new(holder::RadioHolder::open(&path)))
        .manage(Arc::new(
            voice::Voice::open(&path).listed_in(fathom_recordings::library_dir()),
        ))
        .manage(uploads::Uploads::open(&path))
        .manage(Arc::new(phone::Phone::open(&path)))
        .manage(Arc::new(parks::Parks::default()))
        .manage(Arc::new(flora::Flora::default()))
        .manage(reception::Reception::default())
        .manage(sky::Sky::default())
        .manage(streets::Streets::open(&path))
        .manage(net::Switch::open(&path))
        .manage(cluster::Cluster::default())
        .manage(live::Live::default())
        .manage(speaker::Speaker::default())
        .manage(phonesender::PhoneSender::default())
        .manage(screens::Wall::open(&path))
        .setup(move |app| {
            window::open(app, folder, only)?;
            let handle = app.handle().clone();
            // A practice has no station, no other program, no sound card of a
            // radio and nothing to send.
            if practice::folder().is_some() {
                handle.manage(updates::start(handle.clone(), None));
                return Ok(());
            }
            let link = app.state::<Link>();
            let (bus, stop) = (link.bus.clone(), link.stop.clone());
            // Has the sound cards open while the voice panel is on.
            let listener = app.state::<Arc<voice::Voice>>().inner().clone();
            let (its_bus, its_stop) = (link.bus.clone(), link.stop.clone());
            thread::spawn(move || {
                let mut known = Vec::new();
                voice::Engine::new(listener.clone(), voice::Cards).run(|| {
                    let (now, vox) = {
                        let bus = its_bus.lock().unwrap_or_else(|p| p.into_inner());
                        (bus.station_out().to_vec(), bus.vox_on())
                    };
                    if vox {
                        listener.hush(std::time::Duration::from_secs(1));
                    }
                    if now != known {
                        listener.set_station(now.clone());
                        known = now;
                    }
                    !its_stop.load(Ordering::Relaxed)
                });
            });
            let sender = app.handle().clone();
            // Ends with the app. A run cut short is sent again next time.
            thread::spawn(move || {
                let mut auto = sending::Auto::default();
                loop {
                    thread::sleep(std::time::Duration::from_secs(30));
                    if net::is_off() {
                        continue;
                    }
                    let (desk, uploads) = (
                        sender.state::<Arc<Desk>>(),
                        sender.state::<uploads::Uploads>(),
                    );
                    auto.tick(&desk, &uploads, desk::now_ms());
                    if let Ok(targets) = desk.sync_status() {
                        trail::uploads(&targets);
                    }
                    sender.state::<Arc<phone::Phone>>().flush(desk::now_ms());
                    if let Some(kind) = desk.lists.due(desk::now_ms()) {
                        // Why it failed is kept for the window.
                        let _ = desk.lists.fetch(kind, desk::now_ms());
                    }
                }
            });
            let app = app.handle().clone();
            thread::spawn(move || {
                let desk = Arc::clone(&app.state::<Arc<Desk>>());
                let log = Arc::clone(&app.state::<Arc<contestlog::ContestLog>>());
                let stop = Arc::clone(&app.state::<Link>().stop);
                log.run(
                    &desk,
                    || stop.load(Ordering::Relaxed),
                    |told| {
                        let link = app.state::<Link>();
                        match told {
                            contestlog::Told::Said(said) => {
                                let _ = app.emit("logged", said);
                            }
                            contestlog::Told::Changed => renew_needs(&app),
                            contestlog::Told::Radio(rig) => {
                                let mut bus = link.bus();
                                if bus.set_contest_rig(rig) {
                                    let _ = app.emit("bus", bus.view().clone());
                                }
                            }
                        }
                    },
                );
            });
            let app = handle.clone();
            thread::spawn(move || {
                let desk = Arc::clone(&app.state::<Arc<Desk>>());
                let holder = Arc::clone(&app.state::<Arc<holder::RadioHolder>>());
                let stop = Arc::clone(&app.state::<Link>().stop);
                holder.run(
                    &desk,
                    || stop.load(Ordering::Relaxed),
                    |told| {
                        let link = app.state::<Link>();
                        match told {
                            contestlog::Told::Said(said) => {
                                let _ = app.emit("logged", said);
                            }
                            contestlog::Told::Changed => renew_needs(&app),
                            contestlog::Told::Radio(rig) => {
                                let mut bus = link.bus();
                                if bus.set_holder(holder.holder(), rig) {
                                    let _ = app.emit("bus", bus.view().clone());
                                }
                            }
                        }
                    },
                );
            });
            handle.manage(updates::start(handle.clone(), Some(newer)));
            let parks = handle.clone();
            thread::spawn(move || loop {
                thread::sleep(std::time::Duration::from_millis(parks::EVERY_MS as u64));
                fetch_parks(&parks);
                fetch_flora(&parks);
            });
            let radio = Arc::clone(&handle.state::<Arc<ChosenRadio>>());
            let thread = thread::spawn(move || {
                let log = desk.clone();
                let panel = handle.clone();
                let health = move |now| {
                    let mut items = log.health(now);
                    if let Some(live) = panel.state::<live::Live>().health(now) {
                        items.retain(|i| i.kind != live.kind);
                        items.push(live);
                    }
                    items
                };
                bus::run(&radio, bus, asked, desk, stop, health, |note| {
                    let _ = match note {
                        Note::View(view) => {
                            trail::bus(&view);
                            handle.emit("bus", view)
                        }
                        Note::Logged(said) => handle.emit("logged", said),
                        Note::Decodes(rows) => handle.emit("decodes", rows),
                    };
                })
            });
            *link.thread.lock().unwrap_or_else(|p| p.into_inner()) = Some(thread);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            window::window_picture,
            window::window_picture_save,
            practice::start_practice,
            practice::practice_seed,
            trail::log_look,
            trail::log_note,
            trail::show_data_folder,
            logbook_info,
            save_profile,
            operators,
            positions,
            shifts,
            sit,
            awards,
            award_slots,
            log_totals,
            scorecard,
            contest_score,
            contest_serial,
            contest_spots,
            export_cabrillo,
            export_edi,
            set_scoreboard_password,
            post_score,
            check_entry,
            log_entry,
            open_contact,
            edit_contact,
            delete_contact,
            restore_contact,
            shared_contacts,
            resolve_conflict,
            share_log,
            new_activation_key,
            live_start,
            live_stop,
            live_view,
            live_nudge,
            live_addresses,
            live_invite,
            live_decide,
            live_remove,
            live_pass,
            live_put_away,
            live_look,
            live_join,
            live_leave,
            radios_look,
            station_identity,
            radios_choose,
            screens_start,
            screens_stop,
            screens_view,
            screens_addresses,
            screens_show,
            screens_invite,
            screens_decide,
            screens_choose,
            screens_remove,
            page_log,
            page_log_allow,
            deleted_contacts,
            qsl_queue,
            contacts_with,
            mark_qsl,
            import_cabrillo,
            call_aids,
            load_call_files,
            load_country_file,
            marathon,
            load_contest_definition,
            builtin_contests,
            sync_status,
            send_message,
            voice_view,
            voice_devices,
            phone_sender,
            start_phone_sender,
            stop_phone_sender,
            play_sound,
            quiet_sounds,
            set_voice,
            set_voice_profile,
            set_voice_tape,
            choose_voice_reader,
            forget_voice_reader,
            voice_play,
            voice_stop,
            voice_attend,
            voice_record,
            voice_messages,
            voice_message,
            voice_clips,
            keep_clip,
            change_clip,
            read_out_clip,
            point_antenna,
            station_picked,
            recordings,
            forget_recording,
            show_recording,
            lotw_settings,
            auto_send,
            set_auto_send,
            unsent,
            export_unsent,
            mark_sent,
            known_station,
            look_up,
            lookup_settings,
            set_lookup,
            set_lookup_account,
            check_lookup,
            clear_lookups,
            set_lotw,
            set_lotw_place,
            choose_tqsl,
            send_lotw,
            service_accounts,
            set_account,
            forget_account,
            set_other_account,
            check_account,
            send_service,
            log_files,
            change_log_file,
            fetch_logbook,
            read_log_files,
            set_backup,
            restore_backup,
            make_recovery,
            check_recovery,
            take_recovery,
            backup_problem,
            programs,
            contest_log,
            set_contest_log,
            set_programs,
            tell_again,
            set_on_top,
            come_forward,
            change_message,
            stop_messages,
            tell_contest,
            set_markers,
            arm_vox,
            set_sync_target,
            queue_earlier,
            retry_failed,
            correct_contacts,
            find_duplicates,
            fill_contacts,
            search_log,
            import_adif,
            read_confirmations,
            fetch_confirmations,
            export_adif,
            export_final,
            near_places,
            best_bands,
            chance_map,
            use_antenna,
            antenna_in_use,
            compare_antennas,
            forget_antennas,
            contest_qtcs,
            save_qtc,
            delete_qtc,
            outings,
            export_outings,
            summit_chases,
            export_chases,
            connect_cluster,
            disconnect_cluster,
            post_to_cluster,
            post_spot,
            drop_draft,
            clear_spots,
            bus_view,
            script_status,
            choose_script,
            forget_script,
            set_script,
            run_script,
            set_hunt,
            set_counted,
            set_bus_spots,
            set_history,
            activity,
            fetch_reception,
            heard_around,
            facts,
            show_log_file,
            save_report,
            is_offline,
            set_offline,
            space_weather,
            aurora,
            radar,
            street_tile,
            streets,
            keep_streets,
            complete_streets,
            stop_streets,
            forget_streets,
            usable_frequency,
            sun,
            heard_me,
            heard_in,
            heard_where,
            place_names,
            lists,
            phones,
            recent_decodes,
            set_parks,
            parks_feed,
            set_flora,
            flora_feed,
            set_phone,
            set_phone_account,
            forget_phone,
            test_phone,
            alert_phones,
            fetch_list,
            read_list,
            forget_list,
            keep_list_fresh,
            members,
            place,
            ask_for_card,
            heard_day,
            forget_heard,
            qsy,
            tune_other,
            fill_decoder,
            radio_holder,
            set_radio_holder,
            updates::updates_look,
            updates::updates_check,
            updates::updates_set,
            updates::updates_skip,
            updates::updates_get,
            updates::updates_install,
            updates::updates_open
        ])
        .build(context())
        .expect("the window failed to start");
    app.run(|app, event| {
        if let RunEvent::Exit = event {
            leave(app);
        }
    });
}
