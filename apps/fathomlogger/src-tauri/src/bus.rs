//! The window's link to the station bus, on loopback only.
//!
//! The link reads: who else is on the bus, the radio's dial, spots, and
//! contacts other apps hand to the logbook. It sends the hello, a diagnostics
//! request every few seconds to learn who is connected (the station does not
//! relay other clients' hellos), a QSY when the operator presses Ctrl+Enter
//! on a spot and a radio is there to tune, and a message request or stop when
//! the operator presses a function key or Esc. It never asks for the transmit
//! lease or keys the radio: the app that sends for the station owner does.
//!
//! [`Bus`] is the state, kept free of sockets so it can be tested alone.
//! [`run`] is the thread that feeds it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::cluster::{Kind, LinkRow};
use crate::diary::Diary;
use fathomlogger_core::{
    mhz_string, utc_from_ms, wpx_prefix, Activation, Band, Callsign, Countries, Grid, Happened,
    Heard, Mode, UtcDate,
};
use fathomlogger_ipc::{
    draft_evidence, spot_evidence, station_as, ActivityNotice, ApiVersion, BandMarkers,
    ChosenRadio, ContestState, DecodeNotice, DecoderSetup, HealthItem, LogAdded, MapNotice,
    MessageChange, MessageKind, MessagePhase, MessageRequest, MessageStop, PointRequest,
    RadioReport, RadioState, Selection, Session, SignalsHeard, StationLink, SuiteEvent, SuitePeer,
    VoxArm, VoxState,
};
use fathomlogger_spots::{standings, Aggregator, Home, Hunted, Spot, SpotSource};
use serde::Serialize;

use crate::desk::{self, Desk};
use crate::holder::Holder;

/// The entity and zone a spot's call implies, or none without a file.
fn place(spot: &mut Spot, countries: Option<&Countries>) {
    let place = countries.and_then(|countries| countries.place(&spot.call));
    spot.dxcc = place.as_ref().and_then(|place| place.number);
    spot.entity = place.as_ref().map(|place| place.entity.clone());
    spot.continent = place.as_ref().map(|place| place.continent.clone());
    spot.cqz = place.as_ref().and_then(|p| u8::try_from(p.cq).ok());
    spot.ituz = place.as_ref().and_then(|p| u8::try_from(p.itu).ok());
    spot.cq_country = place.filter(|p| p.cq_only).map(|p| p.prefix);
}

/// Where the station is at home, unless it is at a park or summit now.
fn home_of(spot: &Spot, homes: &Homes) -> Option<Home> {
    if !spot.activations.is_empty() {
        return None;
    }
    homes(spot.call.as_str())
}

/// The continent and CQ zone of a spotter's call. Skimmers sign `K1ABC-#`, and nodes add numbers.
fn spotter_place(spotter: &str, countries: Option<&Countries>) -> Option<(String, Option<u8>)> {
    let call = spotter.split('-').next()?;
    let place = countries?.place(&Callsign::parse(call).ok()?)?;
    Some((place.continent, u8::try_from(place.cq).ok()))
}

/// The voice sender tells its state every 5 seconds. Silent for this long, it
/// is gone.
const VOICE_SILENT_MS: i64 = 15_000;
/// How long to wait before trying an absent or dropped station again.
const RETRY: Duration = Duration::from_secs(2);
/// How often to ask the station who is connected.
const DIAGNOSTICS_EVERY: Duration = Duration::from_secs(5);
const TICK: Duration = Duration::from_millis(250);
/// How often the other apps hear which contest this is. Some start late.
const CONTEST_EVERY: Duration = Duration::from_secs(5);
/// The waterfalls of the other apps get a changed list no more often than this.
const MARKERS_LEAST: Duration = Duration::from_secs(1);

/// The same while a talk key is armed. Pressing and letting go must not wait.
const HELD_TICK: Duration = Duration::from_millis(20);
/// A spot leaves the list this long after it was last heard. The page can
/// show fewer minutes, never more.
pub const SPOT_WINDOW_MS: i64 = 60 * 60_000;
/// Two spots of one call this close together are one row.
const SPOT_TOLERANCE_HZ: u64 = 1_000;
/// Spotters this recent may be calling too.
const PEOPLE_MS: i64 = 10 * 60_000;
/// Rows shown, newest first.
const MAX_SPOTS: usize = 400;
/// Of them, stations that only a skimmer feed reports.
const MAX_SKIMMED: usize = 200;
/// Contacts other apps asked to open that wait here, and request ids kept so
/// a retry opens nothing twice.
const MAX_DRAFTS: usize = 10;
const SEEN_DRAFTS: usize = 64;
/// A satellite not reported again for this long is no longer up.
const OVERHEAD_MS: i64 = 60_000;
const MAX_OVERHEAD: usize = 20;
/// Decoded messages kept for a page that opens later.
const MAX_RECENT: usize = 1_000;
/// Decodes come in bursts. The page gets them together, and never waits
/// longer than this.
const BURST_QUIET: Duration = Duration::from_millis(40);
const BURST_MOST: Duration = Duration::from_millis(400);
/// A message request older than this when the link could send it is
/// dropped: a message must never go out late or after a reconnect.
pub const MESSAGE_FRESH: Duration = Duration::from_secs(2);
/// The client id in our hello, which the diagnostics request repeats.
const CLIENT: &str = "fathomlogger";

/// What the top bar and the spot pane show.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BusView {
    /// The station answered our hello.
    pub connected: bool,
    /// Other apps on the bus, such as `fathomcw`. The logger and the station
    /// itself are left out.
    pub peers: Vec<String>,
    /// The app that owns a radio, or none when no radio is open.
    pub owner: Option<String>,
    pub rig: Option<RigView>,
    /// The other radios on this computer whose stations run.
    pub radios: Vec<OtherRadio>,
    /// The radio as a contest logger tells it, used while there is no other.
    pub contest_rig: Option<Box<RigView>>,
    /// The radio as [`holder`](Self::holder) tells it, used after that.
    pub held_rig: Option<Box<RigView>>,
    /// Another program that holds the radio, when the operator follows one.
    pub holder: Option<Holder>,
    /// The station can fill in a decoder program (API 1.12).
    pub fills: bool,
    /// The decoder programs that send to the station, by the name each gave.
    pub decoders: Vec<Decoder>,
    /// Bus spots are a source like any other: off until the operator turns them on.
    pub spots_on: bool,
    /// Heard stations are kept in the logbook file. Off until the operator
    /// turns it on.
    pub history_on: bool,
    /// Why the last heard station could not be kept.
    pub history_problem: Option<String>,
    /// Stations at parks come from the park site. Off until the operator turns it on.
    pub parks_on: bool,
    /// Stations in WWFF areas come from the WWFF site. Off until the operator turns it on.
    pub flora_on: bool,
    /// The cluster that the operator's own spots go to.
    pub cluster: Option<String>,
    pub cluster_session: u32,
    /// Every cluster and skimmer feed that is connected.
    pub clusters: Vec<LinkRow>,
    pub spots: Vec<SpotRow>,
    /// The station relays message requests (API 1.7).
    pub messages: bool,
    /// What became of the message this logger asked for last (API 1.35).
    pub message: Option<MessageView>,
    /// The program that sends the operator's voice, while there is one.
    pub voice: Option<VoiceSender>,
    /// Contacts the operator picked in another app, oldest first. They wait
    /// for review here and are not in the log.
    pub drafts: Vec<DraftRow>,
    /// Satellites another app says are up now, by the name to log. Offered
    /// for a contact, and never filled in by themselves.
    pub overhead: Vec<String>,
    /// The station's clock against its reference, when it has one (API 1.8).
    pub clock: Option<Clock>,
    /// The grid square from the station's GPS receiver while it has a fix,
    /// when the operator turned that on at the station (API 1.18). Offered for
    /// the station profile and never put in by itself.
    pub gps_grid: Option<String>,
    /// The station picked last in another app of the suite (API 1.43).
    pub picked: Option<Picked>,
    /// Somebody stopped the station from an app or a phone (API 1.38).
    pub stopped: Option<Stopped>,
    /// Receivers that hear many stations at once, and at which of the listed
    /// ones there is a signal now (API 1.47).
    pub receivers: Vec<EarReport>,
}

/// The last stop of the station.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stopped {
    /// Who wished it, or the app that asked.
    pub by: String,
    /// Tells two stops apart.
    pub at_ms: i64,
}

/// What one receiver, such as FathomSDR, hears of the listed stations.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EarReport {
    /// Its client id on the station.
    pub client: String,
    pub name: String,
    pub signals: Vec<EarSignal>,
}

/// One frequency that a receiver listened to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EarSignal {
    pub freq_hz: u64,
    pub mode: String,
    /// Whole decibels over the noise. None when there was no signal.
    pub snr: Option<i32>,
}

/// More receivers than this are not listened to.
const MOST_EARS: usize = 8;

/// A station that the operator picked in another app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Picked {
    pub call: String,
    /// The app that says so.
    pub app: String,
    /// Tells two picks of one station apart.
    pub at_ms: i64,
}

/// How far the computer's clock is off.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Clock {
    /// `gps`, `manual`, or `system` when there is nothing to compare with.
    pub source: &'static str,
    /// Reference minus computer, to the nearest tenth of a second. Positive
    /// means the computer is behind.
    pub offset_ms: Option<i64>,
    pub stale: bool,
}

impl From<&fathomlogger_ipc::ClockReport> for Clock {
    fn from(report: &fathomlogger_ipc::ClockReport) -> Self {
        use fathomlogger_ipc::ClockSource;
        Self {
            source: match report.source {
                ClockSource::Gps => "gps",
                ClockSource::Manual => "manual",
                ClockSource::System => "system",
            },
            offset_ms: report
                .offset_ms
                .map(|ms| ms.saturating_add(50).div_euclid(100).saturating_mul(100)),
            stale: report.stale,
        }
    }
}

/// What the program that sends the operator's voice says (API 1.13).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSender {
    /// The message that goes out now, or empty.
    pub sending: String,
    pub vox: VoxState,
    /// It is armed for holding a key, not for speaking.
    pub by_hand: bool,
    /// It can be. Without this it must not be asked for.
    pub takes_hand: bool,
    /// It joins several recordings to one message (API 1.48).
    pub takes_parts: bool,
    pub microphone: bool,
    pub problem: String,
}

/// A contact another app asked to open (API 1.9).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftRow {
    pub id: String,
    pub spot: SpotRow,
    /// The contest exchanges, when the other app had them.
    pub exchange_sent: String,
    pub exchange_rcvd: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RigView {
    pub freq_hz: u64,
    pub mode: String,
    /// The station says the reading is too old to fill a contact.
    pub stale: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpotRow {
    pub grid: Option<String>,
    /// With no grid of its own, the one this station gave when it was last
    /// worked. Only for the map.
    pub log_grid: Option<String>,
    /// With neither, the one a callsign lookup gave for its home. Only for the map.
    pub lookup_grid: Option<String>,
    pub call: String,
    pub freq_hz: u64,
    pub mhz: String,
    pub band: Option<String>,
    pub mode: String,
    /// `suite`, `cluster` and so on, one per source that reported it.
    pub sources: Vec<String>,
    /// When each source last reported it.
    pub ages: BTreeMap<String, i64>,
    /// How many stations reported it.
    pub reporters: usize,
    /// Cluster spotters of the last 10 minutes.
    pub people: usize,
    /// `doubtful`, `single`, `likely` or `sure`, by who reports it.
    pub trust: &'static str,
    /// A better reported call on the frequency that this may be a wrong copy of.
    pub maybe: Option<String>,
    /// Where it was before on this band and mode, or where it went, in MHz.
    pub moved_from: Option<String>,
    pub moved_to: Option<String>,
    /// Who heard it: the app on the bus, or a cluster spotter.
    pub reporter: String,
    pub comment: String,
    pub heard_ms: i64,
    /// Worked on this band and mode inside the dupe window.
    pub dupe: bool,
    /// What working it would add that the log does not have yet, such as
    /// "new grid". Empty when nothing is new or nothing is known.
    pub needs: Vec<String>,
    /// The log has a contact with this call.
    pub known: bool,
    /// From the operator's country file.
    pub entity: Option<String>,
    pub continent: Option<String>,
    /// The entity's DXCC number, from a file that has them.
    pub dxcc: Option<u16>,
    pub cq_zone: Option<u8>,
    pub itu_zone: Option<u8>,
    /// The prefix that counts for WPX. It needs no file.
    pub prefix: Option<String>,
    /// Where the reporter's call is, from the same file.
    pub reporter_continent: Option<String>,
    pub reporter_zone: Option<u8>,
    /// The parks and summit the station says it is at.
    pub activations: Vec<ActivationRow>,
    /// The US state it is in, when a spot said so.
    pub state: Option<String>,
    /// The state of its home address, and the counties that could be in.
    pub home_state: Option<String>,
    pub counties: Vec<String>,
    /// The last message a decoder program read from it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decode: Option<DecodeRow>,
}

/// One message a decoder program read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecodeRow {
    pub id: String,
    /// When its period began.
    pub utc_ms: i64,
    pub program: String,
    pub message: String,
    pub mode: String,
    pub freq_hz: u64,
    pub band: Option<String>,
    /// Above the dial. None when the dial is not known.
    pub audio_hz: Option<u64>,
    pub snr: i32,
    pub dt_ms: i32,
    /// Who sent it, to whom, and the grid in it. Empty when it has none.
    pub call: String,
    pub to: String,
    pub grid: String,
    pub power_dbm: Option<i32>,
    pub doubtful: bool,
    pub playback: bool,
}

impl DecodeRow {
    fn of(d: &DecodeNotice) -> Self {
        Self {
            id: d.event_id.clone(),
            utc_ms: d.utc_ms,
            program: d.program.clone(),
            message: d.message.clone(),
            mode: d.mode.clone(),
            freq_hz: d.freq_hz,
            band: Band::from_hz(d.freq_hz).map(|b| b.as_adif().to_string()),
            audio_hz: (d.dial_hz > 0)
                .then(|| d.freq_hz.checked_sub(d.dial_hz))
                .flatten(),
            snr: d.snr,
            dt_ms: d.dt_ms,
            call: d.call.clone(),
            to: d.to.clone(),
            grid: d.grid.clone(),
            power_dbm: d.power_dbm,
            doubtful: d.doubtful,
            playback: d.playback,
        }
    }
}

/// What a decoder program is doing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Decoder {
    pub program: String,
    pub dial_hz: u64,
    pub mode: String,
    pub my_call: String,
    /// The station it is set to work, or empty.
    pub dx_call: String,
    pub tx_enabled: bool,
    pub transmitting: bool,
    pub tx_message: String,
    pub period_s: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivationRow {
    /// `POTA`, `SOTA` or `WWFF`.
    pub program: &'static str,
    /// None when the spot named only the program.
    pub reference: Option<String>,
    /// From the operator's own park or summit list.
    pub name: Option<String>,
    /// Where the lists place it. The station did not say this itself.
    pub grid: Option<String>,
    /// `new`, `before`, `elsewhere`, `today` or `unknown`.
    pub status: &'static str,
}

/// What became of a message request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageView {
    pub request_id: String,
    pub phase: MessagePhase,
    pub note: String,
    /// What really goes out. Empty when the sender does not tell.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
}

/// What the page asks the link to send.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Qsy {
        freq_hz: u64,
        mode: Option<String>,
        call: String,
    },
    /// The same for a radio that the logger does not use.
    TuneOther {
        radio: String,
        freq_hz: u64,
        mode: Option<String>,
        call: String,
    },
    /// Put a station into a decoder program, asked for at `asked`.
    Setup {
        request: DecoderSetup,
        asked: Instant,
    },
    /// Point the antenna, asked for at `asked`.
    Point {
        request: PointRequest,
        asked: Instant,
    },
    /// Arm, renew or disarm voice keying, asked for at `asked`.
    Vox { arm: VoxArm, asked: Instant },
    /// A function-key message, asked for at `asked`. `radio` names one that
    /// the logger does not use, for its second entry line.
    Message {
        radio: Option<String>,
        request: MessageRequest,
        asked: Instant,
    },
    /// Give a message another text, on the station of `radio`.
    ChangeMessage {
        radio: Option<String>,
        change: MessageChange,
    },
    /// Stop one message, or with an empty id every one the logger asked for.
    StopMessage { request_id: String },
    /// The operator picked a station here.
    Picked { selection: Selection },
    /// A line for the station's list of changes.
    Tell { activity: ActivityNotice },
}

/// What became of a function-key message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum MessageSent {
    /// Handed to the station, which relays it to the app that sends for the
    /// station owner. Whether and when it goes on the air is that app's call.
    Sent {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    /// No station on this computer.
    NoStation,
    /// The station is older than API 1.7 and would drop the request.
    OldStation,
    /// The message cannot be sent as written.
    Refused { problem: String },
}

/// What happened, for the page.
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    View(Box<BusView>),
    /// Messages that decoder programs read.
    Decodes(Vec<DecodeRow>),
    /// A contact from another app was stored or completed. The text says how.
    Logged(String),
}

/// An answer for the station, and what the window is told about it.
type Answer = (SuiteEvent, Option<String>);

type Homes = Arc<dyn Fn(&str) -> Option<Home> + Send + Sync>;

pub struct Bus {
    view: BusView,
    spots: Aggregator,
    /// Sound cards the station plays to its radio on.
    station_out: Vec<String>,
    /// When the voice sender last said something.
    voice_heard: i64,
    /// How voice keying was armed, for its renewals.
    vox: Option<VoxArm>,
    /// The id of the last message request, or empty.
    asked: String,
    /// What the other apps hear about the contest.
    contest: ContestState,
    /// The stations of the window's list, for the waterfalls of those apps.
    markers: BandMarkers,
    /// What the log has worked, for the spots' needs.
    hunted: Arc<Hunted>,
    /// The operator's country file, for the entity and zone of each spot.
    countries: Option<Arc<Countries>>,
    /// Where US stations are at home, from what the shell has at hand.
    homes: Option<Homes>,
    cat_stale: bool,
    /// Reports not yet kept. [`keep_heard`] stores them.
    heard: Vec<Heard>,
    /// What other apps said has happened, not yet kept either.
    happened: Vec<Happened>,
    /// What this window saw happen, while history is on.
    diary: Option<Diary>,
    /// The calls the operator uses, for messages that call them.
    mine: Vec<String>,
    /// Names of the parks and summits spotted so far.
    names: BTreeMap<String, (String, Option<String>)>,
    /// The UTC day the activations were last judged for.
    day: Option<UtcDate>,
    /// Draft requests already shown, by client and request id.
    seen_drafts: VecDeque<(String, String)>,
    /// Satellites reported up, by name, and when each was last heard of.
    overhead: BTreeMap<String, i64>,
    /// When each receiver last spoke, by its client id.
    ears: BTreeMap<String, i64>,
    /// The last message from each call, for its row.
    decodes: BTreeMap<String, DecodeRow>,
    /// The latest messages, for a page that has just opened.
    recent: VecDeque<DecodeRow>,
    /// Messages the page has not had yet.
    unsaid: Vec<DecodeRow>,
}

impl Bus {
    pub fn new(spots_on: bool) -> Self {
        Self {
            view: BusView {
                spots_on,
                ..BusView::default()
            },
            spots: Aggregator::new(SPOT_WINDOW_MS, SPOT_TOLERANCE_HZ),
            hunted: Arc::default(),
            countries: None,
            homes: None,
            cat_stale: false,
            heard: Vec::new(),
            happened: Vec::new(),
            diary: None,
            mine: Vec::new(),
            names: BTreeMap::new(),
            day: None,
            seen_drafts: VecDeque::new(),
            overhead: BTreeMap::new(),
            ears: BTreeMap::new(),
            decodes: BTreeMap::new(),
            recent: VecDeque::new(),
            unsaid: Vec::new(),
            station_out: Vec::new(),
            voice_heard: 0,
            vox: None,
            asked: String::new(),
            contest: ContestState::default(),
            markers: BandMarkers::default(),
        }
    }

    /// Keep what the feeds report from now on, or stop. What was kept stays.
    pub fn set_history(&mut self, on: bool, now_ms: i64) {
        if on != self.view.history_on {
            self.diary = on.then(|| {
                let mut diary = Diary::new(now_ms);
                diary.connected(self.view.connected, now_ms);
                // The station tells the dial only when it changes.
                if let Some(rig) = &self.view.rig {
                    diary.dial(Some((rig.freq_hz, &rig.mode)), now_ms);
                }
                diary
            });
        }
        self.view.history_on = on;
        self.view.history_problem = None;
        self.heard.clear();
        self.happened.clear();
    }

    /// The calls the operator uses here.
    pub fn set_mine(&mut self, mine: Vec<String>) {
        self.mine = mine;
    }

    /// Note a stay of the radio that is long enough by now.
    pub fn tick(&mut self, now_ms: i64) {
        let stay = self.diary.as_mut().and_then(|d| d.tick(now_ms));
        self.happened.extend(stay);
    }

    /// Note a message that calls the operator, by the calls set here or in
    /// the program that heard it.
    fn note_call(&mut self, decode: &DecodeNotice) {
        if !self.view.history_on {
            return;
        }
        let theirs = self.view.decoders.iter();
        let mine: Vec<&str> = theirs
            .filter(|d| d.program == decode.program)
            .map(|d| d.my_call.as_str())
            .chain(self.mine.iter().map(String::as_str))
            .collect();
        self.happened.extend(Diary::called(decode, &mine));
    }

    /// Show a report in the spot list, and note it down when history is on.
    fn take_in(&mut self, spot: Spot, now: i64) {
        self.take_in_quietly(spot, true);
        self.refresh_spots(now);
    }

    fn take_in_quietly(&mut self, mut spot: Spot, history: bool) {
        // A skimmer feed sends many a second, too many to keep for months.
        if self.view.history_on && history && spot.source != SpotSource::Rbn {
            self.heard.push(Heard {
                source: source_name(spot.source).into(),
                reporter: spot.spotter.clone(),
                call: spot.call.clone(),
                freq_hz: spot.freq_hz,
                mode: spot.mode.clone(),
                comment: spot.comment.clone(),
                first_ms: spot.spotted_at_ms,
                last_ms: spot.spotted_at_ms,
            });
        }
        place(&mut spot, self.countries.as_deref());
        spot.home = self.homes.as_ref().and_then(|homes| home_of(&spot, homes));
        if !self.spots.close(&spot) {
            self.spots.ingest(spot, &self.hunted);
            // It must not push out what the other sources say.
            self.spots.keep_latest_only(SpotSource::Rbn, MAX_SKIMMED);
            self.spots.keep_latest(MAX_SPOTS);
        }
    }

    pub fn view(&self) -> &BusView {
        &self.view
    }

    /// Whether the station would relay a message request.
    pub fn can_message(&self) -> bool {
        self.view.connected && self.view.messages
    }

    /// The request to point an antenna, or why there is none. The station
    /// passes it on, and whoever runs the rotator decides.
    pub fn point_request(
        &self,
        id: String,
        target: &str,
        azimuth_deg: f64,
        long_path: bool,
    ) -> Result<PointRequest, String> {
        let request = PointRequest {
            request_id: id,
            target: target.trim().to_string(),
            azimuth_deg,
            long_path,
            ..PointRequest::default()
        };
        if let Some(problem) = request.problem() {
            return Err(problem.to_string());
        }
        // Stations that relay messages (1.7) relay this too (1.6).
        if !self.can_message() {
            return Err("No station is running that could point an antenna".into());
        }
        Ok(request)
    }

    /// The request for a function-key message, or why there is none. Nothing
    /// is sent while no station would relay it, so a message never waits to
    /// go out later.
    pub fn message_request(
        &self,
        radio: Option<&str>,
        id: String,
        kind: MessageKind,
        text: &str,
        label: &str,
        wpm: Option<u16>,
    ) -> Result<MessageRequest, MessageSent> {
        let request = MessageRequest {
            request_id: id,
            kind,
            text: text.trim().to_string(),
            wpm,
            label: label.trim().to_string(),
            ..MessageRequest::default()
        };
        if let Some(problem) = request.problem() {
            return Err(MessageSent::Refused {
                problem: problem.to_string(),
            });
        }
        if !self.view.connected {
            return Err(MessageSent::NoStation);
        }
        let relays = match radio {
            None => self.view.messages,
            Some(name) => {
                let there = self.view.radios.iter().find(|r| r.name == name);
                there.ok_or(MessageSent::NoStation)?.messages
            }
        };
        if !relays {
            return Err(MessageSent::OldStation);
        }
        Ok(request)
    }

    /// The contest the operator works in, or none with an empty id.
    ///
    /// # Errors
    ///
    /// A text is too long for the station.
    pub fn set_contest(&mut self, state: ContestState) -> Result<(), String> {
        if let Some(problem) = state.problem() {
            return Err(problem.into());
        }
        self.contest = state;
        Ok(())
    }

    /// The window has a contest open.
    pub fn in_contest(&self) -> bool {
        self.contest != ContestState::default()
    }

    /// The radio that fills in a contact, as in the window.
    pub fn dial(&self) -> Option<&RigView> {
        let view = &self.view;
        view.rig
            .as_ref()
            .or(view.held_rig.as_deref())
            .or(view.contest_rig.as_deref())
    }

    /// The stations the window lists now.
    ///
    /// # Errors
    ///
    /// The station would refuse the list.
    pub fn set_markers(&mut self, list: BandMarkers) -> Result<(), String> {
        if let Some(problem) = list.problem() {
            return Err(problem.into());
        }
        self.markers = list;
        Ok(())
    }

    /// The list for the other apps. In an unassisted entry none may show a
    /// spot, whatever the window said last.
    fn markers(&self) -> BandMarkers {
        if self.contest.unassisted {
            BandMarkers::default()
        } else {
            self.markers.clone()
        }
    }

    /// `id` is the message to follow from now on.
    pub fn asked(&mut self, id: &str) {
        self.asked = id.into();
    }

    /// The arming, renewal or disarming of voice keying to send. `how` arms
    /// it, and without it what was armed is renewed. `None` when there is
    /// nothing to renew. `talk` says that the talk key is held, when it was
    /// armed for that.
    pub fn vox(
        &mut self,
        on: bool,
        how: Option<VoxArm>,
        talk: bool,
    ) -> Result<Option<VoxArm>, String> {
        if !on {
            self.vox = None;
            return Ok(Some(VoxArm::default()));
        }
        let Some(voice) = &self.view.voice else {
            return Err("no voice sender is running".into());
        };
        let Some(arm) = how else {
            let renewal = self.vox.clone().map(|arm| VoxArm {
                renew: true,
                talk: talk && arm.by_hand,
                ..arm
            });
            return Ok(renewal);
        };
        if !voice.microphone {
            return Err("the voice sender was started without a microphone".into());
        }
        if arm.by_hand && !voice.takes_hand {
            // An older one would let any sound key the radio.
            return Err("the voice sender or the station is too old for a talk key".into());
        }
        self.vox = Some(arm.clone());
        Ok(Some(arm))
    }

    /// Whether sound at the microphone may go on the air now.
    pub fn vox_on(&self) -> bool {
        let voice = self.view.voice.as_ref();
        voice.is_some_and(|v| match v.vox {
            VoxState::Off => false,
            VoxState::Armed => !v.by_hand,
            VoxState::Open => true,
        })
    }

    /// Whether a held key may key the radio, so requests must not wait.
    fn by_hand(&self) -> bool {
        self.vox.as_ref().is_some_and(|arm| arm.by_hand)
    }

    /// The sound cards the station plays to its radio on.
    pub fn station_out(&self) -> &[String] {
        &self.station_out
    }

    pub fn set_messages(&mut self, messages: bool) {
        self.view.messages = messages;
    }

    /// Whether a QSY has a radio to tune.
    pub fn can_qsy(&self) -> bool {
        self.view.connected && self.view.owner.is_some()
    }

    /// The station answered, or went away. Going away forgets who was there
    /// and the dial, but keeps the spots until they age out.
    pub fn set_connected(&mut self, connected: bool, now_ms: i64) {
        if let Some(diary) = &mut self.diary {
            self.happened.extend(diary.connected(connected, now_ms));
        }
        self.view.connected = connected;
        if !connected {
            self.view.radios.clear();
            self.view.receivers.clear();
            self.ears.clear();
            self.view.peers.clear();
            self.view.owner = None;
            self.view.rig = None;
            self.view.messages = false;
            self.station_out.clear();
            self.view.message = None;
            self.asked.clear();
            self.view.voice = None;
            self.vox = None;
            self.view.fills = false;
            self.view.decoders.clear();
            self.view.gps_grid = None;
            self.cat_stale = false;
        }
    }

    /// What is connected now. Spots of a kind that is gone go too.
    pub fn clusters_now(&mut self, links: Vec<LinkRow>) {
        let had = std::mem::replace(&mut self.view.clusters, links);
        let to = self.view.clusters.iter().find(|link| link.posts);
        self.view.cluster_session = to.map_or(0, |link| link.session);
        self.view.cluster = to.map(|link| link.label.clone());
        for kind in [Kind::Cluster, Kind::Rbn] {
            let any = |links: &[LinkRow]| links.iter().any(|link| link.kind == kind);
            if any(&had) && !any(&self.view.clusters) {
                self.remove_feed(kind.source());
            }
        }
    }

    pub fn cluster_spots(&mut self, spots: Vec<Spot>, now: i64) -> bool {
        let mut any = false;
        for spot in spots {
            let on = |link: &LinkRow| link.kind.source() == spot.source;
            let fresh = now - spot.spotted_at_ms <= SPOT_WINDOW_MS;
            if fresh && self.view.clusters.iter().any(on) {
                self.take_in_quietly(spot, true);
                any = true;
            }
        }
        if any {
            self.refresh_spots(now);
        }
        any
    }

    pub fn set_parks(&mut self, on: bool) {
        self.view.parks_on = on;
        if !on {
            self.remove_feed(SpotSource::Pota);
        }
    }

    pub fn set_flora(&mut self, on: bool) {
        self.view.flora_on = on;
        if !on {
            self.remove_feed(SpotSource::Wwff);
        }
    }

    /// Take in what the park site or the WWFF site has now. False once it is
    /// turned off.
    pub fn site_spots(
        &mut self,
        source: SpotSource,
        update: crate::parks::Update,
        now: i64,
    ) -> bool {
        let on = match source {
            SpotSource::Pota => self.view.parks_on,
            SpotSource::Wwff => self.view.flora_on,
            _ => false,
        };
        if !on {
            return false;
        }
        for (reference, place) in update.places {
            // The operator's own list comes first.
            self.names.entry(reference).or_insert(place);
        }
        self.spots
            .keep_listed(source, |call| update.active.contains(call.as_str()));
        for spot in update.fresh {
            if now - spot.spotted_at_ms <= SPOT_WINDOW_MS {
                self.take_in(spot, now);
            }
        }
        self.refresh_spots(now);
        true
    }

    pub fn clear_spots(&mut self) {
        self.spots = Aggregator::new(SPOT_WINDOW_MS, SPOT_TOLERANCE_HZ);
        self.decodes.clear();
        self.view.spots.clear();
    }

    fn remove_feed(&mut self, source: SpotSource) {
        self.spots.remove_source(source);
        self.view.spots.retain_mut(|row| {
            let name = source_name(source);
            row.sources.retain(|s| s != name);
            self.spots
                .spots()
                .iter()
                .any(|r| r.spot.call.as_str() == row.call && r.spot.freq_hz == row.freq_hz)
        });
    }

    pub fn set_spots(&mut self, on: bool) {
        self.view.spots_on = on;
        if !on {
            self.decodes.clear();
            self.recent.clear();
            self.remove_feed(SpotSource::Suite);
        }
    }

    /// Take in one event that arrived at `now_ms`. True when the view changed.
    /// Spots come back with `dupe` false; [`Bus::mark_dupes`] fills it.
    pub fn apply(&mut self, event: &SuiteEvent, now_ms: i64) -> bool {
        let before = self.view.clone();
        if let Some(diary) = &mut self.diary {
            self.happened.extend(diary.apply(event, now_ms));
        }
        if let SuiteEvent::Decode { decode } = event {
            self.note_call(decode);
        }
        match event {
            SuiteEvent::Audio { audio } => {
                let playback = audio.direction == fathomlogger_ipc::AudioDirection::Playback;
                if playback && !self.station_out.contains(&audio.device) {
                    self.station_out.push(audio.device.clone());
                }
            }
            SuiteEvent::VoiceState { state } => {
                self.voice_heard = now_ms;
                if !state.output.is_empty() && !self.station_out.contains(&state.output) {
                    self.station_out.push(state.output.clone());
                }
                self.view.voice = Some(VoiceSender {
                    sending: state.sending.clone(),
                    vox: state.vox,
                    by_hand: state.by_hand,
                    takes_hand: state.takes_hand,
                    takes_parts: state.takes_parts,
                    microphone: state.microphone,
                    problem: state.problem.clone(),
                });
            }
            // Every logger window hears it. Only the last one asked for here counts.
            SuiteEvent::MessageState { state } if state.request_id == self.asked => {
                self.view.message = Some(MessageView {
                    request_id: state.request_id.clone(),
                    phase: state.phase,
                    note: state.note.clone(),
                    text: state.text.clone(),
                });
            }
            SuiteEvent::RigState { snapshot } => {
                let open = snapshot.radio != "none" && snapshot.freq_hz > 0;
                self.view.owner = open.then(|| snapshot.owner.as_str().to_string());
                self.view.rig = open.then(|| RigView {
                    freq_hz: snapshot.freq_hz,
                    mode: snapshot.mode.clone(),
                    stale: self.cat_stale,
                });
            }
            SuiteEvent::CatHealth { health } => {
                self.cat_stale = health.stale || !health.answering;
                if let Some(rig) = &mut self.view.rig {
                    rig.stale = self.cat_stale;
                }
            }
            SuiteEvent::StationGrid { grid, fixed } => {
                let shape = [2, 4, 6].contains(&grid.len()) && Grid::parse(grid).is_ok();
                self.view.gps_grid = (*fixed && shape).then(|| grid.clone());
            }
            SuiteEvent::Diagnostics { report } => {
                let mut peers: Vec<String> = report
                    .clients
                    .iter()
                    .map(|c| c.peer)
                    .filter(|p| !matches!(p, SuitePeer::FathomLogger | SuitePeer::Station))
                    .map(|p| p.as_str().to_string())
                    .collect();
                peers.sort();
                peers.dedup();
                self.view.peers = peers;
                self.view.clock = report.clock.as_ref().map(Clock::from);
            }
            SuiteEvent::Spot { spot } if self.view.spots_on => {
                let Ok(heard) = spot_evidence(spot, now_ms) else {
                    return false;
                };
                self.take_in(
                    Spot {
                        source: SpotSource::Suite,
                        spotter: heard.reporter,
                        call: heard.call,
                        freq_hz: heard.freq_hz,
                        mode: heard.mode,
                        activations: Activation::in_comment(&spot.comment),
                        comment: spot.comment.clone(),
                        spotted_at_ms: heard.heard_at_ms,
                        dxcc: None,
                        entity: None,
                        continent: None,
                        state: None,
                        home: None,
                        grid: heard.grid,
                        cqz: None,
                        ituz: None,
                        cq_country: None,
                        iota: None,
                    },
                    now_ms,
                );
            }
            SuiteEvent::Decode { decode } if self.view.spots_on => {
                // An old one the program sent again was here before.
                if decode.repeated || decode.message.len() > 200 || decode.utc_ms > now_ms + 60_000
                {
                    return false;
                }
                let row = DecodeRow::of(decode);
                self.recent.push_back(row.clone());
                if self.recent.len() > MAX_RECENT {
                    self.recent.pop_front();
                }
                self.unsaid.push(row.clone());
                self.decoded(decode, row, now_ms);
            }
            SuiteEvent::DecoderState { state } => {
                let at = self
                    .view
                    .decoders
                    .iter()
                    .position(|d| d.program == state.program);
                if state.closed {
                    self.view.decoders.retain(|d| d.program != state.program);
                } else {
                    let now = Decoder {
                        program: state.program.clone(),
                        dial_hz: state.dial_hz,
                        mode: state.mode.clone(),
                        my_call: state.my_call.clone(),
                        dx_call: state.dx_call.trim_matches(['<', '>']).to_ascii_uppercase(),
                        tx_enabled: state.tx_enabled,
                        transmitting: state.transmitting,
                        tx_message: state.tx_message.clone(),
                        period_s: state.period_s,
                    };
                    match at {
                        Some(i) => self.view.decoders[i] = now,
                        None => self.view.decoders.push(now),
                    }
                }
            }
            // What this log told the station itself is in the log already.
            SuiteEvent::Activity { activity }
                if self.view.history_on && activity.source != CLIENT =>
            {
                self.happened
                    .extend(fathomlogger_ipc::happened(activity, now_ms));
                // Nothing on the page changes until it is asked for.
                return false;
            }
            SuiteEvent::DraftRequest { request } => {
                let id = (request.client.clone(), request.request_id.clone());
                if self.seen_drafts.contains(&id) {
                    return false;
                }
                let Ok(heard) = draft_evidence(request, now_ms) else {
                    return false;
                };
                self.seen_drafts.push_back(id);
                if self.seen_drafts.len() > SEEN_DRAFTS {
                    self.seen_drafts.pop_front();
                }
                self.view.drafts.push(DraftRow {
                    id: format!("{}/{}", request.client, request.request_id),
                    exchange_sent: request.exchange_sent.trim().to_uppercase(),
                    exchange_rcvd: request.exchange_rcvd.trim().to_uppercase(),
                    spot: SpotRow {
                        grid: heard.grid.map(|g| g.as_str().to_string()),
                        log_grid: None,
                        lookup_grid: None,
                        call: heard.call.as_str().to_string(),
                        freq_hz: heard.freq_hz,
                        mhz: mhz_string(heard.freq_hz),
                        band: Band::from_hz(heard.freq_hz).map(|b| b.as_adif().to_string()),
                        entity: None,
                        continent: None,
                        dxcc: None,
                        cq_zone: None,
                        itu_zone: None,
                        prefix: wpx_prefix(heard.call.as_str()),
                        reporter_continent: None,
                        reporter_zone: None,
                        activations: self.activation_rows(
                            &Activation::in_comment(&request.note),
                            heard.call.as_str(),
                            heard.freq_hz,
                            heard.mode.as_ref(),
                            day_of(now_ms),
                        ),
                        mode: heard
                            .mode
                            .map_or(String::new(), |m| m.as_adif().to_string()),
                        sources: vec!["suite".into()],
                        ages: BTreeMap::new(),
                        reporters: 1,
                        people: 0,
                        trust: "likely",
                        maybe: None,
                        moved_from: None,
                        moved_to: None,
                        reporter: heard.reporter,
                        comment: request.note.clone(),
                        heard_ms: heard.heard_at_ms,
                        dupe: false,
                        needs: Vec::new(),
                        state: None,
                        home_state: None,
                        counties: Vec::new(),
                        decode: None,
                        known: self.hunted.calls.contains(heard.call.as_str()),
                    },
                });
                if self.view.drafts.len() > MAX_DRAFTS {
                    self.view.drafts.remove(0);
                }
            }
            SuiteEvent::StationSelected { selection } => {
                if let Ok(call) = Callsign::parse(&selection.call) {
                    self.view.picked = Some(Picked {
                        call: call.as_str().into(),
                        app: selection.client.clone(),
                        at_ms: now_ms,
                    });
                }
            }
            SuiteEvent::StationStop { client, by } => {
                let by = if by.trim().is_empty() { client } else { by };
                self.view.stopped = Some(Stopped {
                    by: by.trim().into(),
                    at_ms: now_ms,
                });
            }
            SuiteEvent::SignalsHeard { heard } => self.listen(heard, now_ms),
            SuiteEvent::MapObservation { observation } => {
                if let Some(name) = satellite_up(observation, now_ms) {
                    if self.overhead.len() < MAX_OVERHEAD || self.overhead.contains_key(&name) {
                        self.overhead.insert(name, now_ms);
                    }
                    self.view.overhead = self.overhead.keys().cloned().collect();
                }
            }
            _ => {}
        }
        self.view != before
    }

    /// Put a decode on its station's row. The spot sent with it has no grid.
    fn decoded(&mut self, decode: &DecodeNotice, row: DecodeRow, now_ms: i64) {
        let Ok(call) = Callsign::parse(&decode.call) else {
            return;
        };
        if Band::from_hz(decode.freq_hz).is_none() || now_ms - decode.utc_ms > SPOT_WINDOW_MS {
            return;
        }
        self.decodes.insert(call.as_str().to_string(), row);
        let spot = Spot {
            source: SpotSource::Suite,
            // The program that read it, which need not be on this computer.
            spotter: if decode.program.trim().is_empty() {
                SuitePeer::WsjtX.as_str().into()
            } else {
                decode.program.trim().into()
            },
            call,
            freq_hz: decode.freq_hz,
            mode: Some(decode.mode.trim())
                .filter(|m| !m.is_empty())
                .map(Mode::parse),
            comment: decode.message.clone(),
            spotted_at_ms: decode.utc_ms,
            dxcc: None,
            entity: None,
            continent: None,
            state: None,
            home: None,
            grid: Grid::parse(&decode.grid).ok(),
            cqz: None,
            ituz: None,
            cq_country: None,
            iota: None,
            activations: Activation::in_comment(&decode.message),
        };
        // The history has the spot already. A beacon has none.
        self.take_in_quietly(spot, decode.power_dbm.is_some());
        self.refresh_spots(now_ms);
    }

    /// The messages the page has not had yet.
    pub fn take_unsaid(&mut self) -> Vec<DecodeRow> {
        std::mem::take(&mut self.unsaid)
    }

    pub fn recent_decodes(&self) -> Vec<DecodeRow> {
        self.recent.iter().cloned().collect()
    }

    /// Forget a draft: the page opened it, or the operator dismissed it.
    pub fn drop_draft(&mut self, id: &str) {
        self.view.drafts.retain(|d| d.id != id);
    }

    /// The radio a contest logger has, or none. True when that is news.
    pub fn set_contest_rig(&mut self, rig: Option<RigView>) -> bool {
        let rig = rig.map(Box::new);
        let news = self.view.contest_rig != rig;
        self.view.contest_rig = rig;
        news
    }

    /// The radio another program holds, and that program. It comes after the
    /// contest logger's. True when either is news.
    pub fn set_holder(&mut self, holder: Option<Holder>, rig: Option<RigView>) -> bool {
        let rig = rig.map(Box::new);
        let news = self.view.holder != holder || self.view.held_rig != rig;
        self.view.holder = holder;
        self.view.held_rig = rig;
        news
    }

    /// The request to fill in a decoder program, or why there is none. One
    /// set to transmit is left alone: a new call would change what it sends.
    pub fn decoder_setup(
        &self,
        id: String,
        program: &str,
        call: &str,
        grid: &str,
    ) -> Result<DecoderSetup, String> {
        let Some(state) = self.view.decoders.iter().find(|d| d.program == program) else {
            return Err(format!("{program} is not running"));
        };
        if state.transmitting || state.tx_enabled {
            return Err(format!("{program} is set to transmit. Stop it there first"));
        }
        if !self.view.fills {
            return Err("Filling in a decoder needs station API 1.12".into());
        }
        let request = DecoderSetup {
            request_id: id,
            program: program.into(),
            call: call.trim().to_ascii_uppercase(),
            grid: grid.trim().into(),
        };
        match request.problem() {
            Some(problem) => Err(problem.into()),
            None => Ok(request),
        }
    }

    /// Drop spots older than the window, and judge activations again on a new
    /// UTC day. True when either happened.
    pub fn expire(&mut self, now_ms: i64) -> bool {
        let quiet = i64::try_from(SignalsHeard::OVER_MS).unwrap_or(i64::MAX);
        let ears = self.ears.len();
        self.ears.retain(|_, seen| (now_ms - *seen).abs() <= quiet);
        self.view
            .receivers
            .retain(|r| self.ears.contains_key(&r.client));
        let deaf = self.ears.len() != ears;
        let gone = self.view.voice.is_some() && (now_ms - self.voice_heard).abs() > VOICE_SILENT_MS;
        if gone {
            self.view.voice = None;
            self.vox = None;
        }
        let set = self.view.overhead.len();
        self.overhead
            .retain(|_, seen| (now_ms - *seen).abs() <= OVERHEAD_MS);
        self.view.overhead = self.overhead.keys().cloned().collect();
        let new_day = self.day.is_some() && self.day != day_of(now_ms);
        if self.spots.expire(now_ms) == 0 && !new_day {
            return gone || deaf || self.view.overhead.len() != set;
        }
        // A new day may have started a new year for the marathon, and a source
        // that is gone may have had a hunt of its own.
        self.spots.renew_needs(&self.hunted);
        self.refresh_spots(now_ms);
        true
    }

    /// A receiver says where it hears a signal.
    fn listen(&mut self, heard: &SignalsHeard, now_ms: i64) {
        let known = self.ears.contains_key(&heard.client);
        if !known && self.ears.len() >= MOST_EARS {
            return;
        }
        self.ears.insert(heard.client.clone(), now_ms);
        let name = if heard.label.is_empty() {
            &heard.client
        } else {
            &heard.label
        };
        #[allow(clippy::cast_possible_truncation)]
        let signals = heard.signals.iter().map(|s| EarSignal {
            freq_hz: s.freq_hz,
            mode: s.mode.clone(),
            snr: s.snr_db.map(|db| db.round() as i32),
        });
        let report = EarReport {
            client: heard.client.clone(),
            name: name.clone(),
            signals: signals.collect(),
        };
        let all = &mut self.view.receivers;
        match all.iter_mut().find(|r| r.client == heard.client) {
            Some(old) => *old = report,
            None => all.push(report),
        }
    }

    /// Use what the log has now worked. True when any spot's needs changed.
    pub fn set_hunted(&mut self, hunted: Arc<Hunted>, now_ms: i64) -> bool {
        if Arc::ptr_eq(&hunted, &self.hunted) || hunted == self.hunted {
            return false;
        }
        self.hunted = hunted;
        self.renew_needs(now_ms)
    }

    /// Place every spot with another country file, or with none. True when
    /// any spot's needs changed.
    pub fn set_countries(&mut self, countries: Option<Arc<Countries>>, now_ms: i64) -> bool {
        self.countries = countries;
        let countries = self.countries.as_deref();
        self.spots.update(|spot| place(spot, countries));
        self.renew_needs(now_ms)
    }

    /// Ask `homes` where stations are at home, from now on.
    pub fn set_homes(&mut self, homes: Homes) {
        self.homes = Some(homes);
    }

    /// Ask again for the spots of `call`, or of every station. True when a
    /// spot changed.
    pub fn renew_homes(&mut self, call: Option<&str>, now_ms: i64) -> bool {
        let Some(homes) = self.homes.clone() else {
            return false;
        };
        self.spots.update(|spot| {
            if call.is_none_or(|c| c.eq_ignore_ascii_case(spot.call.as_str())) {
                spot.home = home_of(spot, &homes);
            }
        });
        self.renew_needs(now_ms)
    }

    fn renew_needs(&mut self, now_ms: i64) -> bool {
        self.spots.renew_needs(&self.hunted);
        let before = self.view.spots.clone();
        self.refresh_spots(now_ms);
        // Carry each surviving row's dupe flag across the rebuild.
        for row in &mut self.view.spots {
            row.dupe = before.iter().any(|old| {
                old.dupe
                    && old.call == row.call
                    && old.freq_hz == row.freq_hz
                    && old.heard_ms == row.heard_ms
            });
        }
        self.view.spots != before
    }

    /// Mark the spots worked inside the dupe window, one flag per row in order.
    pub fn mark_dupes(&mut self, dupes: &[bool]) {
        for (row, dupe) in self.view.spots.iter_mut().zip(dupes) {
            row.dupe = *dupe;
        }
    }

    fn named(&self, reference: &Option<String>) -> Option<&(String, Option<String>)> {
        self.names.get(reference.as_ref()?)
    }

    fn activation_rows(
        &self,
        activations: &[Activation],
        call: &str,
        freq_hz: u64,
        mode: Option<&Mode>,
        day: Option<UtcDate>,
    ) -> Vec<ActivationRow> {
        let Some(day) = day else {
            return Vec::new();
        };
        let band = Band::from_hz(freq_hz);
        activations
            .iter()
            .map(|a| ActivationRow {
                program: a.program.as_sig(),
                name: self.named(&a.reference).map(|n| n.0.clone()),
                grid: self.named(&a.reference).and_then(|n| n.1.clone()),
                status: a.status(&self.hunted.log, call, band, mode, day).as_str(),
                reference: a.reference.clone(),
            })
            .collect()
    }

    fn refresh_spots(&mut self, now_ms: i64) {
        if self.spots.expire(now_ms) > 0 {
            self.spots.renew_needs(&self.hunted);
        }
        self.decodes
            .retain(|_, d| now_ms - d.utc_ms <= SPOT_WINDOW_MS);
        self.day = day_of(now_ms);
        let standings = standings(self.spots.spots(), &self.hunted.calls);
        let mut rows: Vec<SpotRow> = self
            .spots
            .spots()
            .iter()
            .zip(standings)
            .map(|(row, standing)| {
                let mhz = |hz: Option<u64>| hz.map(mhz_string);
                let age = |s: &SpotSource| Some((source_name(*s).into(), row.last_from(*s)?));
                let spotter = spotter_place(&row.spot.spotter, self.countries.as_deref());
                let log_grid = self.hunted.homes.of(&row.spot);
                let looked_up = || row.spot.home.as_ref()?.grid.as_ref();
                let lookup_grid = match (&row.spot.grid, log_grid) {
                    (None, None) => looked_up(),
                    _ => None,
                };
                SpotRow {
                    grid: row.spot.grid.as_ref().map(|g| g.as_str().to_string()),
                    log_grid: log_grid.map(|g| g.as_str().to_string()),
                    lookup_grid: lookup_grid.map(|g| g.as_str().to_string()),
                    call: row.spot.call.as_str().to_string(),
                    freq_hz: row.spot.freq_hz,
                    mhz: mhz_string(row.spot.freq_hz),
                    band: Band::from_hz(row.spot.freq_hz).map(|b| b.as_adif().to_string()),
                    mode: row
                        .spot
                        .mode
                        .as_ref()
                        .map_or(String::new(), |m| m.as_adif().to_string()),
                    sources: row.sources.iter().map(|s| source_name(*s).into()).collect(),
                    ages: row.sources.iter().filter_map(age).collect(),
                    reporters: row.reporters(),
                    people: row.people(now_ms - PEOPLE_MS),
                    trust: standing.trust.as_str(),
                    maybe: standing.maybe,
                    moved_from: mhz(standing.from_hz),
                    moved_to: mhz(standing.to_hz),
                    reporter: row.spot.spotter.clone(),
                    comment: row.spot.comment.clone(),
                    heard_ms: row.spot.spotted_at_ms,
                    dupe: false,
                    known: self.hunted.calls.contains(row.spot.call.as_str()),
                    needs: row.needs.iter().map(|n| n.to_string()).collect(),
                    entity: row.spot.entity.clone(),
                    continent: row.spot.continent.clone(),
                    dxcc: row.spot.dxcc,
                    cq_zone: row.spot.cqz,
                    itu_zone: row.spot.ituz,
                    prefix: wpx_prefix(row.spot.call.as_str()),
                    reporter_zone: spotter.as_ref().and_then(|place| place.1),
                    reporter_continent: spotter.map(|place| place.0),
                    activations: self.activation_rows(
                        &row.spot.activations,
                        row.spot.call.as_str(),
                        row.spot.freq_hz,
                        row.spot.mode.as_ref(),
                        self.day,
                    ),
                    state: row.spot.state.clone(),
                    home_state: row.spot.home.as_ref().and_then(|h| h.state.clone()),
                    counties: row
                        .spot
                        .home
                        .as_ref()
                        .map_or_else(Vec::new, |h| h.counties.clone()),
                    decode: self
                        .decodes
                        .get(row.spot.call.as_str())
                        .filter(|d| d.freq_hz.abs_diff(row.spot.freq_hz) <= 4_000)
                        .cloned(),
                }
            })
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.heard_ms));
        rows.truncate(MAX_SPOTS);
        self.view.spots = rows;
    }
}

fn day_of(now_ms: i64) -> Option<UtcDate> {
    utc_from_ms(now_ms).ok().map(|now| now.0)
}

fn source_name(source: SpotSource) -> &'static str {
    match source {
        SpotSource::Suite => "suite",
        SpotSource::TelnetDxCluster => "cluster",
        SpotSource::Rbn => "rbn",
        SpotSource::Pota => "pota",
        SpotSource::Sota => "sota",
        SpotSource::Wwff => "wwff",
        SpotSource::PskReporter => "pskreporter",
    }
}

/// Fill the spot rows' dupe flags and place names from the logbook.
pub fn mark_dupes(bus: &mut Bus, desk: &Desk) {
    let unnamed: BTreeSet<String> = bus
        .view
        .spots
        .iter()
        .flat_map(|s| &s.activations)
        .filter_map(|a| a.reference.clone())
        .filter(|r| !bus.names.contains_key(r))
        .collect();
    if !unnamed.is_empty() {
        bus.names.extend(desk.place_names(unnamed));
        for row in bus.view.spots.iter_mut().flat_map(|s| &mut s.activations) {
            let found = row.reference.as_ref().and_then(|r| bus.names.get(r));
            row.name = found.map(|n| n.0.clone());
            row.grid = found.and_then(|n| n.1.clone());
        }
    }
    let spots: Vec<_> = bus
        .view
        .spots
        .iter()
        .map(|s| (s.call.clone(), s.freq_hz, s.mode.clone()))
        .collect();
    if let Ok(flags) = desk.dupes(&spots, desk::now()) {
        bus.mark_dupes(&flags);
    }
}

/// Store what the feeds and apps reported. A failure is shown, and the spots
/// stay.
pub fn keep_heard(bus: &mut Bus, desk: &Desk) {
    if bus.heard.is_empty() && bus.happened.is_empty() {
        return;
    }
    let heard = std::mem::take(&mut bus.heard);
    let happened = std::mem::take(&mut bus.happened);
    bus.view.history_problem = desk.keep_heard(heard, happened).err();
}

fn lock(bus: &Mutex<Bus>) -> std::sync::MutexGuard<'_, Bus> {
    bus.lock().unwrap_or_else(|p| p.into_inner())
}

/// Send every waiting request. False when the session failed.
fn send_requests(session: &mut Session, others: &mut Others, requests: &Receiver<Request>) -> bool {
    loop {
        match requests.try_recv() {
            // The scan sees that the dial did not move, and ends.
            Ok(Request::TuneOther {
                radio,
                freq_hz,
                mode,
                call,
            }) => {
                others.tune(&radio, freq_hz, mode, call);
            }
            Ok(Request::Qsy {
                freq_hz,
                mode,
                call,
            }) => {
                let qsy = SuiteEvent::Qsy {
                    freq_hz,
                    mode,
                    call,
                };
                if session.send(&qsy).is_err() {
                    return false;
                }
            }
            Ok(Request::Message {
                radio,
                request,
                asked,
            }) => {
                if asked.elapsed() > MESSAGE_FRESH {
                    continue;
                }
                if let Some(radio) = radio {
                    // Never on this radio instead. The page hears nothing
                    // back then, and says so.
                    others.send(&radio, &SuiteEvent::MessageRequest { request });
                    continue;
                }
                if session
                    .send(&SuiteEvent::MessageRequest { request })
                    .is_err()
                {
                    return false;
                }
            }
            Ok(Request::Vox { arm, asked }) => {
                // Switching off is never too late.
                if arm.on && asked.elapsed() > MESSAGE_FRESH {
                    continue;
                }
                if session.send(&SuiteEvent::VoxArm { arm }).is_err() {
                    return false;
                }
            }
            Ok(Request::Setup { request, asked }) => {
                if asked.elapsed() > MESSAGE_FRESH {
                    continue;
                }
                if session.send(&SuiteEvent::DecoderSetup { request }).is_err() {
                    return false;
                }
            }
            Ok(Request::Point { request, asked }) => {
                if asked.elapsed() > MESSAGE_FRESH {
                    continue;
                }
                if session.send(&SuiteEvent::PointRequest { request }).is_err() {
                    return false;
                }
            }
            Ok(Request::Tell { activity }) => {
                // An older station would not know what to do with it.
                if session.peer_api().supports(ApiVersion::ACTIVITY)
                    && activity.problem().is_none()
                    && session.send(&SuiteEvent::Activity { activity }).is_err()
                {
                    return false;
                }
            }
            Ok(Request::Picked { selection }) => {
                if session.peer_api().supports(ApiVersion::SELECTIONS)
                    && selection.problem().is_none()
                    && session
                        .send(&SuiteEvent::StationSelected { selection })
                        .is_err()
                {
                    return false;
                }
            }
            Ok(Request::ChangeMessage { radio, change }) => {
                let change = SuiteEvent::MessageChange { change };
                if let Some(radio) = radio {
                    others.send(&radio, &change);
                } else if session.send(&change).is_err() {
                    return false;
                }
            }
            Ok(Request::StopMessage { request_id }) => {
                let stop = SuiteEvent::MessageStop {
                    stop: MessageStop {
                        request_id,
                        client: String::new(),
                    },
                };
                // On whichever radio it is.
                for (_, other) in &mut others.links {
                    let _ = other.send(&stop);
                }
                if session.send(&stop).is_err() {
                    return false;
                }
            }
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => return true,
        }
    }
}

/// The name to log for a satellite an app reports as up at this moment: a
/// predicted position timed now, with its coverage and no path. A whole
/// predicted pass has a path and is not one.
fn satellite_up(notice: &MapNotice, now_ms: i64) -> Option<String> {
    let now = notice.utc_ms.is_some_and(|at| {
        at.checked_sub(now_ms)
            .is_some_and(|d| d.abs() <= OVERHEAD_MS)
    });
    (notice.layer == "satellite"
        && notice.predicted
        && now
        && notice.path.is_empty()
        && notice.footprint_km.is_some()
        && notice.problem().is_none())
    .then(|| logged_satellite(&notice.label))
    .flatten()
}

/// `AO-7` from a catalog name such as `OSCAR 7 (AO-7)`. Without such a
/// designator in brackets, the name before them: `ISS` from `ISS (ZARYA)`.
fn logged_satellite(label: &str) -> Option<String> {
    let label = label.trim().to_ascii_uppercase();
    let (before, designator) = match label.split_once('(') {
        Some((before, rest)) => (before.trim(), rest.split(')').next().unwrap_or("").trim()),
        None => (label.as_str(), ""),
    };
    let short = designator.split_once('-').is_some_and(|(letters, number)| {
        (1..=3).contains(&letters.len())
            && letters.bytes().all(|b| b.is_ascii_uppercase())
            && (1..=3).contains(&number.len())
            && number.bytes().all(|b| b.is_ascii_digit())
    });
    let name = if short { designator } else { before };
    let plain = name.bytes().all(|b| b == b' ' || b.is_ascii_graphic());
    (!name.is_empty() && name.len() <= 30 && plain).then(|| name.to_string())
}

/// What the station was last told about this log's uploads, sharing and
/// backup, and when.
#[derive(Default)]
struct Told {
    looked: Option<Instant>,
    said: Option<(Instant, Vec<HealthItem>)>,
}

impl Told {
    const LOOK_EVERY: Duration = Duration::from_secs(20);
    /// Said again unchanged, so the times stay true.
    const SAY_EVERY: Duration = Duration::from_secs(300);

    /// What to say now, if anything.
    fn due(&mut self, health: impl Fn(i64) -> Vec<HealthItem>) -> Option<Vec<HealthItem>> {
        if self.looked.is_some_and(|t| t.elapsed() < Self::LOOK_EVERY) {
            return None;
        }
        self.looked = Some(Instant::now());
        let items = health(desk::now_ms());
        let same = |a: &HealthItem, b: &HealthItem| {
            (&a.kind, a.waiting, a.review, &a.problem) == (&b.kind, b.waiting, b.review, &b.problem)
        };
        if self.said.as_ref().is_some_and(|(at, old)| {
            at.elapsed() < Self::SAY_EVERY
                && old.len() == items.len()
                && old.iter().zip(&items).all(|(a, b)| same(a, b))
        }) {
            return None;
        }
        if self.said.is_none() && items.is_empty() {
            return None;
        }
        self.said = Some((Instant::now(), items.clone()));
        Some(items)
    }
}

/// What the station was told about each upload service: how many contacts it
/// took and how many it refused.
#[derive(Default)]
struct Uploaded {
    looked: Option<Instant>,
    seen: Option<Vec<(String, usize, usize)>>,
}

impl Uploaded {
    /// A line for each service that took or refused contacts since the last
    /// look. The first look only counts.
    fn due(&mut self, status: impl Fn() -> Vec<desk::TargetView>) -> Vec<ActivityNotice> {
        if self.looked.is_some_and(|t| t.elapsed() < Told::LOOK_EVERY) {
            return Vec::new();
        }
        self.looked = Some(Instant::now());
        self.compare(&status(), desk::now_ms())
    }

    fn compare(&mut self, status: &[desk::TargetView], now_ms: i64) -> Vec<ActivityNotice> {
        let now: Vec<_> = status
            .iter()
            .map(|t| (t.name.clone(), t.sent, t.failed + t.conflicts))
            .collect();
        let Some(before) = self.seen.replace(now.clone()) else {
            return Vec::new();
        };
        let contacts = |n: usize| format!("{n} contact{}", if n == 1 { "" } else { "s" });
        let mut lines = Vec::new();
        for (name, sent, refused) in now {
            let Some((_, old_sent, old_refused)) = before.iter().find(|b| b.0 == name) else {
                continue;
            };
            if sent > *old_sent {
                let text = format!("{name} took {}", contacts(sent - old_sent));
                lines.push(line_for_station("upload", "done", &text, now_ms));
            }
            if refused > *old_refused {
                let text = format!("{name} refused {}", contacts(refused - old_refused));
                lines.push(line_for_station("upload", "failed", &text, now_ms));
            }
        }
        lines
    }
}

/// A line for the station's list of changes. It is cut to what fits.
pub fn line_for_station(kind: &str, state: &str, text: &str, now_ms: i64) -> ActivityNotice {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(ActivityNotice::MAX_TEXT)
        .collect();
    ActivityNotice {
        event_id: format!(
            "{kind} {state} {now_ms} {}",
            text.chars().take(20).collect::<String>()
        ),
        kind: kind.into(),
        state: state.into(),
        text,
        utc_ms: now_ms,
        source: CLIENT.into(),
        ..ActivityNotice::default()
    }
}

/// The stations of the radios that the logger does not use. Their apps report
/// contacts, drafts and spots there, and none of them is to be missed. These
/// stations are only asked to tune, for a scan that the operator started on
/// that radio, and for what the operator does on a second entry line.
#[derive(Default)]
struct Others {
    links: Vec<(SocketAddr, Session)>,
    radios: Vec<OtherRadio>,
}

/// A radio beside the one that the logger uses.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OtherRadio {
    pub name: String,
    pub freq_hz: u64,
    pub mode: String,
    /// It answers its station.
    pub answers: bool,
    pub transmits: bool,
    /// The radio whose dial it follows now.
    pub follows: Option<String>,
    /// Its station relays function-key messages.
    pub messages: bool,
    #[serde(skip)]
    at: Option<SocketAddr>,
}

impl From<&RadioReport> for OtherRadio {
    fn from(radio: &RadioReport) -> Self {
        Self {
            name: radio.name.clone(),
            freq_hz: radio.freq_hz,
            mode: radio.mode.clone(),
            answers: matches!(radio.state, RadioState::Receives | RadioState::Transmits),
            transmits: radio.state == RadioState::Transmits,
            follows: radio.follows.clone().filter(|_| radio.paused.is_none()),
            messages: false,
            at: radio.station,
        }
    }
}

impl Others {
    /// Follow the radios that run besides `own`.
    fn follow(&mut self, own: SocketAddr, radios: &[RadioReport]) {
        let wanted: Vec<SocketAddr> = radios
            .iter()
            .filter(|r| !r.this && !matches!(r.state, RadioState::Off | RadioState::Unsure))
            .filter_map(|r| r.station)
            .filter(|at| *at != own && at.ip().is_loopback())
            .collect();
        self.links.retain(|(at, _)| wanted.contains(at));
        for at in wanted {
            if self.links.iter().all(|(known, _)| *known != at) {
                if let Ok(StationLink::Live(session)) =
                    station_as(at, &crate::window::instance().title("fathomlogger"))
                {
                    self.links.push((at, session));
                }
            }
        }
        self.radios = radios
            .iter()
            .filter_map(|r| {
                let (_, session) = self.links.iter().find(|(at, _)| r.station == Some(*at))?;
                Some(OtherRadio {
                    messages: session.peer_api().supports(ApiVersion::MESSAGES),
                    ..OtherRadio::from(r)
                })
            })
            .collect();
    }

    /// Tune one of these radios. False when it is not there any more.
    fn tune(&mut self, name: &str, freq_hz: u64, mode: Option<String>, call: String) -> bool {
        let qsy = SuiteEvent::Qsy {
            freq_hz,
            mode,
            call,
        };
        self.send(name, &qsy)
    }

    /// Tell the station of the radio `name`. False when it is not there.
    fn send(&mut self, name: &str, event: &SuiteEvent) -> bool {
        let radio = self.radios.iter().find(|r| r.name == name);
        let Some(at) = radio.and_then(|r| r.at) else {
            return false;
        };
        let link = self.links.iter_mut().find(|(known, _)| *known == at);
        link.is_some_and(|(_, session)| session.send(event).is_ok())
    }

    /// The next thing that the log, the spot list or a message key takes.
    fn next(&mut self) -> Option<SuiteEvent> {
        let mut found = None;
        let radios = &mut self.radios;
        self.links.retain_mut(|(at, session)| {
            while found.is_none() {
                match session.recv_timeout(Duration::from_millis(1)) {
                    Ok(Some(
                        event @ (SuiteEvent::QsoLogged { .. }
                        | SuiteEvent::DraftRequest { .. }
                        | SuiteEvent::MessageState { .. }
                        | SuiteEvent::Spot { .. }),
                    )) => found = Some(event),
                    // The report comes only every few seconds.
                    Ok(Some(SuiteEvent::RigState { snapshot })) => {
                        if let Some(radio) = radios.iter_mut().find(|r| r.at == Some(*at)) {
                            radio.freq_hz = snapshot.freq_hz;
                            radio.mode = snapshot.mode;
                            radio.answers = snapshot.radio != "none";
                        }
                    }
                    // Otherwise about the other radio, or an answer to nobody.
                    Ok(Some(_)) => {}
                    Ok(None) => break,
                    Err(_) => return false,
                }
            }
            true
        });
        let links = &self.links;
        self.radios
            .retain(|r| links.iter().any(|(at, _)| r.at == Some(*at)));
        found
    }
}

/// Keep a link to the station of `radio` until `stop` is set. Contacts from
/// other apps go into the logbook through `desk`. `notify` hears every change.
pub fn run(
    radio: &ChosenRadio,
    bus: Arc<Mutex<Bus>>,
    requests: Receiver<Request>,
    desk: Arc<Desk>,
    stop: Arc<AtomicBool>,
    health: impl Fn(i64) -> Vec<HealthItem>,
    notify: impl Fn(Note),
) {
    let show = |bus: &mut Bus| {
        notify(Note::View(Box::new(bus.view().clone())));
        let decodes = bus.take_unsaid();
        if !decodes.is_empty() {
            notify(Note::Decodes(decodes));
        }
    };
    let mut last = radio.addr();
    let mut uploaded = Uploaded::default();
    while !stop.load(Ordering::Relaxed) {
        let chosen = radio.name();
        let at = radio.station();
        if at.as_ref().is_ok_and(|at| *at != last) {
            // What was asked for was meant for the radio before.
            while requests.try_recv().is_ok() {}
        }
        let link = at.ok().and_then(|at| {
            last = at;
            station_as(at, &crate::window::instance().title("fathomlogger")).ok()
        });
        if let Some(StationLink::Live(mut session)) = link {
            let mut others = Others::default();
            // Lookups can take a while, so each has a thread of its own.
            let (answered, answers) = std::sync::mpsc::channel::<Answer>();
            {
                let mut b = lock(&bus);
                b.set_connected(true, desk::now_ms());
                b.set_messages(session.peer_api().supports(ApiVersion::MESSAGES));
                b.view.fills = session.peer_api().supports(ApiVersion::DECODER_SETUP);
                show(&mut b);
            }
            // A 1.0 station has no diagnostics, so its peers stay unknown.
            let diagnostics = session.peer_api().supports(ApiVersion::DIAGNOSTICS);
            let mut asked: Option<Instant> = None;
            let mut told = session
                .peer_api()
                .supports(ApiVersion::APP_HEALTH)
                .then(Told::default);
            let tells = session.peer_api().supports(ApiVersion::ACTIVITY);
            let contests = session.peer_api().supports(ApiVersion::CONTEST);
            // Without a contest there is nothing to say at the start.
            let mut said = (ContestState::default(), Instant::now());
            let marks = session.peer_api().supports(ApiVersion::BAND_MARKERS);
            let mut marked = (BandMarkers::default(), Instant::now());
            // Spots that arrived and are not shown yet, and since when.
            let mut burst: Option<Instant> = None;
            loop {
                if !send_requests(&mut session, &mut others, &requests) {
                    break;
                }
                if stop.load(Ordering::Relaxed) || radio.name() != chosen {
                    let _ = session.send(&SuiteEvent::Bye {
                        client: CLIENT.into(),
                    });
                    break;
                }
                if diagnostics && asked.is_none_or(|t| t.elapsed() >= DIAGNOSTICS_EVERY) {
                    let ask = SuiteEvent::DiagnosticsRequest {
                        client: CLIENT.into(),
                    };
                    if session.send(&ask).is_err() {
                        break;
                    }
                    asked = Some(Instant::now());
                }
                let state = lock(&bus).contest.clone();
                let again = said.1.elapsed() >= CONTEST_EVERY && state != ContestState::default();
                if contests && (state != said.0 || again) {
                    said = (state.clone(), Instant::now());
                    if session.send(&SuiteEvent::ContestState { state }).is_err() {
                        break;
                    }
                }
                if marks && marked.1.elapsed() >= MARKERS_LEAST {
                    let list = lock(&bus).markers();
                    let again = marked.1.elapsed().as_millis() >= BandMarkers::REPEAT_MS.into()
                        && !list.markers.is_empty();
                    if list != marked.0 || again {
                        marked = (list.clone(), Instant::now());
                        if session.send(&SuiteEvent::BandMarkers { list }).is_err() {
                            break;
                        }
                    }
                }
                let sent = answers.try_iter().all(|(event, said)| {
                    if let Some(text) = said {
                        notify(Note::Logged(text));
                    }
                    session.send(&event).is_ok()
                });
                if !sent {
                    break;
                }
                if let Some(items) = told.as_mut().and_then(|t| t.due(&health)) {
                    if session.send(&SuiteEvent::AppHealth { items }).is_err() {
                        break;
                    }
                }
                if tells {
                    let lines = uploaded.due(|| desk.sync_status().unwrap_or_default());
                    let told = lines
                        .into_iter()
                        .all(|activity| session.send(&SuiteEvent::Activity { activity }).is_ok());
                    if !told {
                        break;
                    }
                }
                let wait = if burst.is_some() {
                    BURST_QUIET
                } else if lock(&bus).by_hand() {
                    HELD_TICK
                } else {
                    TICK
                };
                let next = match others.next() {
                    Some(event) => Ok(Some(event)),
                    None => session.recv_timeout(wait),
                };
                if lock(&bus).view.radios != others.radios {
                    let mut b = lock(&bus);
                    b.view.radios.clone_from(&others.radios);
                    show(&mut b);
                }
                let event = match next {
                    Ok(Some(event)) => event,
                    Ok(None) => {
                        let mut b = lock(&bus);
                        b.tick(desk::now_ms());
                        keep_heard(&mut b, &desk);
                        let waiting = burst.take().is_some();
                        if b.expire(desk::now_ms()) || waiting {
                            mark_dupes(&mut b, &desk);
                            show(&mut b);
                        }
                        continue;
                    }
                    Err(_) => break,
                };
                if let SuiteEvent::LookupRequest { request } = event {
                    let (desk, answered) = (Arc::clone(&desk), answered.clone());
                    thread::spawn(move || {
                        let answer = desk.answer(&request);
                        let _ = answered.send((SuiteEvent::LookupAnswer { answer }, None));
                    });
                    continue;
                }
                if let SuiteEvent::LogRequest { request } = event {
                    let (desk, answered) = (Arc::clone(&desk), answered.clone());
                    let contest = lock(&bus).in_contest();
                    thread::spawn(move || {
                        let answer = desk.page.answer(&desk, contest, &request);
                        let said = match &answer.added {
                            Some(LogAdded::Saved(text)) => {
                                Some(format!("Logged from the station's page: {text}"))
                            }
                            _ => None,
                        };
                        let _ = answered.send((SuiteEvent::LogAnswer { answer }, said));
                    });
                    continue;
                }
                if let SuiteEvent::Diagnostics { report } = &event {
                    others.follow(last, &report.radios);
                    let mine = desk.own_calls();
                    lock(&bus).set_mine(mine);
                }
                if let Some(said) = desk.ingest(&event) {
                    notify(Note::Logged(said));
                }
                // Read before locking: a rebuild after a new contact scans the log.
                let hunted = desk.hunted().ok();
                let mut b = lock(&bus);
                let now = desk::now_ms();
                let renewed = hunted.is_some_and(|h| b.set_hunted(h, now));
                let changed = b.apply(&event, now);
                b.tick(now);
                keep_heard(&mut b, &desk);
                if changed || renewed {
                    if matches!(event, SuiteEvent::Spot { .. } | SuiteEvent::Decode { .. })
                        && burst.get_or_insert_with(Instant::now).elapsed() < BURST_MOST
                    {
                        continue;
                    }
                    if burst.take().is_some() {
                        mark_dupes(&mut b, &desk);
                    }
                    show(&mut b);
                }
            }
            let mut b = lock(&bus);
            b.set_connected(false, desk::now_ms());
            keep_heard(&mut b, &desk);
            show(&mut b);
        }
        {
            let mut b = lock(&bus);
            if b.expire(desk::now_ms()) {
                mark_dupes(&mut b, &desk);
                show(&mut b);
            }
        }
        // Absent or dropped: wait, but notice a stop quickly.
        let until = Instant::now() + RETRY;
        while Instant::now() < until && !stop.load(Ordering::Relaxed) && radio.name() == chosen {
            thread::sleep(TICK);
        }
    }
}

/// A report that says nothing, for tests.
#[cfg(test)]
pub fn empty_report() -> fathomlogger_ipc::StationReport {
    let SuiteEvent::Diagnostics { report } = tests::report(&[]) else {
        unreachable!("it is a report");
    };
    *report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stationpage::PageLog;
    use fathomlogger_core::WorkedSet;
    use fathomlogger_ipc::{
        BandMarker, CatHealth, ClientReport, DraftRequest, QsoNotice, RigSnapshot, Server,
        SpotNotice, StationReport,
    };
    use fathomlogger_ipc::{LogAsk, LogEntry, LogRequest, SignalAt};
    use std::sync::mpsc;

    fn spot(call: &str, freq_hz: u64, utc_ms: i64) -> SuiteEvent {
        SuiteEvent::Spot {
            spot: SpotNotice {
                call: call.into(),
                freq_hz,
                mode: "CW".into(),
                snr: 12,
                grid: String::new(),
                comment: "CQ".into(),
                peer: SuitePeer::FathomCw,
                event_id: String::new(),
                utc_ms: Some(utc_ms),
            },
        }
    }

    #[test]
    fn a_site_is_heard_only_while_it_is_on_and_takes_its_spots_along() {
        let now = 3 * SPOT_WINDOW_MS;
        let row = |id: i64, call: &str, ago_ms: i64| {
            serde_json::json!({ "id": id, "activator": call, "frequency_khz": 14_044 + id, "mode": "CW",
                "reference": "KFF-9998", "reference_name": "Example Ridge", "spot_time": (now - ago_ms) / 1_000 })
        };
        let rows = vec![row(1, "K1ABC", 0), row(2, "W1AMXY", 2 * SPOT_WINDOW_MS)];
        let mut seen = Default::default();
        let mut update = |rows| crate::flora::update(rows, &mut seen, now);
        let mut bus = Bus::new(false);
        assert!(!bus.site_spots(SpotSource::Wwff, update(rows.clone()), now));
        assert!(bus.view.spots.is_empty());
        bus.set_flora(true);
        assert!(bus.site_spots(SpotSource::Wwff, update(vec![]), now));
        assert!(bus.site_spots(SpotSource::Wwff, update(rows), now));
        let shown: Vec<_> = bus.view.spots.iter().map(|s| s.call.as_str()).collect();
        assert_eq!(shown, ["K1ABC"], "an old report is left out");
        assert_eq!(bus.view.spots[0].sources, ["wwff"]);
        // The park site says nothing about this one.
        bus.set_parks(true);
        assert!(bus.site_spots(SpotSource::Pota, crate::parks::Update::default(), now));
        assert_eq!(bus.view.spots.len(), 1);
        bus.set_flora(false);
        assert!(bus.view.spots.is_empty());
    }

    #[test]
    fn each_service_says_what_it_took_and_refused() {
        let at = |sent, failed| desk::TargetView {
            target: fathomlogger_core::SyncTarget::Lotw,
            name: "LoTW".into(),
            takes: String::new(),
            on: true,
            waiting: 0,
            sent,
            failed,
            conflicts: 0,
            last_error: Some("the password of N0CALL".into()),
        };
        let mut uploaded = Uploaded::default();
        let mut said = |sent, failed| -> Vec<(String, String)> {
            let lines = uploaded.compare(&[at(sent, failed)], 5);
            assert!(lines.iter().all(|l| l.problem().is_none()));
            lines.into_iter().map(|l| (l.state, l.text)).collect()
        };
        assert_eq!(said(500, 2), []);
        assert_eq!(said(500, 2), []);
        assert_eq!(
            said(503, 3),
            [
                ("done".to_string(), "LoTW took 3 contacts".to_string()),
                ("failed".into(), "LoTW refused 1 contact".into())
            ]
        );
        // Sent again after a change is not a loss.
        assert_eq!(said(501, 0), []);
        let long = line_for_station("alert", "spotted", &"x\n".repeat(300), 5);
        assert_eq!(long.problem(), None);
    }

    #[test]
    fn what_this_window_sees_is_kept_only_while_history_is_on() {
        let decode = |to: &str, id: &str| SuiteEvent::Decode {
            decode: DecodeNotice {
                event_id: id.into(),
                utc_ms: 5_000,
                program: "decoder".into(),
                message: format!("{to} K1ABC FN31"),
                mode: "FT8".into(),
                freq_hz: 14_075_000,
                call: "K1ABC".into(),
                to: to.into(),
                ..DecodeNotice::default()
            },
        };
        let rig = SuiteEvent::RigState {
            snapshot: RigSnapshot {
                freq_hz: 14_074_000,
                mode: "USB".into(),
                radio: "sim".into(),
                ..RigSnapshot::default()
            },
        };
        let mut bus = Bus::new(false);
        bus.set_mine(vec!["N0CALL".into()]);
        bus.set_connected(true, 0);
        bus.apply(&rig, 0);
        bus.apply(&decode("N0CALL", "1"), 5_000);
        bus.tick(60_000);
        assert!(bus.happened.is_empty());

        // The radio is where it was before history was turned on.
        bus.set_history(true, 60_000);
        bus.apply(&decode("N0CALL", "2"), 65_000);
        bus.apply(&decode("K1ABD", "3"), 65_000);
        bus.tick(70_000);
        let kinds = |bus: &Bus| -> Vec<String> {
            let rows = bus.happened.iter();
            rows.map(|h| format!("{} {}", h.kind, h.comment)).collect()
        };
        assert_eq!(
            kinds(&bus),
            [
                "message Heard: N0CALL K1ABC FN31",
                "frequency The radio stayed here"
            ]
        );
        bus.set_history(false, 80_000);
        bus.set_connected(false, 90_000);
        assert!(bus.happened.is_empty());
    }

    pub(super) fn report(peers: &[SuitePeer]) -> SuiteEvent {
        let client = |peer: &SuitePeer| ClientReport {
            client: peer.as_str().into(),
            peer: *peer,
            version: "0".into(),
            api: ApiVersion::CURRENT,
            health: Vec::new(),
        };
        SuiteEvent::Diagnostics {
            report: Box::new(StationReport {
                interlocks: Vec::new(),
                extras: None,
                api: ApiVersion::CURRENT,
                version: "0".into(),
                uptime_ms: 0,
                armed: false,
                max_key_ms: 0,
                watchdog_trips: 0,
                radio_reason: String::new(),
                cat: CatHealth::default(),
                rig: RigSnapshot::default(),
                lease: None,
                clients: peers.iter().map(client).collect(),
                audio: Vec::new(),
                audio_fault: None,
                clock: None,
                tracking: None,
                setup: None,
                rotator: None,
                tx_stopped: false,
                pointing: None,
                forwards: Vec::new(),
                decoders: Vec::new(),
                events: Vec::new(),
                radios: Vec::new(),
                second: None,
                meters: None,
                amplifier: None,
            }),
        }
    }

    fn rig(radio: &str, freq_hz: u64) -> SuiteEvent {
        SuiteEvent::RigState {
            snapshot: RigSnapshot {
                owner: SuitePeer::Station,
                freq_hz,
                mode: "CW".into(),
                radio: radio.into(),
                ..RigSnapshot::default()
            },
        }
    }

    #[test]
    fn spots_say_what_they_would_add_until_the_log_has_it() {
        let mut bus = Bus::new(true);
        let mut event = spot("K1ABC", 14_025_000, 1_000);
        if let SuiteEvent::Spot { spot } = &mut event {
            spot.grid = "FN31".into();
        }
        assert!(bus.apply(&event, 1_000));
        assert_eq!(bus.view().spots[0].grid.as_deref(), Some("FN31"));
        assert_eq!(bus.view().spots[0].needs, ["new grid"]);
        bus.mark_dupes(&[true]);

        let mut worked = WorkedSet::default();
        worked.grids.insert("FN31".into());
        assert!(bus.set_hunted(Arc::new(worked.clone().into()), 2_000));
        let row = &bus.view().spots[0];
        assert!(row.needs.is_empty(), "{row:?}");
        // The rebuild keeps the row's dupe flag.
        assert!(row.dupe);
        // The same set again changes nothing.
        assert!(!bus.set_hunted(Arc::new(worked.into()), 2_000));
    }

    #[test]
    fn a_looked_up_home_places_a_spot_that_gave_no_grid() {
        let mut bus = Bus::new(true);
        let grid = Grid::parse("FN32").ok();
        let home = Home {
            grid,
            ..Home::default()
        };
        bus.set_homes(Arc::new(move |_| Some(home.clone())));
        assert!(bus.apply(&spot("K1ABC", 14_025_000, 1_000), 1_000));
        let row = &bus.view().spots[0];
        assert_eq!((&row.grid, &row.log_grid), (&None, &None));
        assert_eq!(row.lookup_grid.as_deref(), Some("FN32"));
        // It is a guess, so it is no grid to work.
        assert!(row.needs.is_empty(), "{row:?}");
        let mut told = spot("K1ABD", 14_035_000, 1_000);
        if let SuiteEvent::Spot { spot } = &mut told {
            spot.grid = "FN31".into();
        }
        assert!(bus.apply(&told, 1_000));
        let own = bus.view().spots.iter().find(|s| s.call == "K1ABD");
        assert_eq!(own.unwrap().lookup_grid, None);
    }

    #[test]
    fn a_decode_fills_its_row_and_the_decoder_says_what_it_does() {
        let mut bus = Bus::new(true);
        let mut heard = DecodeNotice {
            event_id: "d1".into(),
            utc_ms: 1_000,
            program: "one".into(),
            message: "N0CALL K1ABC FN31".into(),
            mode: "FT8".into(),
            freq_hz: 14_075_200,
            dial_hz: 14_074_000,
            snr: -11,
            dt_ms: 200,
            call: "K1ABC".into(),
            to: "N0CALL".into(),
            grid: "FN31".into(),
            ..DecodeNotice::default()
        };
        let say = |bus: &mut Bus, d: &DecodeNotice| {
            bus.apply(&SuiteEvent::Decode { decode: d.clone() }, 2_000)
        };
        let mut plain = spot("K1ABC", 14_075_200, 1_000);
        if let SuiteEvent::Spot { spot } = &mut plain {
            spot.mode = "FT8".into();
        }
        bus.apply(&plain, 2_000);
        assert!(say(&mut bus, &heard));
        let [row] = &bus.view().spots[..] else {
            panic!("one station, one row")
        };
        let d = row.decode.as_ref().unwrap();
        assert_eq!(
            (d.audio_hz, d.snr, d.to.as_str()),
            (Some(1_200), -11, "N0CALL")
        );
        assert_eq!(
            (row.grid.as_deref(), &row.needs[..]),
            (Some("FN31"), &["new grid".to_string()][..])
        );
        assert_eq!(row.reporter, "one");

        // Free text has no row, and an old message sent again is not news.
        heard.call.clear();
        heard.message = "TNX BOB 73 GL".into();
        say(&mut bus, &heard);
        heard.repeated = true;
        say(&mut bus, &heard);
        assert_eq!((bus.view().spots.len(), bus.take_unsaid().len()), (1, 2));
        assert_eq!(
            (bus.take_unsaid().len(), bus.recent_decodes().len()),
            (0, 2)
        );

        // A beacon is listed too.
        let beacon = DecodeNotice {
            mode: "WSPR".into(),
            call: "K1ABD".into(),
            message: "K1ABD FN31 23".into(),
            power_dbm: Some(23),
            freq_hz: 14_097_100,
            repeated: false,
            ..heard
        };
        say(&mut bus, &beacon);
        assert_eq!(bus.view().spots.len(), 2);

        let mut state = fathomlogger_ipc::DecoderState {
            program: "one".into(),
            dx_call: "<K1ABC>".into(),
            transmitting: true,
            ..Default::default()
        };
        let tell = |bus: &mut Bus, s: &fathomlogger_ipc::DecoderState| {
            bus.apply(&SuiteEvent::DecoderState { state: s.clone() }, 2_000)
        };
        assert!(tell(&mut bus, &state));
        assert!(!tell(&mut bus, &state));
        assert_eq!(bus.view().decoders[0].dx_call, "K1ABC");
        state.closed = true;
        assert!(tell(&mut bus, &state) && bus.view().decoders.is_empty());
        // With bus spots off, nothing is taken in.
        bus.set_spots(false);
        assert!(!say(&mut bus, &beacon) && bus.recent_decodes().is_empty());
    }

    #[test]
    fn a_decoder_is_filled_in_only_when_it_is_there_and_not_set_to_transmit() {
        let mut bus = Bus::new(true);
        bus.set_connected(true, 0);
        let mut state = fathomlogger_ipc::DecoderState {
            program: "WSJT-X".into(),
            dial_hz: 14_074_000,
            mode: "FT8".into(),
            ..fathomlogger_ipc::DecoderState::default()
        };
        let tell = |bus: &mut Bus, state: &fathomlogger_ipc::DecoderState| {
            let state = state.clone();
            bus.apply(&SuiteEvent::DecoderState { state }, 1_000);
        };
        let ask = |bus: &Bus| bus.decoder_setup("d1".into(), "WSJT-X", "k1abc", "FN31");
        assert!(ask(&bus).unwrap_err().contains("not running"));
        tell(&mut bus, &state);
        assert!(ask(&bus).unwrap_err().contains("1.12"));
        bus.view.fills = true;
        assert_eq!(ask(&bus).unwrap().call, "K1ABC");
        state.tx_enabled = true;
        tell(&mut bus, &state);
        assert!(ask(&bus).unwrap_err().contains("set to transmit"));
    }

    #[test]
    fn the_cards_the_station_plays_on_are_known_while_it_is_there() {
        let mut bus = Bus::new(true);
        bus.set_connected(true, 0);
        let mut tell = |device: &str, direction| {
            let audio = fathomlogger_ipc::AudioMeta {
                device: device.into(),
                direction,
                sample_rate_hz: 48_000,
                channels: 1,
                sample_format: "f32".into(),
            };
            bus.apply(&SuiteEvent::Audio { audio }, 1_000);
        };
        use fathomlogger_ipc::AudioDirection::{Capture, Playback};
        tell("rig out", Playback);
        tell("rig out", Playback);
        tell("rig in", Capture);
        assert_eq!(bus.station_out(), ["rig out"]);
        bus.set_connected(false, 0);
        assert!(bus.station_out().is_empty());
    }

    #[test]
    fn a_country_file_marks_new_entities_and_zones() {
        let csv = "K,United States,291,NA,5,8,37.6,91.87,5.0,K W;\n\
                   VE,Canada,1,NA,4,9,44.35,78.75,5.0,VE;\n";
        let countries = Arc::new(Countries::parse(csv).unwrap());
        let mut bus = Bus::new(true);
        let hear = |bus: &mut Bus, call: &str, hz: u64| {
            bus.take_in(
                Spot {
                    source: SpotSource::TelnetDxCluster,
                    spotter: "VE3/N0CALL-#".into(),
                    call: fathomlogger_core::Callsign::parse(call).unwrap(),
                    freq_hz: hz,
                    mode: None,
                    comment: String::new(),
                    spotted_at_ms: 1_000,
                    dxcc: None,
                    entity: None,
                    continent: None,
                    state: None,
                    home: None,
                    grid: None,
                    cqz: None,
                    ituz: None,
                    cq_country: None,
                    iota: None,
                    activations: Vec::new(),
                },
                1_000,
            );
        };
        let needs = |bus: &Bus, call: &str| -> Vec<String> {
            let row = bus.view().spots.iter().find(|row| row.call == call);
            row.unwrap().needs.iter().map(ToString::to_string).collect()
        };
        hear(&mut bus, "K1ABC", 14_025_000);
        assert!(needs(&bus, "K1ABC").is_empty());
        // The file reaches spots already in the list, and later ones.
        assert!(bus.set_countries(Some(countries), 1_000));
        assert_eq!(needs(&bus, "K1ABC"), ["new entity", "new zone"]);
        let row = &bus.view().spots[0];
        assert_eq!(row.reporter_continent.as_deref(), Some("NA"));
        assert_eq!((row.cq_zone, row.reporter_zone), (Some(5), Some(4)));
        assert_eq!((row.itu_zone, row.prefix.as_deref()), (Some(8), Some("K1")));
        hear(&mut bus, "VE/N0CALL", 14_030_000);
        hear(&mut bus, "K1AMXT/MM", 14_035_000);
        let mut worked = WorkedSet::default();
        worked.dxcc.insert(291);
        worked.zones.extend([4, 5]);
        bus.set_hunted(Arc::new(worked.into()), 1_000);
        assert!(needs(&bus, "K1ABC").is_empty());
        assert_eq!(needs(&bus, "VE/N0CALL"), ["new entity"]);
        assert!(needs(&bus, "K1AMXT/MM").is_empty());
        assert!(bus.set_countries(None, 1_000));
        assert!(needs(&bus, "VE/N0CALL").is_empty());
    }

    #[test]
    fn a_picked_contact_waits_once_for_review() {
        let ask = |id: &str, call: &str| SuiteEvent::DraftRequest {
            request: DraftRequest {
                request_id: id.into(),
                call: call.into(),
                freq_hz: 7_030_100,
                mode: "CW".into(),
                utc_ms: Some(5_000),
                note: "CQ DE K1ABC K".into(),
                client: "fathomcw".into(),
                ..DraftRequest::default()
            },
        };
        // Spots are off: the operator asked for this one.
        let mut bus = Bus::new(false);
        assert!(bus.apply(&ask("d1", "K1ABC"), 9_000));
        assert!(!bus.apply(&ask("d1", "K1ABC"), 9_500), "a retry");
        assert!(!bus.apply(&ask("d2", "not a call"), 9_500));
        let row = &bus.view().drafts[0];
        assert_eq!(
            (
                row.spot.call.as_str(),
                row.spot.mhz.as_str(),
                row.spot.heard_ms
            ),
            ("K1ABC", mhz_string(7_030_100).as_str(), 5_000)
        );
        assert!(bus.view().spots.is_empty());
        bus.drop_draft("fathomcw/d1");
        assert!(bus.view().drafts.is_empty());
        assert!(!bus.apply(&ask("d1", "K1ABC"), 9_900), "still a retry");
        for n in 0..12 {
            bus.apply(&ask(&format!("n{n}"), "K1ABC"), 10_000);
        }
        assert_eq!(bus.view().drafts.len(), MAX_DRAFTS);
    }

    #[test]
    fn peers_rig_and_spots_follow_the_events() {
        let mut bus = Bus::new(false);
        bus.set_connected(true, 0);
        assert!(bus.apply(
            &report(&[
                SuitePeer::FathomLogger,
                SuitePeer::FathomCw,
                SuitePeer::FathomCw,
                SuitePeer::FathomDigital
            ]),
            0
        ));
        assert_eq!(bus.view().peers, ["fathomcw", "fathomdigital"]);
        assert_eq!(bus.view().clock, None);

        // A GPS square is shown only while the receiver knows where it is.
        let told = |grid: &str, fixed| SuiteEvent::StationGrid {
            grid: grid.into(),
            fixed,
        };
        assert!(bus.apply(&told("FN31pr", true), 0));
        assert_eq!(bus.view().gps_grid.as_deref(), Some("FN31pr"));
        assert!(!bus.apply(&told("FN31pr", true), 0), "nothing changed");
        bus.apply(&told("FN31pr", false), 0);
        assert_eq!(bus.view().gps_grid, None);
        bus.apply(&told("here", true), 0);
        assert_eq!(bus.view().gps_grid, None);

        // The clock is shown to a tenth of a second.
        let mut timed = report(&[]);
        if let SuiteEvent::Diagnostics { report } = &mut timed {
            report.clock = Some(fathomlogger_ipc::ClockReport {
                source: fathomlogger_ipc::ClockSource::Gps,
                offset_ms: Some(-1_249),
                ..Default::default()
            });
        }
        bus.apply(&timed, 0);
        let clock = bus.view().clock.as_ref().unwrap();
        assert_eq!((clock.source, clock.offset_ms), ("gps", Some(-1_200)));

        // No radio open: nothing to tune.
        bus.apply(&rig("none", 0), 0);
        assert!(!bus.can_qsy());
        assert!(bus.apply(&rig("rigctld", 14_025_000), 0));
        assert!(bus.can_qsy());
        assert_eq!(bus.view().owner.as_deref(), Some("fathom-stationd"));
        let stale = SuiteEvent::CatHealth {
            health: CatHealth {
                radio: "rigctld".into(),
                answering: false,
                last_answer_ms: None,
                stale: true,
            },
        };
        assert!(bus.apply(&stale, 0));
        assert!(bus.view().rig.as_ref().unwrap().stale);

        // Spots are off by default.
        assert!(!bus.apply(&spot("K1ABC", 14_025_000, 1_000), 1_000));
        assert!(bus.view().spots.is_empty());
        bus.set_spots(true);
        assert!(bus.apply(&spot("K1ABC", 14_025_000, 1_000), 1_000));
        assert!(bus.apply(&spot("K1ABC", 14_025_300, 2_000), 2_000));
        assert!(bus.apply(&spot("W1AMXY", 7_030_000, 3_000), 3_000));
        let spots = &bus.view().spots;
        assert_eq!(spots.len(), 2);
        assert_eq!(spots[0].call, "W1AMXY");
        assert_eq!(spots[1].freq_hz, 14_025_300);
        assert_eq!(spots[1].band.as_deref(), Some("20M"));
        assert_eq!(spots[1].sources, ["suite"]);
        assert_eq!(spots[1].reporter, "fathomcw");

        assert!(bus.expire(1_000 + SPOT_WINDOW_MS + 1_500));
        assert_eq!(bus.view().spots.len(), 1);

        bus.set_connected(false, 0);
        assert!(bus.view().peers.is_empty() && bus.view().rig.is_none());
        assert!(!bus.can_qsy());
        bus.set_spots(false);
        assert!(bus.view().spots.is_empty());
    }

    fn welcome(server: &Server) -> Session {
        let mut session = server.accept().unwrap();
        let hello = session.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(hello, Some(SuiteEvent::Hello { .. })), "{hello:?}");
        session
            .send(&SuiteEvent::Welcome {
                version: fathomlogger_ipc::VERSION.into(),
                api: Some(ApiVersion::CURRENT),
            })
            .unwrap();
        session
    }

    fn usual(addr: SocketAddr) -> ChosenRadio {
        ChosenRadio::open(None, SuitePeer::FathomLogger).usual(addr)
    }

    fn wait_for(notes: &Receiver<Note>, what: impl Fn(&Note) -> bool) -> Note {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Ok(note) = notes.recv_timeout(Duration::from_millis(100)) {
                if what(&note) {
                    return note;
                }
            }
        }
        panic!("timed out waiting for a note");
    }

    #[test]
    fn the_station_hears_of_the_records_when_they_change() {
        let item = |waiting| HealthItem {
            kind: "uploads".into(),
            waiting,
            ..HealthItem::default()
        };
        let mut told = Told::default();
        let mut look = |items: &[HealthItem]| {
            told.looked = None;
            told.due(|_| items.to_vec())
        };
        assert_eq!(look(&[]), None);
        assert!(look(&[item(1)]).is_some());
        assert_eq!(look(&[item(1)]), None);
        assert!(look(&[item(2)]).is_some());
        // Nothing left to say takes back the last one.
        assert_eq!(look(&[]), Some(Vec::new()));
        assert!(told.due(|_| panic!("asked again at once")).is_none());
    }

    #[test]
    fn contacts_and_spots_at_another_radio_are_taken_and_nothing_else() {
        let main = Server::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let second = Server::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let (own, at) = (main.local_addr().unwrap(), second.local_addr().unwrap());
        let radio = |station, this, state| RadioReport {
            name: if this { "Main" } else { "Second" }.into(),
            station: Some(station),
            this,
            state,
            ..RadioReport::default()
        };
        let list = |state| {
            [
                radio(own, true, RadioState::Receives),
                radio(at, false, state),
            ]
        };
        let answers = thread::spawn(move || {
            let mut station = welcome(&second);
            station.send(&rig("rigctld", 7_030_000)).unwrap();
            station
                .send(&spot("K1ABC", 7_030_000, desk::now_ms()))
                .unwrap();
            station
        });
        let mut others = Others::default();
        others.follow(own, &list(RadioState::Off));
        assert!(others.links.is_empty() && others.radios.is_empty());
        others.follow(own, &list(RadioState::Receives));
        // Once, however often it is listed.
        others.follow(own, &list(RadioState::Receives));
        assert_eq!((others.links.len(), others.radios.len()), (1, 1));
        let mut station = answers.join().unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        let got = loop {
            assert!(Instant::now() < until, "no event");
            if let Some(event) = others.next() {
                break event;
            }
        };
        assert!(matches!(got, SuiteEvent::Spot { .. }), "{got:?}");
        assert!(others.next().is_none());
        let there = &others.radios[0];
        assert_eq!((there.freq_hz, there.answers), (7_030_000, true));

        // A scan on that radio asks its own station.
        assert!(!others.tune("Third", 7_024_000, None, "K1ABC".into()));
        assert!(others.tune("Second", 7_024_000, Some("CW".into()), "K1ABC".into()));
        let asked = station.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(
            matches!(
                asked,
                Some(SuiteEvent::Qsy {
                    freq_hz: 7_024_000,
                    ..
                })
            ),
            "{asked:?}"
        );
        // A message key of the second entry line goes there too, and what
        // became of it comes back.
        let mut bus = Bus::new(false);
        bus.set_connected(true, 0);
        bus.view.radios.clone_from(&others.radios);
        let key = |bus: &Bus, name| {
            bus.message_request(Some(name), "m1".into(), MessageKind::Cw, "TU", "F3", None)
        };
        assert_eq!(key(&bus, "Third"), Err(MessageSent::NoStation));
        let request = key(&bus, "Second").unwrap();
        assert!(others.send("Second", &SuiteEvent::MessageRequest { request }));
        let asked = station.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(asked, Some(SuiteEvent::MessageRequest { .. })));
        bus.asked("m1");
        let state = fathomlogger_ipc::MessageState {
            request_id: "m1".into(),
            phase: MessagePhase::Sent,
            ..fathomlogger_ipc::MessageState::default()
        };
        station.send(&SuiteEvent::MessageState { state }).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while !others.next().is_some_and(|event| bus.apply(&event, 0)) {
            assert!(Instant::now() < until, "nothing became of it");
        }
        assert_eq!(
            bus.view().message.as_ref().unwrap().phase,
            MessagePhase::Sent
        );

        // A stop goes to every radio, and a message for a lost one nowhere.
        let mut session = {
            let answers = thread::spawn(move || welcome(&main));
            let Ok(StationLink::Live(session)) = station_as(own, "test") else {
                panic!("no station");
            };
            (session, answers.join().unwrap())
        };
        let (requests, waiting) = std::sync::mpsc::channel();
        requests
            .send(Request::StopMessage {
                request_id: String::new(),
            })
            .unwrap();
        requests
            .send(Request::Message {
                radio: Some("Third".into()),
                request: MessageRequest::default(),
                asked: Instant::now(),
            })
            .unwrap();
        assert!(send_requests(&mut session.0, &mut others, &waiting));
        for at in [&mut session.1, &mut station] {
            let heard = at.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(matches!(heard, Some(SuiteEvent::MessageStop { .. })));
        }
        let more = session.1.recv_timeout(Duration::from_millis(100));
        assert!(matches!(more, Ok(None)), "{more:?}");

        drop(station);
        thread::sleep(Duration::from_millis(50));
        assert!(others.next().is_none());
        assert!(others.links.is_empty() && others.radios.is_empty());
    }

    #[test]
    fn the_link_stores_contacts_shows_peers_and_sends_only_what_the_page_asks() {
        let dir = std::env::temp_dir().join(format!("fathomlogger-bus-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let desk = Arc::new(Desk::open(&dir.join("log.sqlite")).unwrap());
        let server = Server::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = server.local_addr().unwrap();
        let bus = Arc::new(Mutex::new(Bus::new(true)));
        let stop = Arc::new(AtomicBool::new(false));
        let (requests, asked) = mpsc::channel();
        let (tell, notes) = mpsc::channel();
        let link = {
            let (bus, desk, stop) = (bus.clone(), desk.clone(), stop.clone());
            thread::spawn(move || {
                let own = desk.clone();
                run(
                    &usual(addr),
                    bus,
                    asked,
                    desk,
                    stop,
                    move |now| own.health(now),
                    move |note| {
                        let _ = tell.send(note);
                    },
                )
            })
        };

        let mut station = welcome(&server);
        wait_for(&notes, |n| matches!(n, Note::View(v) if v.connected));
        let first = station.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(
            matches!(first, Some(SuiteEvent::DiagnosticsRequest { .. })),
            "{first:?}"
        );
        station.send(&report(&[SuitePeer::FathomCw])).unwrap();
        station.send(&rig("rigctld", 14_025_000)).unwrap();
        wait_for(
            &notes,
            |n| matches!(n, Note::View(v) if v.peers == ["fathomcw"] && v.owner.is_some()),
        );

        // Just now, so the spot below falls inside the dupe window.
        let (date, time) = desk::now();
        let contact = SuiteEvent::QsoLogged {
            qso: QsoNotice {
                call: "K1ABC".into(),
                freq_hz: 14_025_000,
                mode: "CW".into(),
                grid: "FN31".into(),
                time_on: format!("{} {}", date.to_adif(), time.to_adif()),
                rst_sent: "599".into(),
                rst_rcvd: "579".into(),
                adif: String::new(),
                event_id: "cw-1".into(),
                utc_ms: Some(desk::now_ms()),
            },
        };
        station.send(&contact).unwrap();
        station.send(&contact).unwrap();
        let said = wait_for(&notes, |n| matches!(n, Note::Logged(_)));
        assert_eq!(said, Note::Logged("Stored K1ABC from the bus".into()));
        // The replay changes nothing and says nothing.
        station
            .send(&spot("K1ABC", 14_025_000, desk::now_ms()))
            .unwrap();
        let Note::View(view) = wait_for(
            &notes,
            |n| matches!(n, Note::View(v) if !v.spots.is_empty()),
        ) else {
            unreachable!()
        };
        assert_eq!(desk.search("K1ABC", 10).unwrap().len(), 1);
        // Another app's operator asks who that was. No service is turned on.
        let request = fathomlogger_ipc::LookupRequest {
            request_id: "who".into(),
            call: "K1ABC".into(),
        };
        station
            .send(&SuiteEvent::LookupRequest { request })
            .unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        let answer = loop {
            assert!(Instant::now() < end, "the lookup is answered");
            if let Some(SuiteEvent::LookupAnswer { answer }) =
                station.recv_timeout(Duration::from_millis(100)).unwrap()
            {
                break answer;
            }
        };
        assert_eq!(
            [&answer.request_id, &answer.grid, &answer.source],
            ["who", "FN31", "your log"]
        );
        // The station's page asks for the log, which is off until it is allowed.
        let mut ask = |ask: LogAsk| {
            let request = LogRequest {
                request_id: fathomlogger_ipc::new_event_id(),
                ask,
            };
            assert_eq!(request.problem(), None);
            station.send(&SuiteEvent::LogRequest { request }).unwrap();
            let end = Instant::now() + Duration::from_secs(5);
            loop {
                assert!(Instant::now() < end, "the log is answered");
                if let Some(SuiteEvent::LogAnswer { answer }) =
                    station.recv_timeout(Duration::from_millis(100)).unwrap()
                {
                    assert_eq!(answer.invalid(), None);
                    break answer;
                }
            }
        };
        let find = |text: &str| LogAsk::Find {
            text: text.into(),
            most: 1,
        };
        let add = |key: &str, call: &str, again: bool| {
            LogAsk::Add(Box::new(LogEntry {
                key: key.into(),
                call: call.into(),
                freq_hz: 14_025_000,
                mode: "CW".into(),
                sent: "599".into(),
                again,
                ..LogEntry::default()
            }))
        };
        assert!(ask(find("")).problem.contains("does not show"));
        desk.page.allow(PageLog::Log).unwrap();
        let found = ask(find("K1ABC"));
        assert_eq!((found.lines[0].call.as_str(), found.adds), ("K1ABC", false));
        assert!(ask(add("a", "K1ABD", false))
            .problem
            .contains("no contacts"));
        desk.page.allow(PageLog::Write).unwrap();
        assert!(matches!(
            ask(add("a", "K1ABC", false)).added,
            Some(LogAdded::Dupe(_))
        ));
        let first = ask(add("b", "K1ABD", false)).added;
        assert!(matches!(first, Some(LogAdded::Saved(_))), "{first:?}");
        let said = wait_for(&notes, |n| matches!(n, Note::Logged(_)));
        assert!(matches!(said, Note::Logged(t) if t.contains("station's page: K1ABD")));
        // Its answer was lost, so the page asks once more.
        assert_eq!(ask(add("b", "K1ABD", false)).added, first);
        assert_eq!(desk.search("K1ABD", 10).unwrap().len(), 1);
        assert!(ask(find("")).more);
        assert_eq!(
            crate::stationpage::StationPage::open(&dir.join("log.sqlite")).may(),
            PageLog::Write
        );
        desk.page.allow(PageLog::Nothing).unwrap();
        assert!(ask(find("")).lines.is_empty());

        // K1ABC was just worked on 20 m CW, so the spot is a dupe.
        assert!(view.spots[0].dupe, "{view:?}");

        let message = |id: &str, text: &str| MessageRequest {
            request_id: id.into(),
            kind: MessageKind::Cw,
            text: text.into(),
            wpm: None,
            label: "F2".into(),
            ..MessageRequest::default()
        };
        // A request that waited too long is dropped, never sent late.
        requests
            .send(Request::Message {
                radio: None,
                request: message("stale", "CQ TEST N0CALL"),
                asked: Instant::now() - MESSAGE_FRESH * 2,
            })
            .unwrap();
        requests
            .send(Request::Message {
                radio: None,
                request: message("fresh", "K1ABC 5NN MA"),
                asked: Instant::now(),
            })
            .unwrap();
        requests
            .send(Request::ChangeMessage {
                radio: None,
                change: MessageChange {
                    request_id: "fresh".into(),
                    text: "K1ABD 5NN MA".into(),
                    client: String::new(),
                },
            })
            .unwrap();
        requests
            .send(Request::StopMessage {
                request_id: String::new(),
            })
            .unwrap();
        requests
            .send(Request::Qsy {
                freq_hz: 14_025_000,
                mode: Some("CW".into()),
                call: "K1ABC".into(),
            })
            .unwrap();
        let contest = ContestState {
            contest: "CQ-WW-CW".into(),
            exchange: "05".into(),
            unassisted: false,
            client: String::new(),
        };
        lock(&bus).set_contest(contest.clone()).unwrap();
        let list = BandMarkers {
            markers: vec![BandMarker {
                call: "K1ABC".into(),
                freq_hz: 14_025_000,
                ..BandMarker::default()
            }],
            client: String::new(),
        };
        lock(&bus).set_markers(list.clone()).unwrap();
        let mut marked = None;
        let mut contests = Vec::new();
        // Everything the link sends: diagnostics requests, the fresh message,
        // the stop, the contest, the marked stations, the QSY, then a bye. Never a lease or a key.
        let mut sent_messages = Vec::new();
        let mut stopped = false;
        let mut changed = String::new();
        let mut qsy = false;
        let mut bye = false;
        let deadline = Instant::now() + Duration::from_secs(10);
        while !bye && Instant::now() < deadline {
            match station.recv_timeout(Duration::from_millis(200)) {
                Ok(Some(SuiteEvent::DiagnosticsRequest { .. })) | Ok(None) => {}
                Ok(Some(SuiteEvent::Qsy { freq_hz, call, .. })) => {
                    assert_eq!((freq_hz, call.as_str()), (14_025_000, "K1ABC"));
                    qsy = true;
                }
                Ok(Some(SuiteEvent::ContestState { state })) => {
                    contests.push(state);
                }
                Ok(Some(SuiteEvent::BandMarkers { list })) => {
                    marked = Some(list);
                    stop.store(true, Ordering::Relaxed);
                }
                Ok(Some(SuiteEvent::MessageRequest { request })) => {
                    sent_messages.push(request.request_id)
                }
                Ok(Some(SuiteEvent::MessageChange { change })) => {
                    assert_eq!(change.request_id, "fresh");
                    changed = change.text;
                }
                Ok(Some(SuiteEvent::MessageStop { stop })) => {
                    assert!(stop.request_id.is_empty());
                    stopped = true;
                }
                Ok(Some(SuiteEvent::Bye { .. })) => bye = true,
                Ok(Some(other)) => panic!("the link sent {other:?}"),
                Err(err) => panic!("the link hung up without a bye: {err}"),
            }
        }
        link.join().unwrap();
        assert!(qsy && bye && stopped);
        assert_eq!(contests, [contest]);
        assert_eq!(marked, Some(list));
        assert_eq!(sent_messages, vec!["fresh".to_string()]);
        assert_eq!(changed, "K1ABD 5NN MA");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn no_station_is_marked_in_an_unassisted_entry() {
        let mut bus = Bus::new(true);
        let marker = BandMarker {
            call: "K1ABC".into(),
            freq_hz: 14_025_000,
            ..BandMarker::default()
        };
        let list = |markers| BandMarkers {
            markers,
            client: String::new(),
        };
        bus.set_markers(list(vec![marker.clone()])).unwrap();
        assert_eq!(bus.markers().markers.len(), 1);
        bus.set_contest(ContestState {
            contest: "CQ-WW-CW".into(),
            unassisted: true,
            ..ContestState::default()
        })
        .unwrap();
        assert!(bus.markers().markers.is_empty());
        let nameless = BandMarker {
            call: String::new(),
            ..marker
        };
        assert!(bus.set_markers(list(vec![nameless])).is_err());
    }

    #[test]
    fn an_antenna_is_asked_for_only_where_a_station_listens() {
        let mut bus = Bus::new(false);
        let ask = |bus: &Bus, azimuth| bus.point_request("p1".into(), " K1ABC ", azimuth, false);
        assert!(ask(&bus, 45.0).is_err());
        bus.set_connected(true, 0);
        assert!(ask(&bus, 45.0).is_err(), "too old to pass it on");
        bus.set_messages(true);
        assert_eq!(ask(&bus, 45.0).unwrap().target, "K1ABC");
        assert!(ask(&bus, 360.0).is_err());
        assert!(ask(&bus, f64::NAN).is_err());
    }

    #[test]
    fn a_message_goes_only_to_a_station_that_relays_it() {
        let mut bus = Bus::new(false);
        let ask = |bus: &Bus, text: &str| {
            bus.message_request(None, "m1".into(), MessageKind::Cw, text, "F2", Some(28))
        };
        assert_eq!(ask(&bus, "K1ABC 5NN MA"), Err(MessageSent::NoStation));
        bus.set_connected(true, 0);
        assert_eq!(ask(&bus, "K1ABC 5NN MA"), Err(MessageSent::OldStation));
        bus.set_messages(true);
        assert!(bus.can_message());
        let request = ask(&bus, " K1ABC 5NN MA ").unwrap();
        assert_eq!(
            (request.text.as_str(), request.label.as_str()),
            ("K1ABC 5NN MA", "F2")
        );
        assert!(matches!(
            ask(&bus, "73 \u{263a}"),
            Err(MessageSent::Refused { .. })
        ));
        // What became of it, and of nothing another window asked for.
        bus.asked("m1");
        let tell = |bus: &mut Bus, id: &str, phase, note: &str| {
            let state = fathomlogger_ipc::MessageState {
                request_id: id.into(),
                phase,
                note: note.into(),
                ..fathomlogger_ipc::MessageState::default()
            };
            bus.apply(&SuiteEvent::MessageState { state }, 1_000)
        };
        assert!(!tell(&mut bus, "m0", MessagePhase::Sent, ""));
        assert!(tell(&mut bus, "m1", MessagePhase::Refused, "not armed"));
        let shown = bus.view().message.clone().unwrap();
        assert_eq!(
            (shown.phase, shown.note.as_str()),
            (MessagePhase::Refused, "not armed")
        );
        // Losing the station forgets that it relayed messages.
        bus.set_connected(false, 0);
        assert!(bus.view().message.is_none());
        bus.set_connected(true, 0);
        assert!(!bus.can_message());
    }

    #[test]
    fn voice_keying_is_armed_by_the_operator_and_forgotten_with_the_sender() {
        let mut bus = Bus::new(false);
        bus.set_connected(true, 0);
        let arm = VoxArm {
            on: true,
            hang_ms: 900,
            ..VoxArm::default()
        };
        assert!(
            bus.vox(true, Some(arm.clone()), false).is_err(),
            "nobody sends"
        );
        let mut state = fathomlogger_ipc::VoiceState {
            output: "rig out".into(),
            ..fathomlogger_ipc::VoiceState::default()
        };
        let tell = |bus: &mut Bus, state: &fathomlogger_ipc::VoiceState, at| {
            let state = state.clone();
            bus.apply(&SuiteEvent::VoiceState { state }, at)
        };
        assert!(tell(&mut bus, &state, 1_000));
        assert_eq!(bus.station_out(), ["rig out"], "never played on here");
        assert!(
            bus.vox(true, Some(arm.clone()), false).is_err(),
            "no microphone"
        );
        assert_eq!(bus.vox(true, None, false), Ok(None), "nothing to renew");
        state.microphone = true;
        tell(&mut bus, &state, 2_000);
        assert_eq!(
            bus.vox(true, Some(arm.clone()), false),
            Ok(Some(arm.clone()))
        );
        state.vox = VoxState::Armed;
        tell(&mut bus, &state, 3_000);
        assert!(bus.vox_on());
        let renewal = bus.vox(true, None, false).unwrap().unwrap();
        assert!(renewal.renew && renewal.hang_ms == 900);
        assert!(!tell(&mut bus, &state, 9_000), "nothing new to show");
        assert!(!bus.expire(20_000) && bus.vox_on());
        assert!(bus.expire(25_000) && !bus.vox_on(), "the sender is gone");
        tell(&mut bus, &state, 26_000);
        assert_eq!(bus.vox(true, None, false), Ok(None));
        assert!(!bus.vox(false, None, false).unwrap().unwrap().on);

        // Holding a key is asked for only where it is understood.
        let hand = VoxArm {
            by_hand: true,
            ..arm
        };
        let tell = |bus: &mut Bus, takes_hand, vox, by_hand| {
            let state = fathomlogger_ipc::VoiceState {
                microphone: true,
                takes_hand,
                by_hand,
                vox,
                ..fathomlogger_ipc::VoiceState::default()
            };
            bus.apply(&SuiteEvent::VoiceState { state }, 1_000);
        };
        tell(&mut bus, false, VoxState::Off, false);
        assert!(bus.vox(true, Some(hand.clone()), false).is_err());
        tell(&mut bus, true, VoxState::Off, false);
        assert!(!bus.vox(true, Some(hand), true).unwrap().unwrap().talk);
        assert!(bus.by_hand() && bus.vox(true, None, true).unwrap().unwrap().talk);
        // The radio is heard until the key is down.
        tell(&mut bus, true, VoxState::Armed, true);
        assert!(!bus.vox_on());
        tell(&mut bus, true, VoxState::Open, true);
        assert!(bus.vox_on());
    }

    #[test]
    fn satellites_up_now_are_offered_until_they_set() {
        let now = 1_797_000_000_000;
        let mut bus = Bus::new(true);
        let up = |label: &str| MapNotice {
            event_id: "now:7530".into(),
            layer: "satellite".into(),
            label: label.into(),
            source: "fathomsatellite".into(),
            utc_ms: Some(now),
            lat: Some(41.5),
            lon: Some(-73.0),
            predicted: true,
            footprint_km: Some(3_900.0),
            ..MapNotice::default()
        };
        let say = |bus: &mut Bus, observation, at| {
            bus.apply(&SuiteEvent::MapObservation { observation }, at)
        };
        assert!(say(&mut bus, up("OSCAR 7 (AO-7)"), now));
        assert!(say(&mut bus, up("ISS (ZARYA)"), now));
        assert_eq!(bus.view().overhead, ["AO-7", "ISS"]);
        // Heard again: nothing new to show.
        assert!(!say(&mut bus, up("OSCAR 7 (AO-7)"), now + 15_000));

        // A whole pass, a later one, an observed one and another layer.
        let not_now = [
            MapNotice {
                path: vec![[0.0, 0.0], [1.0, 1.0]],
                ..up("SO-50 max 40°")
            },
            MapNotice {
                utc_ms: Some(now + 3_600_000),
                ..up("SO-50")
            },
            MapNotice {
                predicted: false,
                ..up("SO-50")
            },
            MapNotice {
                layer: "aprs".into(),
                ..up("SO-50")
            },
            up("(  )"),
        ];
        for notice in not_now {
            assert!(!say(&mut bus, notice, now));
        }

        assert!(bus.expire(now + 65_000));
        assert_eq!(bus.view().overhead, ["AO-7"]);
        assert!(!bus.expire(now + 70_000));
        assert!(bus.expire(now + 80_000));
        assert!(bus.view().overhead.is_empty());
    }

    #[test]
    fn a_stop_of_the_station_is_shown_with_who_wished_it() {
        let mut bus = Bus::new(true);
        let mut stop = |by: &str, at| {
            let (client, by) = ("gateway".into(), by.into());
            bus.apply(&SuiteEvent::StationStop { client, by }, at);
            let stopped = bus.view().stopped.clone().unwrap();
            (stopped.by, stopped.at_ms)
        };
        assert_eq!(stop("Phone", 1_000), ("Phone".into(), 1_000));
        assert_eq!(stop(" ", 2_000), ("gateway".into(), 2_000));
    }

    #[test]
    fn a_receiver_that_falls_silent_is_forgotten() {
        let mut bus = Bus::new(true);
        let mut say = |snr_db, at| {
            let signal = SignalAt {
                freq_hz: 14_025_000,
                mode: "CW".into(),
                snr_db,
            };
            let heard = SignalsHeard {
                low_hz: 14_000_000,
                high_hz: 14_096_000,
                signals: vec![signal],
                client: "fathomsdr-hunt".into(),
                ..SignalsHeard::default()
            };
            bus.apply(&SuiteEvent::SignalsHeard { heard }, at)
        };
        assert!(say(Some(12.4), 1_000));
        assert!(!say(Some(12.2), 3_000), "a little louder is no news");
        assert!(say(None, 5_000));
        let ears = &bus.view().receivers;
        assert_eq!((ears.len(), ears[0].signals[0].snr), (1, None));
        assert_eq!(ears[0].name, "fathomsdr-hunt");
        assert!(!bus.expire(14_000));
        assert!(bus.expire(15_001) && bus.view().receivers.is_empty());
    }

    #[test]
    fn a_station_picked_elsewhere_is_shown_and_changes_nothing_else() {
        let mut bus = Bus::new(true);
        let mut say = |call: &str, at| {
            let selection = Selection {
                call: call.into(),
                client: "fathomcw".into(),
                ..Selection::default()
            };
            bus.apply(&SuiteEvent::StationSelected { selection }, at)
        };
        assert!(say("k1abc", 1_000));
        assert!(!say("SK DE", 2_000));
        assert!(say("K1ABC", 3_000), "again is new");
        let mut view = bus.view().clone();
        let picked = view.picked.take().unwrap();
        assert_eq!((&*picked.call, &*picked.app), ("K1ABC", "fathomcw"));
        assert_eq!(view, Bus::new(true).view().clone());
    }
}
