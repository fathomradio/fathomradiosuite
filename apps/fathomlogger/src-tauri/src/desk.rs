//! What the window can ask the logbook. Every call goes to the logbook
//! thread through [`LogbookHandle`]; the window never opens SQLite.
//!
//! Kept free of Tauri so the tests run without a WebView.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::lists::{self, Lists};
use crate::logfiles::{self, FilesView, LogFile, LogFiles, Moment};
use crate::lookup::Lookups;
use crate::relay::{Origin, Relay};
use crate::scoreboard::Report;
use crate::stationpage::StationPage;
use crate::uploads::{Contact, Outcome, SERVICES};
use fathomlogger_adif::AdifFile;
use fathomlogger_adif::{
    band_name, category_mode, write_cabrillo, write_edi, CabrilloLog, EdiLog, LineShape, EDI_FIELDS,
};
use fathomlogger_awards::{
    outing_contacts, outings, us_state, AwardId, AwardTracker, ListId, ListTracker, Marathon,
    MarathonGroup, MarathonScore, Outing, OutingKey, Reach, Scope, Scorecard, Slot, Tally,
};
use fathomlogger_core::{
    build_qso, chaser_csv, check_entry, contest_rates, fill_exchange_fields, find_duplicates,
    mhz_string, mobile_note, next_load, own_grid, qsl_cards, spawn_logbook, summit_chases,
    utc_from_ms, Band, BulkFix, CallHistory, Callsign, ChangeKind, Changed as Revised, Chase,
    CheckPartial, Claims, Confirmation, ContactEdit, ContestDefinition, ContestRates, ContestRules,
    ContestSession, Counted, CountedRule, Countries, EntryLine, FieldStanding, Grid, Happened,
    Heard, HistoryHint, HistoryQuery, Home, LogbookHandle, Matcher, ModeFamily, Multiplier,
    ProfileEdit, QslMark, QslRoute, QslSource, Qso, QsoChange, QsoId, QsoRevision, Saved,
    SourceKey, SpotStanding, StationProfile, SummitChase, SummitRef, SyncJob, SyncState,
    SyncTarget, UtcDate, UtcTime, WorkedSet, DEFAULT_DUPE_MINUTES, PLACE_FIELDS, PLACE_FILTERS,
};
use fathomlogger_core::{
    is_shift_field, position_name, Shift, StoreError, POSITION_FIELD, TRANSMITTER_FIELD,
};
use fathomlogger_core::{
    is_state_or_province, BandScore, EntryClass, Mode, QtcLine, QtcSeries, SECTIONS,
};
use fathomlogger_db::SqliteLogbook;
use fathomlogger_ipc::{HealthItem, Ingested, LookupAnswer, LookupRequest, QsoNotice, SuiteEvent};
use fathomlogger_spots::{Homes, Hunt, HuntScope, Hunted, OwnHunt, Part};
use fathomlogger_sync::SyncQueue;
use serde::{Deserialize, Serialize};

use crate::antennas::{self, Antenna, AntennasView};
use crate::chances::{self, ChancesView};
use crate::share;

/// The dashboard's awards, in order, and whether QSLs confirm them. POTA
/// credit comes from log uploads rather than QSLs.
const AWARDS: [(&str, AwardId, bool); 7] = [
    ("DXCC entities", AwardId::Dxcc, true),
    ("US states (WAS)", AwardId::Was, true),
    ("CQ zones (WAZ)", AwardId::Waz, true),
    ("Grids (all bands)", AwardId::Vucc, true),
    ("Islands (IOTA)", AwardId::Iota, true),
    ("Parks hunted (POTA)", AwardId::PotaHunter, false),
    ("Parks activated (POTA)", AwardId::PotaActivator, false),
];

/// Excluded contacts shown, oldest first. The count covers all.
const EXCLUDED_ROWS: usize = 500;

/// What the rule for counting leaves out, and what it can be set to.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CountedView {
    total: usize,
    excluded: usize,
    rows: Vec<ExcludedRow>,
    /// Station calls and own grids in the log.
    stations: Vec<String>,
    grids: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ExcludedRow {
    why: &'static str,
    row: Row,
}

/// What some of the contacts have worked.
#[derive(Default)]
struct Toward {
    tracker: AwardTracker,
    region: WorkedSet,
}

impl Toward {
    fn observe(&mut self, qso: &Qso) {
        self.tracker.observe(qso, false);
        self.region.add_region(qso);
    }

    fn set(self) -> WorkedSet {
        WorkedSet {
            counties: self.region.counties,
            itu_zones: self.region.itu_zones,
            continents: self.region.continents,
            prefixes: self.region.prefixes,
            flora: self.region.flora,
            ..self.tracker.worked_set()
        }
    }
}

/// The search word for contacts that would count for more once confirmed.
const WANTED: &str = "confirmed:wanted";

/// A search split into what the logbook answers, the filters on where a
/// station is, and whether only wanted contacts are asked for.
fn split_search(query: &str) -> (String, String, bool) {
    let (mut rest, mut place, mut wanted) = (Vec::new(), Vec::new(), false);
    for word in query.split_whitespace() {
        let key = word.split_once(':').map_or("", |(key, _)| key);
        if word.eq_ignore_ascii_case(WANTED) {
            wanted = true;
        } else if PLACE_FILTERS.iter().any(|f| f.eq_ignore_ascii_case(key)) {
            place.push(word);
        } else {
            rest.push(word);
        }
    }
    (rest.join(" "), place.join(" "), wanted)
}

/// A heading of the log list, and which way it sorts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct LogSort {
    pub by: LogColumn,
    pub down: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LogColumn {
    Date,
    Time,
    Call,
    Band,
    Mode,
    Mhz,
    RstSent,
    RstRcvd,
    Exchange,
    TheirRef,
    Qsl,
    Comment,
}

/// What sorts a contact under a heading: a number where there is one, then
/// text in capitals with its numbers padded, so `K2` comes before `K10`.
fn sort_key(qso: &Qso, by: LogColumn) -> (u64, String) {
    let text = |v: &Option<String>| v.as_deref().unwrap_or_default().trim().to_string();
    let when = |first: String, then: String| (0, first + &then);
    let (day, time) = (qso.qso_date.to_adif(), qso.time_on.to_adif());
    let raw = match by {
        LogColumn::Date => return when(day, time),
        LogColumn::Time => return when(time, day),
        LogColumn::Band | LogColumn::Mhz => {
            let hz = qso.freq_hz.or(qso.band.map(|b| b.range_hz().0));
            return (hz.unwrap_or(0), String::new());
        }
        LogColumn::Call => qso.call.as_str().to_string(),
        LogColumn::Mode => qso
            .mode
            .as_ref()
            .map(|m| m.as_adif().to_string())
            .unwrap_or_default(),
        LogColumn::RstSent => text(&qso.rst_sent),
        LogColumn::RstRcvd => text(&qso.rst_rcvd),
        LogColumn::Exchange => format!("{} {}", text(&qso.stx), text(&qso.srx)),
        LogColumn::TheirRef => text(&qso.sig_info),
        LogColumn::Qsl => QslSource::ALL
            .into_iter()
            .filter(|source| qso.confirmed_by(*source))
            .map(|source| format!("{source:?} "))
            .collect(),
        LogColumn::Comment => text(&qso.comment),
    };
    let mut key = String::new();
    let mut digits = String::new();
    for c in raw.trim().to_uppercase().chars().chain(['\0']) {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        if !digits.is_empty() {
            key.push_str(&format!("{digits:0>12}"));
            digits.clear();
        }
        if c != '\0' {
            key.push(c);
        }
    }
    (0, key)
}

/// Entities, states and CQ zones worked without a confirmation that counts.
#[derive(Default)]
struct Unconfirmed {
    entities: BTreeSet<String>,
    states: BTreeSet<String>,
    zones: BTreeSet<String>,
}

/// The prefix of a country that only the CQ list has.
fn cq_country(countries: Option<&Countries>, qso: &Qso) -> Option<String> {
    let place = countries?.place(&qso.call)?;
    (place.cq_only && place.number == qso.dxcc).then_some(place.prefix)
}

/// Contacts read for the dupe check: enough for any dupe window in a run.
const DUPE_SCAN: usize = 500;

pub struct Desk {
    logbook: LogbookHandle,
    path: PathBuf,
    /// What the log has worked, for marking spots needed. Cleared whenever a
    /// contact is stored, rebuilt on the next read.
    worked: Mutex<Option<Arc<Hunted>>>,
    /// What is worked and not confirmed. Cleared with the worked cache.
    unconfirmed: Mutex<Option<Arc<Unconfirmed>>>,
    /// What the operator hunts, and the confirmations that count toward it.
    hunt: Mutex<(Hunt, Vec<OwnHunt>, Vec<QslSource>)>,
    /// Which contacts count toward awards, scores and needed spots.
    counted: Mutex<CountedRule>,
    /// The contest session last asked for, with its contacts. Cleared with
    /// the worked cache.
    contest: Mutex<Option<(ContestSetup, ContestSession)>>,
    /// Calls and exchanges from the log for the call aids. Cleared with the
    /// worked cache.
    from_log: Mutex<Option<(CheckPartial, CallHistory)>>,
    /// The operator's check-partial and call history files, when chosen.
    files: Mutex<(Option<CheckPartial>, Option<CallHistory>)>,
    /// The operator's country file, when chosen. It fills in the entity and
    /// zone while counting. Saved contacts never change.
    countries: Mutex<Option<Arc<Countries>>>,
    /// The upload queue, read from `sync_jobs` on first use. Every change
    /// goes through this lock and is saved before it is released.
    sync: Mutex<Option<SyncQueue>>,
    /// Held while the window changes contacts, one change at a time.
    turns: Mutex<()>,
    /// Held during an exchange with the shared folder, one at a time.
    sharing: Mutex<()>,
    /// The last exchange through a folder, for the station panel.
    last_share: Mutex<Option<HealthItem>>,
    /// Other logging programs that are told about new contacts.
    pub relay: Relay,
    /// Who uses which service, and the parks and summits.
    pub lists: Arc<Lists>,
    /// Who calls belong to, from the lookup services.
    pub lookups: Lookups,
    /// The log on the page of the station's paired devices.
    pub page: StationPage,
    /// Other programs' logs, and the backup of new contacts.
    log_files: Mutex<LogFiles>,
    /// The antenna in use, as the operator said.
    antenna: Mutex<Antenna>,
}

/// The upload targets the Sync settings offer, in order, and what each takes.
const UPLOAD_TARGETS: &[(SyncTarget, &str, &str)] = &[
    (SyncTarget::Lotw, "LoTW", "every contact"),
    (SyncTarget::Qrz, "QRZ Logbook", "every contact"),
    (SyncTarget::ClubLog, "Club Log", "every contact"),
    (SyncTarget::Eqsl, "eQSL", "every contact"),
    (SyncTarget::Hrdlog, "HRDLOG.net", "every contact"),
    (SyncTarget::Pota, "POTA", "park activations"),
];

/// One upload target in the Sync settings.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TargetView {
    pub target: SyncTarget,
    pub name: String,
    /// What the target takes: every contact, or park activations.
    pub takes: String,
    pub on: bool,
    /// Waiting to be sent, including those waiting to retry.
    pub waiting: usize,
    pub sent: usize,
    pub failed: usize,
    /// Held until the operator resolves them.
    pub conflicts: usize,
    pub last_error: Option<String>,
}

/// Fields that record confirmations and upload status. A change to them is
/// not a change to the contact, so it does not send it again.
fn status_field(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    ["QSL_", "QSLRDATE", "QSLSDATE", "LOTW_", "EQSL_", "DCL_"]
        .iter()
        .any(|p| name.starts_with(p))
        || name.starts_with(PLACE_FIELDS)
        || name.contains("_QSO_UPLOAD")
        || name.contains("_QSO_DOWNLOAD")
}

/// The ADIF record `target` would receive for `qso`, or `None` when it does
/// not take the contact.
fn upload_payload(qso: &Qso, target: SyncTarget) -> Option<String> {
    if target == SyncTarget::Pota {
        let activates = qso
            .activity()
            .ok()
            .and_then(|a| a.pota)
            .is_some_and(|p| !p.my_parks.is_empty());
        if !activates {
            return None;
        }
    }
    let record = qso
        .to_fields()
        .into_iter()
        .filter(|f| !status_field(&f.name) && !is_shift_field(&f.name))
        .filter(|f| {
            !SERVICES.contains(&target)
                || SHARED_FIELDS.iter().any(|n| f.name.eq_ignore_ascii_case(n))
        })
        .collect();
    Some(fathomlogger_adif::write(&AdifFile {
        header: Vec::new(),
        records: vec![record],
    }))
}

/// How long contacts wait when a service cannot be reached.
const LATER_MS: i64 = 5 * 60_000;

/// After this many refusals in a row, sending stops.
const MOST_REFUSED: usize = 5;

fn target_name(target: SyncTarget) -> Result<&'static str, String> {
    UPLOAD_TARGETS
        .iter()
        .find(|(t, _, _)| *t == target)
        .map(|(_, name, _)| *name)
        .ok_or_else(|| "that is not an upload target".into())
}

/// What the services that keep a log online get. Notes, comments, addresses
/// and exact positions stay here, and so do fields nobody knows.
const SHARED_FIELDS: &[&str] = &[
    "CALL",
    "QSO_DATE",
    "TIME_ON",
    "QSO_DATE_OFF",
    "TIME_OFF",
    "BAND",
    "BAND_RX",
    "FREQ",
    "FREQ_RX",
    "MODE",
    "SUBMODE",
    "RST_SENT",
    "RST_RCVD",
    "STATION_CALLSIGN",
    "OPERATOR",
    "PROP_MODE",
    "SAT_NAME",
    "SAT_MODE",
    "GRIDSQUARE",
    "VUCC_GRIDS",
    "DXCC",
    "STATE",
    "CNTY",
    "CQZ",
    "ITUZ",
    "IOTA",
    "SOTA_REF",
    "POTA_REF",
    "WWFF_REF",
    "SIG",
    "SIG_INFO",
    "MY_GRIDSQUARE",
    "MY_VUCC_GRIDS",
    "MY_DXCC",
    "MY_STATE",
    "MY_CNTY",
    "MY_CQ_ZONE",
    "MY_ITU_ZONE",
    "MY_IOTA",
    "MY_SOTA_REF",
    "MY_POTA_REF",
    "MY_WWFF_REF",
    "MY_SIG",
    "MY_SIG_INFO",
    "CONTEST_ID",
    "STX",
    "STX_STRING",
    "SRX",
    "SRX_STRING",
    "TX_PWR",
    "NAME",
    "QTH",
    "QSLMSG",
];

/// The station call in a queued record.
fn value_in(payload: &str, name: &str) -> Option<String> {
    let file = fathomlogger_adif::parse(payload).ok()?;
    let field = file.records.first()?.iter();
    let mut field = field.filter(|f| f.name.eq_ignore_ascii_case(name));
    Some(field.next()?.value.trim().to_string())
}

/// Whether `target` does not have the contact and could still get it.
fn unsent(job: &SyncJob, target: SyncTarget) -> bool {
    job.target == target
        && matches!(
            job.state,
            SyncState::Pending | SyncState::RetryWait | SyncState::Failed
        )
}

/// How sending a queue went.
#[derive(Debug)]
pub struct Ran {
    said: String,
    /// Contacts made as another call that still wait.
    others: usize,
    call: String,
    failed: bool,
    /// Contacts made as this call that still wait.
    waiting: usize,
    /// The service could not be reached.
    pub offline: bool,
    /// What the operator has to sort out before more is sent.
    pub trouble: Option<String>,
}

impl Ran {
    /// What to tell the operator, as an error when something was not sent.
    pub fn said(self) -> Result<String, String> {
        let mut said = self.said;
        if self.others > 0 {
            let s = if self.others == 1 { "" } else { "s" };
            let _ = write!(
                said,
                ". {} contact{s} not made as {} in the queue",
                self.others, self.call
            );
        }
        if self.failed {
            Err(said)
        } else {
            Ok(said)
        }
    }

    /// This and what another account sent after it.
    pub fn and(mut self, next: Self) -> Self {
        // Each counts what only the other one can send as left over.
        self.others = next.others.saturating_sub(self.waiting);
        self.waiting += next.waiting;
        self.said = format!("{}. {}", self.said, next.said);
        self.call = format!("{} or {}", self.call, next.call);
        self.failed |= next.failed;
        self.offline |= next.offline;
        self.trouble = self.trouble.or(next.trouble);
        self
    }
}

/// A contact a target does not have yet.
#[derive(Debug, Serialize)]
pub struct Unsent {
    pub call: String,
    pub date: String,
    pub time: String,
    pub band: String,
    pub mode: String,
    pub station: String,
    pub state: SyncState,
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Exported {
    pub said: String,
    pub ids: Vec<i64>,
}

fn station_of(payload: &str) -> Option<String> {
    let file = fathomlogger_adif::parse(payload).ok()?;
    let fields = file.records.first()?;
    let call = fields
        .iter()
        .find(|f| f.name.eq_ignore_ascii_case("STATION_CALLSIGN"))?;
    Some(call.value.trim().to_ascii_uppercase())
}

/// How many lines of each kind a report of confirmations lists.
const CONFIRMED_ROWS: usize = 100;

/// What a report of confirmations did.
#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmedView {
    /// Records that match a contact, and contacts not confirmed before.
    pub matched: usize,
    pub confirmed: usize,
    /// Records that are not confirmations, and those that cannot be read.
    pub unconfirmed: usize,
    pub unread: usize,
    pub problems: Vec<String>,
    /// Confirmations of contacts that are not in the log.
    pub missing: usize,
    pub not_logged: Vec<String>,
    /// Contacts whose report gives another place than the log.
    pub elsewhere: usize,
    pub differs: Vec<PlaceDiffers>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct PlaceDiffers {
    pub row: Row,
    pub said: String,
}

/// How this computer shares its log. The page keeps it.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareSetup {
    pub key_file: PathBuf,
    pub folder: PathBuf,
    /// What the other computers call this one.
    pub label: String,
    /// 16 hex digits the page made up once.
    pub device: String,
    /// UTC, as `2026-12-17T12:00`. Contacts made earlier stay private.
    pub since: String,
}

pub(crate) fn share_start(text: &str) -> Result<(UtcDate, UtcTime), String> {
    let bad = |_| format!("{text} is not a UTC date and time");
    let digits: String = text
        .chars()
        .filter(|c| !matches!(c, '-' | ':' | 'T'))
        .collect();
    let (date, time) = digits.split_at_checked(8).unwrap_or((&digits, ""));
    Ok((
        UtcDate::parse_adif(date).map_err(bad)?,
        UtcTime::parse_adif(time).map_err(bad)?,
    ))
}

/// Another computer with a file in the folder.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ShareComputer {
    pub name: String,
    /// Shared contacts it had not taken when it last wrote its file.
    pub behind: usize,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShareView {
    /// Contacts of this log that were shared for the first time.
    pub joined: usize,
    pub added: usize,
    pub updated: usize,
    pub shared: usize,
    pub conflicts: usize,
    /// Contacts no other computer has shown that it holds.
    pub only_here: usize,
    pub computers: Vec<ShareComputer>,
    /// Files that were left out, and why.
    pub problems: Vec<String>,
}

/// The contacts shared with other field computers, for the Shared log dialog.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SharedView {
    /// Contacts this log shares under the chosen key.
    pub shared: usize,
    pub conflicts: Vec<ConflictView>,
}

/// A contact two or more computers changed differently.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConflictView {
    /// Names the contact on every computer, in hexadecimal.
    pub contact: String,
    pub sides: Vec<SideView>,
    pub differences: Vec<DifferenceView>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SideView {
    pub version: String,
    /// The version this log shows now.
    pub shown: bool,
    pub deleted: bool,
    pub row: Row,
    /// The station that logged it, when recorded.
    pub station: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DifferenceView {
    /// The ADIF field.
    pub name: String,
    /// One value for each side.
    pub values: Vec<Option<String>>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != 2 * N || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0; N];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// The activation key in `file`. It is read when needed and never kept.
pub(crate) fn activation_key(file: &Path) -> Result<[u8; 32], String> {
    use std::io::Read;
    let mut data = Vec::new();
    std::fs::File::open(file)
        .and_then(|f| f.take(33).read_to_end(&mut data))
        .map_err(|e| format!("{}: {e}", file.display()))?;
    data.try_into()
        .map_err(|_| format!("{} is not an activation key", file.display()))
}

/// Help for the call being typed. See [`Desk::call_aids`].
#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CallAids {
    /// Calls containing what was typed, the exact call first.
    pub matches: Vec<String>,
    /// Calls one character away.
    pub neighbours: Vec<String>,
    /// What the station sent before, from the log, then the history file.
    pub history: Option<HistoryHint>,
    /// Where the call is, from the operator's country file.
    pub country: Option<CountryHint>,
    /// Set for a station at sea or in the air, which is in no entity.
    pub mobile: Option<&'static str>,
}

/// Where a call is.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CountryHint {
    pub entity: String,
    pub prefix: String,
    pub continent: String,
    pub cq_zone: u16,
    pub itu_zone: u16,
    /// The entity is not in the log. Never set without DXCC numbers.
    pub new_entity: bool,
    pub new_zone: bool,
}

/// What the chosen country file has.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CountryFile {
    pub prefixes: usize,
    /// Whether it has DXCC numbers, which only `cty.csv` does.
    pub numbers: bool,
}

/// Years the Marathon table shows, this one first.
const MARATHON_YEARS: i32 = 5;

/// One year of the CQ DX Marathon.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MarathonYear {
    pub year: i32,
    /// All modes, then CW, phone, digital, image and contacts with no mode.
    pub scores: Vec<MarathonCell>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MarathonCell {
    pub name: &'static str,
    pub countries: usize,
    pub zones: usize,
    pub score: usize,
}

impl MarathonCell {
    fn new(name: &'static str, score: MarathonScore) -> Self {
        Self {
            name,
            countries: score.countries,
            zones: score.zones,
            score: score.total(),
        }
    }
}

/// How many calls each file gave, or none when no file is chosen.
#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CallFiles {
    pub check_partial: Option<usize>,
    pub call_history: Option<usize>,
}

/// The contest the window is logging, as the operator set it up. The
/// session is the contacts carrying `id` as their `CONTEST_ID` from `since`
/// on, so last year's running of the same contest stays out.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ContestSetup {
    /// The ADIF `CONTEST_ID`, such as `ARRL-SS-CW`.
    pub id: String,
    pub points: u32,
    pub multiplier: Multiplier,
    /// First UTC day, `2026-12-20` or `20261220`, with a time of day when the
    /// contest starts at one: `2026-12-20T18:00`. None counts every year.
    pub since: Option<String>,
    /// The contest's shortest off period, in minutes, for the on-time
    /// readout. None when the contest has no off-time rule.
    #[serde(default)]
    pub off_minutes: Option<u32>,
    /// Rules loaded from a contest definition file. When set, its points,
    /// multipliers, dupe rule and rover rule replace `points` and
    /// `multiplier`.
    #[serde(default)]
    pub definition: Option<ContestDefinition>,
    /// The entry's Cabrillo `CATEGORY-OPERATOR`, which picks the
    /// definition's band-change limits.
    #[serde(default)]
    pub category: Option<String>,
    /// The entry's Cabrillo `CATEGORY-TRANSMITTER`, which picks limits and
    /// how serial numbers count.
    #[serde(default)]
    pub transmitters: Option<String>,
    /// The entry's Cabrillo `CATEGORY-OVERLAY`, which picks a limit of the
    /// time on the air.
    #[serde(default)]
    pub overlay: Option<String>,
    /// The entry's Cabrillo `CATEGORY-STATION`, such as `ROVER`.
    #[serde(default)]
    pub station: Option<String>,
    /// Which of the entry's transmitters this computer logs for, 0 or 1.
    #[serde(default)]
    pub transmitter: Option<u8>,
    /// When the contest ends, as `since`. A contact from then on is not in
    /// the session.
    #[serde(default)]
    pub until: Option<String>,
    /// The power, objectives and bonuses the entrant claims.
    #[serde(default)]
    pub claims: Claims,
    /// The exchange sent with every contact. `#` stands for the serial number.
    #[serde(default)]
    pub sent_exchange: String,
}

/// `2027-01-23`, `20270123` or `2027-01-23T16:00`, in UTC.
fn moment(raw: &str) -> Result<(UtcDate, UtcTime), String> {
    let refused = |_| format!("{raw} is not a date, or a date and a time");
    let (day, time) = raw.split_once('T').unwrap_or((raw, "0000"));
    Ok((
        UtcDate::parse_adif(&day.replace('-', "")).map_err(refused)?,
        UtcTime::parse_adif(&time.replace(':', "")).map_err(refused)?,
    ))
}

impl ContestSetup {
    fn rules(&self, id: String, home: Option<Home>) -> ContestRules {
        let mut words = self.sent_exchange.split_whitespace();
        let serial_at = words.position(|word| word.contains('#'));
        match &self.definition {
            Some(definition) => ContestRules {
                id,
                home,
                serial_at,
                sent: Some(self.sent_exchange.clone()),
                ..definition.rules_claiming(self.class(), &self.claims)
            },
            None => ContestRules {
                serial_at,
                ..ContestRules::simple(id, self.points, self.multiplier)
            },
        }
    }

    fn class(&self) -> EntryClass<'_> {
        EntryClass {
            operator: self.category.as_deref(),
            transmitters: self.transmitters.as_deref(),
            station: self.station.as_deref(),
        }
    }

    /// Say which transmitter makes a contact, when the entry has two.
    fn mark(&self, qso: &mut Qso) {
        if let Some(number) = self.transmitter.filter(|n| *n < 2) {
            qso.set_adif_value(TRANSMITTER_FIELD, Some(&number.to_string()));
        }
    }

    fn id(&self) -> Result<String, String> {
        let id = self.id.trim().to_ascii_uppercase();
        if id.is_empty() {
            return Err("name the contest first".into());
        }
        Ok(id)
    }

    /// When the contest begins and ends, as far as it is set.
    fn window(&self) -> Result<Window, String> {
        let read = |raw: &Option<String>| {
            raw.as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(moment)
                .transpose()
        };
        Ok(Window {
            from: read(&self.since)?,
            until: read(&self.until)?,
        })
    }
}

struct Window {
    from: Option<(UtcDate, UtcTime)>,
    until: Option<(UtcDate, UtcTime)>,
}

impl Window {
    fn includes(&self, qso: &Qso, id: &str) -> bool {
        qso.contest_id
            .as_deref()
            .is_some_and(|c| c.trim().eq_ignore_ascii_case(id))
            && self.outside(qso).is_none()
    }

    /// Why a contact is not in the contest's time.
    fn outside(&self, qso: &Qso) -> Option<String> {
        self.away((qso.qso_date, qso.time_on))
    }

    fn holds(&self, at: (UtcDate, UtcTime)) -> bool {
        self.away(at).is_none()
    }

    fn away(&self, at: (UtcDate, UtcTime)) -> Option<String> {
        let say = |(day, time): (UtcDate, UtcTime)| {
            format!("{} at {} UTC", day.to_cabrillo(), time.to_cabrillo())
        };
        if let Some(from) = self.from.filter(|from| at < *from) {
            return Some(format!("the contest starts on {}", say(from)));
        }
        let until = self.until.filter(|until| at >= *until)?;
        Some(format!("the contest ended on {}", say(until)))
    }
}

/// The live score of a contest session.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ContestView {
    pub qsos: usize,
    pub dupes: usize,
    pub points: u64,
    /// QTCs that count, a point each beside `points`.
    pub qtcs: u32,
    pub multipliers: usize,
    /// Contacts on a band or in a mode the contest does not have.
    pub not_counted: usize,
    /// Contacts with no points yet, because their country is not known.
    pub unplaced: usize,
    pub factor: u64,
    /// What `factor` is divided by.
    pub factor_over: u64,
    pub bonus: u64,
    pub total: u64,
    /// The most minutes on the air for the entry's category.
    pub on_limit: Option<u32>,
    /// The next serial number, when the exchange has one.
    pub next_serial: Option<u32>,
    /// The same by band, when every band counts by itself. A band that is
    /// not here starts at 1.
    pub next_serials: Option<BTreeMap<&'static str, u32>>,
    /// The exchange received last, for a contest that passes it on.
    pub last_received: Option<String>,
    pub by_band: Vec<BandScore>,
    pub rates: ContestRates,
}

/// Where the entry stands with QTCs, and with one station.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QtcView {
    /// How many more go to or come from the station.
    pub left: u32,
    /// The number of the next series sent.
    pub next: u32,
    /// The next contacts to report to the station.
    pub offer: Vec<QtcLine>,
    /// Why none are sent to the station, and why none are taken from it.
    pub no_sending: Option<String>,
    pub no_taking: Option<String>,
    /// Every series so far, the newest first.
    pub series: Vec<QtcSeries>,
}

/// A QTC series as the operator typed it.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QtcEntry {
    /// The series to correct, or 0 for a new one. One that is corrected keeps
    /// its time, frequency and mode.
    pub id: i64,
    pub call: String,
    pub sent: bool,
    pub freq_hz: Option<u64>,
    pub mode: String,
    pub number: u32,
    /// `1307 DA1AA 431` on each line.
    pub lines: String,
}

/// The Cabrillo categories the operator picks for an export. The call,
/// grid and claimed score come from the profile and the session.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CabrilloHeader {
    pub category_operator: String,
    pub category_band: String,
    pub category_power: String,
    /// The other operators of a multi-operator entry, space separated. None:
    /// everyone who logged a contact.
    pub operators: Option<String>,
    /// More header lines by Cabrillo tag, such as `LOCATION` and `CLUB`.
    /// Those with no value are left out.
    #[serde(default)]
    pub more: BTreeMap<String, String>,
}

/// What the operator fills in for an EDI export. The call, the locator and the
/// claimed score come from the profile and the session.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EdiHeader {
    /// Values by the format's own names, such as `PSect` and `SPowe`.
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
    #[serde(default)]
    pub remarks: String,
}

/// Everyone who logged a contact, or those the operator typed.
fn operators_of(qsos: &[Qso], typed: Option<&str>) -> Vec<String> {
    let typed = typed.unwrap_or("").trim();
    if !typed.is_empty() {
        return typed.split_whitespace().map(str::to_string).collect();
    }
    let logged = qsos.iter().filter_map(|q| q.operator.as_ref());
    let logged: BTreeSet<&str> = logged.map(|call| call.as_str()).collect();
    logged.into_iter().map(str::to_string).collect()
}

/// The header lines the window may ask for besides the ones above, in the
/// order they are written.
const CABRILLO_MORE: &[&str] = &[
    "LOCATION",
    "CATEGORY-ASSISTED",
    "CATEGORY-STATION",
    "CATEGORY-TRANSMITTER",
    "CATEGORY-TIME",
    "CATEGORY-OVERLAY",
    "CLUB",
    "EMAIL",
    "ADDRESS",
    "ADDRESS-CITY",
    "ADDRESS-STATE-PROVINCE",
    "ADDRESS-POSTALCODE",
    "ADDRESS-COUNTRY",
    "SOAPBOX",
];

/// A spot as the page asks about it.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpotAsked {
    pub call: String,
    pub freq_hz: u64,
    pub mode: String,
    /// The state it said it is in.
    pub state: Option<String>,
    /// The state of its home address, which it may have left.
    pub home_state: Option<String>,
}

/// What a contact on the entry line would bring to the contest.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ContestCheck {
    pub points: u32,
    pub new_multiplier: bool,
    /// The band-change limit the contact would break. A warning only.
    pub band_change: Option<String>,
    /// What is missing or wrong in the received exchange. Enter then asks.
    pub exchange: Option<String>,
    /// Why the contact would count for nothing, or has no points yet.
    pub not_counted: Option<String>,
}

struct Changed<'a>(&'a Desk);

impl Drop for Changed<'_> {
    fn drop(&mut self) {
        self.0.log_changed();
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// One line that fits in a report to the station.
fn short(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(HealthItem::MAX_TEXT)
        .collect()
}

/// How many shifts the window lists.
const SHOWN_SHIFTS: usize = 20;

/// When a contact began, in milliseconds since 1970.
fn began_ms(qso: &Qso) -> i64 {
    let epoch = UtcDate::new(1970, 1, 1).expect("a date").julian_day();
    (qso.qso_date.julian_day() - epoch) * 86_400_000
        + i64::from(qso.time_on.millis_since_midnight())
}

pub fn now() -> (UtcDate, UtcTime) {
    utc_from_ms(now_ms()).expect("the system clock is after 1970")
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub path: String,
    pub profile: Option<Profile>,
    pub seat: Seat,
}

/// Where this computer sits, and who types when that is not the operator.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Seat {
    pub position: Option<String>,
    pub helper: Option<String>,
}

/// One person's time in the seat.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShiftRow {
    /// The station call when no operator is set.
    pub operator: String,
    pub helper: Option<String>,
    pub position: Option<String>,
    pub start_ms: i64,
    /// `None` while they are still there.
    pub end_ms: Option<i64>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub call: String,
    pub grid: Option<String>,
    pub power_w: Option<f64>,
    /// `POTA K-0001` or `SOTA W1/HA-001`, or none at home.
    pub activity: Option<String>,
    pub operator: Option<String>,
    pub antenna: Option<String>,
    pub rig: Option<String>,
}

/// The whole log in a few numbers.
#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LogTotals {
    pub contacts: usize,
    pub today: usize,
    /// As the search `confirmed:yes` finds them.
    pub confirmed: usize,
    pub entities: usize,
    /// The latest contact by its time, whatever the list is sorted by.
    pub last: Option<Row>,
    /// Its entity, by the country file.
    pub last_entity: Option<String>,
}

/// Contacts one operator made under the station call, or one position's.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OperatorTotal {
    /// `None` is the station call itself.
    pub call: Option<String>,
    pub today: usize,
    pub total: usize,
}

/// One line of the award dashboard.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AwardRow {
    pub name: &'static str,
    pub worked: usize,
    /// `None` where confirmation does not apply, such as POTA, whose
    /// credit comes from log uploads rather than QSLs.
    pub confirmed: Option<usize>,
    /// Slots a sponsor's credit report granted (`CREDIT_GRANTED`). `None`
    /// where ADIF names no credit for the award.
    pub granted: Option<usize>,
    /// What the award needs, when it has a fixed number.
    pub total: Option<usize>,
}

/// Worked and confirmed counts in one cell of a breakdown.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Count {
    pub worked: usize,
    /// `None` where confirmation does not apply.
    pub confirmed: Option<usize>,
    /// `None` where ADIF names no credit for the award in this column.
    pub granted: Option<usize>,
}

/// One award across the columns of a breakdown.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SplitRow {
    pub name: &'static str,
    pub cells: Vec<Count>,
}

/// Awards counted per band or per mode group. `columns` lists only the
/// bands or groups the log has contacts on.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Split {
    pub columns: Vec<String>,
    pub rows: Vec<SplitRow>,
}

/// Everything the award dashboard shows.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AwardBoard {
    /// Each award over the whole log.
    pub rows: Vec<AwardRow>,
    /// VUCC grid squares per band from 6 m up, then satellite. Only bands
    /// with a contact that carries a grid appear.
    pub vucc: Vec<AwardRow>,
    pub by_band: Split,
    pub by_mode: Split,
    /// Contacts whose entity or zone came from the country file.
    pub from_calls: usize,
}

/// One contact on the scorecard.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReachView {
    pub contact: Option<i64>,
    pub call: String,
    pub km: u32,
}

/// One line of the scorecard: the whole log, a band or a mode group.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TallyRow {
    pub name: String,
    pub contacts: usize,
    pub confirmed: usize,
    pub stations: usize,
    pub farthest: Option<ReachView>,
    pub nearest: Option<ReachView>,
    pub measured: usize,
}

impl TallyRow {
    fn new(name: &str, tally: Tally) -> Self {
        let view = |reach: Reach| ReachView {
            contact: reach.id.map(|id| id.0),
            call: reach.call,
            km: reach.km,
        };
        Self {
            name: name.into(),
            contacts: tally.contacts,
            confirmed: tally.confirmed,
            stations: tally.stations,
            farthest: tally.farthest.map(view),
            nearest: tally.nearest.map(view),
            measured: tally.measured,
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScorecardView {
    pub total: TallyRow,
    pub bands: Vec<TallyRow>,
    pub modes: Vec<TallyRow>,
}

/// The parts of one award, needed or not.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AwardSlots {
    /// The bands with a contact, lowest first.
    pub bands: Vec<String>,
    pub slots: Vec<SlotRow>,
    /// Whether `slots` has the ones still needed. Entities are only known in
    /// full from a country file.
    pub complete: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SlotRow {
    /// `KH6 Hawaii`, `CT` or `Zone 5`.
    pub name: String,
    /// The DXCC number, state or zone.
    pub key: String,
    pub worked: bool,
    pub confirmed: bool,
    pub granted: bool,
    /// For each of the bands: `null` when not worked there, else whether it
    /// was confirmed.
    pub cells: Vec<Option<bool>>,
}

impl SlotRow {
    fn new(slot: Slot, name: String, bands: &[Band]) -> Self {
        Self {
            name,
            worked: slot.worked,
            confirmed: slot.confirmed,
            granted: slot.granted,
            cells: bands
                .iter()
                .map(|band| Some(slot.bands.iter().find(|(b, _)| b == band)?.1))
                .collect(),
            key: slot.key,
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub field: String,
    pub message: String,
}

/// The readouts beside the entry line.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub band: Option<String>,
    pub dupe: Option<Row>,
    pub problems: Vec<Problem>,
    pub ready: bool,
    /// Only while a contest is set up. `dupe` is then the contest's dupe:
    /// the same call, band and mode anywhere in the session.
    pub contest: Option<ContestCheck>,
}

/// One line of the activity timeline: a contact, a station that was heard, or
/// something an app reported.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ActivityRow {
    /// The contact, or none for a station that was only heard.
    pub contact: Option<i64>,
    /// What an app reported, such as `transfer`. None for the others.
    pub happened: Option<String>,
    /// `2026-12-17 1944`, the contact's start or when it was last heard.
    pub at: String,
    /// When it was first heard, in the same form, if that was earlier.
    pub since: Option<String>,
    pub call: String,
    pub mhz: String,
    pub band: String,
    pub mode: String,
    /// Which feed and receiver heard it. Empty for a contact.
    pub heard_by: String,
    pub comment: String,
}

impl ActivityRow {
    fn contact(qso: &Qso) -> Self {
        let row = Row::from(qso);
        ActivityRow {
            contact: Some(row.id),
            happened: None,
            at: format!("{} {}", row.date, row.time),
            since: None,
            call: row.call,
            mhz: row.mhz,
            band: row.band,
            mode: row.mode,
            heard_by: String::new(),
            comment: row.comment,
        }
    }

    fn happened(happened: &Happened) -> Result<Self, String> {
        let (at, since) = stay(happened.first_ms, happened.last_ms)?;
        Ok(ActivityRow {
            contact: None,
            happened: Some(happened.kind.clone()),
            since,
            at,
            call: happened.call.as_ref().map_or("", |c| c.as_str()).into(),
            mhz: happened.freq_hz.map(mhz_string).unwrap_or_default(),
            band: happened
                .freq_hz
                .and_then(Band::from_hz)
                .map_or("", |b| b.as_adif())
                .into(),
            mode: happened.mode.as_ref().map_or("", |m| m.as_adif()).into(),
            heard_by: happened.reporter.clone(),
            comment: happened.comment.clone(),
        })
    }

    fn heard(heard: &Heard) -> Result<Self, String> {
        let (at, since) = stay(heard.first_ms, heard.last_ms)?;
        Ok(ActivityRow {
            contact: None,
            happened: None,
            since,
            at,
            call: heard.call.as_str().into(),
            mhz: mhz_string(heard.freq_hz),
            band: heard.band().map_or("", |b| b.as_adif()).into(),
            mode: heard.mode.as_ref().map_or("", |m| m.as_adif()).into(),
            heard_by: format!("{} · {}", heard.reporter, heard.source),
            comment: heard.comment.clone(),
        })
    }
}

/// One station on one frequency, as someone heard it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stay {
    pub call: String,
    pub mhz: String,
    pub band: Option<String>,
    pub mode: String,
    pub source: String,
    pub reporter: String,
    pub first_ms: i64,
    pub last_ms: i64,
}

/// `cut` when the day had more than can be shown.
#[derive(Clone, Debug, Serialize)]
pub struct HeardDay {
    pub stays: Vec<Stay>,
    pub cut: bool,
}

const MAX_DAY: usize = 20_000;

/// The last minute, and the first when it was another.
fn stay(first_ms: i64, last_ms: i64) -> Result<(String, Option<String>), String> {
    let clock = |ms: i64| {
        let (date, time) = utc_from_ms(ms).map_err(err)?;
        let date = date.to_adif();
        Ok::<_, String>(format!(
            "{}-{}-{} {}",
            &date[..4],
            &date[4..6],
            &date[6..],
            time.to_cabrillo()
        ))
    };
    let (at, since) = (clock(last_ms)?, clock(first_ms)?);
    let since = (since != at).then_some(since);
    Ok((at, since))
}

/// One contact in the log table.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub grid: Option<String>,
    pub confirmations: Vec<QslSource>,
    pub id: i64,
    /// `2026-12-17`
    pub date: String,
    /// `1944`
    pub time: String,
    pub call: String,
    pub band: String,
    pub mode: String,
    pub mhz: String,
    pub rst_sent: String,
    pub rst_rcvd: String,
    pub exchange_sent: String,
    pub exchange_rcvd: String,
    pub their_ref: String,
    pub my_ref: String,
    pub comment: String,
    /// The satellite's name, or `SAT` when the record does not name it.
    pub satellite: String,
    /// What a confirmation would be the first for. Only a search fills it.
    pub wants: Vec<String>,
}

impl Row {
    fn from(qso: &Qso) -> Self {
        let date = qso.qso_date.to_adif();
        let opt = |v: &Option<String>| v.clone().unwrap_or_default();
        Row {
            wants: Vec::new(),
            grid: qso.grid.as_ref().map(|g| g.as_str().to_string()),
            confirmations: QslSource::ALL
                .into_iter()
                .filter(|source| qso.confirmed_by(*source))
                .collect(),
            satellite: match qso.satellite() {
                Some(name) => name.to_string(),
                None if qso.via_satellite() => "SAT".into(),
                None => String::new(),
            },
            id: qso.id.map_or(0, |id| id.0),
            date: format!("{}-{}-{}", &date[..4], &date[4..6], &date[6..8]),
            time: qso.time_on.to_adif()[..4].to_string(),
            call: qso.call.as_str().to_string(),
            band: qso
                .band
                .map(|b| b.as_adif().to_string())
                .unwrap_or_default(),
            mode: qso
                .mode
                .as_ref()
                .map(|m| m.as_adif().to_string())
                .unwrap_or_default(),
            mhz: qso.freq_hz.map(mhz_string).unwrap_or_default(),
            rst_sent: opt(&qso.rst_sent),
            rst_rcvd: opt(&qso.rst_rcvd),
            exchange_sent: opt(&qso.stx),
            exchange_rcvd: opt(&qso.srx),
            their_ref: opt(&qso.sig_info),
            my_ref: opt(&qso.my_sig_info),
            comment: opt(&qso.comment),
        }
    }
}

/// A saved contact opened for correction, with its recorded changes.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ContactView {
    pub id: i64,
    pub edit: ContactEdit,
    /// Its `CONTEST_ID`.
    pub contest: Option<String>,
    /// Oldest first.
    pub history: Vec<HistoryRow>,
}

/// One recorded change, for reading.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryRow {
    pub revision: u32,
    pub kind: ChangeKind,
    /// `2026-12-20 1951` UTC.
    pub at: String,
    /// `COMMENT: ridge trail → lower trail`, one per ADIF field that changed.
    pub changes: Vec<String>,
}

impl From<&QsoRevision> for HistoryRow {
    fn from(r: &QsoRevision) -> Self {
        let at = utc_from_ms(r.at_ms)
            .map(|(d, t)| {
                let d = d.to_adif();
                format!("{}-{}-{} {}", &d[..4], &d[4..6], &d[6..], &t.to_adif()[..4])
            })
            .unwrap_or_default();
        let changes = match &r.after {
            Some(after) if r.kind == ChangeKind::Edit => field_changes(&r.before, after),
            _ => Vec::new(),
        };
        HistoryRow {
            revision: r.revision,
            kind: r.kind,
            at,
            changes,
        }
    }
}

/// The ADIF fields that differ between two versions of a contact.
fn field_changes(before: &Qso, after: &Qso) -> Vec<String> {
    let old = before.to_fields();
    let new = after.to_fields();
    let value = |fields: &[fathomlogger_core::AdifField], name: &str| {
        fields
            .iter()
            .find(|f| f.name == name)
            .map(|f| f.value.clone())
    };
    let mut names: Vec<String> = old.iter().chain(&new).map(|f| f.name.clone()).collect();
    names.dedup();
    let mut seen = std::collections::BTreeSet::new();
    names
        .into_iter()
        .filter(|n| seen.insert(n.clone()))
        .filter_map(|name| {
            let (a, b) = (value(&old, &name), value(&new, &name));
            (a != b).then(|| {
                let show = |v: Option<String>| v.unwrap_or_else(|| "(none)".into());
                format!("{name}: {} → {}", show(a), show(b))
            })
        })
        .collect()
}

/// What happened when a correction was saved.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Edited {
    Saved {
        row: Box<Row>,
    },
    /// Every value was as stored. Nothing was recorded.
    Unchanged,
    /// A field was refused. Nothing was stored.
    Refused {
        problem: Problem,
    },
}

/// What happened to a correction across many contacts.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Corrected {
    /// `changed` contacts got a new revision; the rest already had the value.
    Saved { changed: usize, unchanged: usize },
    /// The fix does not fit the contact with `call`. Nothing was stored.
    Refused { problem: Problem, call: String },
}

/// One QSL card to print: the station, its manager, the route and the
/// contacts on it, oldest first.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CardView {
    pub call: String,
    pub via: Option<String>,
    pub route: QslRoute,
    pub rows: Vec<Row>,
}

/// What the window asks for. The desk adds today's UTC date.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum QslAction {
    Queue { route: QslRoute },
    Unqueue,
    Sent,
    Received { route: QslRoute },
}

/// What happened when Enter was pressed.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Logged {
    Saved {
        row: Row,
    },
    /// A dupe the operator has not confirmed. Nothing was stored.
    Dupe {
        of: Row,
    },
    /// The contest's exchange looks wrong or is missing. Nothing was stored;
    /// confirming logs it as typed.
    Unsure {
        problem: Problem,
    },
    /// A field stops the contact. Nothing was stored.
    Refused {
        problem: Problem,
    },
}

fn profile_view(p: &StationProfile) -> Profile {
    Profile {
        call: p.call.as_str().to_string(),
        grid: p.grid.as_ref().map(|g| g.as_str().to_string()),
        power_w: p.power_w,
        activity: match (&p.my_sig, &p.my_sig_info) {
            (Some(sig), Some(info)) => Some(format!("{sig} {info}")),
            _ => None,
        },
        operator: p.operator.as_ref().map(|c| c.as_str().to_string()),
        antenna: p.antenna.clone(),
        rig: p.rig.clone(),
    }
}

/// Write beside `file`, then rename, so a failed write leaves no half file.
fn write_atomically(file: &Path, text: &str) -> Result<(), String> {
    let partial = file.with_extension("partial");
    std::fs::write(&partial, text).map_err(|e| format!("{}: {e}", partial.display()))?;
    std::fs::rename(&partial, file).map_err(|e| format!("{}: {e}", file.display()))
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Desk {
    /// Open (or create) the logbook at `path` on its own thread.
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let db = SqliteLogbook::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let lists = Arc::new(Lists::open(path));
        Ok(Desk {
            logbook: spawn_logbook(db),
            path: path.to_path_buf(),
            worked: Mutex::new(None),
            unconfirmed: Mutex::new(None),
            counted: Mutex::new(CountedRule::default()),
            hunt: Mutex::default(),
            contest: Mutex::new(None),
            from_log: Mutex::new(None),
            files: Mutex::new((None, None)),
            countries: Mutex::new(None),
            sync: Mutex::new(None),
            turns: Mutex::new(()),
            sharing: Mutex::new(()),
            last_share: Mutex::new(None),
            relay: Relay::open(path),
            lookups: Lookups::open(path, Arc::clone(&lists)),
            page: StationPage::open(path),
            lists,
            log_files: Mutex::new(LogFiles::open(path)),
            antenna: Mutex::default(),
        })
    }

    /// A list was read or deleted, so what is needed is counted again.
    pub fn lists_changed(&self) {
        *self.worked.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }

    /// Everything worked in the log, for marking spots needed.
    pub fn worked(&self) -> Result<WorkedSet, String> {
        Ok(self.hunted()?.log.clone())
    }

    /// Hunt for something else from now on.
    pub fn set_hunt(&self, hunt: Hunt, own: Vec<OwnHunt>, sources: Vec<QslSource>) {
        *self.hunt.lock().unwrap_or_else(|p| p.into_inner()) = (hunt, own, sources);
        *self.worked.lock().unwrap_or_else(|p| p.into_inner()) = None;
        *self.unconfirmed.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }

    /// Count only some contacts from now on, in awards, the scorecard and
    /// needed spots. A rule that cannot be read changes nothing.
    pub fn set_counted(&self, counted: &Counted) -> Result<CountedView, String> {
        let rule = counted.rule().map_err(err)?;
        {
            let mut now = self.counted.lock().unwrap_or_else(|p| p.into_inner());
            if *now != rule {
                *now = rule.clone();
                *self.worked.lock().unwrap_or_else(|p| p.into_inner()) = None;
                *self.unconfirmed.lock().unwrap_or_else(|p| p.into_inner()) = None;
            }
        }
        let mut view = CountedView::default();
        let (mut stations, mut grids) = (BTreeSet::new(), BTreeSet::new());
        let contacts = self.logbook.contacts().map_err(err)?;
        for qso in &contacts {
            stations.extend(qso.station_call.as_ref().map(|c| c.as_str().to_string()));
            grids.extend(own_grid(qso));
            view.total += 1;
            if let Some(why) = rule.excludes(qso) {
                view.excluded += 1;
                if view.rows.len() < EXCLUDED_ROWS {
                    view.rows.push(ExcludedRow {
                        why: why.as_str(),
                        row: Row::from(qso),
                    });
                }
            }
        }
        view.stations = stations.into_iter().collect();
        view.grids = grids.into_iter().collect();
        Ok(view)
    }

    fn counted(&self) -> CountedRule {
        let rule = self.counted.lock().unwrap_or_else(|p| p.into_inner());
        rule.clone()
    }

    /// [`Self::placed_contacts`] without those the operator does not count.
    fn counted_contacts(&self) -> Result<(Vec<Qso>, usize), String> {
        let rule = self.counted();
        let mut contacts = self.logbook.contacts().map_err(err)?;
        contacts.retain(|qso| rule.excludes(qso).is_none());
        Ok(self.place(contacts))
    }

    /// What the log holds toward the operator's hunt.
    pub fn hunted(&self) -> Result<Arc<Hunted>, String> {
        let mut cache = self.worked.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(worked) = cache.as_ref() {
            return Ok(worked.clone());
        }
        let (hunt, own, sources) = self.hunt.lock().unwrap_or_else(|p| p.into_inner()).clone();
        // One map holds the parts of every scope, since no two scopes cut the
        // log into the same part. Each scope is counted once.
        let mut scopes: Vec<(HuntScope, bool)> = Vec::new();
        for hunt in std::iter::once(&hunt).chain(own.iter().map(|own| &own.hunt)) {
            match scopes.iter_mut().find(|(scope, _)| *scope == hunt.scope) {
                Some((_, confirmed)) => *confirmed |= hunt.confirmed,
                None => scopes.push((hunt.scope, hunt.confirmed)),
            }
        }
        let mut parts: BTreeMap<Part, Toward> = BTreeMap::new();
        let mut confirmed: BTreeMap<Part, Toward> = BTreeMap::new();
        let today = now().0;
        let mut log = Toward::default();
        let mut calls = BTreeSet::new();
        let mut marathon = Marathon::new();
        let countries = self.countries();
        let mut chases = BTreeSet::new();
        let mut homes = Homes::default();
        let rule = self.counted();
        let mut contacts = self.logbook.contacts().map_err(err)?;
        // What another program logged is worked too, though not in this log.
        let beside = self.log_files().beside(&contacts);
        contacts.extend(beside);
        for mut qso in self.place(contacts).0 {
            // These are about the station and today, whatever counts.
            calls.insert(qso.call.as_str().to_string());
            homes.observe(&qso);
            if qso.qso_date >= today {
                chases.extend(Chase::of(&qso));
            }
            if rule.excludes(&qso).is_some() {
                continue;
            }
            if let Some(countries) = &countries {
                countries.fill_region(&mut qso);
            }
            log.observe(&qso);
            marathon.observe(&qso, cq_country(countries.as_deref(), &qso).as_deref());
            for (scope, wants_confirmed) in &scopes {
                let Some(part) = scope.part(qso.band, qso.mode.as_ref()) else {
                    continue;
                };
                if *scope != HuntScope::Log {
                    parts.entry(part.clone()).or_default().observe(&qso);
                }
                if *wants_confirmed && qso.confirmed_by_any(&sources) {
                    confirmed.entry(part).or_default().observe(&qso);
                }
            }
        }
        let sets = |parts: BTreeMap<Part, Toward>| {
            let sets = parts.into_iter().map(|(part, t)| (part, t.set()));
            sets.collect()
        };
        let mut log = WorkedSet {
            chases,
            ..log.set()
        };
        let mut confirmed: BTreeMap<Part, WorkedSet> = sets(confirmed);
        // Parks the site credits were hunted, on a band and mode it does not say.
        let credited = self.lists.hunted();
        if scopes.contains(&(HuntScope::Log, true)) {
            let whole = confirmed.entry((None, None)).or_default();
            whole.parks.extend(credited.iter().cloned());
        }
        log.parks.extend(credited);
        let worked = Arc::new(Hunted {
            hunt,
            own,
            log,
            worked: sets(parts),
            confirmed,
            homes,
            marathon: marathon.years(),
            calls,
        });
        *cache = Some(worked.clone());
        Ok(worked)
    }

    /// Contacts, stations and distances for the whole log, each band and
    /// each mode group.
    pub fn scorecard(&self, sources: &[QslSource]) -> Result<ScorecardView, String> {
        let mut card = Scorecard::new();
        for qso in self.counted_contacts()?.0 {
            card.observe(&qso, qso.confirmed_by_any(sources));
        }
        let bands = card.bands().into_iter();
        let modes = card.modes().into_iter();
        Ok(ScorecardView {
            total: TallyRow::new("All", card.total()),
            bands: bands.map(|(b, t)| TallyRow::new(b.as_adif(), t)).collect(),
            modes: modes.map(|(m, t)| TallyRow::new(m.label(), t)).collect(),
        })
    }

    /// The parts of one of the lists that are not on the award board.
    fn list_slots(
        &self,
        id: ListId,
        mode: Option<ModeFamily>,
        sources: &[QslSource],
    ) -> Result<AwardSlots, String> {
        let mut list = ListTracker::new(id);
        let mut contacts = self.counted_in(mode)?;
        if let Some(countries) = self.countries() {
            contacts.iter_mut().for_each(|q| countries.fill_region(q));
        }
        for qso in &contacts {
            list.observe(qso, qso.confirmed_by_any(sources));
        }
        let bands = list.bands();
        let slots = list.slots().into_iter();
        Ok(AwardSlots {
            slots: slots
                .map(|slot| {
                    let name = id.name(&slot.key);
                    SlotRow::new(slot, name, &bands)
                })
                .collect(),
            bands: bands.iter().map(|b| b.as_adif().to_string()).collect(),
            complete: id.complete(),
        })
    }

    /// The contacts that count, in one kind of mode or in all.
    fn counted_in(&self, mode: Option<ModeFamily>) -> Result<Vec<Qso>, String> {
        let mut contacts = self.counted_contacts()?.0;
        if let Some(family) = mode {
            contacts.retain(|q| q.mode.as_ref().is_some_and(|m| m.family() == family));
        }
        Ok(contacts)
    }

    /// What is worked and what is still needed, part by part, in one kind of
    /// mode or in all.
    pub fn award_slots(
        &self,
        award: &str,
        mode: Option<ModeFamily>,
        sources: &[QslSource],
    ) -> Result<AwardSlots, String> {
        let id = match award {
            "dxcc" => AwardId::Dxcc,
            "was" => AwardId::Was,
            "waz" => AwardId::Waz,
            "grids" | "summits" => AwardId::Vucc,
            "iota" => AwardId::Iota,
            "parks" => AwardId::PotaHunter,
            "ituz" => return self.list_slots(ListId::ItuZones, mode, sources),
            "continents" => return self.list_slots(ListId::Continents, mode, sources),
            "provinces" => return self.list_slots(ListId::Provinces, mode, sources),
            "counties" => return self.list_slots(ListId::Counties, mode, sources),
            "usgrids" => return self.list_slots(ListId::UsGrids, mode, sources),
            "prefixes" => return self.list_slots(ListId::Prefixes, mode, sources),
            _ => return Err(format!("no list for {award}")),
        };
        let mut tracker = AwardTracker::new();
        for qso in self.counted_in(mode)? {
            tracker.observe(&qso, qso.confirmed_by_any(sources));
        }
        let bands = tracker.bands();
        let row = |slot: Slot, name: String| SlotRow::new(slot, name, &bands);
        let mut slots: Vec<SlotRow> = Vec::new();
        let complete;
        let countries = self.countries.lock().unwrap_or_else(|p| p.into_inner());
        if id == AwardId::Dxcc {
            let mut worked = tracker.slots(id);
            let mut entities = countries.as_ref().map(|c| c.entities()).unwrap_or_default();
            entities.sort_unstable_by_key(|(_, prefix, _)| *prefix);
            complete = !entities.is_empty();
            for (number, prefix, name) in entities {
                let key = number.to_string();
                let slot = match worked.iter().position(|slot| slot.key == key) {
                    Some(at) => worked.remove(at),
                    None => Slot {
                        key,
                        worked: false,
                        confirmed: false,
                        granted: false,
                        bands: Vec::new(),
                    },
                };
                slots.push(row(slot, format!("{prefix} {name}")));
            }
            // Deleted entities, or every one when there is no file.
            slots.extend(worked.into_iter().map(|slot| {
                let name = format!("Entity {}", slot.key);
                row(slot, name)
            }));
        } else {
            // There is no list of the grids, islands, parks and summits left.
            complete = matches!(id, AwardId::Was | AwardId::Waz);
            let worked = match award {
                "summits" => tracker.summits(),
                _ => tracker.slots(id),
            };
            slots.extend(worked.into_iter().map(|slot| {
                let name = match id {
                    AwardId::Waz => format!("Zone {}", slot.key),
                    _ => slot.key.clone(),
                };
                row(slot, name)
            }));
        }
        Ok(AwardSlots {
            bands: bands.iter().map(|b| b.as_adif().to_string()).collect(),
            slots,
            complete,
        })
    }

    /// Award progress from the whole log, counting a slot confirmed when any
    /// contact for it was confirmed by one of `sources`, with the same counts
    /// per band, per mode group and for VUCC band by band.
    pub fn awards(&self, sources: &[QslSource]) -> Result<AwardBoard, String> {
        let mut tracker = AwardTracker::new();
        let (contacts, from_calls) = self.counted_contacts()?;
        for qso in contacts {
            tracker.observe(&qso, qso.confirmed_by_any(sources));
        }
        let count = |award, confirmable: bool, scope| {
            let p = tracker.progress_in(award, scope);
            Count {
                worked: p.worked,
                confirmed: confirmable.then_some(p.confirmed),
                granted: p.granted,
            }
        };
        let row = |(name, award, confirmable): (&'static str, AwardId, bool)| {
            let c = count(award, confirmable, Scope::All);
            AwardRow {
                name,
                worked: c.worked,
                confirmed: c.confirmed,
                granted: c.granted,
                // VUCC counts 6 m and up, band by band; the grid row counts every band.
                total: (award != AwardId::Vucc)
                    .then(|| tracker.progress(award).total)
                    .flatten(),
            }
        };
        let split = |columns: Vec<String>, scopes: Vec<Scope>| Split {
            columns,
            rows: AWARDS
                .iter()
                .map(|&(name, award, confirmable)| SplitRow {
                    name,
                    cells: scopes
                        .iter()
                        .map(|&scope| count(award, confirmable, scope))
                        .collect(),
                })
                .collect(),
        };
        let bands = tracker.bands();
        let modes = tracker.modes();
        Ok(AwardBoard {
            rows: AWARDS.iter().copied().map(row).collect(),
            vucc: tracker
                .vucc()
                .into_iter()
                .map(|v| AwardRow {
                    name: v.band.label(),
                    worked: v.worked,
                    confirmed: Some(v.confirmed),
                    granted: Some(v.granted),
                    total: Some(v.total),
                })
                .collect(),
            by_band: split(
                bands.iter().map(|b| b.as_adif().to_string()).collect(),
                bands.into_iter().map(Scope::Band).collect(),
            ),
            by_mode: split(
                modes.iter().map(|m| m.label().to_string()).collect(),
                modes.into_iter().map(Scope::Mode).collect(),
            ),
            from_calls,
        })
    }

    /// The CQ DX Marathon for this year and the four before it.
    pub fn marathon(&self, today: UtcDate) -> Result<Vec<MarathonYear>, String> {
        let countries = self.countries();
        let mut marathon = Marathon::new();
        for qso in self.counted_contacts()?.0 {
            marathon.observe(&qso, cq_country(countries.as_deref(), &qso).as_deref());
        }
        Ok((0..MARATHON_YEARS)
            .map(|back| today.year() - back)
            .map(|year| MarathonYear {
                year,
                scores: std::iter::once(MarathonCell::new("All modes", marathon.mixed(year)))
                    .chain(
                        MarathonGroup::ALL.into_iter().map(|group| {
                            MarathonCell::new(group.label(), marathon.group(year, group))
                        }),
                    )
                    .collect(),
            })
            .collect())
    }

    /// The operator's country file, when chosen.
    pub fn countries(&self) -> Option<Arc<Countries>> {
        self.countries
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Read the operator's country file, `cty.csv` or `cty.dat`. `None`
    /// forgets it. A file that cannot be read is refused and the one loaded
    /// before stays.
    pub fn load_country_file(&self, file: Option<&Path>) -> Result<Option<CountryFile>, String> {
        let countries = file
            .map(|file| {
                let data = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
                // Names may be in an older encoding. Prefixes are always ASCII.
                Countries::parse(&String::from_utf8_lossy(&data))
                    .map_err(|e| format!("{}: {e}", file.display()))
            })
            .transpose()?;
        let view = countries.as_ref().map(|c| CountryFile {
            prefixes: c.prefixes(),
            numbers: c.has_numbers(),
        });
        *self.countries.lock().unwrap_or_else(|p| p.into_inner()) = countries.map(Arc::new);
        self.log_changed();
        Ok(view)
    }

    /// Every contact, with the entity and zone its call implies where the
    /// record has none, and how many contacts that changed. For counting
    /// only: never save these.
    fn placed_contacts(&self) -> Result<(Vec<Qso>, usize), String> {
        Ok(self.place(self.logbook.contacts().map_err(err)?))
    }

    fn place(&self, mut contacts: Vec<Qso>) -> (Vec<Qso>, usize) {
        let from = self.counted().place;
        for qso in &mut contacts {
            from.place(qso);
        }
        let Some(countries) = self.countries() else {
            return (contacts, 0);
        };
        let placed = contacts
            .iter_mut()
            .filter_map(|qso| countries.fill(qso).then_some(()))
            .count();
        (contacts, placed)
    }

    fn log_files(&self) -> std::sync::MutexGuard<'_, LogFiles> {
        self.log_files.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The log files, with what each holds that this log does not.
    pub fn log_files_view(&self, said: String) -> Result<FilesView, String> {
        let found = logfiles::log_folder().map_or_else(Vec::new, |f| logfiles::discover(&f));
        let contacts = self.logbook.contacts().map_err(err)?;
        Ok(self.log_files().view(&contacts, found, said))
    }

    pub fn keep_log_file(&self, file: LogFile) -> Result<(), String> {
        self.log_files().keep(file)
    }

    /// Read a log file again. Its missing contacts go into the log only when
    /// the operator chose that for the file.
    pub fn load_log_file(&self, path: &Path) -> Result<String, String> {
        self.log_files().load(path, now_ms())?;
        self.log_changed();
        let add = self.log_files().get(path).is_some_and(|f| f.add);
        let said = if add {
            self.add_from_log_file(path)?
        } else {
            String::new()
        };
        // Contacts deleted here are no news each time the file changes.
        Ok(if said.starts_with("Added") {
            said
        } else {
            String::new()
        })
    }

    /// Keep the logbook a service gave, or note why there is none. The log
    /// itself changes only when the operator chose to add from this copy.
    pub fn take_logbook(
        &self,
        target: SyncTarget,
        got: Result<String, String>,
    ) -> Result<String, String> {
        let kept = got.and_then(|adif| self.log_files().keep_copy(target, &adif, now_ms()));
        match kept {
            Ok(path) => self.load_log_file(&path),
            Err(why) => {
                self.log_files().copy_failed(target, &why);
                Err(why)
            }
        }
    }

    /// Forget what was read from a log file, and the file too when asked.
    /// Neither the file nor a contact in this log changes.
    pub fn unload_log_file(&self, path: &Path, forget: bool) -> Result<(), String> {
        if forget {
            self.log_files().forget(path)?;
        } else {
            self.log_files().unload(path);
        }
        self.log_changed();
        Ok(())
    }

    /// Read the files due at `moment`. Whether any was.
    pub fn read_due_log_files(&self, moment: Moment) -> (bool, Vec<String>) {
        let due = self.log_files().due(moment);
        let told = due.iter().map(|path| match self.load_log_file(path) {
            Ok(said) => said,
            Err(problem) => problem,
        });
        let told: Vec<String> = told.filter(|said| !said.is_empty()).collect();
        (!due.is_empty(), told)
    }

    /// Put the contacts of a log file that this log lacks into it.
    pub fn add_from_log_file(&self, path: &Path) -> Result<String, String> {
        let (qsos, file) = {
            let files = self.log_files();
            let file = files.get(path).ok_or("that file is not in the list")?;
            (files.contacts(path).to_vec(), file.clone())
        };
        let (added, left) = self.add_missing(&qsos, file.send)?;
        self.log_files().back_up(&added);
        Ok(match (added.len(), left) {
            (0, 0) => String::new(),
            (0, left) => format!(
                "Nothing new from {}. {left} are deleted or changed here",
                file.name
            ),
            (added, _) => format!("Added {added} contacts from {}", file.name),
        })
    }

    /// Why the last new contact is not in the backup.
    pub fn backup_problem(&self) -> Option<String> {
        self.log_files().backup_problem.clone()
    }

    /// Where the backup goes, and whether there is one.
    pub fn set_backup(&self, on: bool, folder: Option<PathBuf>) -> Result<(), String> {
        self.log_files().set_backup(on, folder)
    }

    /// Put back contacts the backup has and this log lacks. Deleted and
    /// corrected ones stay as they are here.
    pub fn restore_backup(&self) -> Result<String, String> {
        let file = self.log_files().backup_file().ok_or("there is no backup")?;
        let (added, _) = self.add_missing(&logfiles::read_backup(&file)?, true)?;
        Ok(match added.len() {
            0 => "This log has everything in the backup".into(),
            1 => "Put back 1 contact from the backup".into(),
            n => format!("Put back {n} contacts from the backup"),
        })
    }

    /// Those added, and how many this log had before in another form.
    fn add_missing(&self, qsos: &[Qso], send: bool) -> Result<(Vec<Qso>, usize), String> {
        let contacts = self.logbook.contacts().map_err(err)?;
        let missing = logfiles::Known::new(&contacts).missing(qsos);
        if missing.is_empty() {
            return Ok((Vec::new(), 0));
        }
        let _changed = self.writing();
        let mut added = Vec::new();
        let mut ids = Vec::new();
        let mut left = 0;
        for qso in missing {
            match self
                .logbook
                .insert_qso_once(&SourceKey::fingerprint(&qso), &qso)
                .map_err(err)?
            {
                Saved::Inserted(id) => {
                    ids.push(id);
                    added.push(qso);
                }
                _ => left += 1,
            }
        }
        if send {
            self.queue_uploads(&ids);
        }
        Ok((added, left))
    }

    fn log_changed(&self) {
        *self.worked.lock().unwrap_or_else(|p| p.into_inner()) = None;
        *self.unconfirmed.lock().unwrap_or_else(|p| p.into_inner()) = None;
        *self.contest.lock().unwrap_or_else(|p| p.into_inner()) = None;
        *self.from_log.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }

    /// Read a contest definition file: JSON naming the contest's points,
    /// multipliers, dupe rule and whether rovers may work a station again.
    pub fn load_contest_definition(&self, file: &Path) -> Result<ContestDefinition, String> {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let definition: ContestDefinition =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        definition
            .check()
            .map_err(|e| format!("{}: {e}", file.display()))?;
        Ok(definition)
    }

    /// Read the operator's check-partial and call history files. `None`
    /// forgets a file. Nothing is downloaded; a file that cannot be read is
    /// refused and the one loaded before stays.
    pub fn load_call_files(
        &self,
        check_partial: Option<&Path>,
        call_history: Option<&Path>,
    ) -> Result<CallFiles, String> {
        let read =
            |p: &Path| std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()));
        let scp = check_partial
            .map(|p| read(p).map(|t| CheckPartial::parse(&t)))
            .transpose()?;
        let history = call_history
            .map(|p| {
                read(p).and_then(|t| {
                    CallHistory::parse(&t).map_err(|e| format!("{}: {e}", p.display()))
                })
            })
            .transpose()?;
        let view = CallFiles {
            check_partial: scp.as_ref().map(CheckPartial::len),
            call_history: history.as_ref().map(CallHistory::len),
        };
        *self.files.lock().unwrap_or_else(|p| p.into_inner()) = (scp, history);
        Ok(view)
    }

    /// Matches, one-character neighbours and history for the call being
    /// typed, from the log and the operator's files. Never changes the call.
    pub fn call_aids(&self, typed: &str) -> Result<CallAids, String> {
        let (matches, neighbours, history) = self.log_aids(typed)?;
        Ok(CallAids {
            matches,
            neighbours,
            history,
            country: self.country_hint(typed)?,
            mobile: mobile_note(typed),
        })
    }

    /// What the log, then the history file, has about a station.
    /// What another Fathom app on this computer may know about a station that
    /// its operator asked about: a name, a place and a grid.
    pub fn answer(&self, request: &LookupRequest) -> LookupAnswer {
        let history = self.sent_before(&request.call);
        match self
            .lookups
            .look_up(&request.call, history.as_ref(), false, now_ms())
        {
            Ok(found) => found.answer(request),
            Err(why) => LookupAnswer::none(request, crate::lookup::one_line(&why)),
        }
    }

    pub fn sent_before(&self, call: &str) -> Option<HistoryHint> {
        self.log_aids(call).ok()?.2
    }

    #[allow(clippy::type_complexity)]
    fn log_aids(
        &self,
        typed: &str,
    ) -> Result<(Vec<String>, Vec<String>, Option<HistoryHint>), String> {
        let mut cache = self.from_log.lock().unwrap_or_else(|p| p.into_inner());
        if cache.is_none() {
            let qsos = self.logbook.contacts().map_err(err)?;
            let calls = CheckPartial::from_calls(qsos.iter().map(|q| q.call.as_str()));
            *cache = Some((calls, CallHistory::from_log(&qsos)));
        }
        let (log_calls, log_history) = cache.as_ref().expect("filled above");
        let files = self.files.lock().unwrap_or_else(|p| p.into_inner());
        let calls = match &files.0 {
            Some(scp) => scp.union(log_calls),
            None => log_calls.clone(),
        };
        Ok((
            calls.matches(typed, 12),
            calls.neighbours(typed, 8),
            log_history.hint(typed, files.1.as_ref()),
        ))
    }

    fn country_hint(&self, typed: &str) -> Result<Option<CountryHint>, String> {
        let (Some(countries), Ok(call)) = (self.countries(), Callsign::parse(typed)) else {
            return Ok(None);
        };
        let Some(place) = countries.place(&call) else {
            return Ok(None);
        };
        let worked = self.worked()?;
        Ok(Some(CountryHint {
            new_entity: place.number.is_some_and(|n| !worked.dxcc.contains(&n)),
            new_zone: u8::try_from(place.cq).is_ok_and(|zone| !worked.zones.contains(&zone)),
            entity: place.entity,
            prefix: place.prefix,
            continent: place.continent,
            cq_zone: place.cq,
            itu_zone: place.itu,
        }))
    }

    /// Run `f` on the session for `setup`, reading it from the log only when
    /// the setup or the log changed since the last call.
    fn with_session<R>(
        &self,
        setup: &ContestSetup,
        f: impl FnOnce(&ContestSession) -> R,
    ) -> Result<R, String> {
        let id = setup.id()?;
        let window = setup.window()?;
        let mut cache = self.contest.lock().unwrap_or_else(|p| p.into_inner());
        if cache.as_ref().is_none_or(|(cached, _)| cached != setup) {
            let countries = self.countries();
            let profile = self.logbook.default_profile().map_err(err)?;
            let home = countries
                .as_ref()
                .zip(profile)
                .and_then(|(countries, profile)| countries.home(&profile.call));
            let mut session = ContestSession::new(setup.rules(id.clone(), home));
            for mut qso in self.placed_contacts()?.0 {
                if window.includes(&qso, &id) {
                    if let Some(countries) = &countries {
                        countries.fill_contest(&mut qso);
                    }
                    session.add(qso);
                }
            }
            if session.rules().qtc.is_some() {
                for series in self.logbook.qtcs(id.clone()).map_err(err)? {
                    if window.holds((series.date, series.time)) {
                        session.add_qtc(series);
                    }
                }
            }
            *cache = Some((setup.clone(), session));
        }
        let (_, session) = cache.as_ref().expect("filled above");
        Ok(f(session))
    }

    /// The live score of the session.
    pub fn contest(
        &self,
        setup: &ContestSetup,
        now: (UtcDate, UtcTime),
    ) -> Result<ContestView, String> {
        self.with_session(setup, |session| {
            let score = session.score();
            let rates = contest_rates(session.qsos(), session.qtcs(), now, setup.off_minutes);
            ContestView {
                qsos: score.qsos,
                dupes: score.dupes,
                points: score.points,
                qtcs: score.qtcs,
                multipliers: score.multipliers,
                not_counted: score.not_counted,
                unplaced: score.unplaced,
                factor: score.factor,
                factor_over: score.factor_over,
                bonus: score.bonus,
                total: score.total,
                on_limit: setup.definition.as_ref().and_then(|d| {
                    d.on_minutes(setup.category.as_deref(), setup.overlay.as_deref())
                }),
                next_serial: session.next_serial(),
                next_serials: session.next_serials(),
                last_received: session.last_received(),
                by_band: session.by_band(),
                rates,
            }
        })
    }

    /// Where the entry stands with QTCs, and with the station `call`.
    pub fn qtcs(&self, setup: &ContestSetup, call: &str) -> Result<QtcView, String> {
        let call = call.trim();
        let theirs = Callsign::parse(call).ok();
        let place = theirs.and_then(|call| self.countries()?.place(&call));
        self.with_session(setup, |session| {
            let rule = session.rules().qtc.as_ref();
            let home = session.rules().home.as_ref();
            let refused = |sent: bool| {
                let (rule, home, place) = (rule?, home?, place.as_ref()?);
                rule.refuses(sent, &home.continent, &place.continent)
            };
            QtcView {
                left: session.qtc_left(call),
                next: session.next_qtc(),
                offer: session.qtc_offer(call),
                no_sending: refused(true),
                no_taking: refused(false),
                series: session.qtcs().iter().rev().cloned().collect(),
            }
        })
    }

    /// Store or correct a QTC series.
    pub fn save_qtc(
        &self,
        setup: &ContestSetup,
        entry: &QtcEntry,
        (date, time): (UtcDate, UtcTime),
    ) -> Result<String, String> {
        let mut lines: Vec<QtcLine> = Vec::new();
        for text in entry.lines.lines().filter(|l| !l.trim().is_empty()) {
            lines.push(QtcLine::read(text, lines.last())?);
        }
        let mut series = QtcSeries {
            id: entry.id,
            contest_id: setup.id()?,
            call: entry.call.trim().to_ascii_uppercase(),
            sent: entry.sent,
            date,
            time,
            freq_hz: entry.freq_hz,
            band: entry.freq_hz.and_then(Band::from_hz),
            mode: match entry.mode.trim() {
                "" => String::new(),
                mode => match Mode::parse(mode).cabrillo() {
                    "FM" => "PH".into(),
                    letters => letters.into(),
                },
            },
            number: entry.number,
            lines,
        };
        let own = self.logbook.default_profile().map_err(err)?;
        if let Some(own) = own.filter(|_| !series.sent) {
            let own = own.call.as_str().to_string();
            if series.lines.iter().any(|l| l.call == own) {
                return Err("a contact with you is not reported to you".into());
            }
        }
        if entry.id == 0 && setup.window()?.away((date, time)).is_some() {
            return Err("the contest is not on now".into());
        }
        let view = self.qtcs(setup, &series.call)?;
        let refused = if series.sent {
            view.no_sending
        } else {
            view.no_taking
        };
        if let Some(why) = refused {
            return Err(why);
        }
        if entry.id != 0 {
            let before = view.series.into_iter().find(|s| s.id == entry.id);
            let before = before.ok_or("that series is not in this contest any more")?;
            series = QtcSeries {
                lines: series.lines,
                number: series.number,
                call: series.call,
                sent: series.sent,
                ..before
            };
        }
        if let Some(why) = self.with_session(setup, |session| {
            if session.rules().qtc.is_none() {
                return Some("this contest has no QTCs".to_string());
            }
            session.qtc_problem(&series)
        })? {
            return Err(why);
        }
        let said = format!(
            "QTC {}/{} {} {}",
            series.number,
            series.lines.len(),
            if series.sent { "sent to" } else { "taken from" },
            series.call
        );
        self.logbook.save_qtc(series).map_err(err)?;
        *self.contest.lock().unwrap_or_else(|p| p.into_inner()) = None;
        Ok(said)
    }

    pub fn delete_qtc(&self, id: i64) -> Result<(), String> {
        self.logbook.delete_qtc(id).map_err(err)?;
        *self.contest.lock().unwrap_or_else(|p| p.into_inner()) = None;
        Ok(())
    }

    /// The sequence that the next serial number on `band` belongs to, and the
    /// number this log would go on with. None when the exchange has no number.
    pub fn contest_series(
        &self,
        setup: &ContestSetup,
        band: Option<&str>,
    ) -> Result<Option<(String, u32)>, String> {
        let id = setup.id()?;
        self.with_session(setup, |session| match (session.next_serials(), band) {
            (Some(next), Some(band)) => {
                let least = next.get(band).copied().unwrap_or(1);
                Some((format!("{id} {band}"), least))
            }
            (Some(_), None) => None,
            // A contest set up by hand can count too, as its exchange says.
            _ => Some((id, session.next_serial().unwrap_or(1))),
        })
    }

    /// What each spot would bring to the contest, in the order given. A spot
    /// that makes no contact, such as one without a mode, brings nothing.
    pub fn contest_spots(
        &self,
        setup: &ContestSetup,
        spots: &[SpotAsked],
        now: (UtcDate, UtcTime),
    ) -> Result<Vec<SpotStanding>, String> {
        let countries = self.countries();
        let id = setup.id()?;
        let mut asked = Vec::new();
        let mut at_home = Vec::new();
        let mut places = Vec::new();
        for (place, spot) in spots.iter().enumerate() {
            let line = EntryLine {
                call: spot.call.clone(),
                freq_hz: Some(spot.freq_hz),
                mode: spot.mode.clone(),
                ..EntryLine::default()
            };
            let Ok(mut qso) = build_qso(&line, None, now) else {
                continue;
            };
            qso.contest_id = Some(id.clone());
            if let Some(countries) = &countries {
                countries.fill(&mut qso);
                countries.fill_contest(&mut qso);
            }
            // The place stands in for the exchange that is not known yet.
            let state = spot.state.as_ref().or(spot.home_state.as_ref());
            qso.srx = state.map(|s| s.to_ascii_uppercase());
            at_home.push(spot.state.is_none() && spot.home_state.is_some());
            places.push(place);
            asked.push(qso);
        }
        let found = self.with_session(setup, |session| session.standings(&asked))?;
        let mut all = vec![SpotStanding::default(); spots.len()];
        for ((mut standing, at_home), place) in found.into_iter().zip(at_home).zip(places) {
            if at_home {
                for need in &mut standing.needs {
                    if need == "new multiplier" || need == "new state" {
                        need.push_str(", at home");
                    }
                }
            }
            all[place] = standing;
        }
        Ok(all)
    }

    /// Write the session to `file` as Cabrillo 3.0, every contact in the
    /// order made, dupes included for the sponsor to judge. Contacts on a
    /// band or in a mode the contest does not have become `X-QSO` lines. The
    /// call and grid come from the station profile.
    pub fn export_cabrillo(
        &self,
        setup: &ContestSetup,
        header: &CabrilloHeader,
        file: &Path,
    ) -> Result<String, String> {
        let profile = self
            .logbook
            .default_profile()
            .map_err(err)?
            .ok_or("set the station call in Settings first")?;
        let id = setup.id()?;
        let text = self.with_session(setup, |session| {
            let written = setup.definition.as_ref().map_or_else(
                || session.qsos().to_vec(),
                |d| d.for_cabrillo(session.qsos()),
            );
            let qsos = written.as_slice();
            let left_out = session.not_counted();
            let given = |tag: &str| {
                let typed = header.more.get(tag).map(|v| v.trim().to_string());
                typed.filter(|v| !v.is_empty())
            };
            let mut more: Vec<(&str, String)> = CABRILLO_MORE
                .iter()
                .filter_map(|tag| Some((*tag, given(tag)?)))
                .collect();
            if id == "WFD" {
                // The Winter Field Day rules ask for the class sent.
                let sent = qsos.iter().find_map(|q| q.stx.as_deref());
                if let Some(class) = sent.and_then(|s| s.split_whitespace().next()) {
                    more.push(("X-EXCHANGE", class.to_string()));
                }
            }
            let operators = operators_of(qsos, header.operators.as_deref()).join(" ");
            write_cabrillo(&CabrilloLog {
                callsign: profile.call.as_str(),
                contest: setup
                    .definition
                    .as_ref()
                    .filter(|d| d.id.trim().eq_ignore_ascii_case(&id))
                    .map_or(id.as_str(), |d| d.cabrillo_name()),
                category_operator: header.category_operator.trim(),
                category_band: header.category_band.trim(),
                category_power: header.category_power.trim(),
                category_mode: category_mode(qsos),
                claimed_score: Some(session.score().total),
                operators: Some(operators.as_str()).filter(|o| !o.is_empty()),
                grid: profile.grid.as_ref().map(|g| g.as_str()),
                name: given("NAME").as_deref(),
                created_by: concat!("FathomLogger ", env!("CARGO_PKG_VERSION")),
                more: &more,
                shape: setup
                    .definition
                    .as_ref()
                    .map_or_else(LineShape::default, LineShape::of)
                    .numbered(qsos),
                left_out: &left_out,
                qtcs: session.qtcs(),
                qsos,
            })
            .map(|text| (text, qsos.len()))
        })??;
        let (text, count) = text;
        write_atomically(file, &text)?;
        Ok(format!(
            "Exported {count} {id} contacts to {}",
            file.display()
        ))
    }

    /// What a live scoreboard is told of the session. `name` is the contest's
    /// name there, when it is not the one in the Cabrillo file.
    pub fn board_report(
        &self,
        setup: &ContestSetup,
        header: &CabrilloHeader,
        name: &str,
        (day, time): (UtcDate, UtcTime),
    ) -> Result<Report, String> {
        let profile = self
            .logbook
            .default_profile()
            .map_err(err)?
            .ok_or("set the station call in Settings first")?;
        let given = |tag: &str| header.more.get(tag).map_or("", |v| v.trim());
        let assisted = match given("CATEGORY-ASSISTED") {
            "ASSISTED" => true,
            "NON-ASSISTED" => false,
            _ => return Err("choose under Cabrillo whether the entry is assisted".into()),
        };
        let multi = match header.category_operator.trim() {
            "MULTI-OP" => true,
            "SINGLE-OP" => false,
            _ => return Err("a check log has no place on the scoreboard".into()),
        };
        let place = self.countries().and_then(|c| c.place(&profile.call));
        let location = given("LOCATION").to_ascii_uppercase();
        let id = setup.id()?;
        self.with_session(setup, |session| {
            let named = setup.definition.as_ref();
            let named = named.filter(|d| d.id.trim().eq_ignore_ascii_case(&id));
            let ours = named.map_or(id.as_str(), |d| d.cabrillo_name());
            Report {
                contest: Some(name.trim())
                    .filter(|n| !n.is_empty())
                    .unwrap_or(ours)
                    .to_string(),
                call: profile.call.as_str().to_string(),
                operators: operators_of(session.qsos(), header.operators.as_deref()),
                power: header.category_power.trim().to_string(),
                assisted,
                transmitter: match (given("CATEGORY-TRANSMITTER"), multi) {
                    ("ONE", _) | ("", false) => "ONE",
                    ("TWO", _) => "TWO",
                    _ => "UNLIMITED",
                },
                multi,
                bands: header.category_band.trim().to_string(),
                mode: category_mode(session.qsos()).to_string(),
                overlay: Some(given("CATEGORY-OVERLAY"))
                    .filter(|o| ["TB-WIRES", "ROOKIE", "CLASSIC", "WIRE-ONLY"].contains(o))
                    .unwrap_or("N/A")
                    .to_string(),
                club: given("CLUB").to_string(),
                country: place.as_ref().map(|p| p.prefix.clone()).unwrap_or_default(),
                cq_zone: place.as_ref().map(|p| p.cq),
                itu_zone: place.as_ref().map(|p| p.itu),
                section: Some(location.clone())
                    .filter(|l| SECTIONS.contains(&l.as_str()))
                    .unwrap_or_default(),
                state: Some(location)
                    .filter(|l| is_state_or_province(l))
                    .unwrap_or_default(),
                grid: profile
                    .grid
                    .as_ref()
                    .map(|g| g.square().to_string())
                    .unwrap_or_default(),
                rows: session.board(),
                score: session.score().total,
                at: format!(
                    "{} {:02}:{:02}:{:02}",
                    day.to_cabrillo(),
                    time.hour(),
                    time.minute(),
                    time.second()
                ),
            }
        })
    }

    /// Write the session as the EDI files VHF contests take, one for each
    /// band. With one band the file is `file` itself; with more, each has its
    /// band in its name. The days are those of the contest, or else those of
    /// the contacts.
    pub fn export_edi(
        &self,
        setup: &ContestSetup,
        header: &EdiHeader,
        file: &Path,
    ) -> Result<String, String> {
        let profile = self
            .logbook
            .default_profile()
            .map_err(err)?
            .ok_or("set the station call in Settings first")?;
        if let Some(tag) = header
            .fields
            .keys()
            .find(|k| !EDI_FIELDS.contains(&k.as_str()))
        {
            return Err(format!("an EDI file has no field called {tag}"));
        }
        let id = setup.id()?;
        let definition = setup.definition.as_ref();
        let contest = definition.and_then(|d| d.name.as_deref()).unwrap_or(&id);
        let window = setup.window()?;
        let files = self.with_session(setup, |session| -> Result<Vec<_>, String> {
            let qsos = session.qsos();
            if qsos.is_empty() {
                return Err("no contacts to export".into());
            }
            let mut bands = BTreeSet::new();
            for qso in qsos {
                let call = qso.call.as_str();
                let none = || format!("the contact with {call} has no band");
                bands.insert(qso.band.ok_or_else(none)?);
            }
            let days = qsos.iter().map(|q| q.qso_date);
            let (first, last) = (days.clone().min(), days.max());
            // One that ends at midnight ends the day before.
            let ends = window.until.map(|(day, time)| {
                let before = time.hour() == 0 && time.minute() == 0;
                UtcDate::from_julian_day(day.julian_day() - i64::from(before)).unwrap_or(day)
            });
            let from = window.from.map(|(day, _)| day).or(first);
            // An end that is not set is the last contact's day.
            let days = from.zip(ends.or(last)).ok_or("no contacts to export")?;
            let operators = operators_of(qsos, None);
            let one = |band: Band| {
                let log = EdiLog {
                    contest,
                    days,
                    callsign: profile.call.as_str(),
                    grid: profile.grid.as_ref(),
                    band,
                    fields: &header.fields,
                    operators: &operators,
                    remarks: &header.remarks,
                };
                Ok((band, write_edi(&log, session)?))
            };
            bands.into_iter().map(one).collect()
        })??;
        let many = files.len() > 1;
        let mut written = Vec::new();
        for (band, text) in files {
            let path = if many {
                let stem = file
                    .file_stem()
                    .map_or("log".into(), |s| s.to_string_lossy());
                let name = band_name(band)
                    .unwrap_or("")
                    .replace(' ', "")
                    .replace(',', "_");
                file.with_file_name(format!("{stem}-{name}.edi"))
            } else {
                file.to_path_buf()
            };
            // The operator picked one name. The others may be anything.
            let theirs = many && path.exists();
            if theirs && !std::fs::read(&path).is_ok_and(|b| b.starts_with(b"[REG1TEST;1]")) {
                return Err(format!(
                    "{} is there already and is not an EDI file",
                    path.display()
                ));
            }
            written.push((path, text));
        }
        for (path, text) in &written {
            write_atomically(path, text)?;
        }
        let names: Vec<String> = written
            .iter()
            .map(|(p, _)| p.display().to_string())
            .collect();
        Ok(format!("Exported {contest} to {}", names.join(", ")))
    }

    /// The window's commands run beside each other. One that logs or changes
    /// contacts holds this, so that a second Enter sees the contact the first
    /// one logged. An import does not, so logging goes on during one.
    pub fn turn(&self) -> std::sync::MutexGuard<'_, ()> {
        self.turns.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Clears the worked cache when dropped, on every way out of a write,
    /// so a rebuild that raced the write cannot outlive it.
    fn writing(&self) -> Changed<'_> {
        Changed(self)
    }

    /// Bring every switched-on target's queue in line with the contacts in
    /// `ids`. Saving the log never waits on this and never fails because of
    /// it: a contact that missed its queue is found by
    /// [`Desk::queue_earlier`].
    fn queue_uploads(&self, ids: &[QsoId]) {
        if let Err(e) = self.try_queue_uploads(ids) {
            eprintln!("fathomlogger: upload queue not updated: {e}");
        }
    }

    fn try_queue_uploads(&self, ids: &[QsoId]) -> Result<usize, String> {
        let targets: Vec<SyncTarget> = self
            .logbook
            .sync_targets()
            .map_err(err)?
            .into_iter()
            .map(|(t, _)| t)
            .collect();
        if targets.is_empty() || ids.is_empty() {
            return Ok(0);
        }
        let mut contacts = Vec::with_capacity(ids.len());
        for &id in ids {
            contacts.push((id, self.logbook.get_qso(id).map_err(err)?));
        }
        self.refresh_queue(&targets, &contacts)
    }

    /// Refresh `targets` for `contacts` (`None`: deleted) and save the jobs
    /// that changed, all or none. Returns how many were queued.
    fn refresh_queue(
        &self,
        targets: &[SyncTarget],
        contacts: &[(QsoId, Option<Qso>)],
    ) -> Result<usize, String> {
        let mut guard = self.sync.lock().unwrap_or_else(|p| p.into_inner());
        if guard.is_none() {
            *guard = Some(SyncQueue::load(self.logbook.sync_jobs().map_err(err)?));
        }
        let queue = guard.as_mut().expect("loaded above");
        let (mut save, mut remove, mut queued) = (Vec::new(), Vec::new(), 0);
        for &target in targets {
            let items: Vec<_> = contacts
                .iter()
                .map(|(id, q)| (*id, q.as_ref().and_then(|q| upload_payload(q, target))))
                .collect();
            let done = queue.refresh(target, &items, now_ms());
            save.extend(done.saved.iter().filter_map(|id| queue.job(*id).cloned()));
            remove.extend(done.withdrawn);
            queued += done.queued;
        }
        if let Err(e) = self.logbook.save_sync_jobs(&save, &remove) {
            // Read the queue again from the file next time.
            *guard = None;
            return Err(err(e));
        }
        Ok(queued)
    }

    /// The upload targets with their switches and queue counts.
    pub fn sync_status(&self) -> Result<Vec<TargetView>, String> {
        let on = self.logbook.sync_targets().map_err(err)?;
        let jobs = self.logbook.sync_jobs().map_err(err)?;
        Ok(UPLOAD_TARGETS
            .iter()
            .map(|&(target, name, takes)| {
                let mine: Vec<_> = jobs.iter().filter(|j| j.target == target).collect();
                let count = |states: &[SyncState]| {
                    mine.iter().filter(|j| states.contains(&j.state)).count()
                };
                TargetView {
                    target,
                    name: name.into(),
                    takes: takes.into(),
                    on: on.iter().any(|(t, _)| *t == target),
                    waiting: count(&[
                        SyncState::Pending,
                        SyncState::RetryWait,
                        SyncState::InFlight,
                    ]),
                    sent: count(&[SyncState::Succeeded]),
                    failed: count(&[SyncState::Failed]),
                    conflicts: count(&[SyncState::Conflict]),
                    last_error: mine
                        .iter()
                        .rev()
                        .find(|j| j.state != SyncState::Succeeded)
                        .and_then(|j| j.last_error.clone()),
                }
            })
            .collect())
    }

    /// Switch an upload target on or off. Only contacts saved after it is
    /// switched on are queued; [`Desk::queue_earlier`] adds the rest. Off
    /// keeps the target's queue for when it is switched on again.
    pub fn set_sync_target(&self, target: SyncTarget, on: bool) -> Result<Vec<TargetView>, String> {
        if !UPLOAD_TARGETS.iter().any(|(t, _, _)| *t == target) {
            return Err("that is not an upload target".into());
        }
        self.logbook
            .set_sync_target(target, on.then(now_ms))
            .map_err(err)?;
        self.sync_status()
    }

    /// Queue every contact in the log that `target` takes and has not
    /// received as it now is. Running it twice queues nothing new.
    pub fn queue_earlier(&self, target: SyncTarget) -> Result<String, String> {
        let name = UPLOAD_TARGETS
            .iter()
            .find(|(t, _, _)| *t == target)
            .map(|(_, n, _)| *n)
            .ok_or("that is not an upload target")?;
        let contacts: Vec<_> = self
            .logbook
            .contacts()
            .map_err(err)?
            .into_iter()
            .filter_map(|q| q.id.map(|id| (id, Some(q))))
            .collect();
        let queued = self.refresh_queue(&[target], &contacts)?;
        Ok(match queued {
            0 => format!("Every contact {name} takes is already queued or sent"),
            1 => format!("Queued 1 contact for {name}"),
            n => format!("Queued {n} contacts for {name}"),
        })
    }

    /// Send `target`'s failed jobs again from their first attempt.
    pub fn retry_failed(&self, target: SyncTarget) -> Result<Vec<TargetView>, String> {
        {
            let mut guard = self.sync.lock().unwrap_or_else(|p| p.into_inner());
            if guard.is_none() {
                *guard = Some(SyncQueue::load(self.logbook.sync_jobs().map_err(err)?));
            }
            let queue = guard.as_mut().expect("loaded above");
            let failed: Vec<i64> = queue
                .jobs()
                .iter()
                .filter(|j| j.target == target && j.state == SyncState::Failed)
                .map(|j| j.id)
                .collect();
            let now = now_ms();
            for &id in &failed {
                queue.retry(id, now).map_err(|e| e.to_string())?;
            }
            let save: Vec<_> = failed
                .iter()
                .filter_map(|id| queue.job(*id).cloned())
                .collect();
            if let Err(e) = self.logbook.save_sync_jobs(&save, &[]) {
                *guard = None;
                return Err(err(e));
            }
        }
        self.sync_status()
    }

    /// Change the upload queue and keep what changed. `change` gives the ids.
    fn change_queue<T>(
        &self,
        change: impl FnOnce(&mut SyncQueue) -> (Vec<i64>, T),
    ) -> Result<T, String> {
        let mut guard = self.sync.lock().unwrap_or_else(|p| p.into_inner());
        if guard.is_none() {
            *guard = Some(SyncQueue::load(self.logbook.sync_jobs().map_err(err)?));
        }
        let queue = guard.as_mut().expect("loaded above");
        let (ids, answer) = change(queue);
        let save: Vec<_> = ids
            .iter()
            .filter_map(|id| queue.job(*id).cloned())
            .collect();
        if let Err(e) = self.logbook.save_sync_jobs(&save, &[]) {
            *guard = None;
            return Err(err(e));
        }
        Ok(answer)
    }

    /// Send `target`'s waiting contacts of `call`, `batch` at a time and at
    /// most `most`. `send` gives one outcome for each it gets. Contacts of
    /// another station call, or of none, stay: an account is for one call.
    #[cfg(test)]
    pub fn send_waiting(
        &self,
        target: SyncTarget,
        call: &str,
        batch: usize,
        most: usize,
        send: impl FnMut(&[Contact]) -> Vec<Outcome>,
    ) -> Result<String, String> {
        self.run_queue(target, call, batch, most, i64::MAX, send)?
            .said()
    }

    /// Whether a contact queued by `until_ms` waits for `target`.
    pub fn waits(&self, target: SyncTarget, until_ms: i64) -> Result<bool, String> {
        let on = self.logbook.sync_targets().map_err(err)?;
        if !on.iter().any(|(t, _)| *t == target) {
            return Ok(false);
        }
        self.change_queue(|queue| {
            let changed = queue.reap(now_ms());
            let waits = queue.jobs().iter().any(|j| {
                j.target == target
                    && matches!(j.state, SyncState::Pending | SyncState::RetryWait)
                    && j.next_attempt_ms <= until_ms
            });
            (changed, waits)
        })
    }

    /// The contacts not at `target` yet, newest first, at most `most`.
    pub fn unsent(&self, target: SyncTarget, most: usize) -> Result<Vec<Unsent>, String> {
        let jobs = self.logbook.sync_jobs().map_err(err)?;
        let mut out = Vec::new();
        for job in jobs.iter().rev().filter(|j| unsent(j, target)).take(most) {
            let field = |name: &str| value_in(&job.payload, name).unwrap_or_default();
            out.push(Unsent {
                call: field("CALL"),
                date: field("QSO_DATE"),
                time: field("TIME_ON").chars().take(4).collect(),
                band: field("BAND"),
                mode: field("MODE"),
                station: field("STATION_CALLSIGN"),
                state: job.state,
                error: job.last_error.clone(),
            });
        }
        Ok(out)
    }

    /// Write every contact not at `target` yet to `file`. The queue stays as
    /// it is. Gives the jobs, for [`Desk::mark_sent`].
    pub fn export_unsent(&self, target: SyncTarget, file: &Path) -> Result<Exported, String> {
        let jobs = self.logbook.sync_jobs().map_err(err)?;
        let (mut ids, mut contacts) = (Vec::new(), Vec::new());
        for job in jobs.into_iter().filter(|j| unsent(j, target)) {
            ids.push(job.id);
            contacts.push(Contact {
                adif: job.payload,
                before: None,
            });
        }
        write_atomically(file, &crate::uploads::one_file(&contacts))?;
        Ok(Exported {
            said: format!("Wrote {} contacts to {}", ids.len(), file.display()),
            ids,
        })
    }

    /// The operator uploaded these another way. One that was corrected or
    /// sent meanwhile is left as it is.
    pub fn mark_sent(&self, target: SyncTarget, ids: &[i64]) -> Result<Vec<TargetView>, String> {
        self.change_queue(|queue| {
            let mut changed = Vec::new();
            for &id in ids {
                let Some(job) = queue.job(id).filter(|j| unsent(j, target)) else {
                    continue;
                };
                if job.state == SyncState::Failed {
                    let _ = queue.retry(id, 0);
                }
                queue.begin_waiting(target, 1, 0, |j| j.id == id);
                if queue.succeed(id).is_ok() {
                    changed.push(id);
                }
            }
            (changed, ())
        })?;
        self.sync_status()
    }

    pub fn run_queue(
        &self,
        target: SyncTarget,
        call: &str,
        batch: usize,
        most: usize,
        until_ms: i64,
        mut send: impl FnMut(&[Contact]) -> Vec<Outcome>,
    ) -> Result<Ran, String> {
        let name = target_name(target)?;
        let on = self.logbook.sync_targets().map_err(err)?;
        if !on.iter().any(|(t, _)| *t == target) {
            return Err(format!("switch {name} on first"));
        }
        let made_as = |job: &SyncJob| station_of(&job.payload).as_deref() == Some(call);
        let (mut sent, mut refused, mut in_a_row) = (0, 0, 0);
        let (mut why, mut away) = (String::new(), None);
        let (mut offline, mut trouble) = (false, None);
        while sent + refused < most && away.is_none() {
            let room = batch.min(most - sent - refused);
            let (ids, contacts) = self.change_queue(|queue| {
                let mut changed = queue.reap(now_ms());
                let jobs = queue.begin_waiting(target, room, now_ms(), |j| {
                    j.next_attempt_ms <= until_ms && made_as(j)
                });
                let ids: Vec<i64> = jobs.iter().map(|j| j.id).collect();
                changed.extend(&ids);
                let contacts: Vec<_> = jobs
                    .into_iter()
                    .map(|job| Contact {
                        before: queue
                            .jobs()
                            .iter()
                            .rfind(|j| {
                                j.target == target
                                    && j.subject == job.subject
                                    && j.state == SyncState::Succeeded
                            })
                            .map(|j| j.payload.clone()),
                        adif: job.payload,
                    })
                    .collect();
                (changed, (ids, contacts))
            })?;
            if ids.is_empty() {
                break;
            }
            let mut outcomes = send(&contacts);
            outcomes.resize(ids.len(), Outcome::Later("no answer".into()));
            for outcome in &outcomes {
                match outcome {
                    Outcome::Sent => (sent, in_a_row) = (sent + 1, 0),
                    Outcome::Refused(said) => {
                        (refused, in_a_row) = (refused + 1, in_a_row + 1);
                        why = said.clone();
                    }
                    Outcome::Later(said) => {
                        away = Some(said.clone());
                        trouble = Some(said.clone());
                    }
                    Outcome::Offline(said) => {
                        away = Some(said.clone());
                        offline = true;
                    }
                }
            }
            self.change_queue(|queue| {
                for (&id, outcome) in ids.iter().zip(&outcomes) {
                    // One settled some other way meanwhile stays as it is.
                    let _ = match outcome {
                        Outcome::Sent => queue.succeed(id),
                        Outcome::Later(why) | Outcome::Offline(why) => {
                            queue.postpone(id, now_ms() + LATER_MS, why)
                        }
                        Outcome::Refused(why) => queue.refuse(id, why),
                    };
                }
                (ids.clone(), ())
            })?;
            // Something is wrong with more than one contact.
            if in_a_row >= MOST_REFUSED && away.is_none() {
                trouble = Some(why.clone());
                break;
            }
        }
        let (mine, others) = self.change_queue(|queue| {
            let waiting = |j: &&SyncJob| {
                j.target == target && matches!(j.state, SyncState::Pending | SyncState::RetryWait)
            };
            let all = queue.jobs().iter().filter(waiting).count();
            let mine = queue.jobs().iter().filter(waiting);
            let mine = mine.filter(|j| made_as(j)).count();
            (Vec::new(), (mine, all - mine))
        })?;
        let some = |n: usize| match n {
            1 => "1 contact".to_string(),
            n => format!("{n} contacts"),
        };
        let mut said = match (sent, refused) {
            (0, 0) if away.is_none() => vec![format!("Nothing to send to {name} as {call}")],
            (0, _) => Vec::new(),
            (n, _) => vec![format!("Sent {} to {name}", some(n))],
        };
        if refused > 0 {
            said.push(format!("{} refused. {why}", some(refused)));
        }
        if let Some(why) = &away {
            said.push(format!(
                "{} not sent and kept in the queue. {why}",
                some(mine)
            ));
        } else if mine > 0 {
            said.push(format!("{} still waiting", some(mine)));
        }
        let said = said.join(". ");
        Ok(Ran {
            said,
            others,
            call: call.into(),
            waiting: mine,
            failed: refused > 0 || away.is_some(),
            offline,
            trouble,
        })
    }

    /// How this log's uploads, sharing and backup stand, for the station
    /// panel. It names no contact, call or account.
    pub fn health(&self, now_ms: i64) -> Vec<HealthItem> {
        let mut items = Vec::new();
        let on: Vec<_> = self
            .sync_status()
            .unwrap_or_default()
            .into_iter()
            .filter(|t| t.on)
            .collect();
        if !on.is_empty() {
            let refused = |t: &&TargetView| t.failed + t.conflicts > 0;
            items.push(HealthItem {
                kind: "uploads".into(),
                waiting: count(on.iter().map(|t| t.waiting).sum()),
                review: count(on.iter().map(|t| t.failed + t.conflicts).sum()),
                last_ok_ms: None,
                problem: on
                    .iter()
                    .find(refused)
                    .map(|t| format!("{} refused some", t.name))
                    .unwrap_or_default(),
            });
        }
        let shared = self.last_share.lock().unwrap_or_else(|p| p.into_inner());
        items.extend(shared.clone());
        drop(shared);
        let (file, problem) = {
            let files = self.log_files();
            (files.backup_file(), files.backup_problem())
        };
        let logged = !self.logbook.search("", 1).unwrap_or_default().is_empty();
        if let Some(file) = file.filter(|_| logged) {
            // Each contact is added as it is logged, so a backup without a
            // problem is as new as the log.
            let whole = problem.is_none() && file.exists();
            items.push(HealthItem {
                kind: "backup".into(),
                last_ok_ms: if whole {
                    Some(now_ms)
                } else {
                    logfiles::changed_ms(&file)
                },
                problem: if problem.is_some() {
                    "the last contact was not backed up".into()
                } else {
                    String::new()
                },
                ..HealthItem::default()
            });
        }
        items
    }

    /// How many contacts the log has.
    pub fn size(&self) -> Result<usize, String> {
        Ok(self.logbook.contacts().map_err(err)?.len())
    }

    pub fn info(&self) -> Result<Info, String> {
        Ok(Info {
            path: self.path.display().to_string(),
            profile: self
                .logbook
                .default_profile()
                .map_err(err)?
                .as_ref()
                .map(profile_view),
            seat: self
                .open_shift()?
                .map(|s| Seat {
                    position: s.position,
                    helper: s.helper.map(|c| c.as_str().to_string()),
                })
                .unwrap_or_default(),
        })
    }

    fn open_shift(&self) -> Result<Option<Shift>, String> {
        let newest = self.logbook.shifts(1).map_err(err)?.pop();
        Ok(newest.filter(|s| s.end_ms.is_none()))
    }

    /// Say which radio position this is and who types for the operator.
    /// Contacts already logged keep what they have.
    pub fn sit(&self, seat: &Seat, now_ms: i64) -> Result<Info, String> {
        let profile = self
            .logbook
            .default_profile()
            .map_err(err)?
            .ok_or("set the station call in Settings first")?;
        let text = |v: &Option<String>| v.as_deref().unwrap_or("").trim().to_string();
        let helper = match text(&seat.helper) {
            t if t.is_empty() => None,
            t => Some(Callsign::parse(&t).map_err(err)?),
        };
        let own = profile.operator.as_ref().unwrap_or(&profile.call);
        self.change_shift(Shift {
            helper: helper.filter(|h| h != own),
            station_call: profile.call,
            operator: profile.operator,
            position: position_name(&text(&seat.position))?,
            start_ms: now_ms,
            end_ms: None,
        })?;
        self.info()
    }

    /// Begin `next` unless the same people already sit there.
    fn change_shift(&self, next: Shift) -> Result<(), String> {
        let same = self.open_shift()?.is_some_and(|open| {
            Shift {
                start_ms: next.start_ms,
                ..open
            } == next
        });
        if same {
            return Ok(());
        }
        self.logbook.start_shift(&next).map_err(err)
    }

    /// The last shifts at this computer, newest first.
    pub fn shifts(&self) -> Result<Vec<ShiftRow>, String> {
        let text = |c: Option<Callsign>| c.map(|c| c.as_str().to_string());
        Ok(self
            .logbook
            .shifts(SHOWN_SHIFTS)
            .map_err(err)?
            .into_iter()
            .map(|s| ShiftRow {
                operator: s.operator.unwrap_or(s.station_call).as_str().to_string(),
                helper: text(s.helper),
                position: s.position,
                start_ms: s.start_ms,
                end_ms: s.end_ms,
            })
            .collect())
    }

    /// Change the station profile, or start one, by the same rules as
    /// `fathomlogger profile`. Contacts already logged keep what they were
    /// signed with.
    pub fn save_profile(&self, edit: &ProfileEdit) -> Result<Info, String> {
        self.save_profile_at(edit, now_ms())
    }

    /// Another operator or station call begins a shift at the same position.
    /// Whoever typed for the last operator does not carry over.
    fn save_profile_at(&self, edit: &ProfileEdit, now_ms: i64) -> Result<Info, String> {
        let current = self.logbook.default_profile().map_err(err)?;
        let profile = edit.apply(current)?;
        self.logbook.save_profile(&profile).map_err(err)?;
        // Where the entrant is decides the points of some contests.
        *self.contest.lock().unwrap_or_else(|p| p.into_inner()) = None;
        let open = self.open_shift()?;
        let stays = open
            .as_ref()
            .is_some_and(|s| s.station_call == profile.call && s.operator == profile.operator);
        if !stays {
            self.change_shift(Shift {
                station_call: profile.call,
                operator: profile.operator,
                helper: None,
                position: open.and_then(|s| s.position),
                start_ms: now_ms,
                end_ms: None,
            })?;
        }
        self.info()
    }

    /// What the totals above the log say. Each is what its list holds.
    pub fn log_totals(&self, today: UtcDate) -> Result<LogTotals, String> {
        let confirmed = HistoryQuery::parse("confirmed:yes").ok_or("no such search")?;
        let mut totals = LogTotals::default();
        let mut last: Option<Qso> = None;
        for qso in self.logbook.contacts().map_err(err)? {
            totals.contacts += 1;
            totals.today += usize::from(qso.qso_date == today);
            totals.confirmed += usize::from(confirmed.matches(&qso));
            let at = |q: &Qso| (q.qso_date, q.time_on);
            if last.as_ref().is_none_or(|old| at(old) <= at(&qso)) {
                last = Some(qso);
            }
        }
        // As Awards counts them, with what the country file adds.
        totals.entities = self.worked()?.dxcc.len();
        if let Some(qso) = last {
            let place = self.country_hint(qso.call.as_str())?;
            totals.last_entity = place.map(|p| p.entity);
            totals.last = Some(Row::from(&qso));
        }
        Ok(totals)
    }

    /// Who has logged under the profile's station call, busiest today first.
    /// `today` is a UTC day.
    pub fn operators(&self, today: UtcDate) -> Result<Vec<OperatorTotal>, String> {
        self.totals(today, |q| {
            q.operator.as_ref().map(|c| c.as_str().to_string())
        })
    }

    fn totals(
        &self,
        today: UtcDate,
        of: impl Fn(&Qso) -> Option<String>,
    ) -> Result<Vec<OperatorTotal>, String> {
        let station = self.logbook.default_profile().map_err(err)?.map(|p| p.call);
        let mut totals = std::collections::BTreeMap::new();
        for qso in self.logbook.contacts().map_err(err)? {
            if station.is_some() && qso.station_call != station {
                continue;
            }
            let (day, all) = totals.entry(of(&qso)).or_insert((0, 0));
            *all += 1;
            *day += usize::from(qso.qso_date == today);
        }
        let mut totals: Vec<_> = totals
            .into_iter()
            .map(|(call, (today, total))| OperatorTotal { call, today, total })
            .collect();
        totals.sort_by_key(|t| std::cmp::Reverse((t.today, t.total)));
        Ok(totals)
    }

    /// Contacts made at each radio position under the profile's station call.
    pub fn positions(&self, today: UtcDate) -> Result<Vec<OperatorTotal>, String> {
        let totals = self.totals(today, |q| q.adif_value(POSITION_FIELD).map(str::to_string))?;
        Ok(totals.into_iter().filter(|t| t.call.is_some()).collect())
    }

    fn recent_for_dupes(&self) -> Result<Vec<Qso>, String> {
        self.logbook.search("", DUPE_SCAN).map_err(err)
    }

    #[cfg(test)]
    pub fn check(&self, line: &EntryLine, at: (UtcDate, UtcTime)) -> Result<Check, String> {
        self.check_in(line, at, None)
    }

    /// The readouts for the entry line. In a contest the dupe is the
    /// contest's, and the check says what the contact would score.
    pub fn check_in(
        &self,
        line: &EntryLine,
        at: (UtcDate, UtcTime),
        contest: Option<&ContestSetup>,
    ) -> Result<Check, String> {
        let recent = self.recent_for_dupes()?;
        let check = check_entry(line, &recent, at, DEFAULT_DUPE_MINUTES);
        let mut dupe = check
            .dupe_of
            .and_then(|id| recent.iter().find(|q| q.id == Some(id)))
            .map(Row::from);
        let mut scored = None;
        if let (Some(setup), true) = (contest, check.problems.is_empty()) {
            if let Ok(mut qso) = build_qso(line, None, at) {
                qso.contest_id = Some(setup.id()?);
                setup.mark(&mut qso);
                if let Some(countries) = self.countries() {
                    countries.fill(&mut qso);
                    countries.fill_contest(&mut qso);
                }
                let outside = setup.window()?.outside(&qso);
                let (of, preview) = self.with_session(setup, |session| {
                    (session.dupe_of(&qso).map(Row::from), session.check(&qso))
                })?;
                dupe = of;
                scored = Some(ContestCheck {
                    points: preview.points,
                    new_multiplier: preview.new_multiplier,
                    band_change: preview.band_change,
                    exchange: preview.exchange,
                    not_counted: outside.or(preview.not_counted),
                });
            }
        }
        Ok(Check {
            ready: check.problems.is_empty() && dupe.is_none(),
            contest: scored,
            band: check.band.map(|b| b.as_adif().to_string()),
            dupe,
            problems: check
                .problems
                .into_iter()
                .map(|p| Problem {
                    field: p.field.to_string(),
                    message: p.message,
                })
                .collect(),
        })
    }

    /// Log the entry line. A dupe is stored only with `confirm_dupe`.
    #[cfg(test)]
    pub fn log(
        &self,
        line: &EntryLine,
        confirm_dupe: bool,
        at: (UtcDate, UtcTime),
    ) -> Result<Logged, String> {
        self.log_in(line, confirm_dupe, at, None)
    }

    /// Log the entry line, into `contest` when one is set up: the contact
    /// carries its `CONTEST_ID`, and a contest dupe needs `confirm_dupe`.
    pub fn log_in(
        &self,
        line: &EntryLine,
        confirm_dupe: bool,
        at: (UtcDate, UtcTime),
        contest: Option<&ContestSetup>,
    ) -> Result<Logged, String> {
        let _changed = self.writing();
        let check = self.check_in(line, at, contest)?;
        if let Some(problem) = check.problems.into_iter().next() {
            return Ok(Logged::Refused { problem });
        }
        if let (Some(of), false) = (check.dupe, confirm_dupe) {
            return Ok(Logged::Dupe { of });
        }
        let exchange = check.contest.and_then(|c| c.exchange);
        if let (Some(message), false) = (exchange, confirm_dupe) {
            return Ok(Logged::Unsure {
                problem: Problem {
                    field: "exchangeRcvd".into(),
                    message,
                },
            });
        }
        let profile = self.logbook.default_profile().map_err(err)?;
        let mut qso = match build_qso(line, profile.as_ref(), at) {
            Ok(qso) => qso,
            Err(p) => {
                return Ok(Logged::Refused {
                    problem: Problem {
                        field: p.field.to_string(),
                        message: p.message,
                    },
                })
            }
        };
        if let Some(shift) = self.open_shift()? {
            shift.mark_entry(&mut qso);
        }
        if let Some(setup) = contest {
            qso.contest_id = Some(setup.id()?);
            setup.mark(&mut qso);
            for exchange in [&mut qso.stx, &mut qso.srx] {
                *exchange = exchange.take().map(|text| text.to_uppercase());
            }
            if let Some(definition) = &setup.definition {
                fill_exchange_fields(&mut qso, definition);
            }
        } else {
            // In a contest only what was sent counts.
            let there = line.their_ref.trim().is_empty();
            let history = self.sent_before(qso.call.as_str());
            self.lookups.fill(&mut qso, history.as_ref(), there);
        }
        // Register the fingerprint too, so importing this log's own export
        // later finds the contact instead of adding it again.
        let id = match self
            .logbook
            .insert_qso_once(&SourceKey::fingerprint(&qso), &qso)
            .map_err(err)?
        {
            Saved::Inserted(id) => id,
            // A confirmed dupe in the same minute as the first contact.
            _ if confirm_dupe => self.logbook.insert_qso(&qso).map_err(err)?,
            Saved::Filled(id) | Saved::AlreadyStored { id, .. } => {
                match self.logbook.get_qso(id).map_err(err)? {
                    Some(q) => return Ok(Logged::Dupe { of: Row::from(&q) }),
                    // The contact with this fingerprint was deleted: this is
                    // a new one, and the deleted one stays restorable.
                    None => self.logbook.insert_qso(&qso).map_err(err)?,
                }
            }
        };
        self.queue_uploads(&[id]);
        self.log_files().back_up(std::slice::from_ref(&qso));
        self.relay.tell(&qso, Origin::Own);
        let mut stored = qso;
        stored.id = Some(id);
        Ok(Logged::Saved {
            row: Row::from(&stored),
        })
    }

    /// A saved contact and its history, for the correction form.
    pub fn contact(&self, id: i64) -> Result<ContactView, String> {
        let qso = self
            .logbook
            .get_qso(QsoId(id))
            .map_err(err)?
            .ok_or("that contact is not in the log")?;
        Ok(ContactView {
            id,
            edit: ContactEdit::from_qso(&qso),
            contest: qso.contest_id.clone(),
            history: self.history(id)?,
        })
    }

    fn history(&self, id: i64) -> Result<Vec<HistoryRow>, String> {
        Ok(self
            .logbook
            .revisions(QsoId(id))
            .map_err(err)?
            .iter()
            .map(HistoryRow::from)
            .collect())
    }

    /// Save a correction. Fields the form does not show stay as they were.
    pub fn edit_contact(&self, id: i64, edit: &ContactEdit) -> Result<Edited, String> {
        let _changed = self.writing();
        let stored = self
            .logbook
            .get_qso(QsoId(id))
            .map_err(err)?
            .ok_or("that contact is not in the log")?;
        let mut next = match edit.apply(&stored) {
            Ok(next) => next,
            Err(p) => {
                return Ok(Edited::Refused {
                    problem: Problem {
                        field: p.field.to_string(),
                        message: p.message,
                    },
                })
            }
        };
        if next != stored {
            if let Some(shift) = self.open_shift()? {
                shift.mark_correction(&mut next);
            }
        }
        match self
            .logbook
            .change_qso(&QsoChange::Update(QsoId(id), Box::new(next.clone())))
            .map_err(err)?
        {
            Revised::Unchanged => Ok(Edited::Unchanged),
            Revised::Revision(_) => {
                self.queue_uploads(&[QsoId(id)]);
                Ok(Edited::Saved {
                    row: Box::new(Row::from(&next)),
                })
            }
        }
    }

    /// Contacts shared under the activation key in `file`, with those that
    /// were changed differently on two computers.
    pub fn shared_contacts(&self, file: &Path) -> Result<SharedView, String> {
        let review = self
            .logbook
            .field_review(&activation_key(file)?)
            .map_err(err)?;
        Ok(SharedView {
            shared: review.shared,
            conflicts: review
                .conflicts
                .iter()
                .map(|c| ConflictView {
                    contact: hex(&c.event),
                    sides: c
                        .choices
                        .iter()
                        .map(|side| SideView {
                            version: hex(&side.version),
                            shown: side.shown,
                            deleted: side.deleted,
                            row: Row::from(&side.qso),
                            station: side
                                .qso
                                .station_call
                                .as_ref()
                                .map(|call| call.as_str().to_string()),
                        })
                        .collect(),
                    differences: c
                        .differences()
                        .into_iter()
                        .map(|d| DifferenceView {
                            name: d.name,
                            values: d.values,
                        })
                        .collect(),
                })
                .collect(),
        })
    }

    /// One exchange with the other field computers through a folder. Contacts
    /// made here at `setup.since` or later join the activation first.
    pub fn share(&self, setup: &ShareSetup) -> Result<ShareView, String> {
        let Ok(_one) = self.sharing.try_lock() else {
            return Err("an exchange is still running".into());
        };
        let key = activation_key(&setup.key_file)?;
        let own = share::Computer::new(&setup.label, &setup.device)?;
        let since = share_start(&setup.since)?;
        let (found, mut problems) = share::read(&setup.folder, &own)?;
        let bundles = found.iter().map(|f| f.bundle.clone()).collect();
        let pass = {
            let _changed = self.writing();
            self.logbook
                .exchange_field(&key, since, bundles)
                .map_err(err)?
        };
        let mut computers = Vec::new();
        for (file, standing) in found.iter().zip(&pass.standing) {
            match (standing, &file.computer) {
                (FieldStanding::Refused(why), _) => problems.push(format!("{}: {why}", file.name)),
                (FieldStanding::Behind(behind), Some(name)) => computers.push(ShareComputer {
                    name: name.clone(),
                    behind: *behind,
                }),
                (FieldStanding::Behind(_), None) => {}
            }
        }
        if let Some(data) = &pass.publish {
            share::publish(&setup.folder, &own, data)?;
        }
        share::retire(&setup.folder, &own, &found);
        *self.last_share.lock().unwrap_or_else(|p| p.into_inner()) = Some(HealthItem {
            kind: "shared_log".into(),
            waiting: count(pass.only_here),
            review: count(pass.conflicts),
            last_ok_ms: Some(now_ms()),
            problem: short(problems.first().map_or("", String::as_str)),
        });
        Ok(ShareView {
            joined: pass.joined,
            added: pass.added,
            updated: pass.updated,
            shared: pass.shared,
            conflicts: pass.conflicts,
            only_here: pass.only_here,
            computers,
            problems,
        })
    }

    /// The folder for what this log keeps about live sharing, beside the log.
    pub fn live_folder(&self) -> PathBuf {
        let mut name = self.path.clone().into_os_string();
        name.push(".live");
        name.into()
    }

    /// Contacts from another computer over the network, as in [`Desk::share`].
    pub fn take_live(
        &self,
        key: &[u8; 32],
        records: String,
    ) -> Result<fathomlogger_core::FieldTaken, String> {
        let _changed = self.writing();
        self.logbook.take_field(key, records).map_err(err)
    }

    pub fn live_holding(
        &self,
        key: &[u8; 32],
        since: (UtcDate, UtcTime),
    ) -> Result<fathomlogger_core::FieldHolding, String> {
        self.logbook.field_holding(key, since).map_err(err)
    }

    pub fn live_records(
        &self,
        key: &[u8; 32],
        events: Vec<[u8; 16]>,
        limit: usize,
    ) -> Result<String, String> {
        self.logbook.field_records(key, events, limit).map_err(err)
    }

    /// Settle a conflict with the version the operator chose, and show what
    /// is left. A side that is no longer open is refused.
    pub fn resolve_conflict(
        &self,
        file: &Path,
        contact: &str,
        version: &str,
    ) -> Result<SharedView, String> {
        let key = activation_key(file)?;
        let (Some(contact), Some(version)) = (unhex(contact), unhex(version)) else {
            return Err("that is not a version of a shared contact".into());
        };
        let _changed = self.writing();
        let id = self
            .logbook
            .resolve_field(&key, &contact, &version)
            .map_err(err)?;
        self.queue_uploads(&[id]);
        self.shared_contacts(file)
    }

    /// Delete a contact. It stays in the file and [`Desk::restore_contact`]
    /// brings it back with the same id.
    pub fn delete_contact(&self, id: i64) -> Result<Row, String> {
        let _changed = self.writing();
        let qso = self
            .logbook
            .get_qso(QsoId(id))
            .map_err(err)?
            .ok_or("that contact is not in the log")?;
        self.logbook
            .change_qso(&QsoChange::Delete(QsoId(id)))
            .map_err(err)?;
        self.queue_uploads(&[QsoId(id)]);
        Ok(Row::from(&qso))
    }

    pub fn restore_contact(&self, id: i64) -> Result<Row, String> {
        let _changed = self.writing();
        self.logbook
            .change_qso(&QsoChange::Restore(QsoId(id)))
            .map_err(err)?;
        self.queue_uploads(&[QsoId(id)]);
        self.logbook
            .get_qso(QsoId(id))
            .map_err(err)?
            .map(|q| Row::from(&q))
            .ok_or_else(|| "the restored contact is not readable".into())
    }

    /// Apply one correction to every contact in `ids`, all or none.
    pub fn correct(&self, ids: &[i64], fix: &BulkFix) -> Result<Corrected, String> {
        let _changed = self.writing();
        let mut changes = Vec::new();
        for &id in ids {
            let stored = self
                .logbook
                .get_qso(QsoId(id))
                .map_err(err)?
                .ok_or("a contact to correct is no longer in the log")?;
            match fix.apply(&stored) {
                Ok(next) if next == stored => {}
                Ok(next) => changes.push(QsoChange::Update(QsoId(id), Box::new(next))),
                Err(p) => {
                    return Ok(Corrected::Refused {
                        problem: Problem {
                            field: p.field.to_string(),
                            message: p.message,
                        },
                        call: stored.call.as_str().to_string(),
                    })
                }
            }
        }
        let done = self.logbook.change_qsos(&changes).map_err(err)?;
        let changed_ids: Vec<QsoId> = changes
            .iter()
            .zip(&done)
            .filter(|(_, c)| matches!(c, Revised::Revision(_)))
            .filter_map(|(change, _)| match change {
                QsoChange::Update(id, _) => Some(*id),
                _ => None,
            })
            .collect();
        self.queue_uploads(&changed_ids);
        let changed = changed_ids.len();
        Ok(Corrected::Saved {
            changed,
            unchanged: ids.len() - changed,
        })
    }

    /// Fill blanks of contacts in the log from kept lookup answers. Contest
    /// contacts stay as they were, because a place can change the score.
    pub fn fill_contacts(&self, ids: &[i64], place: bool, grid: bool) -> Result<Corrected, String> {
        let _changed = self.writing();
        let mut changes = Vec::new();
        for &id in ids {
            // One deleted since the lookups began is left out.
            let Some(stored) = self.logbook.get_qso(QsoId(id)).map_err(err)? else {
                continue;
            };
            if stored.contest_id.is_some() {
                continue;
            }
            let edit = ContactEdit::from_qso(&stored);
            let there = edit.their_ref.is_empty()
                && ["POTA_REF", "SOTA_REF", "WWFF_REF", "SIG_INFO"]
                    .iter()
                    .all(|f| stored.adif_value(f).is_none());
            let mut next = stored.clone();
            let history = self.sent_before(stored.call.as_str());
            self.lookups
                .fill_old(&mut next, history.as_ref(), there, place, grid);
            if next != stored {
                changes.push(QsoChange::Update(QsoId(id), Box::new(next)));
            }
        }
        self.logbook.change_qsos(&changes).map_err(err)?;
        let changed: Vec<QsoId> = changes
            .iter()
            .filter_map(|change| match change {
                QsoChange::Update(id, _) => Some(*id),
                _ => None,
            })
            .collect();
        self.queue_uploads(&changed);
        Ok(Corrected::Saved {
            changed: changed.len(),
            unchanged: ids.len() - changed.len(),
        })
    }

    /// Send the newest contact to a program again, because the operator asked.
    pub fn tell_again(&self, address: &str) -> Result<String, String> {
        let last = self.logbook.search("", 1).map_err(err)?.pop();
        self.relay
            .send_again(address, &last.ok_or("the log is empty")?)
    }

    /// Contacts that look logged twice: the same call, band and mode within
    /// `minutes`. Oldest group first; each group oldest first.
    pub fn duplicates(&self, minutes: u32) -> Result<Vec<Vec<Row>>, String> {
        let qsos = self.logbook.contacts().map_err(err)?;
        let by_id: std::collections::HashMap<_, _> =
            qsos.iter().filter_map(|q| Some((q.id?, q))).collect();
        Ok(find_duplicates(&qsos, minutes)
            .into_iter()
            .map(|group| group.iter().map(|id| Row::from(by_id[id])).collect())
            .collect())
    }

    /// Cards waiting to go out, by `route` when given, at most `per_card`
    /// contacts to a card.
    pub fn qsl_queue(
        &self,
        route: Option<QslRoute>,
        per_card: usize,
    ) -> Result<Vec<CardView>, String> {
        let qsos = self.logbook.contacts().map_err(err)?;
        Ok(qsl_cards(&qsos, route, per_card)
            .into_iter()
            .map(|card| CardView {
                call: card.call,
                via: card.via,
                route: card.route,
                rows: card.qsos.into_iter().map(Row::from).collect(),
            })
            .collect())
    }

    /// Contacts with exactly `call` from `from` to `to` (UTC days, either
    /// end open), oldest first, for recording a received card.
    pub fn contacts_with(
        &self,
        call: &str,
        from: Option<&str>,
        to: Option<&str>,
    ) -> Result<Vec<Row>, String> {
        let day = |raw: Option<&str>| -> Result<Option<UtcDate>, String> {
            raw.map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| {
                    UtcDate::parse_adif(&s.replace('-', ""))
                        .map_err(|_| format!("{s} is not a date (YYYY-MM-DD)"))
                })
                .transpose()
        };
        let (from, to) = (day(from)?, day(to)?);
        let call = call.trim().to_ascii_uppercase();
        let mut found: Vec<Qso> = self
            .logbook
            .contacts()
            .map_err(err)?
            .into_iter()
            .filter(|q| q.call.as_str() == call)
            .filter(|q| from.is_none_or(|d| q.qso_date >= d) && to.is_none_or(|d| q.qso_date <= d))
            .collect();
        found.sort_by_key(|q| (q.qso_date, q.time_on));
        Ok(found.iter().map(Row::from).collect())
    }

    /// Queue, unqueue, or mark sent or received, all or none. Each changed
    /// contact gets a revision. Returns how many changed.
    pub fn mark_qsl(
        &self,
        ids: &[i64],
        action: &QslAction,
        today: UtcDate,
    ) -> Result<usize, String> {
        let _changed = self.writing();
        let mark = match action {
            QslAction::Queue { route } => QslMark::Queue { route: *route },
            QslAction::Unqueue => QslMark::Unqueue,
            QslAction::Sent => QslMark::Sent { date: today },
            QslAction::Received { route } => QslMark::Received {
                date: today,
                route: *route,
            },
        };
        let mut changes = Vec::new();
        for &id in ids {
            let stored = self
                .logbook
                .get_qso(QsoId(id))
                .map_err(err)?
                .ok_or("a contact is no longer in the log")?;
            let next = mark.apply(&stored);
            if next != stored {
                changes.push(QsoChange::Update(QsoId(id), Box::new(next)));
            }
        }
        let done = self.logbook.change_qsos(&changes).map_err(err)?;
        Ok(done
            .iter()
            .filter(|c| matches!(c, Revised::Revision(_)))
            .count())
    }

    /// Deleted contacts, most recently deleted first.
    pub fn deleted_contacts(&self, limit: usize) -> Result<Vec<Row>, String> {
        Ok(self
            .logbook
            .deleted(limit)
            .map_err(err)?
            .iter()
            .map(Row::from)
            .collect())
    }

    /// Newest first. An empty query lists the latest contacts.
    #[cfg(test)]
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<Row>, String> {
        self.find(query, None, limit)
    }

    /// The first `limit` contacts of a search in the order asked for, newest
    /// first without one.
    pub fn find(
        &self,
        query: &str,
        sort: Option<LogSort>,
        limit: usize,
    ) -> Result<Vec<Row>, String> {
        let (rest, place, wanted) = split_search(query);
        let Some(place_query) = HistoryQuery::parse(&place) else {
            return Ok(Vec::new());
        };
        let all = sort.is_some() || wanted || !place.is_empty();
        let mut found = self
            .logbook
            .search(&rest, if all { usize::MAX } else { limit })
            .map_err(err)?;
        let open = self.unconfirmed()?;
        // Where a station was is judged on a copy, as Awards does. The rows
        // show what was logged.
        if !place.is_empty() {
            let placed = self.whole_place(found.clone());
            let mut keep = placed.iter().map(|qso| place_query.matches(qso));
            found.retain(|_| keep.next().unwrap_or(false));
        }
        if wanted {
            let wants = self.wants(&found, &open);
            let mut keep = wants.iter().map(|w| !w.is_empty());
            found.retain(|_| keep.next().unwrap_or(false));
        }
        if let Some(LogSort { by, down }) = sort {
            let mut keyed: Vec<_> = found.into_iter().map(|q| (sort_key(&q, by), q)).collect();
            // Empty values go last either way.
            let empty = |key: &(u64, String)| key.0 == 0 && key.1.is_empty();
            keyed.sort_by(|(a, _), (b, _)| {
                empty(a).cmp(&empty(b)).then_with(|| match down {
                    true => b.cmp(a),
                    false => a.cmp(b),
                })
            });
            found = keyed.into_iter().map(|(_, qso)| qso).collect();
        }
        found.truncate(limit);
        let wants = self.wants(&found, &open);
        Ok(found
            .iter()
            .zip(wants)
            .map(|(qso, wants)| Row {
                wants,
                ..Row::from(qso)
            })
            .collect())
    }

    /// [`Self::place`], with the continent and ITU zone too.
    fn whole_place(&self, contacts: Vec<Qso>) -> Vec<Qso> {
        let mut placed = self.place(contacts).0;
        if let Some(countries) = self.countries() {
            for qso in &mut placed {
                countries.fill_region(qso);
            }
        }
        placed
    }

    /// What still lacks a confirmation that counts. Kept until the log or
    /// what counts changes.
    fn unconfirmed(&self) -> Result<Arc<Unconfirmed>, String> {
        let mut cache = self.unconfirmed.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(open) = cache.as_ref() {
            return Ok(open.clone());
        }
        let sources = self
            .hunt
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .2
            .clone();
        let mut open = Unconfirmed::default();
        // Without a source nothing could ever be confirmed.
        if !sources.is_empty() {
            let mut tracker = AwardTracker::new();
            for qso in self.counted_contacts()?.0 {
                tracker.observe(&qso, qso.confirmed_by_any(&sources));
            }
            let left = |award| {
                let slots = tracker.slots(award).into_iter();
                slots
                    .filter(|s| s.worked && !s.confirmed && !s.granted)
                    .map(|s| s.key)
                    .collect()
            };
            open.entities = left(AwardId::Dxcc);
            open.states = left(AwardId::Was);
            open.zones = left(AwardId::Waz);
        }
        let open = Arc::new(open);
        *cache = Some(open.clone());
        Ok(open)
    }

    /// For each contact, what a confirmation of it would be the first for.
    fn wants(&self, contacts: &[Qso], open: &Unconfirmed) -> Vec<Vec<String>> {
        let rule = self.counted();
        let placed = self.place(contacts.to_vec()).0;
        contacts
            .iter()
            .zip(placed)
            .map(|(logged, qso)| {
                if rule.excludes(logged).is_some() {
                    return Vec::new();
                }
                let among = |open: &BTreeSet<String>, word: &str, key: Option<String>| {
                    let key = key.filter(|key| open.contains(key))?;
                    Some(format!("{word} {key}"))
                };
                [
                    among(&open.entities, "entity", qso.dxcc.map(|v| v.to_string())),
                    among(&open.states, "state", us_state(&qso)),
                    among(&open.zones, "CQ zone", qso.cqz.map(|v| v.to_string())),
                ]
                .into_iter()
                .flatten()
                .collect()
            })
            .collect()
    }

    /// Say which antenna is in use from now on, or with an empty name that
    /// nobody says.
    pub fn use_antenna(&self, name: &str, now_ms: i64) -> Result<(), String> {
        let mut antenna = self.antenna.lock().unwrap_or_else(|p| p.into_inner());
        // The one before was in use until now.
        antenna.goes_on(now_ms);
        let before = antenna.stay().cloned();
        antenna.choose(name, now_ms);
        let stays = [before, antenna.stay().cloned()];
        for stay in stays.into_iter().flatten() {
            self.logbook
                .keep_antenna(Some(stay), Vec::new(), now_ms)
                .map_err(err)?;
        }
        Ok(())
    }

    /// The antenna in use. The window asks while it is open, and that is what
    /// keeps the antenna in use.
    pub fn antenna(&self, now_ms: i64) -> Result<Option<String>, String> {
        let mut antenna = self.antenna.lock().unwrap_or_else(|p| p.into_inner());
        antenna.goes_on(now_ms);
        let Some(stay) = antenna.stay().cloned() else {
            return Ok(None);
        };
        let name = stay.antenna.clone();
        self.logbook
            .keep_antenna(Some(stay), Vec::new(), now_ms)
            .map_err(err)?;
        Ok(Some(name))
    }

    /// Keep how strongly the operator was received while an antenna was named.
    pub fn keep_signals(&self, heard: &[Heard], now_ms: i64) -> Result<(), String> {
        self.antenna(now_ms)?;
        let calls = self.own_calls();
        let is_own = |h: &&Heard| calls.iter().any(|c| c == h.call.as_str());
        let own: Vec<Heard> = heard.iter().filter(is_own).cloned().collect();
        let Some(oldest) = own.iter().map(|h| h.last_ms).min() else {
            return Ok(());
        };
        let stays = self.logbook.antenna_stays(oldest).map_err(err)?;
        let signals = antennas::signals(&own, &stays);
        if signals.is_empty() {
            return Ok(());
        }
        self.logbook
            .keep_antenna(None, signals, now_ms)
            .map_err(err)
    }

    /// What the reports say about two antennas.
    pub fn compare_antennas(
        &self,
        first: &str,
        second: &str,
        now_ms: i64,
    ) -> Result<AntennasView, String> {
        let since = now_ms - antennas::NAMES_MS;
        let current = self.antenna(now_ms)?;
        let signals = self.logbook.signals(since).map_err(err)?;
        let mut known: Vec<(String, usize)> = Vec::new();
        for stay in self.logbook.antenna_stays(since).map_err(err)? {
            if known.iter().all(|(name, _)| *name != stay.antenna) {
                let reports = signals.iter().filter(|s| s.antenna == stay.antenna);
                let count = reports.count();
                known.push((stay.antenna, count));
            }
        }
        let countries = self.countries();
        Ok(AntennasView {
            current,
            known,
            rows: antennas::compare(&signals, first, second, countries.as_deref()),
        })
    }

    /// Delete the antennas and what was received from them. The log and the
    /// heard stations stay.
    pub fn forget_antennas(&self) -> Result<(), String> {
        *self.antenna.lock().unwrap_or_else(|p| p.into_inner()) = Antenna::default();
        self.logbook.forget_antennas().map_err(err)
    }

    /// Keep heard stations, and what other apps report, beside the log.
    pub fn keep_heard(&self, heard: Vec<Heard>, happened: Vec<Happened>) -> Result<(), String> {
        let now = now_ms();
        if !heard.is_empty() {
            self.logbook.keep_heard(heard, now).map_err(err)?;
        }
        if !happened.is_empty() {
            self.logbook.keep_happened(happened, now).map_err(err)?;
        }
        Ok(())
    }

    /// The calls in the station profile, for messages that call the operator.
    pub fn own_calls(&self) -> Vec<String> {
        let profile = self.logbook.default_profile().ok().flatten();
        profile.map_or(Vec::new(), |p| {
            let calls = std::iter::once(p.call).chain(p.operator);
            calls.map(|c| c.as_str().to_string()).collect()
        })
    }

    /// Contacts, heard stations and reports for one log search, newest first.
    /// `kind` is `contact`, `heard`, a kind of report, or empty for all.
    /// The heard stations of the 24 hours from `from_ms`, as they came.
    pub fn heard_day(&self, from_ms: i64) -> Result<HeardDay, String> {
        let to_ms = from_ms
            .checked_add(86_400_000)
            .ok_or("Choose another day")?;
        let mut found = self
            .logbook
            .heard_between(from_ms, to_ms, MAX_DAY + 1)
            .map_err(err)?;
        let cut = found.len() > MAX_DAY;
        found.truncate(MAX_DAY);
        let stays = found.into_iter().map(|h| Stay {
            mhz: mhz_string(h.freq_hz),
            band: h.band().map(|b| b.as_adif().to_string()),
            mode: h.mode.as_ref().map_or("", |m| m.as_adif()).into(),
            call: h.call.as_str().into(),
            source: h.source,
            reporter: h.reporter,
            first_ms: h.first_ms,
            last_ms: h.last_ms,
        });
        Ok(HeardDay {
            stays: stays.collect(),
            cut,
        })
    }

    pub fn activity(
        &self,
        query: &str,
        kind: &str,
        limit: usize,
    ) -> Result<Vec<ActivityRow>, String> {
        let mut rows = Vec::new();
        if ["", "heard"].contains(&kind) {
            for heard in self.logbook.heard(query, limit).map_err(err)? {
                rows.push(ActivityRow::heard(&heard)?);
            }
        }
        if !["contact", "heard"].contains(&kind) {
            for happened in self.logbook.happened(query, kind, limit).map_err(err)? {
                rows.push(ActivityRow::happened(&happened)?);
            }
        }
        if ["", "contact"].contains(&kind) {
            for qso in self.logbook.search(query, limit).map_err(err)? {
                rows.push(ActivityRow::contact(&qso));
            }
        }
        rows.sort_by(|a, b| b.at.cmp(&a.at));
        rows.truncate(limit);
        Ok(rows)
    }

    /// Delete the heard stations and reports `query` finds, of `kind` or all.
    /// Contacts stay.
    pub fn forget_heard(&self, query: &str, kind: &str) -> Result<usize, String> {
        self.logbook.forget_heard(query, kind).map_err(err)
    }

    /// Store another program's contact, credited to who sat here when it
    /// began. One that comes again is compared as the program sent it, and the
    /// people it names replace those filled in here.
    fn insert_during_shift(&self, key: &SourceKey, qso: &Qso) -> Result<Saved, StoreError> {
        let mut qso = qso.clone();
        let mut renamed = false;
        if let Some(shift) = self.logbook.shift_at(began_ms(&qso))? {
            match self.logbook.find_source(key)? {
                None => shift.mark_import(&mut qso),
                // One corrected by hand is left as it is.
                Some(id) if self.logbook.revisions(id)?.is_empty() => {
                    let stored = self.logbook.get_qso(id)?;
                    if let Some(next) = stored.and_then(|s| shift.unmark_import(&s, &qso)) {
                        self.logbook
                            .change_qso(&QsoChange::Update(id, Box::new(next)))?;
                        renamed = true;
                    }
                }
                Some(_) => {}
            }
        }
        Ok(match self.logbook.insert_qso_once(key, &qso)? {
            Saved::AlreadyStored { id, differs: false } if renamed => Saved::Filled(id),
            saved => saved,
        })
    }

    /// Store a contact another app put on the bus, once under its event id
    /// or fingerprint. Returns what to tell the operator, or `None` for any
    /// other event and for a replay that changed nothing.
    pub fn ingest(&self, event: &SuiteEvent) -> Option<String> {
        let outcome =
            fathomlogger_ipc::ingest(event, |key, qso| self.insert_during_shift(key, qso))?;
        if let Ingested::Stored { id, .. } | Ingested::Filled { id, .. } = &outcome {
            self.log_changed();
            self.queue_uploads(&[*id]);
            if matches!(outcome, Ingested::Stored { .. }) {
                if let Ok(Some(qso)) = self.logbook.get_qso(*id) {
                    // The station names WSJT-X's contacts this way.
                    let origin = match event {
                        SuiteEvent::QsoLogged { qso } if qso.event_id.starts_with("wsjtx-qso") => {
                            Origin::Wsjtx
                        }
                        SuiteEvent::QsoLogged { qso }
                            if qso.event_id.starts_with("n1mm-")
                                || qso.event_id.starts_with("n3fjp") =>
                        {
                            Origin::ContestLog
                        }
                        _ => Origin::Own,
                    };
                    self.relay.tell(&qso, origin);
                    self.log_files().back_up(&[qso]);
                }
            }
        }
        match outcome {
            Ingested::Stored { call, .. } => Some(format!("Stored {call} from the bus")),
            Ingested::Filled { call, .. } => Some(format!("Completed {call} from the bus")),
            Ingested::Replay { .. } => None,
            Ingested::HeldForReview { call, .. } => Some(format!(
                "{call} arrived again with different details; held for review"
            )),
            Ingested::Rejected { reason } => {
                Some(format!("A contact from the bus was refused: {reason}"))
            }
        }
    }

    /// Whether the contact another program knows as `event_id` is in the log.
    pub fn has_event(&self, event_id: &str) -> bool {
        let find = |key| self.logbook.find_source(&key).ok().flatten();
        let id = SourceKey::event(event_id).and_then(find);
        id.is_some_and(|id| matches!(self.logbook.get_qso(id), Ok(Some(_))))
    }

    /// A contest logger changed a contact: make the same change here, as a
    /// revision. What that program does not have stays. One never stored is
    /// new, and one deleted here stays deleted. Gives what to tell.
    pub fn follow(&self, notice: &QsoNotice) -> Result<Option<String>, String> {
        let known = match SourceKey::event(&notice.event_id) {
            Some(key) => self.logbook.find_source(&key).map_err(err)?,
            None => return Err("it gave the contact no id".into()),
        };
        let Some(id) = known else {
            let qso = notice.clone();
            return Ok(self.ingest(&SuiteEvent::QsoLogged { qso }));
        };
        let _changed = self.writing();
        let Some(stored) = self.logbook.get_qso(id).map_err(err)? else {
            return Ok(None);
        };
        let (theirs, _) = fathomlogger_ipc::contact(notice)?;
        let mut next = stored.clone();
        next.call = theirs.call;
        next.qso_date = theirs.qso_date;
        next.time_on = theirs.time_on;
        next.band = theirs.band.or(next.band);
        next.freq_hz = theirs.freq_hz.or(next.freq_hz);
        next.mode = theirs.mode.or(next.mode);
        next.submode = theirs.submode;
        next.rst_sent = theirs.rst_sent.or(next.rst_sent);
        next.rst_rcvd = theirs.rst_rcvd.or(next.rst_rcvd);
        next.stx = theirs.stx.or(next.stx);
        next.srx = theirs.srx.or(next.srx);
        next.grid = theirs.grid.or(next.grid);
        next.name = theirs.name.or(next.name);
        next.comment = theirs.comment.or(next.comment);
        next.operator = theirs.operator.or(next.operator);
        if next == stored {
            return Ok(None);
        }
        let call = next.call.as_str().to_string();
        self.logbook
            .change_qso(&QsoChange::Update(id, Box::new(next)))
            .map_err(err)?;
        self.queue_uploads(&[id]);
        Ok(Some(format!("N1MM corrected {call}")))
    }

    /// Who heard `call` since `since_ms`, with the band, from the kept reports.
    pub fn heard_me(
        &self,
        call: &str,
        since_ms: i64,
    ) -> Result<BTreeSet<(String, String)>, String> {
        let call = Callsign::parse(call.trim()).map_err(err)?;
        let kept = self
            .logbook
            .heard(&format!("call:{}", call.as_str()), 5_000)
            .map_err(err)?;
        Ok(kept
            .into_iter()
            .filter(|h| h.last_ms >= since_ms)
            .filter_map(|h| Some((h.reporter.to_ascii_uppercase(), h.band()?.as_adif().into())))
            .collect())
    }

    /// In which DXCC entities `call` was heard since `since_ms`, on which band
    /// and by how many stations. Empty without a country file with numbers.
    pub fn heard_in(&self, call: &str, since_ms: i64) -> Result<Vec<(u16, String, usize)>, String> {
        let Some(countries) = self.countries() else {
            return Ok(Vec::new());
        };
        let mut found: BTreeMap<(u16, String), usize> = BTreeMap::new();
        for (reporter, band) in self.heard_me(call, since_ms)? {
            let place = Callsign::parse(&reporter).ok();
            if let Some(entity) = place.and_then(|c| countries.place(&c)?.number) {
                *found.entry((entity, band)).or_default() += 1;
            }
        }
        Ok(found.into_iter().map(|((e, b), n)| (e, b, n)).collect())
    }

    /// The kept reports of `call` since then that say where it was heard,
    /// newest first.
    pub fn heard_where(
        &self,
        call: &str,
        since_ms: i64,
    ) -> Result<Vec<crate::reception::HeardWhere>, String> {
        let call = Callsign::parse(call.trim()).map_err(err)?;
        let kept = self
            .logbook
            .heard(&format!("call:{}", call.as_str()), 5_000)
            .map_err(err)?;
        let mut all: Vec<_> = kept
            .iter()
            // A search finds more than the one call.
            .filter(|h| h.call == call && h.last_ms >= since_ms)
            .filter_map(crate::reception::heard_where)
            .collect();
        all.sort_by_key(|h| std::cmp::Reverse(h.at_ms));
        Ok(all)
    }

    /// The names of parks and summits, from the operator's own lists or the
    /// ones fetched, with the grid where a list gives a position.
    pub fn place_names(
        &self,
        references: BTreeSet<String>,
    ) -> BTreeMap<String, (String, Option<String>)> {
        references
            .into_iter()
            .filter_map(|r| {
                let listed = self.lists.place(&r, "");
                let own = self.logbook.place_name(&r).ok().flatten();
                let name = own.or_else(|| Some(listed.as_ref()?.name.clone()))?;
                Some((r, (name, listed.and_then(|p| p.grid))))
            })
            .collect()
    }

    /// For each `(call, Hz, mode)`, whether it is a dupe at `at`, by the same
    /// rule as the entry line.
    pub fn dupes(
        &self,
        spots: &[(String, u64, String)],
        at: (UtcDate, UtcTime),
    ) -> Result<Vec<bool>, String> {
        let mut recent = self.recent_for_dupes()?;
        // Enough for any window, over midnight too.
        let day = utc_from_ms(now_ms() - 86_400_000).map_err(err)?.0;
        let beside = self.log_files().beside_since(&recent, Some(day));
        recent.extend(beside.into_iter().map(|mut qso| {
            qso.id = Some(QsoId(0));
            qso
        }));
        Ok(spots
            .iter()
            .map(|(call, freq_hz, mode)| {
                let line = EntryLine {
                    call: call.clone(),
                    freq_hz: Some(*freq_hz),
                    mode: mode.clone(),
                    ..EntryLine::default()
                };
                check_entry(&line, &recent, at, DEFAULT_DUPE_MINUTES)
                    .dupe_of
                    .is_some()
            })
            .collect())
    }

    /// Import an ADIF file the way `fathomlogger import` does: all records
    /// valid or nothing stored, each contact once under its fingerprint.
    pub fn import(&self, file: &Path) -> Result<String, String> {
        let _changed = self.writing();
        let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let adif = fathomlogger_adif::parse(&text).map_err(err)?;
        let qsos = adif.valid_qsos().map_err(|errors| {
            format!(
                "{} of {} records are not valid contacts, so nothing was imported. First: {}",
                errors.len(),
                adif.records.len(),
                errors[0]
            )
        })?;
        let differ = self.logbook.add_user_defs(&adif.user_defs()).map_err(err)?;
        let mut text = self.store_imported(&qsos)?;
        if !differ.is_empty() {
            text.push_str(&format!(
                ". Kept the earlier declaration of {}",
                differ.join(", ")
            ));
        }
        Ok(text)
    }

    /// Read a report of confirmations from `source` into the contacts it is
    /// for. The contacts keep the place they were logged with.
    pub fn read_confirmations(
        &self,
        file: &Path,
        source: QslSource,
    ) -> Result<ConfirmedView, String> {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        self.take_confirmations(&text, source)
    }

    /// The same for the text of a report.
    pub fn take_confirmations(
        &self,
        text: &str,
        source: QslSource,
    ) -> Result<ConfirmedView, String> {
        let _changed = self.writing();
        let report = fathomlogger_adif::parse(text).map_err(err)?;
        let mut view = ConfirmedView::default();
        let contacts = self.logbook.contacts().map_err(err)?;
        let matcher = Matcher::new(&contacts);
        let load = next_load(&contacts);
        // Two records can be for one contact.
        let mut next: BTreeMap<QsoId, Qso> = BTreeMap::new();
        let note = |list: &mut Vec<String>, text: String| {
            if list.len() < CONFIRMED_ROWS {
                list.push(text);
            }
        };
        for record in &report.records {
            let confirmation = match Confirmation::read(record, source) {
                None => {
                    view.unconfirmed += 1;
                    continue;
                }
                Some(Err(problem)) => {
                    view.unread += 1;
                    note(&mut view.problems, problem);
                    continue;
                }
                Some(Ok(confirmation)) => confirmation,
            };
            let Some((id, qso)) = matcher.find(&confirmation).and_then(|q| Some((q.id?, q))) else {
                view.missing += 1;
                let c = &confirmation;
                let (day, time) = (c.date.to_adif(), c.time.to_adif());
                note(
                    &mut view.not_logged,
                    format!(
                        "{} {}-{}-{} {} {} {}",
                        c.call.as_str(),
                        &day[..4],
                        &day[4..6],
                        &day[6..],
                        &time[..4],
                        c.band.as_adif(),
                        c.mode.as_adif()
                    ),
                );
                continue;
            };
            view.matched += 1;
            let differs = confirmation.differs(qso);
            if !differs.is_empty() {
                view.elsewhere += 1;
                if view.differs.len() < CONFIRMED_ROWS {
                    view.differs.push(PlaceDiffers {
                        row: Row::from(qso),
                        said: differs.join("; "),
                    });
                }
            }
            let now = next.get(&id).unwrap_or(qso);
            let after = confirmation.record_on(now, source, load);
            if !qso.confirmed_by(source) && !now.confirmed_by(source) {
                view.confirmed += 1;
            }
            next.insert(id, after);
        }
        let changes: Vec<_> = contacts
            .iter()
            .filter_map(|qso| {
                let after = next.remove(&qso.id?)?;
                (after != *qso)
                    .then(|| QsoChange::Update(qso.id.unwrap_or(QsoId(0)), Box::new(after)))
            })
            .collect();
        self.logbook.change_qsos(&changes).map_err(err)?;
        Ok(view)
    }

    /// Import a Cabrillo log. `digital` is the ADIF mode for `DG` lines,
    /// which do not say which digital mode they were. Contacts already in
    /// the log, by the same fingerprint as an ADIF import, are not added
    /// twice; a line that cannot be read refuses the whole file.
    pub fn import_cabrillo(&self, file: &Path, digital: Option<&str>) -> Result<String, String> {
        let _changed = self.writing();
        let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let log = fathomlogger_adif::read_cabrillo(&text, digital)
            .map_err(|e| format!("{e}, so nothing was imported"))?;
        let mut said = self.store_imported(&log.qsos)?;
        if let Some(contest) = &log.contest {
            said.push_str(&format!(" for {contest}"));
        }
        if log.excluded > 0 {
            said.push_str(&format!(". Left out {} X-QSO lines", log.excluded));
        }
        Ok(said)
    }

    /// Store imported contacts once each and say what happened.
    fn store_imported(&self, qsos: &[Qso]) -> Result<String, String> {
        let (mut new, mut same, mut filled, mut held) = (0, 0, 0, 0);
        let mut stored = Vec::new();
        for qso in qsos {
            match self
                .logbook
                .insert_qso_once(&SourceKey::fingerprint(qso), qso)
                .map_err(err)?
            {
                Saved::Inserted(id) => {
                    new += 1;
                    stored.push(id);
                }
                Saved::Filled(id) => {
                    filled += 1;
                    stored.push(id);
                }
                Saved::AlreadyStored { differs: false, .. } => same += 1,
                Saved::AlreadyStored { differs: true, .. } => held += 1,
            }
        }
        self.queue_uploads(&stored);
        let mut text = format!(
            "Imported {} contacts: {new} new, {same} already in the log",
            qsos.len()
        );
        if filled > 0 {
            text.push_str(&format!(", {filled} filled in"));
        }
        if held > 0 {
            text.push_str(&format!(", {held} held for review"));
        }
        Ok(text)
    }

    /// Contacts with stations on summits from `from` until before `to`, in
    /// milliseconds since 1970 so the window can start a day at local
    /// midnight. A repeat is judged against the whole log.
    pub fn summit_chases(&self, from: i64, to: i64) -> Result<Vec<ChaseRow>, String> {
        let (from, to) = (
            utc_from_ms(from).map_err(err)?,
            utc_from_ms(to).map_err(err)?,
        );
        Ok(self
            .chases()?
            .into_iter()
            .filter(|c| (from..to).contains(&(c.qso.qso_date, c.qso.time_on)))
            .map(|c| ChaseRow {
                summit: c.summit.as_str().into(),
                own: c.own.map(|s| s.as_str().to_string()).unwrap_or_default(),
                again: c.again,
                note: c.qso.comment.clone().unwrap_or_default(),
                row: Row::from(&c.qso),
            })
            .collect())
    }

    fn chases(&self) -> Result<Vec<SummitChase>, String> {
        let mut qsos = self.logbook.contacts().map_err(err)?;
        qsos.sort_by_key(|q| (q.qso_date, q.time_on, q.id.map(|id| id.0)));
        Ok(summit_chases(&qsos))
    }

    /// Write the reviewed `lines` for the SOTA site. The log keeps what it has.
    pub fn export_chases(&self, lines: &[ChaseLine], file: &Path) -> Result<String, String> {
        if lines.is_empty() {
            return Err("no contacts are chosen".into());
        }
        let own = self.logbook.default_profile().map_err(err)?.map(|p| p.call);
        let known = self.chases()?;
        let chases: Vec<SummitChase> = lines
            .iter()
            .map(|line| {
                let mut chase = known
                    .iter()
                    .find(|c| c.qso.id.is_some_and(|id| id.0 == line.id))
                    .cloned()
                    .ok_or("a contact changed since the list was made. List them again")?;
                chase.summit = SummitRef::parse(&line.summit).map_err(err)?;
                chase.own = match line.own.trim() {
                    "" => None,
                    own => Some(SummitRef::parse(own).map_err(err)?),
                };
                chase.qso.comment = Some(line.note.clone());
                Ok(chase)
            })
            .collect::<Result<_, String>>()?;
        write_atomically(file, &chaser_csv(&chases, own.as_ref()).map_err(err)?)?;
        Ok(format!(
            "Saved {} contacts to {}",
            chases.len(),
            file.display()
        ))
    }

    /// The listed parks and summits within `km` of the middle of `grid`, and
    /// what the log has from and with each.
    pub fn near_places(&self, grid: &str, km: f64) -> Result<NearView, String> {
        let grid = Grid::parse(grid).map_err(err)?;
        if !(km > 0.0 && km <= MAX_NEAR_KM) {
            return Err(format!("Choose up to {MAX_NEAR_KM} km"));
        }
        let today = now().0.to_adif();
        let (places, more) = self.lists.near(grid.centre(), km, &today, MAX_NEAR);
        let log = self.logbook.contacts().map_err(err)?;
        let mut activated: BTreeMap<String, BTreeSet<UtcDate>> = BTreeMap::new();
        for outing in outings(&log) {
            let days = activated.entry(outing.key.reference).or_default();
            days.insert(outing.key.date);
        }
        let mut hunted: BTreeMap<String, usize> = BTreeMap::new();
        for activity in log.iter().filter_map(|q| q.activity().ok()) {
            let parks = activity.pota.into_iter().flat_map(|p| p.their_parks);
            let summit = activity.sota.and_then(|s| s.their_summit);
            let all = parks.map(|p| p.to_string());
            for reference in all.chain(summit.map(|s| s.to_string())) {
                *hunted.entry(reference).or_default() += 1;
            }
        }
        let rows = places.into_iter().map(|near| NearRow {
            days: activated
                .get(&near.place.reference)
                .map_or(0, BTreeSet::len),
            worked: hunted.get(&near.place.reference).copied().unwrap_or(0),
            near,
        });
        Ok(NearView {
            rows: rows.collect(),
            more,
        })
    }

    /// Which band to try for the place `to`, from this log and the reports of
    /// the last day. With `season`, only contacts at this time of the year.
    pub fn best_bands(&self, to: &str, season: bool, now_ms: i64) -> Result<ChancesView, String> {
        let countries = self.countries();
        let to = chances::To::read(to, countries.as_deref())?;
        let (date, time) = utc_from_ms(now_ms).map_err(err)?;
        let (mut contacts, _) = self.placed_contacts()?;
        if let Some(countries) = &countries {
            for qso in &mut contacts {
                countries.fill_region(qso);
            }
        }
        let since = now_ms - chances::LATELY_MS;
        let own = self.own_calls();
        let kept = self.logbook.heard_between(since, now_ms + 1, MAX_DAY);
        let mut heard = kept.map_err(err)?;
        // Among very many, the reports of the operator are not to be cut off.
        for call in &own {
            let of = self.logbook.heard(&format!("call:{call}"), 5_000);
            let mine = of.map_err(err)?.into_iter();
            heard.retain(|h| h.call.as_str() != call.as_str());
            heard.extend(mine.filter(|h| h.call.as_str() == call && h.last_ms >= since));
        }
        let profile = self.logbook.default_profile().map_err(err)?;
        let known = chances::Known {
            contacts: &contacts,
            heard: &heard,
            own: &own,
            home: profile.and_then(|p| p.grid),
            countries: countries.as_deref(),
        };
        let now = chances::Now {
            ms: now_ms,
            date,
            hour: time.hour(),
        };
        Ok(chances::look(&to, &known, season, now))
    }

    /// How often the log has each part of the world at this hour of the day.
    pub fn chance_map(&self, season: bool, now_ms: i64) -> Result<chances::ChanceMap, String> {
        let (date, time) = utc_from_ms(now_ms).map_err(err)?;
        let (contacts, _) = self.placed_contacts()?;
        let countries = self.countries();
        let profile = self.logbook.default_profile().map_err(err)?;
        let known = chances::Known {
            contacts: &contacts,
            heard: &[],
            own: &[],
            home: profile.and_then(|p| p.grid),
            countries: countries.as_deref(),
        };
        let now = chances::Now {
            ms: now_ms,
            date,
            hour: time.hour(),
        };
        Ok(chances::map(&known, season, now))
    }

    /// Every activation in the log, the newest first.
    pub fn outings(&self) -> Result<Vec<OutingRow>, String> {
        let found = outings(&self.logbook.contacts().map_err(err)?);
        let references = found.iter().map(|o| o.key.reference.clone()).collect();
        let names = self.place_names(references);
        Ok(found
            .into_iter()
            .map(|o| {
                let name = names.get(&o.key.reference).map(|(name, _)| name.clone());
                OutingRow::new(o, name)
            })
            .collect())
    }

    /// Write each of the `chosen` activations to a file of its own in
    /// `folder`. A file that is there already is never replaced.
    pub fn export_outings(&self, chosen: &[OutingId], folder: &Path) -> Result<String, String> {
        if chosen.is_empty() {
            return Err("no activations are chosen".into());
        }
        let log = self.logbook.contacts().map_err(err)?;
        let defs = self.logbook.user_defs().map_err(err)?;
        let mut files = Vec::new();
        for id in chosen {
            let key = OutingKey {
                date: UtcDate::parse_adif(&id.date.replace('-', "")).map_err(err)?,
                reference: id.reference.clone(),
                call: id.call.clone(),
            };
            let (contacts, problems) = outing_contacts(&log, &key);
            if contacts.is_empty() {
                return Err("the log changed since the list was made. List them again".into());
            }
            let adif = AdifFile::export(&contacts, env!("CARGO_PKG_VERSION"), &defs);
            let name = format!("{} {} {}", key.call, key.reference, key.date.to_adif());
            files.push((
                name.trim().replace('/', "-"),
                fathomlogger_adif::write(&adif),
                contacts.len(),
                problems,
            ));
        }
        let mut said = Vec::new();
        for (name, text, contacts, problems) in files {
            let file = (1..)
                .map(|n| match n {
                    1 => folder.join(format!("{name}.adi")),
                    n => folder.join(format!("{name} {n}.adi")),
                })
                .find(|f| !f.exists())
                .ok_or("no free file name")?;
            write_atomically(&file, &text)?;
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            let mut line = format!("{name}: {contacts} contacts");
            for problem in problems {
                line.push_str(&format!(". Look at: {problem}"));
            }
            said.push(line);
        }
        Ok(format!(
            "Saved in {}\n{}",
            folder.display(),
            said.join("\n")
        ))
    }

    /// Write the contacts shared under `key` to `file`, and what they were
    /// beside it. `computers` are the ones that were checked to hold the
    /// same. Refused when the log no longer holds `shared` settled contacts,
    /// because then it changed since the check.
    pub fn export_final(
        &self,
        key: &[u8; 32],
        shared: usize,
        computers: &[String],
        file: &Path,
    ) -> Result<String, String> {
        let review = self.logbook.field_review(key).map_err(err)?;
        if review.shared != shared || !review.conflicts.is_empty() {
            return Err(
                "the log changed just now. Try again when it is the same everywhere".into(),
            );
        }
        let mut kept: Vec<_> = review.contacts.iter().filter(|c| !c.deleted).collect();
        if kept.is_empty() {
            return Err("there are no shared contacts to export".into());
        }
        kept.sort_by_key(|c| (c.qso.qso_date, c.qso.time_on, c.event));
        let qsos: Vec<Qso> = kept.iter().map(|c| c.qso.clone()).collect();
        let defs = self.logbook.user_defs().map_err(err)?;
        let text =
            fathomlogger_adif::write(&AdifFile::export(&qsos, env!("CARGO_PKG_VERSION"), &defs));
        let (date, time) = now();
        let manifest = serde_json::json!({
            "format": "fathomlogger final log 1",
            "madeUtc": format!("{} {}", date.to_adif(), time.to_adif()),
            "adif": file.file_name().map(|n| n.to_string_lossy()),
            "adifSha256": hex(&fathomlogger_db::sha256(text.as_bytes())),
            "computers": computers,
            "deleted": review.shared - kept.len(),
            "submitted": "by hand, not by FathomLogger",
            "contacts": kept.iter().map(|c| serde_json::json!({
                "id": hex(&c.event),
                "version": hex(&c.version),
                "utc": format!("{} {}", c.qso.qso_date.to_adif(), c.qso.time_on.to_adif()),
                "call": c.qso.call.as_str(),
                "station": c.qso.station_call.as_ref().map(|s| s.as_str()),
                "operator": c.qso.operator.as_ref().map(|s| s.as_str()),
            })).collect::<Vec<_>>(),
        });
        let list = file.with_extension("manifest.json");
        write_atomically(file, &text)?;
        write_atomically(
            &list,
            &serde_json::to_string_pretty(&manifest).map_err(err)?,
        )?;
        Ok(format!(
            "Exported {} shared contacts to {}, and the list of them to {}",
            kept.len(),
            file.display(),
            list.display()
        ))
    }

    /// Write every contact, oldest first, to `file`.
    pub fn export(&self, file: &Path) -> Result<String, String> {
        let (text, contacts) = self.as_adif()?;
        write_atomically(file, &text)?;
        Ok(format!(
            "Exported {contacts} contacts to {}",
            file.display()
        ))
    }

    /// Every contact as one ADIF file, and how many there are.
    pub fn as_adif(&self) -> Result<(String, usize), String> {
        let qsos = self.logbook.contacts().map_err(err)?;
        let defs = self.logbook.user_defs().map_err(err)?;
        let file = AdifFile::export(&qsos, env!("CARGO_PKG_VERSION"), &defs);
        Ok((fathomlogger_adif::write(&file), qsos.len()))
    }

    /// Where the logbook is.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// How many contacts of this log `others` lack.
    pub fn not_in(&self, others: &[Qso]) -> Result<usize, String> {
        let contacts = self.logbook.contacts().map_err(err)?;
        Ok(logfiles::Known::new(others).missing(&contacts).len())
    }

    /// Add the contacts of a recovery folder's log that this one lacks. The
    /// computer that made them sends them to the services, not this one.
    pub fn take_recovered(&self, file: &Path) -> Result<usize, String> {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let adif = fathomlogger_adif::parse(&text).map_err(err)?;
        self.logbook.add_user_defs(&adif.user_defs()).map_err(err)?;
        let (added, _) = self.add_missing(&logfiles::read_backup(file)?, false)?;
        Ok(added.len())
    }
}

/// The farthest and the most places that are listed at once.
const MAX_NEAR_KM: f64 = 500.0;
const MAX_NEAR: usize = 500;

/// A place near the operator, the days it was activated by the log and the
/// contacts with stations there.
#[derive(Debug, Serialize)]
pub struct NearRow {
    #[serde(flatten)]
    near: lists::NearPlace,
    days: usize,
    worked: usize,
}

#[derive(Debug, Serialize)]
pub struct NearView {
    rows: Vec<NearRow>,
    /// There are more than are listed.
    more: bool,
}

/// Which activation, as the window names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutingId {
    /// `2026-12-17`
    date: String,
    reference: String,
    call: String,
}

/// One activation for the window.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutingRow {
    #[serde(flatten)]
    id: OutingId,
    name: Option<String>,
    summit: bool,
    contacts: usize,
    counted: usize,
    stations: usize,
    both: usize,
    bands: Vec<String>,
    modes: Vec<String>,
    first: String,
    last: String,
    best_hour: usize,
    /// When each counted contact began.
    times_ms: Vec<i64>,
}

impl OutingRow {
    fn new(o: Outing, name: Option<String>) -> Self {
        let day = o.key.date.to_adif();
        let clock = |t: UtcTime| t.to_adif()[..4].to_string();
        let start = (o.key.date.julian_day() - crate::parks::EPOCH_DAY) * 86_400_000;
        Self {
            id: OutingId {
                date: format!("{}-{}-{}", &day[..4], &day[4..6], &day[6..]),
                reference: o.key.reference,
                call: o.key.call,
            },
            name,
            summit: o.summit,
            contacts: o.contacts,
            counted: o.counted,
            stations: o.stations,
            both: o.both,
            bands: o.bands,
            modes: o.modes,
            first: clock(o.first),
            last: clock(o.last),
            best_hour: o.best_hour,
            times_ms: o
                .times
                .iter()
                .map(|t| start + i64::from(t.millis_since_midnight()))
                .collect(),
        }
    }
}

/// A contact with a station on a summit, to review before the file is made.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChaseRow {
    row: Row,
    summit: String,
    own: String,
    again: bool,
    note: String,
}

/// One reviewed line of the file.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChaseLine {
    id: i64,
    summit: String,
    own: String,
    note: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathomlogger_core::PlaceFrom;
    use fathomlogger_core::SyncSubject;
    use fathomlogger_core::ENTERED_BY_FIELD;
    use fathomlogger_core::{Callsign, Grid};

    fn at(time: &str) -> (UtcDate, UtcTime) {
        (
            UtcDate::parse_adif("20261217").unwrap(),
            UtcTime::parse_adif(time).unwrap(),
        )
    }

    fn line(call: &str) -> EntryLine {
        EntryLine {
            call: call.into(),
            rst_sent: "599".into(),
            rst_rcvd: "579".into(),
            freq_hz: Some(14_025_000),
            mode: "CW".into(),
            ..EntryLine::default()
        }
    }

    /// The window's commands run beside each other.
    #[test]
    fn a_second_enter_sees_the_first_and_an_import_holds_up_neither() {
        let dir = scratch("turns");
        std::fs::create_dir_all(&dir).unwrap();
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let file = dir.join("in.adi");
        // A contact a minute.
        let record = |n: usize| {
            format!(
                "<CALL:6>K1AMXR <QSO_DATE:8>202601{:02} <TIME_ON:4>{:02}{:02} \
                 <BAND:3>20m <MODE:2>CW <EOR>\n",
                1 + n / 1_440,
                n / 60 % 24,
                n % 60
            )
        };
        let records: String = (0..1_500).map(record).collect();
        std::fs::write(&file, format!("x<EOH>\n{records}")).unwrap();
        let enter = || {
            let _turn = desk.turn();
            desk.log_in(&line("W1AMXY"), false, now(), None).unwrap()
        };
        std::thread::scope(|s| {
            let import = s.spawn(|| desk.import(&file).unwrap());
            let both = [s.spawn(enter), s.spawn(enter)].map(|t| t.join().unwrap());
            assert!(!import.is_finished(), "logging waited for the import");
            let saved = both.iter().filter(|l| matches!(l, Logged::Saved { .. }));
            assert_eq!(saved.count(), 1);
            assert!(import.join().unwrap().contains("1500 new"));
        });
        assert_eq!(desk.log_totals(now().0).unwrap().contacts, 1_501);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("fathomlogger-desk-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn another_programs_log_marks_what_is_worked_and_is_added_only_when_asked() {
        let dir = scratch("logfile");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let at = now();
        let text = |call: &str| {
            format!(
                "<CALL:{}>{call} <QSO_DATE:8>{} <TIME_ON:6>{} <FREQ:6>14.025 <BAND:3>20m <MODE:2>CW <EOR>\n",
                call.len(),
                at.0.to_adif(),
                at.1.to_adif()
            )
        };
        let path = dir.join("wsjtx_log.adi");
        let body = format!("x<EOH>\n{}{}", text("K1ABC"), text("K1AMXT"));
        std::fs::write(&path, &body).unwrap();
        let mut file = LogFile {
            path: path.clone(),
            at_start: true,
            ..LogFile::default()
        };
        desk.keep_log_file(file.clone()).unwrap();
        assert!(desk.read_due_log_files(Moment::Start).0);
        let worked = |desk: &Desk| desk.hunted().unwrap().calls.len();
        assert_eq!(worked(&desk), 2);
        let spot = [("K1ABC".to_string(), 14_025_000, "CW".to_string())];
        assert_eq!(desk.dupes(&spot, at).unwrap(), [true]);
        assert!(desk.find("", None, 9).unwrap().is_empty(), "not in the log");

        desk.unload_log_file(&path, false).unwrap();
        assert_eq!(worked(&desk), 0);
        assert_eq!(desk.dupes(&spot, at).unwrap(), [false]);

        file.add = true;
        desk.keep_log_file(file).unwrap();
        assert!(desk.load_log_file(&path).unwrap().starts_with("Added 2"));
        assert_eq!(desk.load_log_file(&path).unwrap(), "");
        let rows = desk.find("", None, 9).unwrap();
        assert_eq!(rows.len(), 2);
        // A contact deleted here does not come back from either file.
        desk.delete_contact(rows[0].id).unwrap();
        assert_eq!(desk.load_log_file(&path).unwrap(), "");
        assert!(desk
            .add_from_log_file(&path)
            .unwrap()
            .starts_with("Nothing"));
        assert!(desk.restore_backup().unwrap().starts_with("This log has"));
        assert_eq!(desk.find("", None, 9).unwrap().len(), 1);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), body);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_lost_log_comes_back_from_the_backup() {
        let dir = scratch("backup");
        let safe = scratch("backup-safe");
        std::fs::create_dir_all(&safe).unwrap();
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        desk.set_backup(true, Some(safe.clone())).unwrap();
        for call in ["K1ABC", "K1AMXT"] {
            let logged = desk.log(&line(call), false, now()).unwrap();
            assert!(matches!(logged, Logged::Saved { .. }));
        }
        drop(desk);
        std::fs::remove_dir_all(&dir).unwrap();

        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        desk.set_backup(true, Some(safe.clone())).unwrap();
        assert_eq!(
            desk.restore_backup().unwrap(),
            "Put back 2 contacts from the backup"
        );
        assert_eq!(desk.find("", None, 9).unwrap().len(), 2);
        assert!(desk.restore_backup().unwrap().starts_with("This log has"));
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(safe);
    }

    #[test]
    fn a_service_gets_only_the_contacts_of_its_own_call_and_each_once() {
        let dir = scratch("lotw");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let never = |_: &[Contact]| -> Vec<Outcome> { panic!("nothing should be sent") };
        let lotw = SyncTarget::Lotw;
        assert!(
            desk.send_waiting(lotw, "N0CALL", 99, 99, never).is_err(),
            "off"
        );
        desk.set_sync_target(SyncTarget::Lotw, true).unwrap();
        for (station, call) in [
            ("N0CALL", "K1ABC"),
            ("N0CALL", "K1AMXT"),
            ("K1ABD", "W1AMXY"),
        ] {
            let edit = ProfileEdit {
                call: Some(station.into()),
                ..ProfileEdit::default()
            };
            desk.save_profile(&edit).unwrap();
            desk.log(&line(call), false, now()).unwrap();
        }
        let view = |desk: &Desk| desk.sync_status().unwrap().remove(0);

        // No network, many times over, loses nothing.
        for _ in 0..12 {
            let away = |c: &[Contact]| vec![Outcome::Later("no network".into()); c.len()];
            assert!(desk.send_waiting(lotw, "N0CALL", 99, 99, away).is_err());
        }
        assert_eq!((view(&desk).waiting, view(&desk).failed), (3, 0));

        let mut got = String::new();
        let said = desk
            .send_waiting(lotw, "N0CALL", 99, 99, |contacts| {
                got = crate::uploads::one_file(contacts);
                vec![Outcome::Sent; contacts.len()]
            })
            .unwrap();
        assert!(said.starts_with("Sent 2 contacts") && said.contains("1 contact not made as"));
        assert!(got.contains("K1ABC") && got.contains("K1AMXT") && !got.contains("W1AMXY"));
        assert_eq!(fathomlogger_adif::parse(&got).unwrap().records.len(), 2);
        let again = desk.send_waiting(lotw, "N0CALL", 99, 99, never).unwrap();
        assert!(again.starts_with("Nothing"));

        let refuse = |c: &[Contact]| vec![Outcome::Refused("rejected".into()); c.len()];
        assert!(desk.send_waiting(lotw, "K1ABD", 99, 99, refuse).is_err());
        assert_eq!((view(&desk).sent, view(&desk).failed), (2, 1));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn each_contact_has_its_own_outcome_and_a_correction_names_what_was_sent() {
        let dir = scratch("services");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let hrdlog = SyncTarget::Hrdlog;
        desk.set_sync_target(hrdlog, true).unwrap();
        let edit = ProfileEdit {
            call: Some("N0CALL".into()),
            ..ProfileEdit::default()
        };
        desk.save_profile(&edit).unwrap();
        let mut calls = ["K1ABC", "K1ABD", "K1AMXT", "W1AMXY", "W1AMXT"].iter();
        for call in calls.by_ref() {
            let mut entry = line(call);
            entry.comment = "private".into();
            desk.log(&entry, false, now()).unwrap();
        }
        // One is refused, and a wrong password on the third stops the rest.
        let mut seen = 0;
        let said = desk
            .send_waiting(hrdlog, "N0CALL", 1, 99, |contacts| {
                seen += 1;
                assert!(!contacts[0].adif.contains("private"));
                assert_eq!(contacts[0].before, None);
                vec![match seen {
                    1 => Outcome::Sent,
                    2 => Outcome::Refused("no band".into()),
                    _ => Outcome::Later("wrong code".into()),
                }]
            })
            .unwrap_err();
        assert_eq!(seen, 3);
        assert_eq!(
            said,
            "Sent 1 contact to HRDLOG.net. 1 contact refused. no band. 3 contacts not sent and kept in the queue. wrong code"
        );
        // Refusals one after another stop it as well.
        desk.retry_failed(hrdlog).unwrap();
        let refuse = |c: &[Contact]| vec![Outcome::Refused("no".into()); c.len()];
        assert!(desk.send_waiting(hrdlog, "N0CALL", 1, 3, refuse).is_err());
        let view = desk.sync_status().unwrap();
        let view = view.iter().find(|t| t.target == hrdlog).unwrap();
        assert_eq!((view.sent, view.failed, view.waiting), (1, 3, 1));

        // The first one again, corrected: the service is told what it had.
        let first = desk.logbook.contacts().unwrap();
        let first = first
            .into_iter()
            .find(|q| q.call.as_str() == "K1ABC")
            .unwrap();
        let mut fixed = first.clone();
        fixed.call = Callsign::parse("K1AMXT").unwrap();
        desk.refresh_queue(&[hrdlog], &[(first.id.unwrap(), Some(fixed))])
            .unwrap();
        let mut before = Vec::new();
        desk.send_waiting(hrdlog, "N0CALL", 9, 99, |contacts| {
            before.extend(contacts.iter().filter_map(|c| c.before.clone()));
            vec![Outcome::Sent; contacts.len()]
        })
        .unwrap();
        assert_eq!(before.len(), 1);
        assert!(before[0].contains("K1ABC"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_reviewed_chaser_file_leaves_the_log_alone() {
        let dir = scratch("chaser");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        desk.save_profile(&ProfileEdit {
            call: Some("N0CALL".into()),
            ..ProfileEdit::default()
        })
        .unwrap();
        for (call, time) in [
            ("K1ABC", "194400"),
            ("K1ABD", "194500"),
            ("K1AMXT", "200000"),
        ] {
            let mut draft = line(call);
            draft.their_ref = "W1/AA-001".into();
            assert!(matches!(
                desk.log(&draft, false, at(time)).unwrap(),
                Logged::Saved { .. }
            ));
        }
        let all = desk.summit_chases(0, i64::from(i32::MAX) * 1000).unwrap();
        assert_eq!(all.len(), 3);
        // The end is not included, and a repeat outside the range still counts.
        let ms = |time: &str| {
            let (date, time) = at(time);
            (date.julian_day() - UtcDate::new(1970, 1, 1).unwrap().julian_day()) * 86_400_000
                + i64::from(time.millis_since_midnight())
        };
        let some = desk.summit_chases(ms("194500"), ms("200000")).unwrap();
        assert_eq!(some.len(), 1);
        assert!(some[0].again && some[0].summit == "W1/AA-001");

        let mut reviewed = ChaseLine {
            id: some[0].row.id,
            summit: "w1/aa-002".into(),
            own: String::new(),
            note: "a, b".into(),
        };
        let file = dir.join("chaser.csv");
        desk.export_chases(std::slice::from_ref(&reviewed), &file)
            .unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.starts_with("V2,N0CALL,,"), "{text}");
        assert!(text.ends_with(",K1ABD,W1/AA-002,a b\r\n"), "{text}");
        assert_eq!(desk.search("K1ABD", 1).unwrap()[0].their_ref, "W1/AA-001");
        reviewed.summit = "nowhere".into();
        assert!(desk.export_chases(&[reviewed], &file).is_err());
        assert!(desk.export_chases(&[], &file).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        drop(desk);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_park_and_day_gets_a_file_and_none_is_replaced() {
        let dir = scratch("outings");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        desk.save_profile(&ProfileEdit {
            call: Some("N0CALL".into()),
            ..ProfileEdit::default()
        })
        .unwrap();
        for (call, time) in [("K1ABC", "194400"), ("K1ABD", "194500")] {
            let mut draft = line(call);
            draft.my_ref = "US-9998,US-9999".into();
            assert!(matches!(
                desk.log(&draft, false, at(time)).unwrap(),
                Logged::Saved { .. }
            ));
        }
        let all = desk.outings().unwrap();
        assert_eq!(all.len(), 2);
        let park = &all[1];
        assert_eq!(
            (park.id.reference.as_str(), park.id.call.as_str()),
            ("US-9998", "N0CALL")
        );
        assert_eq!(
            (park.counted, park.first.as_str(), park.last.as_str()),
            (2, "1944", "1945")
        );
        assert_eq!(park.times_ms[1] - park.times_ms[0], 60_000);
        // Without a list there is nothing near, and no fault.
        assert!(desk.near_places("FN31", 50.0).unwrap().rows.is_empty());
        assert!(desk.near_places("FN31", 5000.0).is_err());
        assert!(desk.near_places("nowhere", 50.0).is_err());

        let folder = dir.join("files");
        std::fs::create_dir(&folder).unwrap();
        let day = park.id.date.replace('-', "");
        let first = folder.join(format!("N0CALL US-9998 {day}.adi"));
        std::fs::write(&first, "mine").unwrap();
        desk.export_outings(std::slice::from_ref(&park.id), &folder)
            .unwrap();
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "mine");
        let text = std::fs::read_to_string(folder.join(format!("N0CALL US-9998 {day} 2.adi")));
        let text = text.unwrap();
        assert!(
            text.contains("US-9998") && !text.contains("US-9999"),
            "{text}"
        );
        assert_eq!(fathomlogger_adif::parse(&text).unwrap().records.len(), 2);

        let gone = OutingId {
            reference: "US-9997".into(),
            ..park.id.clone()
        };
        assert!(desk.export_outings(&[gone], &folder).is_err());
        assert!(desk.export_outings(&[], &folder).is_err());
        drop(desk);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_reviewed_spot_grid_reaches_the_log_and_worked_set() {
        let dir = scratch("spot-grid");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let mut draft = line("K1ABC");
        draft.grid = Some(Grid::parse("FN31").unwrap());
        assert!(matches!(
            desk.log(&draft, false, at("194400")).unwrap(),
            Logged::Saved { .. }
        ));
        assert_eq!(
            desk.search("FN31", 10).unwrap()[0].grid.as_deref(),
            Some("FN31")
        );
        assert!(desk.worked().unwrap().grids.contains("FN31"));
        drop(desk);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_hunt_by_band_waits_for_the_chosen_confirmation() {
        use fathomlogger_spots::{needs_for, HuntScope, NeedKind, Spot, SpotSource};

        let dir = scratch("hunt");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let mut typed = line("K1ABC");
        typed.grid = Some(Grid::parse("FN31").unwrap());
        desk.log(&typed, false, at("194400")).unwrap();
        let said = |desk: &Desk, freq_hz| -> Vec<String> {
            let spot = Spot {
                source: SpotSource::Suite,
                spotter: String::new(),
                call: Callsign::parse("K1ABC").unwrap(),
                freq_hz,
                mode: Some(fathomlogger_core::Mode::Cw),
                comment: String::new(),
                spotted_at_ms: 0,
                dxcc: None,
                entity: None,
                continent: None,
                state: None,
                home: None,
                grid: Some(Grid::parse("FN31").unwrap()),
                cqz: None,
                ituz: None,
                cq_country: None,
                iota: None,
                activations: Vec::new(),
            };
            let needs = needs_for(&spot, &desk.hunted().unwrap());
            needs.iter().map(ToString::to_string).collect()
        };
        assert!(said(&desk, 14_025_000).is_empty());
        let hunt = Hunt {
            scope: HuntScope::Band,
            confirmed: true,
            kinds: [NeedKind::Vucc].into(),
        };
        desk.set_hunt(hunt, vec![], vec![QslSource::Lotw]);
        assert_eq!(said(&desk, 14_025_000), ["unconfirmed grid on 20M"]);
        assert_eq!(said(&desk, 7_025_000), ["new grid on 40M"]);
        // A card arrives, which does not count until the operator says so.
        let id = desk.search("K1ABC", 1).unwrap()[0].id;
        let received = QslAction::Received {
            route: QslRoute::Bureau,
        };
        desk.mark_qsl(&[id], &received, now().0).unwrap();
        assert_eq!(said(&desk, 14_025_000), ["unconfirmed grid on 20M"]);
        desk.set_hunt(
            desk.hunted().unwrap().hunt.clone(),
            vec![],
            vec![QslSource::Card],
        );

        assert!(said(&desk, 14_025_000).is_empty());
        // One mode by itself, in the words the page uses.
        let hunt = r#"{"scope": "oneMode", "kinds": ["prefix", "marathoncountry", "marathonzone", "itu", "continent"]}"#;
        desk.set_hunt(serde_json::from_str(hunt).unwrap(), vec![], vec![]);
        let hunted = desk.hunted().unwrap();
        assert!(hunted.log.prefixes.contains("K1") && hunted.calls.contains("K1ABC"));
        assert!(said(&desk, 14_025_000).is_empty());
        // One band hunts by band while the rest counts the whole log.
        let own = r#"[{"band": "40M", "feed": "suite", "modes": ["cw"], "hunt": {"scope": "band", "kinds": ["prefix"]}}]"#;
        let own = serde_json::from_str(own).unwrap();
        desk.set_hunt(serde_json::from_str(hunt).unwrap(), own, vec![]);
        assert!(said(&desk, 14_025_000).is_empty());
        assert_eq!(said(&desk, 7_025_000), ["new prefix on 40M"]);
        // Every feed that the page offers is known here.
        for feed in ["cluster", "rbn", "suite", "pota", "wwff"] {
            let own = serde_json::json!({"feed": feed, "modes": [], "hunt": {"scope": "band"}});
            serde_json::from_value::<fathomlogger_spots::OwnHunt>(own).unwrap();
        }
        drop(desk);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_park_spot_follows_the_log_through_the_utc_day() {
        use crate::bus::{mark_dupes, Bus};
        use fathomlogger_ipc::{SpotNotice, SuitePeer};

        let dir = scratch("park-spot");
        let file = dir.join("log.sqlite");
        std::fs::create_dir_all(&dir).unwrap();
        SqliteLogbook::open(&file)
            .unwrap()
            .upsert_park(
                &fathomlogger_core::ParkRef::parse("US-9998").unwrap(),
                "Example Ridge",
                "",
            )
            .unwrap();
        let desk = Desk::open(&file).unwrap();
        let now = now_ms();
        let mut bus = Bus::new(true);
        let hear = |bus: &mut Bus, freq_hz: u64, comment: &str| {
            let spot = SpotNotice {
                peer: SuitePeer::FathomCw,
                snr: 0,
                grid: String::new(),
                event_id: String::new(),
                call: "K1ABC".into(),
                freq_hz,
                mode: "CW".into(),
                comment: comment.into(),
                utc_ms: Some(now),
            };
            bus.apply(&SuiteEvent::Spot { spot }, now);
            mark_dupes(bus, &desk);
        };
        let shown = |bus: &Bus| {
            let row = &bus.view().spots[0];
            let a = &row.activations[0];
            (a.name.clone(), a.status, row.needs.clone())
        };
        hear(&mut bus, 14_025_000, "POTA US-9998");
        let name = Some("Example Ridge".to_string());
        assert_eq!(
            shown(&bus),
            (name.clone(), "new", vec!["new park".to_string()])
        );

        let mut typed = line("K1ABC");
        typed.their_ref = "US-9998".into();
        desk.log(&typed, true, utc_from_ms(now).unwrap()).unwrap();
        assert!(bus.set_hunted(desk.hunted().unwrap(), now));
        assert_eq!(shown(&bus), (name.clone(), "today", vec![]));
        // The activator moves: one row, and it counts again on this band.
        hear(&mut bus, 7_030_000, "US-9998");
        assert_eq!(bus.view().spots.len(), 1);
        assert_eq!(shown(&bus), (name, "elsewhere", vec![]));
        hear(&mut bus, 7_030_000, "US-9998 QRT");
        assert!(bus.view().spots.is_empty());
        drop(desk);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn activity_shows_contacts_and_heard_stations_and_forgets_only_the_heard() {
        use crate::bus::{keep_heard, Bus};
        use fathomlogger_ipc::{ActivityNotice, SpotNotice, SuitePeer};

        let file = scratch("activity");
        let desk = Desk::open(&file).unwrap();
        let (now, minute) = (now_ms(), 60_000);
        desk.log(&line("K1ABC"), true, utc_from_ms(now - 2 * minute).unwrap())
            .unwrap();
        let mut bus = Bus::new(true);
        let hear = |bus: &mut Bus, call: &str, ms: i64| {
            let spot = SpotNotice {
                peer: SuitePeer::FathomCw,
                snr: 0,
                grid: String::new(),
                event_id: String::new(),
                call: call.into(),
                freq_hz: 14_025_000,
                mode: "CW".into(),
                comment: "CQ".into(),
                utc_ms: Some(ms),
            };
            bus.apply(&SuiteEvent::Spot { spot }, now);
            keep_heard(bus, &desk);
        };
        // Nothing is kept until the operator asks.
        hear(&mut bus, "K1ABC", now - 9 * minute);
        assert_eq!(desk.activity("", "", 9).unwrap().len(), 1);
        bus.set_history(true, now - 10 * minute);
        hear(&mut bus, "K1ABC", now - 8 * minute);
        hear(&mut bus, "K1ABC", now - 5 * minute);
        hear(&mut bus, "W1AMXY", now);
        assert_eq!(bus.view().history_problem, None);

        let rows = desk.activity("", "", 9).unwrap();
        let shown: Vec<_> = rows
            .iter()
            .map(|r| (r.call.as_str(), r.contact.is_some(), r.since.is_some()))
            .collect();
        assert_eq!(
            shown,
            [
                ("W1AMXY", false, false),
                ("K1ABC", true, false),
                ("K1ABC", false, true)
            ]
        );
        assert_eq!(rows[0].heard_by, "fathomcw · suite");
        assert_eq!(desk.activity("call:K1ABC", "", 9).unwrap().len(), 2);
        assert_eq!(desk.activity("", "", 1).unwrap(), rows[..1]);

        // A file that came through is one row, from its start to its end.
        let mut transfer = |state: &str, ms: i64| {
            let activity = ActivityNotice {
                event_id: "transfer-1".into(),
                kind: "transfer".into(),
                state: state.into(),
                text: format!("net.txt from K1ABD: {state}"),
                call: "K1ABD".into(),
                utc_ms: ms,
                freq_hz: None,
                source: "fathomdigital".into(),
            };
            bus.apply(&SuiteEvent::Activity { activity }, now);
            keep_heard(&mut bus, &desk);
        };
        transfer("started", now - 20 * minute);
        transfer("verified", now - 15 * minute);
        let found = desk.activity("call:K1ABD", "", 9).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].happened.as_deref(), Some("transfer"));
        assert_eq!(found[0].comment, "net.txt from K1ABD: verified");
        assert!(found[0].since.is_some());
        assert_eq!(desk.forget_heard("call:K1ABD", "").unwrap(), 1);

        // Kept across a restart, and left out of the exported log.
        drop(desk);
        let desk = Desk::open(&file).unwrap();
        assert_eq!(desk.activity("", "", 9).unwrap(), rows);
        let adif = scratch("activity-export");
        desk.export(&adif).unwrap();
        assert!(!std::fs::read_to_string(&adif).unwrap().contains("W1AMXY"));

        assert_eq!(desk.forget_heard("", "").unwrap(), 2);
        assert_eq!(desk.activity("", "", 9).unwrap().len(), 1);
        drop(desk);
        for path in [file, adif] {
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn a_run_logs_refuses_and_asks_about_dupes() {
        let dir = scratch("run");
        let desk = Desk::open(&dir.join("nested/log.sqlite")).unwrap();
        assert_eq!(desk.info().unwrap().profile, None);

        let check = desk.check(&line("N0CALL"), at("194400")).unwrap();
        assert!(
            check.ready && check.band.as_deref() == Some("20M"),
            "{check:?}"
        );
        let Logged::Saved { row } = desk.log(&line("N0CALL"), false, at("194400")).unwrap() else {
            panic!("expected a save");
        };
        assert_eq!(
            (row.call.as_str(), row.date.as_str(), row.time.as_str()),
            ("N0CALL", "2026-12-17", "1944")
        );
        assert_eq!(row.mhz, "14.025");

        // The same call, band and mode ten minutes later is a dupe until confirmed.
        let check = desk.check(&line("N0CALL"), at("195400")).unwrap();
        assert!(!check.ready && check.dupe.as_ref().map(|r| r.id) == Some(row.id));
        assert!(matches!(
            desk.log(&line("N0CALL"), false, at("195400")).unwrap(),
            Logged::Dupe { .. }
        ));
        assert_eq!(desk.search("", 10).unwrap().len(), 1);
        assert!(matches!(
            desk.log(&line("N0CALL"), true, at("195400")).unwrap(),
            Logged::Saved { .. }
        ));

        let Logged::Refused { problem } =
            desk.log(&line("not a call"), false, at("195500")).unwrap()
        else {
            panic!("expected a refusal");
        };
        assert_eq!(problem.field, "call");
        assert_eq!(desk.search("N0CALL", 10).unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_profile_signs_contacts_and_adif_round_trips() {
        let dir = scratch("adif");
        let path = dir.join("log.sqlite");
        {
            let mut db = SqliteLogbook::open({
                std::fs::create_dir_all(&dir).unwrap();
                &path
            })
            .unwrap();
            let mut profile = StationProfile::new(Callsign::parse("N0CALL").unwrap());
            profile.grid = Some(Grid::parse("FN31").unwrap());
            profile.my_sig = Some("POTA".into());
            profile.my_sig_info = Some("K-0001".into());
            profile.is_default = true;
            fathomlogger_core::LogbookStore::save_profile(&mut db, &profile).unwrap();
        }
        let desk = Desk::open(&path).unwrap();
        let info = desk.info().unwrap();
        assert_eq!(
            info.profile.unwrap().activity.as_deref(),
            Some("POTA K-0001")
        );
        let mut hunter = line("K1ABC");
        hunter.their_ref = "K-0002".into();
        let Logged::Saved { row } = desk.log(&hunter, false, at("194400")).unwrap() else {
            panic!("expected a save");
        };
        assert_eq!(
            (row.their_ref.as_str(), row.my_ref.as_str()),
            ("K-0002", "K-0001")
        );

        let out = dir.join("out.adi");
        assert!(desk.export(&out).unwrap().contains("Exported 1"));
        let text = std::fs::read_to_string(&out).unwrap();
        assert!(
            text.contains("<MY_GRIDSQUARE:4>FN31") && text.contains("<STATION_CALLSIGN:6>N0CALL"),
            "{text}"
        );
        let declared = dir.join("declared.adi");
        std::fs::write(&declared, "<USERDEF1:8:N>RIG_TEMP<EOH>").unwrap();
        desk.import(&declared).unwrap();
        desk.export(&out).unwrap();
        let text = std::fs::read_to_string(&out).unwrap();
        assert!(text.contains("<USERDEF1:8:N>RIG_TEMP"), "{text}");
        let again = desk.import(&out).unwrap();
        // The export carries the full record, so the stored contact gains its
        // standard fields as written, and nothing new is stored.
        assert!(
            again.contains("0 new") && !again.contains("held"),
            "{again}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn each_total_is_what_its_list_holds() {
        let dir = scratch("totals");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let today = at("0000").0;
        assert_eq!(desk.log_totals(today).unwrap(), LogTotals::default());
        let file = dir.join("in.adi");
        let record = |call: &str, day: &str, more: &str| {
            format!(
                "<CALL:{}>{call}<QSO_DATE:8>{day}<TIME_ON:4>1200<BAND:3>20M<MODE:2>CW{more}<EOR>",
                call.len()
            )
        };
        let text = [
            record("K1ABC", "20200101", "<DXCC:3>291<QSL_RCVD:1>Y"),
            record("K1ABD", "20200102", "<DXCC:3>291"),
            record("W1AMXY", "20200103", "<DXCC:1>1<LOTW_QSL_RCVD:1>Y"),
        ]
        .concat();
        std::fs::write(&file, text).unwrap();
        desk.import(&file).unwrap();
        assert!(matches!(
            desk.log(&line("N0CALL"), false, at("194400")).unwrap(),
            Logged::Saved { .. }
        ));
        let totals = desk.log_totals(today).unwrap();
        assert_eq!((totals.contacts, totals.entities), (4, 2));
        assert_eq!(totals.last.as_ref().unwrap().call, "N0CALL");
        let listed = |query: &str| desk.search(query, 100).unwrap().len();
        assert_eq!(totals.contacts, listed(""));
        assert_eq!((totals.confirmed, listed("confirmed:yes")), (2, 2));
        assert_eq!(totals.today, 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_change_of_operator_credits_each_contact_to_who_made_it() {
        let dir = scratch("operators");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let sit = |call: Option<&str>, operator: &str| {
            desk.save_profile(&ProfileEdit {
                call: call.map(Into::into),
                operator: Some(operator.into()),
                ..Default::default()
            })
            .unwrap()
        };
        let log = |line: &EntryLine, time: &str| {
            let said = desk.log(line, false, at(time)).unwrap();
            assert!(matches!(said, Logged::Saved { .. }), "{said:?}");
        };
        sit(Some("N0CALL"), "K1ABC");
        log(&line("K1AMXT"), "194400");
        // K1ABC's next draft waits while W1AMXY takes the seat.
        sit(None, "W1AMXY");
        log(&line("W1AMXT"), "194600");
        let mut parked = line("K1AMXY");
        parked.operator = Some("K1ABC".into());
        log(&parked, "194800");
        // Another station call's contacts are not in the club's totals.
        sit(Some("W1AMXY"), "");
        log(&line("K1AMXT"), "205000");
        let own = desk.operators(at("0000").0).unwrap();
        assert_eq!(own.len(), 1);
        assert_eq!((own[0].call.as_deref(), own[0].total), (None, 1));
        sit(Some("N0CALL"), "W1AMXY");
        let club = desk.operators(at("0000").0).unwrap();
        let club: Vec<_> = club
            .iter()
            .map(|t| (t.call.as_deref().unwrap(), t.today, t.total))
            .collect();
        assert_eq!(club, [("K1ABC", 2, 2), ("W1AMXY", 1, 1)]);
        assert_eq!(desk.search("operator:K1ABC", 10).unwrap().len(), 2);
        let tomorrow = UtcDate::parse_adif("20261218").unwrap();
        assert!(desk
            .operators(tomorrow)
            .unwrap()
            .iter()
            .all(|t| t.today == 0));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_panel_hears_how_uploads_sharing_and_the_backup_stand() {
        let dir = scratch("health");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        // An empty log with nothing switched on has nothing to say.
        assert_eq!(desk.health(5), []);
        let edit = ProfileEdit {
            call: Some("N0CALL".into()),
            ..Default::default()
        };
        desk.save_profile(&edit).unwrap();
        desk.set_sync_target(SyncTarget::ClubLog, true).unwrap();
        let said = desk.log(&line("K1AMXT"), false, at("194400")).unwrap();
        assert!(matches!(said, Logged::Saved { .. }));
        let items = desk.health(5);
        let kinds: Vec<_> = items.iter().map(|i| (i.kind.as_str(), i.waiting)).collect();
        assert_eq!(kinds, [("uploads", 1), ("backup", 0)]);
        assert_eq!(
            (items[1].last_ok_ms, items[1].problem.as_str()),
            (Some(5), "")
        );
        assert_eq!(HealthItem::problem_with(&items), None);
        // A backup that cannot be written says so, without naming the folder.
        std::fs::remove_file(dir.join("fathomlogger-backup.adi")).unwrap();
        std::fs::create_dir(dir.join("fathomlogger-backup.adi")).unwrap();
        desk.log(&line("K1AMXY"), false, at("194500")).unwrap();
        let backup = desk.health(5).pop().unwrap();
        assert!(backup.problem.contains("not backed up"), "{backup:?}");
        assert!(!backup.problem.contains("fathomlogger"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_shift_names_the_position_and_whoever_typed() {
        let dir = scratch("shifts");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let ms = |time: &str| {
            let (qso_date, time_on) = at(time);
            let call = Callsign::parse("K1ABC").unwrap();
            began_ms(&Qso::new(call, qso_date, time_on))
        };
        let seat = |position: &str, helper: &str| Seat {
            position: Some(position.into()),
            helper: Some(helper.into()),
        };
        let operator = |call: Option<&str>, operator: &str, time: &str| {
            let edit = ProfileEdit {
                call: call.map(Into::into),
                operator: Some(operator.into()),
                ..Default::default()
            };
            desk.save_profile_at(&edit, ms(time)).unwrap()
        };
        let log = |line: &EntryLine, time: &str| {
            let Logged::Saved { row } = desk.log(line, false, at(time)).unwrap() else {
                panic!("not saved");
            };
            desk.logbook.get_qso(QsoId(row.id)).unwrap().unwrap()
        };
        let value = |qso: &Qso, name: &str| qso.adif_value(name).map(str::to_string);
        assert!(desk.sit(&seat("R01", ""), 0).is_err());

        operator(Some("N0CALL"), "K1ABC", "190000");
        let info = desk.sit(&seat("r01", "k1abd"), ms("191000")).unwrap();
        assert_eq!(info.seat, seat("R01", "K1ABD"));
        assert!(desk.sit(&seat("two words", ""), ms("191100")).is_err());
        let helped = log(&line("K1AMXT"), "191500");
        assert_eq!(value(&helped, POSITION_FIELD).as_deref(), Some("R01"));
        assert_eq!(value(&helped, ENTERED_BY_FIELD).as_deref(), Some("K1ABD"));
        assert_eq!(helped.operator.as_ref().unwrap().as_str(), "K1ABC");

        // The next operator keeps the position, not the helper, and finishes
        // the contact the last one began.
        let info = operator(None, "W1AMXY", "200000");
        assert_eq!(
            (info.seat.position.as_deref(), info.seat.helper),
            (Some("R01"), None)
        );
        let mut parked = line("W1AMXT");
        parked.operator = Some("K1ABC".into());
        let parked = log(&parked, "200100");
        assert_eq!(parked.operator.as_ref().unwrap().as_str(), "K1ABC");
        assert_eq!(value(&parked, ENTERED_BY_FIELD).as_deref(), Some("W1AMXY"));

        // A program's contact that arrives late belongs to whoever sat there.
        let notice = |id: &str, time: &str| SuiteEvent::QsoLogged {
            qso: QsoNotice {
                event_id: id.into(),
                call: "K1AMXY".into(),
                freq_hz: 14_074_000,
                mode: "FT8".into(),
                time_on: format!("20261217 {time}"),
                grid: String::new(),
                rst_sent: String::new(),
                rst_rcvd: String::new(),
                adif: String::new(),
                utc_ms: None,
            },
        };
        assert!(desk.ingest(&notice("late", "193000")).is_some());
        let late = desk.logbook.search("call:K1AMXY", 5).unwrap().remove(0);
        assert_eq!(late.operator.as_ref().unwrap().as_str(), "K1ABC");
        assert_eq!(value(&late, POSITION_FIELD).as_deref(), Some("R01"));
        // The same one again changes nothing, even after a correction.
        let id = late.id.unwrap().0;
        let mut edit = desk.contact(id).unwrap().edit;
        edit.operator = "K1ABD".into();
        assert!(matches!(
            desk.edit_contact(id, &edit).unwrap(),
            Edited::Saved { .. }
        ));
        assert_eq!(desk.ingest(&notice("late", "193000")), None);
        let view = desk.contact(id).unwrap();
        let said = view.history.last().unwrap().changes.join("\n");
        assert!(said.contains("CORRECTED_BY: (none) → W1AMXY"), "{said}");

        // The full record that follows a contact may name someone else.
        assert!(desk.ingest(&notice("named", "193100")).is_some());
        let SuiteEvent::QsoLogged { qso: mut full } = notice("named", "193100") else {
            unreachable!()
        };
        full.adif = "<CALL:6>K1AMXY<QSO_DATE:8>20261217<TIME_ON:6>193100<MODE:3>FT8\
                     <FREQ:6>14.074<BAND:3>20M<STATION_CALLSIGN:6>N0CALL<OPERATOR:6>W1AMXT<EOR>"
            .into();
        let said = desk.ingest(&SuiteEvent::QsoLogged { qso: full }).unwrap();
        assert!(!said.contains("review"), "{said}");
        assert_eq!(desk.search("operator:W1AMXT", 5).unwrap().len(), 1);

        // One made before anyone sat down is nobody's.
        assert!(desk.ingest(&notice("early", "180000")).is_some());
        let early = desk.search("operator:K1ABD", 10).unwrap();
        assert_eq!(early.len(), 1);

        assert_eq!(desk.search("position:R01", 10).unwrap().len(), 4);
        let places = desk.positions(at("0000").0).unwrap();
        assert_eq!(
            (places[0].call.as_deref(), places[0].total),
            (Some("R01"), 4)
        );
        // These notes are the club's own, so no upload carries them.
        for (target, _, _) in UPLOAD_TARGETS {
            let sent = upload_payload(&helped, *target).unwrap_or_default();
            assert!(!sent.contains("POSITION") && !sent.contains("ENTERED_BY"));
        }
        assert!(helped
            .to_fields()
            .iter()
            .any(|f| f.name == ENTERED_BY_FIELD));
        drop(desk);
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        assert_eq!(desk.info().unwrap().seat.position.as_deref(), Some("R01"));
        let shifts = desk.shifts().unwrap();
        assert_eq!(shifts.len(), 3);
        assert_eq!(
            (shifts[0].operator.as_str(), shifts[0].end_ms),
            ("W1AMXY", None)
        );
        assert_eq!(shifts[1].end_ms, Some(ms("200000")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_window_edits_the_profile_and_refuses_bad_values() {
        use fathomlogger_core::ProfilePlace;
        let dir = scratch("profile-edit");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        assert!(desk.save_profile(&ProfileEdit::default()).is_err());
        let info = desk
            .save_profile(&ProfileEdit {
                call: Some("N0CALL".into()),
                grid: Some("FN31".into()),
                rig: Some("QRP rig".into()),
                place: Some(ProfilePlace::Parks("US-9998".into())),
                ..ProfileEdit::default()
            })
            .unwrap();
        let profile = info.profile.unwrap();
        assert_eq!(profile.activity.as_deref(), Some("POTA US-9998"));
        assert_eq!(profile.rig.as_deref(), Some("QRP rig"));

        // A bad grid changes nothing.
        assert!(desk
            .save_profile(&ProfileEdit {
                grid: Some("ZZ99".into()),
                ..ProfileEdit::default()
            })
            .is_err());
        assert_eq!(
            desk.info().unwrap().profile.unwrap().grid.as_deref(),
            Some("FN31")
        );

        // The new profile signs the next contact.
        let Logged::Saved { .. } = desk.log(&line("W1AMXY"), false, at("120000")).unwrap() else {
            panic!("expected a save");
        };
        let qso = &desk.logbook.search("W1AMXY", 1).unwrap()[0];
        assert_eq!(
            qso.station_call.as_ref().map(|c| c.as_str()),
            Some("N0CALL")
        );
        assert_eq!(qso.my_sig_info.as_deref(), Some("US-9998"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_worked_set_follows_the_log() {
        use fathomlogger_ipc::{QsoNotice, SuiteEvent};
        let dir = scratch("worked");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        assert!(desk.worked().unwrap().grids.is_empty());
        // A contact from another app brings its grid; the cache sees it.
        let said = desk.ingest(&SuiteEvent::QsoLogged {
            qso: QsoNotice {
                call: "K1ABC".into(),
                freq_hz: 14_025_000,
                mode: "CW".into(),
                grid: "FN31".into(),
                time_on: "20261217 194400".into(),
                rst_sent: "599".into(),
                rst_rcvd: "579".into(),
                adif: String::new(),
                event_id: "cw-1".into(),
                utc_ms: None,
            },
        });
        assert!(said.is_some_and(|s| s.starts_with("Stored")));
        assert!(desk.worked().unwrap().grids.contains("FN31"));
        // A contact from the entry line also clears the cache.
        let mut park = line("W1AMXY");
        park.their_ref = "US-9998".into();
        assert!(matches!(
            desk.log(&park, false, at("195000")).unwrap(),
            Logged::Saved { .. }
        ));
        assert!(
            desk.worked().unwrap().parks.contains("US-9998"),
            "{:?}",
            desk.worked()
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_wwff_area_is_logged_found_and_no_longer_new() {
        use fathomlogger_core::{Activation, ActivationStatus};
        let dir = scratch("flora");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let spotted = Activation::in_comment("KFF-9998 599");
        let status = |desk: &Desk| {
            let worked = desk.worked().unwrap();
            spotted[0].status(&worked, "K1ABC", None, None, now().0)
        };
        assert_eq!(status(&desk), ActivationStatus::New);
        let mut contact = line("K1ABC");
        contact.their_ref = "kff-9998".into();
        assert!(matches!(
            desk.log(&contact, false, at("195000")).unwrap(),
            Logged::Saved { .. }
        ));
        assert_ne!(status(&desk), ActivationStatus::New);
        assert_eq!(desk.search("KFF-9998", 9).unwrap().len(), 1);
        assert!(desk.as_adif().unwrap().0.contains("<WWFF_REF:8>KFF-9998"));
        // It is no park, so the park awards do not have it.
        assert!(desk.worked().unwrap().parks.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn parks_the_site_credits_are_no_longer_new() {
        let dir = scratch("credited");
        std::fs::create_dir_all(&dir).unwrap();
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let file = dir.join("hunter_parks.csv");
        std::fs::write(&file, "Reference,QSOs\nUS-9998,2\n").unwrap();
        assert!(desk.worked().unwrap().parks.is_empty());
        desk.lists.read(lists::Kind::Hunted, &file, 1).unwrap();
        desk.lists_changed();
        assert!(desk.worked().unwrap().parks.contains("US-9998"));
        let hunt = |scope| Hunt {
            scope,
            confirmed: true,
            kinds: [fathomlogger_spots::NeedKind::Pota].into(),
        };
        desk.set_hunt(hunt(HuntScope::Log), vec![], vec![]);
        let hunted = desk.hunted().unwrap();
        assert!(hunted.confirmed[&(None, None)].parks.contains("US-9998"));
        // The file names no band, so the park still counts as new on each.
        desk.set_hunt(hunt(HuntScope::Band), vec![], vec![]);
        let hunted = desk.hunted().unwrap();
        assert!(hunted.worked.is_empty() && hunted.confirmed.is_empty());
        // The log itself, and so the awards, did not change.
        assert!(desk.logbook.contacts().unwrap().is_empty());
        desk.lists.forget(lists::Kind::Hunted).unwrap();
        desk.lists_changed();
        assert!(desk.worked().unwrap().parks.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_counted_contacts_reach_awards_scores_and_needs() {
        let dir = scratch("counted");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("in.adi");
        let contact = |call: &str, own: &str, mine: &str, theirs: &str| {
            format!(
                "<CALL:{}>{call}<STATION_CALLSIGN:{}>{own}<MY_GRIDSQUARE:4>{mine}<GRIDSQUARE:4>{theirs}\
                 <QSO_DATE:8>20260102<TIME_ON:4>1200<BAND:3>20M<MODE:2>CW<EOR>",
                call.len(),
                own.len()
            )
        };
        let text = contact("K1ABC", "N0CALL", "FN31", "FN31")
            + &contact("K1ABD", "N0CALL", "FN42", "FN42")
            + &contact("K1AMXT", "K1AMXT", "FN31", "FN20");
        std::fs::write(&file, text).unwrap();
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        desk.import(&file).unwrap();
        let grids = || desk.worked().unwrap().grids.into_iter().collect::<Vec<_>>();
        assert_eq!(grids(), ["FN20", "FN31", "FN42"]);

        let mut counted = Counted {
            station: "N0CALL".into(),
            ..Counted::default()
        };
        let view = desk.set_counted(&counted).unwrap();
        assert_eq!((view.total, view.excluded), (3, 1));
        assert_eq!(view.rows[0].why, "another station call");
        assert_eq!(view.stations, ["K1AMXT", "N0CALL"]);
        assert_eq!(grids(), ["FN31", "FN42"]);
        counted.grid = "FN31".into();
        assert_eq!(desk.set_counted(&counted).unwrap().excluded, 2);
        assert_eq!(grids(), ["FN31"]);
        let worked = |board: AwardBoard| {
            let rows = board.rows.iter();
            rows.filter(|r| r.name.starts_with("Grids"))
                .map(|r| r.worked)
                .sum::<usize>()
        };
        assert_eq!(worked(desk.awards(&[]).unwrap()), 1);
        let card = serde_json::to_value(desk.scorecard(&[]).unwrap()).unwrap();
        assert_eq!(card["total"]["contacts"], 1);
        // The log still knows every station.
        assert_eq!(desk.hunted().unwrap().calls.len(), 3);
        assert_eq!(desk.search("K1AMXT", 5).unwrap().len(), 1);

        counted.grid = "nowhere".into();
        assert!(desk.set_counted(&counted).is_err());
        assert_eq!(grids(), ["FN31"]);
        desk.set_counted(&Counted::default()).unwrap();
        assert_eq!(grids().len(), 3);
        drop(desk);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_report_confirms_contacts_and_the_chosen_place_counts() {
        let dir = scratch("confirm");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let log = dir.join("log.adi");
        std::fs::write(&log, "<EOH>\n\
             <CALL:5>K1ABC<QSO_DATE:8>20261220<TIME_ON:4>1200<BAND:3>20M<MODE:2>CW<DXCC:3>291<STATE:2>CT<EOR>\n\
             <CALL:5>K1ABD<QSO_DATE:8>20261220<TIME_ON:4>1300<BAND:3>20M<MODE:2>CW<DXCC:3>291<EOR>\n").unwrap();
        desk.import(&log).unwrap();
        let report = dir.join("report.adi");
        std::fs::write(&report, "<APP_LoTW_EXAMPLE:1>1<EOH>\n\
             <CALL:5>K1ABC<QSO_DATE:8>20261220<TIME_ON:4>1204<BAND:3>20M<MODE:2>CW<QSL_RCVD:1>Y<DXCC:3>291<STATE:2>MA<EOR>\n\
             <CALL:5>K1ABD<QSO_DATE:8>20261220<TIME_ON:4>1300<BAND:3>20M<MODE:2>CW<QSL_RCVD:1>Y<STATE:2>VT<EOR>\n\
             <CALL:6>K1AMXT<QSO_DATE:8>20261220<TIME_ON:4>1300<BAND:3>20M<MODE:2>CW<QSL_RCVD:1>Y<EOR>\n\
             <CALL:5>K1ABD<QSO_DATE:8>20261220<TIME_ON:4>1300<BAND:3>40M<MODE:2>CW<QSL_RCVD:1>N<EOR>\n").unwrap();
        let view = desk.read_confirmations(&report, QslSource::Lotw).unwrap();
        assert_eq!(
            (view.matched, view.confirmed, view.missing, view.unconfirmed),
            (2, 2, 1, 1)
        );
        assert_eq!(view.not_logged, ["K1AMXT 2026-12-20 1300 20M CW"]);
        assert_eq!(view.differs[0].said, "STATE MA, logged CT");
        assert_eq!(
            desk.read_confirmations(&report, QslSource::Lotw)
                .unwrap()
                .confirmed,
            0
        );
        let states = |place: PlaceFrom| {
            desk.set_counted(&Counted {
                place,
                ..Counted::default()
            })
            .unwrap();
            let view = desk.award_slots("was", None, &[QslSource::Lotw]).unwrap();
            view.slots
                .iter()
                .filter(|s| s.confirmed)
                .map(|s| s.key.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(states(PlaceFrom::None), ["CT"]);
        assert_eq!(states(PlaceFrom::Log), ["CT", "VT"]);
        assert_eq!(states(PlaceFrom::Lotw), ["MA", "VT"]);
        // The log shows what was logged, whatever counts.
        let id = desk.search("K1ABC", 5).unwrap()[0].id;
        assert_eq!(desk.contact(id).unwrap().edit.state, "CT");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_search_goes_by_place_marks_what_is_wanted_and_sorts_everything() {
        let dir = scratch("drill");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let log = dir.join("log.adi");
        let rec = |call: &str, time: &str, band: &str, extra: &str| {
            format!(
                "<CALL:{}>{call}<QSO_DATE:8>20261220<TIME_ON:4>{time}<BAND:3>{band}<MODE:2>CW{extra}<EOR>\n",
                call.len()
            )
        };
        let text = [
            "<EOH>\n".to_string(),
            rec(
                "K10ABC",
                "1200",
                "20M",
                "<DXCC:3>291<STATE:2>CT<CQZ:1>5<QSL_RCVD:1>Y<COMMENT:1>b",
            ),
            rec(
                "K2ABC",
                "1201",
                "40M",
                "<DXCC:3>291<STATE:2>VT<CQZ:1>5<ITUZ:1>8<CONT:2>NA",
            ),
            rec(
                "VE3/N0CALL",
                "1202",
                "80M",
                "<DXCC:1>1<STATE:2>ON<CQZ:1>4<COMMENT:1>a",
            ),
        ]
        .concat();
        std::fs::write(&log, text).unwrap();
        desk.import(&log).unwrap();
        desk.set_hunt(Hunt::default(), Vec::new(), vec![QslSource::Card]);
        let calls = |query: &str, sort| -> Vec<String> {
            let rows = desk.find(query, sort, 10).unwrap().into_iter();
            rows.map(|r| r.call).collect()
        };
        for (query, want) in [
            ("cqz:5", vec!["K2ABC", "K10ABC"]),
            ("ituz:8", vec!["K2ABC"]),
            ("cont:na", vec!["K2ABC"]),
            ("province:on", vec!["VE3/N0CALL"]),
            ("state:on", vec!["VE3/N0CALL"]),
            ("prefix:VE3", vec!["VE3/N0CALL"]),
            ("cqz:5 band:20m", vec!["K10ABC"]),
            ("cqz:x", vec![]),
            ("confirmed:wanted", vec!["VE3/N0CALL", "K2ABC"]),
            ("confirmed:wanted cqz:5", vec!["K2ABC"]),
        ] {
            assert_eq!(calls(query, None), want, "{query}");
        }
        let sort = |by, down| Some(LogSort { by, down });
        assert_eq!(
            calls("", sort(LogColumn::Call, false)),
            ["K2ABC", "K10ABC", "VE3/N0CALL"]
        );
        assert_eq!(
            calls("", sort(LogColumn::Band, true)),
            ["K10ABC", "K2ABC", "VE3/N0CALL"]
        );
        // Without a comment goes last, whichever way it sorts.
        assert_eq!(
            calls("", sort(LogColumn::Comment, false)),
            ["VE3/N0CALL", "K10ABC", "K2ABC"]
        );
        assert_eq!(
            calls("", sort(LogColumn::Comment, true)),
            ["K10ABC", "VE3/N0CALL", "K2ABC"]
        );
        // The whole log is put in order before it is cut short.
        let first = desk.find("", sort(LogColumn::Date, false), 1).unwrap();
        assert_eq!(first[0].call, "K10ABC");
        let wants = |call: &str| desk.find(call, None, 1).unwrap()[0].wants.clone();
        assert_eq!(wants("K2ABC"), ["state VT"]);
        assert!(wants("K10ABC").is_empty());
        assert_eq!(wants("VE3/N0CALL"), ["entity 1", "CQ zone 4"]);
        desk.set_hunt(Hunt::default(), Vec::new(), Vec::new());
        assert!(wants("K2ABC").is_empty(), "no source could confirm it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn awards_count_worked_and_confirmed_by_the_chosen_sources() {
        let dir = scratch("awards");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let adif = dir.join("in.adi");
        let rec = |call: &str, time: &str, extra: &str| {
            format!(
                "<CALL:{}>{call}<QSO_DATE:8>20261217<TIME_ON:6>{time}<BAND:3>20m<MODE:2>CW{extra}<EOR>\n",
                call.len()
            )
        };
        let text = [
            "<ADIF_VER:5>3.1.4<EOH>\n".to_string(),
            rec(
                "K1ABC",
                "120000",
                "<DXCC:3>291<STATE:2>MA<CQZ:1>5<LOTW_QSL_RCVD:1>Y",
            ),
            rec(
                "W1AMXY",
                "121000",
                "<DXCC:3>291<STATE:2>CT<CQZ:1>5<QSL_RCVD:1>R",
            ),
            rec(
                "K1AMXT",
                "122000",
                "<DXCC:1>1<CQZ:1>4<EQSL_QSL_RCVD:1>Y<SIG:4>POTA<SIG_INFO:7>US-9998",
            ),
        ]
        .concat();
        std::fs::write(&adif, text).unwrap();
        desk.import(&adif).unwrap();

        let find =
            |rows: &[AwardRow], name: &str| rows.iter().find(|r| r.name == name).cloned().unwrap();
        let board = desk.awards(&[QslSource::Card, QslSource::Lotw]).unwrap();
        let rows = board.rows.clone();
        let dxcc = find(&rows, "DXCC entities");
        assert_eq!(
            (dxcc.worked, dxcc.confirmed, dxcc.total),
            (2, Some(1), None)
        );
        let was = find(&rows, "US states (WAS)");
        assert_eq!(
            (was.worked, was.confirmed, was.total),
            (2, Some(1), Some(50))
        );
        let parks = find(&rows, "Parks hunted (POTA)");
        assert_eq!((parks.worked, parks.confirmed), (1, None));
        assert_eq!(find(&rows, "Grids (all bands)").total, None);

        // Counting eQSL confirms Canada too; counting nothing confirms nothing.
        let with_eqsl = desk.awards(&QslSource::ALL).unwrap().rows;
        assert_eq!(find(&with_eqsl, "DXCC entities").confirmed, Some(2));
        assert_eq!(find(&with_eqsl, "CQ zones (WAZ)").confirmed, Some(2));
        assert_eq!(
            find(&desk.awards(&[]).unwrap().rows, "DXCC entities").confirmed,
            Some(0)
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn awards_break_down_by_band_mode_group_and_vucc_band() {
        let dir = scratch("award-split");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let adif = dir.join("in.adi");
        let rec = |call: &str, time: &str, band: &str, mode: &str, extra: &str| {
            format!(
                "<CALL:{}>{call}<QSO_DATE:8>20261217<TIME_ON:6>{time}<BAND:{}>{band}<MODE:{}>{mode}<DXCC:3>291{extra}<EOR>\n",
                call.len(),
                band.len(),
                mode.len()
            )
        };
        let text = [
            "<ADIF_VER:5>3.1.4<EOH>\n".to_string(),
            rec("K1ABC", "120000", "20m", "CW", "<LOTW_QSL_RCVD:1>Y"),
            rec("W1AMXY", "121000", "40m", "SSB", ""),
            rec(
                "K1AMXT",
                "122000",
                "6m",
                "FT8",
                "<GRIDSQUARE:4>FN31<QSL_RCVD:1>Y",
            ),
        ]
        .concat();
        std::fs::write(&adif, text).unwrap();
        desk.import(&adif).unwrap();

        let board = desk.awards(&[QslSource::Card, QslSource::Lotw]).unwrap();
        assert_eq!(board.by_band.columns, ["40M", "20M", "6M"]);
        let dxcc = &board.by_band.rows[0];
        assert_eq!(dxcc.name, "DXCC entities");
        let cells: Vec<_> = dxcc.cells.iter().map(|c| (c.worked, c.confirmed)).collect();
        assert_eq!(cells, [(1, Some(0)), (1, Some(1)), (1, Some(1))]);

        assert_eq!(board.by_mode.columns, ["CW", "Phone", "Digital"]);
        let parks = board.by_mode.rows.last().unwrap();
        assert_eq!(parks.cells[0].confirmed, None);

        assert_eq!(board.vucc.len(), 1);
        let six = &board.vucc[0];
        assert_eq!(
            (six.name, six.worked, six.confirmed, six.total),
            ("6 m", 1, Some(1), Some(100))
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn switched_on_targets_queue_new_corrected_and_imported_contacts() {
        let dir = scratch("sync");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let saved = |logged: Logged| match logged {
            Logged::Saved { row } => row.id,
            other => panic!("{other:?}"),
        };
        let before = saved(desk.log(&line("K1ABC"), false, at("190000")).unwrap());
        // Every target starts off, and nothing is queued while it is.
        let off = desk.sync_status().unwrap();
        assert_eq!(off.len(), 6);
        assert!(off.iter().all(|t| !t.on && t.waiting == 0));

        desk.set_sync_target(SyncTarget::Lotw, true).unwrap();
        desk.set_sync_target(SyncTarget::Pota, true).unwrap();
        let after = saved(desk.log(&line("W1AMXY"), false, at("190100")).unwrap());
        let lotw = |desk: &Desk| {
            desk.sync_status()
                .unwrap()
                .into_iter()
                .find(|t| t.target == SyncTarget::Lotw)
                .unwrap()
        };
        assert_eq!(lotw(&desk).waiting, 1, "only the contact after the switch");
        // POTA takes park activations only.
        let pota = desk.sync_status().unwrap()[5].clone();
        assert_eq!((pota.target, pota.waiting), (SyncTarget::Pota, 0));

        // Earlier contacts join on request, once.
        assert_eq!(
            desk.queue_earlier(SyncTarget::Lotw).unwrap(),
            "Queued 1 contact for LoTW"
        );
        assert!(desk
            .queue_earlier(SyncTarget::Lotw)
            .unwrap()
            .starts_with("Every contact"));
        assert_eq!(lotw(&desk).waiting, 2);

        // A correction updates the waiting job rather than adding one.
        let mut edit = desk.contact(after).unwrap().edit;
        edit.comment = "corrected".into();
        assert!(matches!(
            desk.edit_contact(after, &edit).unwrap(),
            Edited::Saved { .. }
        ));
        let jobs = desk.logbook.sync_jobs().unwrap();
        let job = jobs
            .iter()
            .find(|j| j.subject == SyncSubject::Qso(QsoId(after)))
            .unwrap();
        assert!(job.payload.contains("corrected"), "{}", job.payload);
        assert_eq!(lotw(&desk).waiting, 2);

        // Marking a card sent is not a change to the contact.
        desk.mark_qsl(&[after], &QslAction::Sent, at("190500").0)
            .unwrap();
        assert_eq!(desk.logbook.sync_jobs().unwrap().len(), 2);

        // A deleted contact's waiting job is withdrawn; restoring queues it again.
        desk.delete_contact(before).unwrap();
        assert_eq!(lotw(&desk).waiting, 1);
        desk.restore_contact(before).unwrap();
        assert_eq!(lotw(&desk).waiting, 2);

        // An imported contact is queued too.
        let file = dir.join("import.adi");
        std::fs::write(
            &file,
            "<CALL:5>K1ABD<QSO_DATE:8>20261217<TIME_ON:4>1910<BAND:3>20m<MODE:2>CW<EOR>",
        )
        .unwrap();
        desk.import(&file).unwrap();
        assert_eq!(lotw(&desk).waiting, 3);

        // Off keeps the queue for later.
        desk.set_sync_target(SyncTarget::Lotw, false).unwrap();
        let paused = lotw(&desk);
        assert!(!paused.on && paused.waiting == 3);
        assert!(desk.retry_failed(SyncTarget::Lotw).is_ok());
    }

    #[test]
    fn a_contest_definition_file_replaces_the_simple_rules() {
        let dir = scratch("definition");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/contests");
        let sprint = desk
            .load_contest_definition(&examples.join("example-sprint.json"))
            .unwrap();
        assert_eq!(sprint.id, "EXAMPLE-SPRINT");
        let party = desk
            .load_contest_definition(&examples.join("example-qso-party.json"))
            .unwrap();
        assert_eq!(party.off_minutes, Some(30));

        let bad = dir.join("bad.json");
        std::fs::write(&bad, r#"{"id": "X", "multiplers": []}"#).unwrap();
        let refused = desk.load_contest_definition(&bad).unwrap_err();
        assert!(refused.contains("multiplers"), "{refused}");

        let setup = ContestSetup {
            id: sprint.id.clone(),
            points: 5,
            multiplier: Multiplier::None,
            since: None,
            off_minutes: None,
            definition: Some(sprint),
            category: None,
            transmitters: None,
            overlay: None,
            station: None,
            transmitter: None,
            until: None,
            claims: Claims::default(),
            sent_exchange: String::new(),
        };
        let entry = |call: &str, state: &str| EntryLine {
            exchange_rcvd: state.into(),
            ..line(call)
        };
        desk.log_in(&entry("K1ABC", "MA"), false, at("194400"), Some(&setup))
            .unwrap();
        // The sprint's dupe rule covers the whole contest, so another band is
        // still a dupe.
        let other_band = EntryLine {
            freq_hz: Some(7_025_000),
            ..entry("K1ABC", "MA")
        };
        let again = desk
            .check_in(&other_band, at("194500"), Some(&setup))
            .unwrap();
        assert!(again.dupe.is_some(), "{again:?}");
        // A single operator who arrived on 20 m at 1944 must stay ten minutes.
        let single = ContestSetup {
            category: Some("SINGLE-OP".into()),
            ..setup.clone()
        };
        let early = desk
            .check_in(
                &EntryLine {
                    freq_hz: Some(7_025_000),
                    ..entry("K1AMXT", "CT")
                },
                at("194500"),
                Some(&single),
            )
            .unwrap();
        let warned = early.contest.unwrap().band_change.unwrap_or_default();
        assert!(warned.contains("1954"), "{warned}");
        assert!(
            early.ready,
            "a band-change warning does not hold the contact"
        );
        desk.log_in(&entry("W1AMXY", "CT"), false, at("194600"), Some(&setup))
            .unwrap();
        let score = desk.contest(&setup, at("194900")).unwrap();
        // One point each from the definition, not the setup's five.
        assert_eq!((score.qsos, score.points), (2, 2));
        assert!(score.multipliers >= 2, "{score:?}");
    }

    #[test]
    fn a_field_day_entry_is_checked_scored_and_exported() {
        let dir = scratch("fieldday");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        desk.save_profile(&ProfileEdit {
            call: Some("N0CALL".into()),
            ..ProfileEdit::default()
        })
        .unwrap();
        let mut definitions = fathomlogger_core::builtin_contests();
        definitions.retain(|d| d.id == "WFD");
        let setup = ContestSetup {
            id: "WFD".into(),
            points: 1,
            multiplier: Multiplier::None,
            since: Some("2026-12-17T18:00".into()),
            off_minutes: None,
            definition: definitions.pop(),
            category: None,
            transmitters: None,
            overlay: None,
            station: None,
            transmitter: None,
            until: Some("2026-12-18T21:00".into()),
            claims: Claims {
                objectives: vec!["Away from home".into()],
                ..Claims::default()
            },
            sent_exchange: String::new(),
        };
        let entry = |call: &str, got: &str| EntryLine {
            exchange_sent: "1O AL".into(),
            exchange_rcvd: got.into(),
            ..line(call)
        };
        let log = |line: &EntryLine, confirm, time| {
            desk.log_in(line, confirm, at(time), Some(&setup)).unwrap()
        };
        // A wrong section asks first, and is logged as typed when confirmed.
        let odd = entry("K1ABC", "1h ma");
        let Logged::Unsure { problem } = log(&odd, false, "194400") else {
            panic!("expected a question");
        };
        assert_eq!(problem.field, "exchangeRcvd");
        assert!(problem.message.contains("MA is not"), "{problem:?}");
        assert_eq!(desk.contest(&setup, at("194500")).unwrap().qsos, 0);
        assert!(matches!(log(&odd, true, "194400"), Logged::Saved { .. }));

        let Logged::Saved { row } = log(&entry("K1ABD", "2m ct"), false, "194500") else {
            panic!("expected a save");
        };
        let saved = desk.logbook.get_qso(QsoId(row.id)).unwrap().unwrap();
        assert_eq!(saved.adif_value("CLASS"), Some("2M"));
        assert_eq!(saved.adif_value("ARRL_SECT"), Some("CT"));

        let ft8 = EntryLine {
            mode: "FT8".into(),
            ..entry("W1AMXY", "1H CT")
        };
        let check = desk.check_in(&ft8, at("194600"), Some(&setup)).unwrap();
        assert!(check.contest.unwrap().not_counted.unwrap().contains("FT8"));
        log(&ft8, false, "194600");
        // Before the start: said on the entry line, and not in the score.
        let early = desk
            .check_in(&entry("W1AMXT", "1H CT"), at("175959"), Some(&setup))
            .unwrap();
        let said = early.contest.unwrap().not_counted.unwrap();
        assert_eq!(said, "the contest starts on 2026-12-17 at 1800 UTC");

        let score = desk.contest(&setup, at("194900")).unwrap();
        assert_eq!((score.qsos, score.not_counted), (2, 1));
        assert_eq!((score.points, score.factor, score.total), (4, 4, 16));

        let header = CabrilloHeader {
            category_operator: "SINGLE-OP".into(),
            category_band: "ALL".into(),
            category_power: "LOW".into(),
            operators: None,
            more: [("LOCATION", "AL"), ("CLUB", " "), ("BOGUS", "x")]
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .into(),
        };
        let to_board = |header: &CabrilloHeader, name: &str| {
            desk.board_report(&setup, header, name, at("194900"))
        };
        let why = to_board(&header, "").unwrap_err();
        assert!(why.contains("whether the entry is assisted"));
        let mut told = header.clone();
        let more = [
            ("CATEGORY-ASSISTED", "NON-ASSISTED"),
            ("EMAIL", "op@example.com"),
        ];
        told.more
            .extend(more.map(|(k, v)| (k.to_string(), v.to_string())));
        let report = to_board(&told, "").unwrap();
        assert_eq!(
            (
                &*report.contest,
                &*report.state,
                &*report.section,
                report.score
            ),
            ("WFD", "AL", "AL", 16)
        );
        assert_eq!(
            (report.at.as_str(), report.transmitter),
            ("2026-12-17 19:49:00", "ONE")
        );
        let rows = report.rows.iter().map(|r| (r.band, r.mode, r.qsos));
        assert_eq!(rows.map(|r| r.2).sum::<usize>(), 2);
        let named = to_board(&told, " WFDA-CONTEST ").unwrap();
        assert_eq!(named.contest, "WFDA-CONTEST");
        told.category_operator = "CHECKLOG".into();
        assert!(to_board(&told, "").is_err());

        let out = dir.join("wfd.log");
        desk.export_cabrillo(&setup, &header, &out).unwrap();
        let text = std::fs::read_to_string(&out).unwrap();
        for line in [
            "LOCATION: AL\n",
            "X-EXCHANGE: 1O\n",
            "CLAIMED-SCORE: 16\n",
            "QSO: 14025 CW 2026-12-17 1945 N0CALL 1O AL K1ABD 2M CT\n",
            "X-QSO: 14025 DG 2026-12-17 1946 N0CALL 1O AL W1AMXY 1H CT\n",
        ] {
            assert!(text.contains(line), "{line} in {text}");
        }
        assert!(!text.contains("CLUB") && !text.contains("BOGUS"), "{text}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_new_station_call_or_country_file_scores_cq_ww_again() {
        let dir = scratch("cqww");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let mut definitions = fathomlogger_core::builtin_contests();
        definitions.retain(|d| d.id == "CQ-WW-CW");
        let setup = ContestSetup {
            id: "CQ-WW-CW".into(),
            points: 1,
            multiplier: Multiplier::None,
            since: None,
            off_minutes: None,
            definition: definitions.pop(),
            category: None,
            transmitters: None,
            overlay: None,
            station: None,
            transmitter: None,
            until: None,
            claims: Claims::default(),
            sent_exchange: String::new(),
        };
        let entry = |call: &str, got: &str| EntryLine {
            exchange_sent: "5".into(),
            exchange_rcvd: got.into(),
            ..line(call)
        };
        desk.log_in(&entry("VE3/N0CALL", "4"), false, at("194400"), Some(&setup))
            .unwrap();
        let score = || {
            let s = desk.contest(&setup, at("194900")).unwrap();
            (s.points, s.multipliers, s.unplaced)
        };
        assert_eq!(score(), (0, 1, 1));
        let file = dir.join("cty.csv");
        std::fs::write(
            &file,
            "K,United States,291,NA,5,8,37.60,91.87,5.0,K N W;\n\
             VE,Canada,1,NA,5,9,44.35,78.75,5.0,VE;\n",
        )
        .unwrap();
        desk.load_country_file(Some(&file)).unwrap();
        assert_eq!(score(), (0, 2, 1), "the entrant's own call is not set");
        desk.save_profile(&ProfileEdit {
            call: Some("N0CALL".into()),
            ..ProfileEdit::default()
        })
        .unwrap();
        assert_eq!(score(), (2, 2, 0));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_saved_setup_of_a_contest_no_longer_offered_still_scores_and_exports() {
        // The QCWA QSO Party came with the logbook until it was found to have ended.
        let id = "QCWA-QSO-PARTY";
        let offered = fathomlogger_core::builtin_contests();
        assert!(!offered.iter().any(|d| d.id == id));
        let saved = serde_json::json!({
            "id": id,
            "points": 1,
            "multiplier": "none",
            "since": "2026-12-17",
            "sentExchange": "82 TOM CT",
            "definition": {
                "id": id,
                "name": "QCWA QSO Party",
                "rules": "QCWA rules for 2021, no longer held",
                "exchange": ["year first licensed", "name", "chapter, state or country"],
                "parts": [
                    { "kind": "check", "name": "year first licensed" },
                    { "kind": "name" },
                    { "kind": "list", "list": ["number", "states"], "or": [{ "kind": "word" }] }
                ],
                "report": false,
                "points": { "PH": 1, "CW": 2 },
                "multipliers": [
                    { "kind": "list", "per": "contest", "list": ["number", "states"] }
                ],
                "bonusStations": [{ "calls": ["W2MM"], "points": 100, "per": "band-mode" }],
                "dupe": "band-mode",
                "digitalAsCw": true,
                "bands": ["20M"],
                "modes": ["CW", "PH"],
                "dates": [{ "date": "2021-03-13", "start": "1800", "hours": 24 }]
            }
        })
        .to_string();
        let dir = scratch("ended");
        let path = dir.join("log.sqlite");
        {
            let desk = Desk::open(&path).unwrap();
            desk.save_profile(&ProfileEdit {
                call: Some("N0CALL".into()),
                ..ProfileEdit::default()
            })
            .unwrap();
            let setup: ContestSetup = serde_json::from_str(&saved).unwrap();
            for (call, got) in [("K1ABC", "75 BOB 62"), ("W2MM", "60 JOE 62")] {
                let entry = EntryLine {
                    exchange_sent: "82 TOM CT".into(),
                    exchange_rcvd: got.into(),
                    ..line(call)
                };
                desk.log_in(&entry, false, at("194400"), Some(&setup))
                    .unwrap();
            }
        }
        let desk = Desk::open(&path).unwrap();
        let setup: ContestSetup = serde_json::from_str(&saved).unwrap();
        let score = desk.contest(&setup, at("194900")).unwrap();
        assert_eq!((score.qsos, score.points, score.multipliers), (2, 4, 1));
        assert_eq!(score.total, 104);
        let out = dir.join("old.cbr");
        let header = CabrilloHeader {
            category_operator: "SINGLE-OP".into(),
            category_band: "ALL".into(),
            category_power: "LOW".into(),
            operators: None,
            more: BTreeMap::new(),
        };
        desk.export_cabrillo(&setup, &header, &out).unwrap();
        let text = std::fs::read_to_string(&out).unwrap();
        for part in ["CONTEST: QCWA-QSO-PARTY", "K1ABC", "75 BOB 62", "W2MM"] {
            assert!(text.contains(part), "{part} in {text}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn qtcs_are_logged_scored_corrected_and_exported() {
        let dir = scratch("qtc");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let file = dir.join("cty.csv");
        std::fs::write(
            &file,
            "K,United States,291,NA,5,8,37.60,91.87,5.0,K N W;\n\
             DL,Germany,230,EU,14,28,51.00,-10.00,-1.0,DL;\n",
        )
        .unwrap();
        desk.load_country_file(Some(&file)).unwrap();
        desk.save_profile(&ProfileEdit {
            call: Some("N0CALL".into()),
            ..ProfileEdit::default()
        })
        .unwrap();
        let mut all = fathomlogger_core::builtin_contests().into_iter();
        let definition = all.find(|d| d.id == "DARC-WAEDC-CW").unwrap();
        let setup: ContestSetup = serde_json::from_value(serde_json::json!({
            "id": definition.id,
            "points": 1,
            "multiplier": "none",
            "since": "2026-12-17",
            "until": "2026-12-19",
            "offMinutes": 60,
            "definition": definition,
        }))
        .unwrap();
        for (call, time, number) in [("DL1ABC", "100000", "12"), ("DL2ABC", "100100", "7")] {
            let entry = EntryLine {
                exchange_sent: "1".into(),
                exchange_rcvd: number.into(),
                ..line(call)
            };
            desk.log_in(&entry, false, at(time), Some(&setup)).unwrap();
        }
        let view = desk.qtcs(&setup, "DL1ABC").unwrap();
        assert_eq!((view.left, view.next, view.offer.len()), (10, 1, 1));
        assert_eq!(view.no_sending, None);
        assert!(view.no_taking.is_some());
        assert!(desk.qtcs(&setup, "K1ABC").unwrap().no_sending.is_some());

        let entry = QtcEntry {
            id: 0,
            call: "dl1abc".into(),
            sent: true,
            freq_hz: Some(14_025_300),
            mode: "CW".into(),
            number: 1,
            lines: "1001 dl2abc 7\n".into(),
        };
        let taken = QtcEntry {
            sent: false,
            ..entry.clone()
        };
        assert!(desk.save_qtc(&setup, &taken, at("103000")).is_err());
        let late = (UtcDate::parse_adif("20261220").unwrap(), at("103000").1);
        assert!(desk.save_qtc(&setup, &entry, late).is_err());
        let said = desk.save_qtc(&setup, &entry, at("103000")).unwrap();
        assert_eq!(said, "QTC 1/1 sent to DL1ABC");
        let score = desk.contest(&setup, at("110000")).unwrap();
        assert_eq!((score.points, score.qtcs, score.multipliers), (2, 1, 2));
        assert_eq!(score.total, 6);
        // Half an hour from the last contact to the series is time on the air.
        assert_eq!(score.rates.on_minutes, Some(30));

        let id = desk.qtcs(&setup, "").unwrap().series[0].id;
        let corrected = QtcEntry {
            id,
            lines: "1001 DL2ABC 8".into(),
            ..entry
        };
        desk.save_qtc(&setup, &corrected, at("120000")).unwrap();
        let out = dir.join("run.cbr");
        let header = CabrilloHeader {
            category_operator: "SINGLE-OP".into(),
            category_band: "ALL".into(),
            category_power: "LOW".into(),
            operators: None,
            more: BTreeMap::new(),
        };
        desk.export_cabrillo(&setup, &header, &out).unwrap();
        let text = std::fs::read_to_string(&out).unwrap();
        assert!(
            text.contains(
                "\nQTC: 14025 CW 2026-12-17 1030 DL1ABC 1/1 N0CALL 1001 DL2ABC 8\nEND-OF-LOG:"
            ),
            "{text}"
        );
        assert!(text.contains("CONTEST: DARC-WAEDC-CW"), "{text}");
        desk.delete_qtc(id).unwrap();
        assert_eq!(desk.contest(&setup, at("110000")).unwrap().total, 4);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_vhf_contest_exports_an_edi_file_for_each_band() {
        let dir = scratch("edi");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let mut all = fathomlogger_core::builtin_contests().into_iter();
        let definition = all.find(|d| d.id == "IARU-R1-UHF").unwrap();
        let setup: ContestSetup = serde_json::from_value(serde_json::json!({
            "id": definition.id,
            "points": 1,
            "multiplier": "none",
            "since": "2026-12-17T14:00",
            "until": "2026-12-19T00:00",
            "definition": definition,
        }))
        .unwrap();
        let log = |freq_hz| {
            let entry = EntryLine {
                freq_hz: Some(freq_hz),
                exchange_sent: "001 FN31PR".into(),
                exchange_rcvd: "002 FN31PR".into(),
                ..line("K1ABC")
            };
            desk.log_in(&entry, false, at("194400"), Some(&setup))
                .unwrap()
        };
        let header = EdiHeader {
            fields: BTreeMap::from([("PSect".into(), "SO".into())]),
            remarks: String::new(),
        };
        let out = dir.join("run.edi");
        let export = |header: &EdiHeader| desk.export_edi(&setup, header, &out);
        assert!(export(&header).is_err(), "no station yet");
        desk.save_profile(&ProfileEdit {
            call: Some("N0CALL".into()),
            ..ProfileEdit::default()
        })
        .unwrap();
        assert_eq!(export(&header).unwrap_err(), "no contacts to export");
        assert!(matches!(log(432_100_000), Logged::Saved { .. }));
        export(&header).unwrap();
        let text = std::fs::read_to_string(&out).unwrap();
        // It ends as the 19th begins, so the 18th is its last day.
        assert!(text.contains("TDate=20261217;20261218\r\n"), "{text}");
        assert!(text.contains("PSect=SO\r\nPBand=435 MHz\r\n"), "{text}");

        assert!(matches!(log(1_296_100_000), Logged::Saved { .. }));
        let theirs = dir.join("run-1_3GHz.edi");
        std::fs::write(&theirs, "mine").unwrap();
        assert!(export(&header).unwrap_err().contains("is there already"));
        assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "mine");
        std::fs::remove_file(&theirs).unwrap();
        export(&header).unwrap();
        // Its own files may be written again.
        let said = export(&header).unwrap();
        assert!(said.contains("run-435MHz.edi") && said.contains("run-1_3GHz.edi"));
        let text = std::fs::read_to_string(&theirs).unwrap();
        assert!(text.contains("PBand=1,3 GHz") && text.contains("[QSORecords;1]"));
        let odd = EdiHeader {
            fields: BTreeMap::from([("PCall".into(), "K1ABC".into())]),
            ..header
        };
        assert!(export(&odd).unwrap_err().contains("PCall"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_contest_session_scores_marks_dupes_and_exports_cabrillo() {
        let dir = scratch("contest");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let setup = ContestSetup {
            id: "test-sprint".into(),
            points: 2,
            multiplier: Multiplier::State,
            since: Some("2026-12-17".into()),
            off_minutes: Some(30),
            definition: None,
            category: None,
            transmitters: None,
            overlay: None,
            station: None,
            transmitter: None,
            until: None,
            claims: Claims::default(),
            sent_exchange: String::new(),
        };
        let entry = |call: &str, state: &str| EntryLine {
            exchange_sent: "1".into(),
            exchange_rcvd: state.into(),
            ..line(call)
        };

        // A contact outside the contest is not a contest dupe.
        desk.log(&line("K1ABC"), false, at("190000")).unwrap();
        let first = desk
            .check_in(&entry("K1ABC", "MA"), at("194400"), Some(&setup))
            .unwrap();
        assert!(first.ready && first.dupe.is_none(), "{first:?}");
        let scored = first.contest.unwrap();
        assert!(scored.new_multiplier && scored.points == 2);
        assert!(matches!(
            desk.log_in(&entry("K1ABC", "MA"), false, at("194400"), Some(&setup))
                .unwrap(),
            Logged::Saved { .. }
        ));
        desk.log_in(&entry("W1AMXY", "MA"), false, at("194500"), Some(&setup))
            .unwrap();

        // An hour later the same call, band and mode is still a contest dupe.
        let again = desk
            .check_in(&entry("K1ABC", "MA"), at("204400"), Some(&setup))
            .unwrap();
        assert_eq!(again.dupe.map(|r| r.call).as_deref(), Some("K1ABC"));
        assert!(!again.ready);
        assert!(matches!(
            desk.log_in(&entry("K1ABC", "MA"), false, at("204400"), Some(&setup))
                .unwrap(),
            Logged::Dupe { .. }
        ));
        // `#` counts in a contest without a definition too.
        let counted = ContestSetup {
            sent_exchange: "MA #".into(),
            ..setup.clone()
        };
        let next = |setup| desk.contest(setup, at("204400")).unwrap().next_serial;
        assert_eq!((next(&setup), next(&counted)), (None, Some(1)));
        assert_eq!(
            desk.contest_series(&counted, Some("20M")).unwrap(),
            Some(("TEST-SPRINT".into(), 1))
        );
        let new_state = desk
            .check_in(&entry("K1AMXT", "CT"), at("204500"), Some(&setup))
            .unwrap();
        assert!(new_state.contest.unwrap().new_multiplier);

        // The spot list sees the same contest.
        let spot = |call: &str, home: Option<&str>| SpotAsked {
            call: call.into(),
            freq_hz: 14_025_000,
            mode: "CW".into(),
            state: None,
            home_state: home.map(str::to_string),
        };
        let spots = [
            spot("K1ABC", Some("MA")),
            spot("not a call", None),
            spot("K1AMXT", Some("CT")),
            spot("K1AMXR", Some("MA")),
            spot("K1AMXR", None),
        ];
        let told = desk
            .contest_spots(&setup, &spots, at("204600"))
            .unwrap()
            .into_iter()
            .map(|s| (s.dupe, s.needs.join(", ")))
            .collect::<Vec<_>>();
        let bring = |dupe, needs: &str| (dupe, needs.to_string());
        assert_eq!(
            told,
            [
                bring(true, ""),
                bring(false, ""),
                bring(false, "new state, at home"),
                bring(false, ""),
                bring(false, "")
            ]
        );

        let score = desk.contest(&setup, at("194900")).unwrap();
        assert_eq!(
            (
                score.qsos,
                score.dupes,
                score.points,
                score.multipliers,
                score.total
            ),
            (2, 0, 4, 1, 4)
        );
        // 1944 and 1945, one minute apart, both inside the last ten minutes.
        assert_eq!(
            (
                score.rates.last10,
                score.rates.on_minutes,
                score.rates.by_hour.len()
            ),
            (2, Some(1), 1)
        );
        // Contacts before `since` belong to an earlier running.
        let later = ContestSetup {
            since: Some("20261218".into()),
            ..setup.clone()
        };
        assert_eq!(desk.contest(&later, at("194900")).unwrap().qsos, 0);

        let header = CabrilloHeader {
            category_operator: "SINGLE-OP".into(),
            category_band: "ALL".into(),
            category_power: "LOW".into(),
            operators: None,
            more: BTreeMap::new(),
        };
        let out = dir.join("sprint.log");
        assert!(
            desk.export_cabrillo(&setup, &header, &out).is_err(),
            "needs a call"
        );
        desk.save_profile(&ProfileEdit {
            call: Some("N0CALL".into()),
            grid: Some("FN31".into()),
            ..ProfileEdit::default()
        })
        .unwrap();
        let said = desk.export_cabrillo(&setup, &header, &out).unwrap();
        assert!(
            said.starts_with("Exported 2 TEST-SPRINT contacts"),
            "{said}"
        );
        let text = std::fs::read_to_string(&out).unwrap();
        assert!(text.contains("CONTEST: TEST-SPRINT"), "{text}");
        assert!(text.contains("CLAIMED-SCORE: 4"), "{text}");
        assert!(text.contains("GRID-LOCATOR: FN31"), "{text}");
        assert_eq!(text.matches("\nQSO: ").count(), 2, "{text}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn two_transmitters_number_their_bands_and_their_cabrillo_lines() {
        let dir = scratch("two-transmitters");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        desk.save_profile(&ProfileEdit {
            call: Some("N0CALL".into()),
            ..ProfileEdit::default()
        })
        .unwrap();
        let wpx = fathomlogger_core::builtin_contests()
            .into_iter()
            .find(|d| d.id == "CQ-WPX-CW");
        let run = ContestSetup {
            id: "CQ-WPX-CW".into(),
            points: 1,
            multiplier: Multiplier::None,
            since: None,
            off_minutes: None,
            definition: wpx,
            category: Some("MULTI-OP".into()),
            transmitters: Some("TWO".into()),
            overlay: None,
            station: None,
            transmitter: Some(0),
            until: None,
            claims: Claims::default(),
            sent_exchange: String::new(),
        };
        let second = ContestSetup {
            transmitter: Some(1),
            ..run.clone()
        };
        let entry = |call: &str, hz, sent: &str| EntryLine {
            freq_hz: Some(hz),
            exchange_sent: sent.into(),
            exchange_rcvd: "7".into(),
            ..line(call)
        };
        for (setup, call, hz, sent, at_time) in [
            (&run, "K1ABC", 14_025_000, "001", "194400"),
            (&second, "W1AMXY", 7_025_000, "001", "194500"),
            (&run, "K1AMXT", 14_025_000, "002", "194600"),
        ] {
            let saved = desk.log_in(&entry(call, hz, sent), false, at(at_time), Some(setup));
            assert!(matches!(saved, Ok(Logged::Saved { .. })), "{saved:?}");
        }
        let view = desk.contest(&second, at("194900")).unwrap();
        let next = view.next_serials.unwrap();
        assert_eq!((next["20M"], next["40M"]), (3, 2));
        assert_eq!(view.by_band.len(), 2);
        let header = CabrilloHeader {
            category_operator: "MULTI-OP".into(),
            category_band: "ALL".into(),
            category_power: "LOW".into(),
            operators: None,
            more: BTreeMap::new(),
        };
        let out = dir.join("wpx.log");
        desk.export_cabrillo(&run, &header, &out).unwrap();
        let text = std::fs::read_to_string(&out).unwrap();
        let ends: Vec<&str> = text
            .lines()
            .filter(|l| l.starts_with("QSO:"))
            .map(|l| &l[l.len() - 1..])
            .collect();
        assert_eq!(ends, ["0", "1", "0"], "{text}");

        // One contact is taken out by hand.
        let first = desk.search("K1ABC", 5).unwrap()[0].id;
        let view = desk.contact(first).unwrap();
        assert_eq!(view.contest.as_deref(), Some("CQ-WPX-CW"));
        let form = ContactEdit {
            left_out: true,
            ..view.edit
        };
        assert!(matches!(
            desk.edit_contact(first, &form),
            Ok(Edited::Saved { .. })
        ));
        let view = desk.contest(&run, at("194900")).unwrap();
        assert_eq!((view.qsos, view.not_counted), (2, 1));
        desk.export_cabrillo(&run, &header, &out).unwrap();
        let text = std::fs::read_to_string(&out).unwrap();
        assert_eq!(text.matches("\nX-QSO: ").count(), 1, "{text}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_saved_contact_is_corrected_deleted_and_restored_with_history() {
        let dir = scratch("edit");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let Logged::Saved { row } = desk.log(&line("N0CALL"), false, at("194400")).unwrap() else {
            panic!("expected a save");
        };

        let view = desk.contact(row.id).unwrap();
        assert_eq!(view.edit.call, "N0CALL");
        assert!(view.history.is_empty());

        // Saving the form as it was records nothing.
        assert_eq!(
            desk.edit_contact(row.id, &view.edit).unwrap(),
            Edited::Unchanged
        );
        let mut edit = view.edit.clone();
        edit.call = "K1ABC".into();
        edit.comment = "ridge trail".into();
        edit.grid = "FN31".into();
        let Edited::Saved { row: saved } = desk.edit_contact(row.id, &edit).unwrap() else {
            panic!("expected a save");
        };
        assert_eq!((saved.id, saved.call.as_str()), (row.id, "K1ABC"));
        assert_eq!(desk.search("K1ABC", 10).unwrap().len(), 1);
        assert!(desk.search("N0CALL", 10).unwrap().is_empty());

        let mut bad = edit.clone();
        bad.mhz = "not a frequency".into();
        let Edited::Refused { problem } = desk.edit_contact(row.id, &bad).unwrap() else {
            panic!("expected a refusal");
        };
        assert_eq!(problem.field, "mhz");

        let history = desk.contact(row.id).unwrap().history;
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].kind, ChangeKind::Edit);
        assert!(
            history[0]
                .changes
                .contains(&"CALL: N0CALL → K1ABC".to_string()),
            "{:?}",
            history[0].changes
        );
        assert!(history[0]
            .changes
            .contains(&"COMMENT: (none) → ridge trail".to_string()));

        // A deleted contact leaves the table, the dupe check and the worked
        // set, and comes back with the same id.
        assert_eq!(desk.delete_contact(row.id).unwrap().call, "K1ABC");
        assert!(desk.search("", 10).unwrap().is_empty());
        assert!(desk.contact(row.id).is_err());
        assert_eq!(desk.deleted_contacts(10).unwrap()[0].id, row.id);
        assert!(desk.check(&line("K1ABC"), at("194600")).unwrap().ready);
        assert!(!desk.worked().unwrap().grids.contains("FN31"));
        assert_eq!(desk.restore_contact(row.id).unwrap().id, row.id);
        assert!(desk.deleted_contacts(10).unwrap().is_empty());
        assert!(desk.worked().unwrap().grids.contains("FN31"));
        let kinds: Vec<_> = desk
            .contact(row.id)
            .unwrap()
            .history
            .iter()
            .map(|h| h.kind)
            .collect();
        assert_eq!(
            kinds,
            [ChangeKind::Edit, ChangeKind::Delete, ChangeKind::Restore]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reports_of_the_operator_go_with_the_antenna_that_was_named() {
        let dir = scratch("antennas");
        let path = dir.join("log.db");
        let desk = Desk::open(&path).unwrap();
        desk.save_profile(&ProfileEdit {
            call: Some("N0CALL".into()),
            ..ProfileEdit::default()
        })
        .unwrap();
        let now = now_ms();
        let ago = |minutes: i64| now - minutes * 60_000;
        let heard = |call: &str, minutes: i64, db: i32| Heard {
            source: "PSK Reporter".into(),
            reporter: "K1ABC".into(),
            call: Callsign::parse(call).unwrap(),
            freq_hz: 14_075_000,
            mode: Some(fathomlogger_core::Mode::parse("FT8")),
            comment: format!("{db} dB"),
            first_ms: ago(minutes),
            last_ms: ago(minutes),
        };
        assert_eq!(desk.antenna(ago(60)).unwrap(), None);
        // The page asks each minute.
        let stays_on = |from: i64, to: i64| {
            for minute in (to..from).rev() {
                desk.antenna(ago(minute)).unwrap();
            }
        };
        desk.use_antenna("Beam", ago(20)).unwrap();
        stays_on(20, 10);
        desk.use_antenna("Wire", ago(10)).unwrap();
        stays_on(10, 1);
        let reports = [
            heard("N0CALL", 30, 9),
            heard("N0CALL", 15, -5),
            heard("N0CALL", 5, -12),
            heard("K1ABD", 5, 20),
        ];
        desk.keep_signals(&reports, now).unwrap();
        desk.keep_signals(&reports, now).unwrap();
        let view = desk.compare_antennas("Beam", "Wire", now).unwrap();
        assert_eq!(view.current.as_deref(), Some("Wire"));
        assert_eq!(view.known, [("Wire".to_string(), 1), ("Beam".into(), 1)]);
        assert_eq!((view.rows.len(), view.rows[0].median), (1, 7.0));
        drop(desk);
        // Nobody says after a restart, and what was kept is still there.
        let desk = Desk::open(&path).unwrap();
        let view = desk.compare_antennas("Beam", "Wire", now).unwrap();
        assert_eq!((view.current, view.rows.len()), (None, 1));
        desk.forget_antennas().unwrap();
        assert!(desk
            .compare_antennas("Beam", "Wire", now)
            .unwrap()
            .known
            .is_empty());
        drop(desk);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_countries_that_heard_a_call_are_counted_by_band() {
        let dir = scratch("heard-in");
        let desk = Desk::open(&dir.join("log.db")).unwrap();
        let now = now_ms();
        let heard = |reporter: &str, freq_hz, minutes: i64| Heard {
            source: "PSK Reporter".into(),
            reporter: reporter.into(),
            call: Callsign::parse("N0CALL").unwrap(),
            freq_hz,
            mode: None,
            comment: String::new(),
            first_ms: now - minutes * 60_000,
            last_ms: now - minutes * 60_000,
        };
        let reports = vec![
            heard("K1ABC", 14_075_000, 5),
            heard("K1ABD", 14_075_000, 9),
            heard("K1ABC", 7_075_000, 9),
            heard("K1ABD", 21_075_000, 90),
            heard("VE3/K1ABC", 14_075_000, 5),
            heard("QQ0QQ", 14_075_000, 5),
        ];
        desk.keep_heard(reports, Vec::new()).unwrap();
        let since = now - 3_600_000;
        assert!(desk.heard_in("N0CALL", since).unwrap().is_empty());
        let file = dir.join("cty.csv");
        std::fs::write(
            &file,
            "K,United States,291,NA,5,8,37.60,91.87,5.0,K N W;\n\
             VE,Canada,1,NA,5,9,44.35,78.75,5.0,VE;\n",
        )
        .unwrap();
        desk.load_country_file(Some(&file)).unwrap();
        assert_eq!(
            desk.heard_in("N0CALL", since).unwrap(),
            [
                (1, "20M".to_string(), 1),
                (291, "20M".into(), 2),
                (291, "40M".into(), 1)
            ]
        );
        drop(desk);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn logging_again_after_a_delete_saves_a_new_contact() {
        let dir = scratch("relog");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let Logged::Saved { row } = desk.log(&line("N0CALL"), false, at("194400")).unwrap() else {
            panic!("expected a save");
        };
        desk.delete_contact(row.id).unwrap();
        let Logged::Saved { row: again } = desk.log(&line("N0CALL"), false, at("194400")).unwrap()
        else {
            panic!("expected a new save");
        };
        assert_ne!(again.id, row.id);
        assert_eq!(desk.deleted_contacts(10).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn waiting_contacts_can_be_listed_written_and_marked_as_sent() {
        let dir = scratch("unsent");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let target = SyncTarget::Eqsl;
        desk.set_sync_target(target, true).unwrap();
        desk.save_profile(&serde_json::from_str(r#"{"call":"N0CALL"}"#).unwrap())
            .unwrap();
        for (call, time) in [
            ("K1ABC", "194400"),
            ("K1ABD", "194500"),
            ("K1AMXT", "194600"),
        ] {
            desk.log(&line(call), true, at(time)).unwrap();
        }
        // The first is refused, and one that is refused is still not there.
        let refuse = |_: &[Contact]| vec![Outcome::Refused("no".into())];
        assert!(desk.send_waiting(target, "N0CALL", 1, 1, refuse).is_err());
        let list = desk.unsent(target, 9).unwrap();
        let calls: Vec<_> = list.iter().map(|u| u.call.as_str()).collect();
        assert_eq!(calls, ["K1AMXT", "K1ABD", "K1ABC"]);
        assert_eq!(
            (list[0].time.as_str(), list[0].station.as_str()),
            ("1946", "N0CALL")
        );
        assert_eq!(
            (list[2].state, list[2].error.as_deref()),
            (SyncState::Failed, Some("no"))
        );
        let file = dir.join("waiting.adi");
        let out = desk.export_unsent(target, &file).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(fathomlogger_adif::parse(&text).unwrap().records.len(), 3);
        assert_eq!(desk.unsent(target, 9).unwrap().len(), 3, "still waiting");
        // One logged after the file was written is not marked with it.
        desk.log(&line("W1AMXY"), true, at("194700")).unwrap();
        let of = |all: Vec<TargetView>| {
            let one = all.into_iter().find(|t| t.target == target).unwrap();
            (one.waiting, one.sent, one.failed)
        };
        assert_eq!(of(desk.mark_sent(target, &out.ids).unwrap()), (1, 3, 0));
        // Another target's jobs are not touched by the wrong name.
        let qrz = desk.mark_sent(SyncTarget::Qrz, &out.ids).unwrap();
        assert_eq!(of(qrz), (1, 3, 0));
        drop(desk);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn only_a_contact_new_here_is_told_to_other_programs() {
        let dir = scratch("tell");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let wait = std::time::Duration::from_millis(300);
        socket.set_read_timeout(Some(wait)).unwrap();
        let here = socket.local_addr().unwrap();
        let list = format!(r#"[{{"name":"Other","address":"{here}","on":true}}]"#);
        desk.relay
            .set(serde_json::from_str(&list).unwrap())
            .unwrap();
        let heard = || {
            let mut buf = [0; 9_000];
            let n = socket.recv(&mut buf).ok()?;
            Some(String::from_utf8_lossy(&buf[..n]).into_owned())
        };
        let Logged::Saved { row } = desk.log(&line("K1ABC"), false, at("194400")).unwrap() else {
            panic!("expected a save");
        };
        assert!(heard().unwrap().contains("K1ABC"));
        // A dupe that was not confirmed, a correction and a deletion.
        desk.log(&line("K1ABC"), false, at("194400")).unwrap();
        let mut edit = desk.contact(row.id).unwrap().edit;
        edit.name = "Avery".into();
        desk.edit_contact(row.id, &edit).unwrap();
        desk.delete_contact(row.id).unwrap();
        assert_eq!(heard(), None);
        // From the station: an app's contact goes out once, WSJT-X's not.
        let event = |call: &str, id: &str| SuiteEvent::QsoLogged {
            qso: QsoNotice {
                call: call.into(),
                freq_hz: 14_074_000,
                mode: "FT8".into(),
                grid: String::new(),
                time_on: "20261217 194500".into(),
                rst_sent: "-10".into(),
                rst_rcvd: "-12".into(),
                adif: String::new(),
                event_id: id.into(),
                utc_ms: None,
            },
        };
        desk.ingest(&event("K1ABD", "fathomcw-7"));
        assert!(heard().unwrap().contains("K1ABD"));
        desk.ingest(&event("K1ABD", "fathomcw-7"));
        desk.ingest(&event("K1AMXT", "wsjtx-qso-7"));
        desk.ingest(&event("W1AMXY", "n1mm-7"));
        assert_eq!(heard(), None);
        drop(desk);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn earlier_contacts_are_filled_from_kept_answers_as_revisions() {
        let dir = scratch("fill-old");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("log.sqlite");
        let answer = r#"{"call":"K1ABC","source":"callook","at_ms":5,"station":{"name":"Avery","qth":"Springfield","state":"MA","county":"Hampden","grid":"FN32aa","about":true}}"#;
        std::fs::write(path.with_extension("lookups.jsonl"), format!("{answer}\n")).unwrap();
        let desk = Desk::open(&path).unwrap();
        desk.lookups
            .choose(serde_json::from_str(r#"{"on":["callook"]}"#).unwrap())
            .unwrap();
        let park = EntryLine {
            their_ref: "US-9998".into(),
            ..line("K1ABC")
        };
        let mut ids = Vec::new();
        for (line, time) in [
            (line("K1ABC"), "194400"),
            (park, "195400"),
            (line("K1ABD"), "195600"),
        ] {
            let Logged::Saved { row } = desk.log(&line, true, at(time)).unwrap() else {
                panic!("expected a save");
            };
            assert_eq!(desk.contact(row.id).unwrap().edit.name, "", "switched off");
            ids.push(row.id);
        }
        let fill = |place, grid| desk.fill_contacts(&ids, place, grid).unwrap();
        let saved = |changed| Corrected::Saved {
            changed,
            unchanged: 3 - changed,
        };
        assert_eq!(fill(false, true), saved(2));
        let one = |id| desk.contact(id).unwrap();
        assert_eq!(
            (
                one(ids[0]).edit.name.as_str(),
                one(ids[0]).edit.grid.as_str()
            ),
            ("Avery", ""),
            "the grid is part of the place"
        );
        assert_eq!(fill(true, true), saved(1));
        assert_eq!(fill(true, true), saved(0));
        let home = one(ids[0]);
        assert_eq!(
            (
                home.edit.state.as_str(),
                home.edit.grid.as_str(),
                home.history.len()
            ),
            ("MA", "FN32", 2)
        );
        assert_eq!(one(ids[1]).edit.state, "", "in a park");
        assert_eq!(one(ids[2]).history.len(), 0, "nothing known");
        drop(desk);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_bulk_correction_is_all_or_none_and_duplicates_are_found() {
        let dir = scratch("bulk");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let mut ids = Vec::new();
        for (call, time) in [
            ("N0CALL", "194400"),
            ("K1ABC", "194600"),
            ("N0CALL", "194700"),
        ] {
            let Logged::Saved { row } = desk.log(&line(call), true, at(time)).unwrap() else {
                panic!("expected a save");
            };
            ids.push(row.id);
        }
        // The first and third are the same call, band and mode three minutes apart.
        let groups = desk.duplicates(10).unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(
            groups[0].iter().map(|r| r.id).collect::<Vec<_>>(),
            [ids[0], ids[2]]
        );

        let park = BulkFix::MyRef {
            reference: "US-9998".into(),
        };
        assert_eq!(
            desk.correct(&ids, &park).unwrap(),
            Corrected::Saved {
                changed: 3,
                unchanged: 0
            }
        );
        assert_eq!(
            desk.correct(&ids, &park).unwrap(),
            Corrected::Saved {
                changed: 0,
                unchanged: 3
            }
        );
        assert!(desk
            .search("", 10)
            .unwrap()
            .iter()
            .all(|r| r.my_ref == "US-9998"));

        let Corrected::Refused { problem, .. } = desk
            .correct(&ids, &BulkFix::Band { band: "11M".into() })
            .unwrap()
        else {
            panic!("expected a refusal");
        };
        assert_eq!(problem.field, "band");

        // Moving the clock an hour changes every contact once.
        let later = BulkFix::ShiftTime { minutes: 60 };
        assert!(matches!(
            desk.correct(&ids, &later).unwrap(),
            Corrected::Saved { changed: 3, .. }
        ));
        assert!(desk
            .search("", 10)
            .unwrap()
            .iter()
            .all(|r| r.time.starts_with("20")));
        assert_eq!(desk.contact(ids[1]).unwrap().history.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn call_aids_come_from_the_log_and_the_operators_files() {
        let dir = scratch("aids");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let mut known = line("K1ABC");
        known.exchange_rcvd = "1D EMA".into();
        assert!(matches!(
            desk.log(&known, false, at("194400")).unwrap(),
            Logged::Saved { .. }
        ));
        let aids = desk.call_aids("1AB").unwrap();
        assert_eq!(aids.matches, ["K1ABC"]);
        assert_eq!(
            desk.call_aids("K1ABC")
                .unwrap()
                .history
                .unwrap()
                .exchange
                .as_deref(),
            Some("1D EMA")
        );

        std::fs::write(dir.join("MASTER.SCP"), "# fictional\nK1ABD\nW1AMXY\n").unwrap();
        std::fs::write(
            dir.join("history.txt"),
            "!!Order!!,Call,Name,State\nW1AMXY,Sam,CT\n",
        )
        .unwrap();
        let files = desk
            .load_call_files(
                Some(&dir.join("MASTER.SCP")),
                Some(&dir.join("history.txt")),
            )
            .unwrap();
        assert_eq!(
            (files.check_partial, files.call_history),
            (Some(2), Some(1))
        );
        assert_eq!(desk.call_aids("1AB").unwrap().matches, ["K1ABC", "K1ABD"]);
        assert_eq!(
            desk.call_aids("K1ABX").unwrap().neighbours,
            ["K1ABC", "K1ABD"]
        );
        assert_eq!(
            desk.call_aids("w1amxy")
                .unwrap()
                .history
                .unwrap()
                .state
                .as_deref(),
            Some("CT")
        );

        // A new contact is in the aids at once.
        assert!(matches!(
            desk.log(&line("K1AMXT"), false, at("194600")).unwrap(),
            Logged::Saved { .. }
        ));
        assert_eq!(desk.call_aids("AMX").unwrap().matches, ["K1AMXT", "W1AMXY"]);
        assert!(desk
            .load_call_files(Some(&dir.join("missing")), None)
            .is_err());
        assert_eq!(
            desk.call_aids("W1AMXY").unwrap().matches,
            ["W1AMXY"],
            "the old file stays"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_country_file_places_calls_without_changing_the_log() {
        let dir = scratch("countries");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let file = dir.join("cty.csv");
        std::fs::write(
            &file,
            "K,United States,291,NA,5,8,37.6,91.87,5.0,K N W;\n\
             VE,Canada,1,NA,4,9,44.35,78.75,5.0,VE;\n\
             *IT9,Sicily,248,EU,15,28,37.5,-14.0,-1.0,IT9;\n",
        )
        .unwrap();
        let session = ContestSetup {
            id: "TEST".into(),
            points: 1,
            multiplier: Multiplier::Dxcc,
            since: None,
            off_minutes: None,
            definition: None,
            category: None,
            transmitters: None,
            overlay: None,
            station: None,
            transmitter: None,
            until: None,
            claims: Claims::default(),
            sent_exchange: String::new(),
        };
        for (call, time) in [
            ("K1ABC", "1200"),
            ("K1ABC/MM", "1201"),
            ("IT9/N0CALL", "1202"),
        ] {
            let logged = desk.log_in(&line(call), false, at(time), Some(&session));
            assert!(matches!(logged.unwrap(), Logged::Saved { .. }));
        }
        let before = desk.logbook.contacts().unwrap();
        let count = |name: &str| {
            let rows = desk.awards(&[]).unwrap().rows;
            rows.iter().find(|r| r.name == name).unwrap().worked
        };
        let score = || desk.contest(&session, at("1300")).unwrap().multipliers;
        assert_eq!((count("DXCC entities"), score()), (0, 0));
        assert_eq!(desk.call_aids("K1ABC").unwrap().country, None);
        let list = desk.award_slots("dxcc", None, &[]).unwrap();
        assert_eq!((list.complete, list.slots.len()), (false, 0));
        assert_eq!(desk.award_slots("was", None, &[]).unwrap().slots.len(), 50);
        assert_eq!(desk.award_slots("waz", None, &[]).unwrap().slots.len(), 40);
        assert!(desk.award_slots("moon", None, &[]).is_err());
        let grids = desk.award_slots("grids", None, &[]).unwrap();
        assert_eq!((grids.complete, grids.slots.len()), (false, 0));
        let phone = desk.award_slots("prefixes", Some(ModeFamily::Phone), &[]);
        assert!(phone.unwrap().slots.is_empty(), "the contacts are CW");
        let cw = desk.award_slots("prefixes", Some(ModeFamily::Cw), &[]);
        assert_eq!(cw.unwrap().slots.len(), 2);

        let loaded = desk.load_country_file(Some(&file)).unwrap().unwrap();
        assert_eq!((loaded.prefixes, loaded.numbers), (5, true));
        assert_eq!((count("DXCC entities"), count("CQ zones (WAZ)")), (2, 2));
        assert_eq!(desk.awards(&[]).unwrap().from_calls, 2);
        // A search finds them by it too, along with its other words.
        let find = |query: &str| {
            let rows = desk.search(query, 10).unwrap().into_iter();
            rows.map(|r| r.call).collect::<Vec<_>>()
        };
        assert_eq!(find("dxcc:291 mode:cw"), ["K1ABC"]);
        assert!(find("dxcc:291 mode:phone").is_empty());
        assert!(find("dxcc:291 dxcc:291").is_empty() && find("dxcc:").is_empty());
        let log = &desk.hunted().unwrap().log;
        assert!(log.itu_zones.contains(&28) && log.continents.contains("EU"));
        // The file names what was worked, and what is still needed.
        let list = desk.award_slots("dxcc", None, &[]).unwrap();
        assert!(list.complete);
        assert_eq!(list.bands, ["20M"]);
        let us = list.slots.iter().find(|s| s.key == "291").unwrap();
        assert!(us.name.ends_with(" United States"), "{}", us.name);
        assert_eq!((us.worked, &us.cells[..]), (true, &[Some(false)][..]));
        assert_eq!(list.slots.iter().filter(|s| s.worked).count(), 2);
        let needed: Vec<_> = list.slots.iter().filter(|s| !s.worked).collect();
        assert!(!needed.is_empty() && needed.iter().all(|s| s.cells == [None]));
        // The other lists take what the record lacks from the file too.
        let worked = |award: &str| {
            let slots = desk.award_slots(award, None, &[]).unwrap().slots;
            let names = slots.into_iter().filter(|s| s.worked).map(|s| s.name);
            names.collect::<Vec<_>>()
        };
        assert_eq!(worked("continents"), ["EU Europe", "NA North America"]);
        assert_eq!(worked("ituz"), ["Zone 8", "Zone 28"]);
        assert_eq!(worked("prefixes"), ["IT9", "K1"]);
        assert!(worked("provinces").is_empty() && worked("counties").is_empty());
        assert!(!desk.award_slots("counties", None, &[]).unwrap().complete);
        let card = desk.scorecard(&[]).unwrap();
        assert_eq!((card.total.contacts, card.total.stations), (3, 3));
        assert_eq!(card.bands[0].name, "20M");
        assert_eq!(score(), 2);
        let mult = |call: &str| {
            let check = desk.check_in(&line(call), at("1300"), Some(&session));
            check.unwrap().contest.unwrap().new_multiplier
        };
        assert!(mult("VE3/N0CALL") && !mult("W1AMXY"));

        let hint = desk.call_aids("ve/k1abc").unwrap().country.unwrap();
        assert_eq!((hint.entity.as_str(), hint.cq_zone), ("Canada", 4));
        assert!(hint.new_entity && hint.new_zone);
        let hint = desk.call_aids("W1AMXY").unwrap().country.unwrap();
        assert!(!hint.new_entity && !hint.new_zone);
        let sea = desk.call_aids("K1ABC/MM").unwrap();
        assert_eq!(sea.country, None);
        assert_eq!(sea.mobile, Some("Maritime mobile, in no DXCC entity"));

        // Sicily is a country of its own for the Marathon only.
        let years = desk
            .marathon(UtcDate::parse_adif("20271231").unwrap())
            .unwrap();
        assert_eq!(
            years.iter().map(|y| y.year).collect::<Vec<_>>(),
            [2027, 2026, 2025, 2024, 2023]
        );
        let mixed = &years[1].scores[0];
        assert_eq!((mixed.countries, mixed.zones, mixed.score), (2, 2, 4));
        assert_eq!(years[0].scores[0].score, 0);

        // Nothing was written, and forgetting the file takes it all back.
        assert_eq!(desk.logbook.contacts().unwrap(), before);
        assert!(desk.load_country_file(Some(&dir.join("missing"))).is_err());
        assert_eq!(count("DXCC entities"), 2, "the old file stays");
        assert_eq!(desk.load_country_file(None).unwrap(), None);
        assert_eq!((count("DXCC entities"), score()), (0, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cabrillo_log_imports_once() {
        let dir = scratch("cabrillo-in");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let file = dir.join("sprint.log");
        std::fs::write(
            &file,
            "START-OF-LOG: 3.0\nCONTEST: TEST-SPRINT\nCALLSIGN: N0CALL\n\
             QSO: 14025 CW 2026-12-17 1944 N0CALL 599 1 K1ABC 579 MA\n\
             QSO: 14030 DG 2026-12-17 1950 N0CALL FN31 W1AMXY FN42\n\
             X-QSO: 14030 CW 2026-12-17 1955 N0CALL 599 3 K1AMXT 599 NH\nEND-OF-LOG:\n",
        )
        .unwrap();
        let refused = desk.import_cabrillo(&file, None).unwrap_err();
        assert!(refused.contains("nothing was imported"), "{refused}");
        assert!(desk.search("", 10).unwrap().is_empty());

        let said = desk.import_cabrillo(&file, Some("FT8")).unwrap();
        assert_eq!(
            said,
            "Imported 2 contacts: 2 new, 0 already in the log for TEST-SPRINT. Left out 1 X-QSO lines"
        );
        let again = desk.import_cabrillo(&file, Some("FT8")).unwrap();
        assert!(again.contains("0 new, 2 already in the log"), "{again}");
        let rows = desk.search("", 10).unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows
            .iter()
            .any(|r| r.mode == "FT8" && r.exchange_rcvd == "FN42"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn three_contacts_make_one_card_marked_sent_and_a_received_card_counts() {
        let dir = scratch("qsl");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let mut ids = Vec::new();
        for time in ["194400", "194600", "194800"] {
            let mut l = line("K1ABC");
            l.freq_hz = Some(if time == "194600" {
                7_030_000
            } else {
                14_025_000
            });
            let Logged::Saved { row } = desk.log(&l, true, at(time)).unwrap() else {
                panic!("expected a save");
            };
            ids.push(row.id);
        }
        let day = UtcDate::parse_adif("20261220").unwrap();
        let bureau = QslAction::Queue {
            route: QslRoute::Bureau,
        };
        assert_eq!(desk.mark_qsl(&ids, &bureau, day).unwrap(), 3);
        assert_eq!(
            desk.mark_qsl(&ids, &bureau, day).unwrap(),
            0,
            "already queued"
        );
        let cards = desk.qsl_queue(None, 6).unwrap();
        assert_eq!(cards.len(), 1);
        assert_eq!((cards[0].call.as_str(), cards[0].rows.len()), ("K1ABC", 3));

        assert_eq!(desk.mark_qsl(&ids, &QslAction::Sent, day).unwrap(), 3);
        assert!(desk.qsl_queue(None, 6).unwrap().is_empty());
        let file = dir.join("out.adi");
        desk.export(&file).unwrap();
        let back = fathomlogger_adif::parse(&std::fs::read_to_string(&file).unwrap())
            .unwrap()
            .qsos()
            .unwrap();
        assert!(back.iter().all(|q| q.adif_value("QSL_SENT") == Some("Y")
            && q.adif_value("QSLSDATE") == Some("20261220")));

        // A card arrives for the 40 m contact only, which carries a grid.
        let mut edit = desk.contact(ids[1]).unwrap().edit;
        edit.grid = "FN42".into();
        assert!(matches!(
            desk.edit_contact(ids[1], &edit).unwrap(),
            Edited::Saved { .. }
        ));
        let found = desk
            .contacts_with("k1abc", Some("2026-12-17"), Some("2026-12-17"))
            .unwrap();
        assert_eq!(found.len(), 3);
        let forty: Vec<i64> = found
            .iter()
            .filter(|r| r.band == "40M")
            .map(|r| r.id)
            .collect();
        let direct = QslAction::Received {
            route: QslRoute::Direct,
        };
        assert_eq!(desk.mark_qsl(&forty, &direct, day).unwrap(), 1);
        let mapped = desk.search("band:40m", 10).unwrap();
        assert_eq!(mapped[0].grid.as_deref(), Some("FN42"));
        assert_eq!(mapped[0].confirmations, [QslSource::Card]);
        // The award dashboard counts it under the paper card source.
        let grids = |sources: &[QslSource]| {
            let board = desk.awards(sources).unwrap();
            let row = board
                .rows
                .into_iter()
                .find(|r| r.name.starts_with("Grids"))
                .unwrap();
            (row.worked, row.confirmed)
        };
        assert_eq!(grids(&[QslSource::Card]), (1, Some(1)));
        assert_eq!(grids(&[QslSource::Lotw]), (1, Some(0)));
        assert!(desk
            .contacts_with("K1ABC", Some("2026-12-18"), None)
            .unwrap()
            .is_empty());
        assert!(desk.contacts_with("K1ABC", Some("Dec 17"), None).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_imported_credit_report_shows_granted_credit() {
        let dir = scratch("credit");
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let record = |extra: &str| {
            format!(
                "<ADIF_VER:5>3.1.4<EOH><CALL:5>K1ABC<QSO_DATE:8>20261217<TIME_ON:6>194400\
                 <BAND:3>20M<MODE:2>CW<DXCC:3>291<STATE:2>MA<LOTW_QSL_RCVD:1>Y{extra}<EOR>\n"
            )
        };
        let log = dir.join("log.adi");
        std::fs::write(&log, record("")).unwrap();
        desk.import(&log).unwrap();
        let row = |name: &str| {
            desk.awards(&[QslSource::Lotw])
                .unwrap()
                .rows
                .into_iter()
                .find(|r| r.name == name)
                .unwrap()
        };
        assert_eq!(
            (row("DXCC entities").confirmed, row("DXCC entities").granted),
            (Some(1), Some(0))
        );

        // The sponsor's report is the same contact with CREDIT_GRANTED.
        let report = dir.join("credit.adi");
        std::fs::write(&report, record("<CREDIT_GRANTED:15>DXCC:lotw,WAS:c")).unwrap();
        let said = desk.import(&report).unwrap();
        assert!(said.contains("1 filled in"), "{said}");
        assert_eq!(row("DXCC entities").granted, Some(1));
        assert_eq!(row("US states (WAS)").granted, Some(1));
        assert_eq!(row("Grids (all bands)").granted, None);
        assert_eq!(row("Parks hunted (POTA)").granted, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_conflict_from_another_computer_is_shown_and_settled_in_the_window() {
        use fathomlogger_core::LogbookStore;
        let dir = scratch("conflict");
        std::fs::create_dir_all(&dir).unwrap();
        let (here, there) = (dir.join("here.sqlite"), dir.join("there.sqlite"));
        let key_file = dir.join("park.key");
        let key = [7u8; 32];
        std::fs::write(&key_file, key).unwrap();

        // Both computers have the contact; each then changes it.
        let mut other = SqliteLogbook::open(&there).unwrap();
        {
            let mut log = SqliteLogbook::open(&here).unwrap();
            let mut qso = Qso::new(
                Callsign::parse("K1ABC").unwrap(),
                at("194400").0,
                at("194400").1,
            );
            qso.band = Some(fathomlogger_core::Band::M20);
            qso.mode = Some(fathomlogger_core::Mode::Cw);
            log.save_field(&key, [9; 16], qso).unwrap();
            other
                .import_field(&key, &log.export_field(&key).unwrap())
                .unwrap();
            for (log, name) in [(&mut log, "Ann"), (&mut other, "Bob")] {
                let mut qso = log.contacts().unwrap().remove(0);
                qso.name = Some(name.into());
                log.change_qsos(&[QsoChange::Update(qso.id.unwrap(), Box::new(qso))])
                    .unwrap();
            }
            log.import_field(&key, &other.export_field(&key).unwrap())
                .unwrap();
        }

        let desk = Desk::open(&here).unwrap();
        desk.set_sync_target(SyncTarget::Lotw, true).unwrap();
        desk.queue_earlier(SyncTarget::Lotw).unwrap();
        let view = desk.shared_contacts(&key_file).unwrap();
        assert_eq!((view.shared, view.conflicts.len()), (1, 1));
        let conflict = &view.conflicts[0];
        assert_eq!(conflict.contact, "09".repeat(16));
        assert_eq!(conflict.sides.iter().filter(|s| s.shown).count(), 1);
        let [name] = &conflict.differences[..] else {
            panic!("only the name differs: {:?}", conflict.differences)
        };
        assert_eq!(name.name, "NAME");
        let bob = name
            .values
            .iter()
            .position(|v| v.as_deref() == Some("Bob"))
            .unwrap();
        let theirs = &conflict.sides[bob];
        assert!(!theirs.shown && theirs.row.call == "K1ABC");

        // Neither a slip nor another activation's key settles anything.
        for (contact, version) in [
            (conflict.contact.as_str(), "00".repeat(32)),
            ("é", theirs.version.clone()),
        ] {
            assert!(desk.resolve_conflict(&key_file, contact, &version).is_err());
        }
        let wrong = dir.join("other.key");
        std::fs::write(&wrong, [8u8; 32]).unwrap();
        assert_eq!(desk.shared_contacts(&wrong).unwrap().shared, 0);
        std::fs::write(&wrong, [8u8; 33]).unwrap();
        assert!(desk.shared_contacts(&wrong).is_err());

        let left = desk
            .resolve_conflict(&key_file, &conflict.contact, &theirs.version)
            .unwrap();
        assert_eq!((left.shared, left.conflicts.len()), (1, 0));
        let row = &desk.search("K1ABC", 5).unwrap()[0];
        let opened = desk.contact(row.id).unwrap();
        assert_eq!(opened.edit.name, "Bob");
        // The upload that waits is the version kept.
        let jobs = desk.logbook.sync_jobs().unwrap();
        assert_eq!(jobs.len(), 1);
        assert!(format!("{:?}", jobs[0]).contains("Bob"), "{:?}", jobs[0]);

        // The other computer takes the choice and has nothing to settle.
        drop(desk);
        let mut log = SqliteLogbook::open(&here).unwrap();
        other
            .import_field(&key, &log.export_field(&key).unwrap())
            .unwrap();
        assert!(other.field_conflicts(&key).unwrap().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn three_computers_share_a_folder_and_survive_a_lost_drive_and_a_bad_file() {
        let dir = scratch("share");
        let folder = dir.join("exchange");
        std::fs::create_dir_all(&folder).unwrap();
        let key_file = dir.join("park.key");
        share::new_key(&key_file).unwrap();
        assert!(share::new_key(&key_file).is_err());
        let desk = |name: &str| Desk::open(&dir.join(name)).unwrap();
        let desks = [desk("a.sqlite"), desk("b.sqlite"), desk("c.sqlite")];
        let setup = |n: usize| ShareSetup {
            key_file: key_file.clone(),
            folder: folder.clone(),
            label: format!("Tent {n}"),
            device: format!("{n:016x}"),
            since: "2026-12-17T12:00".into(),
        };
        let log = |n: usize, call: &str, time: &str| {
            let done = desks[n].log(&line(call), false, at(time)).unwrap();
            assert!(matches!(done, Logged::Saved { .. }));
        };
        log(0, "K1ABC", "1100");
        log(0, "K1ABD", "1200");
        log(1, "W1AMXY", "1201");
        log(2, "W1AMXT", "1202");
        let share = |n: usize| desks[n].share(&setup(n)).unwrap();
        assert_eq!((share(0).only_here, share(1).added), (1, 1));
        assert_eq!(share(2).shared, 3);
        let first = share(0);
        assert_eq!((first.shared, first.added, first.only_here), (3, 2, 0));
        let names: Vec<_> = first.computers.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Tent 1", "Tent 2"]);
        assert_eq!(first.computers.iter().map(|c| c.behind).max(), Some(1));
        share(1);
        // Everyone has everything, one file each, and nothing is written again.
        let files = || {
            let entries = std::fs::read_dir(&folder).unwrap().flatten();
            let mut all: Vec<_> = entries
                .map(|e| (e.file_name(), e.metadata().unwrap().modified().unwrap()))
                .collect();
            all.sort();
            all
        };
        (0..3).for_each(|n| drop(share(n)));
        let quiet = files();
        for n in 0..3 {
            let view = share(n);
            assert!(view.computers.iter().all(|c| c.behind == 0));
            assert_eq!((view.shared, view.only_here), (3, 0));
        }
        assert_eq!((files(), quiet.len()), (quiet, 3));
        // The contact from before the activation stayed private.
        assert_eq!(desks[0].search("", 50).unwrap().len(), 4);
        assert_eq!(desks[1].search("", 50).unwrap().len(), 3);

        // The drive goes away. Logging goes on, and the next exchange counts it.
        std::fs::rename(&folder, dir.join("away")).unwrap();
        log(0, "N0CALL", "1300");
        assert!(desks[0].share(&setup(0)).is_err());
        std::fs::rename(dir.join("away"), &folder).unwrap();
        // A damaged file is named, and the rest of the exchange goes on.
        let stray = folder.join("Tent 9.00000000000000ff.fqs");
        std::fs::write(&stray, [7; 99]).unwrap();
        let view = share(0);
        assert_eq!((view.joined, view.only_here), (1, 1));
        assert_eq!(view.problems.len(), 1);
        assert!(view.problems[0].contains("Tent 9"));
        assert_eq!(share(1).added, 1);

        // A new name takes the place of the old one.
        let mut renamed = setup(1);
        renamed.label = "Radio 2".into();
        desks[1].share(&renamed).unwrap();
        assert!(!files()
            .iter()
            .any(|(name, _)| name == "Tent 1.0000000000000001.fqs"));
        assert!(share(0).computers.iter().any(|c| c.name == "Radio 2"));
        for bad in ["", "a/b", "..", "x.y"] {
            renamed.label = bad.into();
            assert!(desks[1].share(&renamed).is_err(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
