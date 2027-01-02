// SPDX-License-Identifier: GPL-2.0-or-later

//! The gateway's session with the station: an ordinary client on loopback.
//!
//! [`Station::tune`], [`Station::send`] and [`Station::stop`] are the only ways
//! in. [`Order`] can only name a dial, a mode and a filter. A text is a
//! message request, which an app that sends for the station takes only while
//! the operator armed it there. A live voice goes the same way, in pieces, to
//! the program that sends it. Nothing here can ask for the lease or key.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathom_ipc::{
    new_event_id, open, ConnectOptions, LogAnswer, LogAsk, LogRequest, MessageKind, MessagePhase,
    MessageRequest, MessageStop, Session, StationLink, StationReport, SuiteEvent, SuitePeer,
    VoiceSound,
};
use fathom_pairing::http::lock;
use serde::Serialize;
use std::collections::VecDeque;

use crate::aerial::AerialOrder;

const REFRESH: Duration = Duration::from_millis(500);
/// A report older than this says nothing about now.
const OLD: Duration = Duration::from_secs(3);
/// An order older than this is dropped.
pub(crate) const ORDER_LIFE: Duration = Duration::from_secs(2);
/// A stop older than this is dropped: the station was away meanwhile, and
/// losing it ends every transmission too.
const STOP_LIFE: Duration = Duration::from_secs(5);
const RETRY: Duration = Duration::from_secs(1);
/// An app that sends says within this time that it took a text.
const UNANSWERED: Duration = Duration::from_secs(4);
const GONE: &str = "The device was not heard any more, or was disarmed";
/// A piece of a voice that waited longer than this is late.
const PIECE_LIFE: Duration = Duration::from_millis(500);
/// The logger has this long to answer. A page waits a little longer.
const LOG_LIFE: Duration = Duration::from_secs(3);
/// A voice sender that says nothing for this long is gone.
const VOICE_GONE: Duration = Duration::from_secs(15);
/// Texts off the air that are kept for the pages.
const HEARD: usize = 30;
const LOWEST_HZ: u64 = 10_000;
const HIGHEST_HZ: u64 = 250_000_000_000;
const MODES: [&str; 11] = [
    "USB", "LSB", "CW", "CWR", "AM", "FM", "PKTUSB", "PKTLSB", "RTTY", "RTTYR", "DATA",
];

/// The widths of the receive filter that can be asked for, in hertz.
const FILTERS: std::ops::RangeInclusive<i32> = 50..=20_000;

/// Set the dial, and the mode and the filter when they are given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Order {
    hz: u64,
    mode: Option<&'static str>,
    filter_hz: Option<i32>,
}

fn known(mode: &str) -> Option<&'static str> {
    MODES.iter().find(|known| **known == mode).copied()
}

impl Order {
    pub(crate) fn new(hz: u64, mode: Option<&str>, filter_hz: Option<i32>) -> Result<Self, String> {
        if !(LOWEST_HZ..=HIGHEST_HZ).contains(&hz) {
            return Err("This frequency is out of range".into());
        }
        let mode = match mode {
            None => None,
            Some(name) => Some(known(name).ok_or("This mode is not known")?),
        };
        if filter_hz.is_some_and(|hz| !FILTERS.contains(&hz)) {
            return Err("This filter is too narrow or too wide".into());
        }
        Ok(Self {
            hz,
            mode,
            filter_hz,
        })
    }

    fn event(&self) -> SuiteEvent {
        SuiteEvent::SetDial {
            freq_hz: self.hz,
            mode: self.mode.map(str::to_string),
            passband_hz: self.filter_hz,
        }
    }
}

/// Asked again just before the order goes to the station.
type StillAllowed = Box<dyn Fn() -> bool + Send>;

enum Wish {
    Tune(Order),
    Send(Text),
    Talk(Piece),
    Log(LogRequest, SyncSender<LogAnswer>),
}

/// A text to send, or the name of a recorded message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Text {
    pub kind: MessageKind,
    pub text: String,
    pub wpm: Option<u16>,
    /// The id of the device, and what the operator calls it.
    pub device: String,
    pub by: String,
}

impl Text {
    fn request(self) -> MessageRequest {
        MessageRequest {
            request_id: new_event_id(),
            kind: self.kind,
            text: self.text,
            wpm: self.wpm,
            mode: String::new(),
            label: self.by,
            client: String::new(),
        }
    }
}

/// A piece of the voice of a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Piece {
    /// The press, as the page numbers it.
    pub press: String,
    pub n: u32,
    pub sound: String,
    pub last: bool,
    pub device: String,
    pub by: String,
}

impl Piece {
    fn sound(self, request_id: String) -> VoiceSound {
        VoiceSound {
            request_id,
            n: self.n,
            sound: self.sound,
            last: self.last,
            label: self.by,
            client: String::new(),
        }
    }
}

/// The last text of a device, and what became of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Message {
    #[serde(skip)]
    id: String,
    #[serde(skip)]
    device: String,
    /// The press of a live voice, as the page numbers it.
    press: Option<String>,
    text: String,
    phase: Phase,
    note: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    /// No app has answered yet.
    Asked,
    Sending,
    Sent,
    Stopped,
    Refused,
}

impl Phase {
    fn is_open(self) -> bool {
        matches!(self, Self::Asked | Self::Sending)
    }
}

/// A text that an app of the station read off the air.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Heard {
    at_ms: i64,
    program: String,
    mode: String,
    text: String,
}

struct Queued {
    wish: Wish,
    at: Instant,
    allowed: StillAllowed,
}

/// What a viewer sees. Every field is chosen here, so one that is added to the
/// station's report stays in the station.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct View {
    pub dial_hz: u64,
    pub mode: String,
    /// The width of the receive filter. None when the radio does not tell it,
    /// and then it cannot be set either.
    pub filter_hz: Option<i32>,
    pub split_hz: Option<u64>,
    /// There is a radio, and it answers.
    pub radio: bool,
    /// The dial is too old to trust.
    pub stale: bool,
    pub transmitting: bool,
    /// Stopped until the operator at the station allows it again.
    pub stopped: bool,
    /// The kind of app that holds the transmitter, never its own name.
    pub by: Option<&'static str>,
    pub callsign: Option<String>,
}

fn view(report: &StationReport, callsign: Option<String>) -> View {
    let lease = report.lease.as_ref();
    View {
        dial_hz: report.rig.freq_hz,
        mode: report.rig.mode.clone(),
        filter_hz: Some(report.rig.passband_hz).filter(|hz| *hz > 0),
        split_hz: report.rig.split.then_some(report.rig.tx_freq_hz),
        radio: report.cat.radio != "none" && report.cat.answering,
        stale: report.cat.stale,
        transmitting: lease.is_some_and(|l| l.keyed),
        stopped: report.tx_stopped,
        by: lease.map(|l| {
            let peer = report.clients.iter().find(|c| c.client == l.client);
            peer.map_or("An app", |c| app(c.peer))
        }),
        callsign,
    }
}

fn app(peer: SuitePeer) -> &'static str {
    match peer {
        SuitePeer::FathomCw => "FathomCW",
        SuitePeer::FathomDigital => "FathomDigital",
        SuitePeer::FathomModem => "FathomModem",
        SuitePeer::FathomLogger => "FathomLogger",
        SuitePeer::FathomSatellite => "FathomSatellite",
        SuitePeer::FathomSdr => "FathomSDR",
        SuitePeer::WsjtX => "WSJT-X",
        SuitePeer::Station => "The station",
        SuitePeer::Plugin => "A plugin",
    }
}

/// The antenna, for a device that may use it. None when the station has
/// neither a rotator nor named sockets.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct AerialView {
    /// Where it points, in degrees. None without a rotator that answers.
    azimuth: Option<f64>,
    rotator: bool,
    turning: bool,
    /// Where it turns to.
    to: Option<f64>,
    /// How the last turn ended, or why it could not be.
    note: Option<String>,
    antenna: Option<String>,
    antennas: Vec<String>,
}

impl AerialView {
    /// Why an order cannot be carried out, before it goes to the station.
    pub(crate) fn fits(&self, order: &AerialOrder) -> Result<(), &'static str> {
        match order {
            AerialOrder::Stop => Ok(()),
            AerialOrder::Turn(_) if self.azimuth.is_none() => Err("The rotator is not answering"),
            AerialOrder::Turn(_) if self.turning => Err("The antenna is turning. Stop it first"),
            AerialOrder::Choose(name) if !self.antennas.contains(name) => {
                Err("The radio has no antenna of this name")
            }
            _ => Ok(()),
        }
    }
}

fn aerial(report: &StationReport) -> Option<AerialView> {
    let extras = report.extras.clone().unwrap_or_default();
    let turn = report.pointing.as_ref();
    let rotator = report.rotator.is_some();
    if !rotator && extras.antennas.is_empty() {
        return None;
    }
    Some(AerialView {
        azimuth: report
            .rotator
            .filter(|r| !r.stale)
            .map(|r| r.azimuth_deg.rem_euclid(360.0)),
        rotator,
        turning: turn.is_some_and(|t| t.turning),
        to: turn
            .filter(|t| t.turning)
            .and_then(|t| t.to)
            .map(|to| to.azimuth_deg.rem_euclid(360.0)),
        note: turn.filter(|t| t.over).and_then(|t| t.note.clone()),
        antenna: extras.antenna,
        antennas: extras.antennas,
    })
}

type Newest = Arc<Mutex<Option<(Instant, StationReport)>>>;

/// What the thread and the pages share.
#[derive(Clone, Default)]
struct Board {
    newest: Newest,
    halt: Halt,
    message: Arc<Mutex<Option<Message>>>,
    /// The press whose first piece is on its way to the thread.
    press: Arc<Mutex<Option<String>>>,
    /// The device wants its text ended.
    hush: Arc<Mutex<bool>>,
    heard: Arc<Mutex<VecDeque<Heard>>>,
    /// When a program last said that it sends a live voice.
    voice: Arc<Mutex<Option<Instant>>>,
    /// Pages that wait for the logger.
    asks: Arc<Mutex<Vec<Ask>>>,
}

/// A page that waits for an answer about the log.
struct Ask {
    request_id: String,
    at: Instant,
    answer: SyncSender<LogAnswer>,
}

impl Board {
    /// End the message that is open, if there is one, and say why. Returns its
    /// id.
    fn end(&self, phase: Phase, note: &str) -> Option<String> {
        let mut message = lock(&self.message);
        let message = message.as_mut().filter(|m| m.phase.is_open())?;
        message.phase = phase;
        message.note = note.into();
        Some(message.id.clone())
    }
}
/// Who wants everything stopped, and since when.
type Halt = Arc<Mutex<Option<(Instant, String)>>>;

pub(crate) struct Station {
    board: Board,
    orders: SyncSender<Queued>,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Station {
    pub(crate) fn start(addr: SocketAddr) -> std::io::Result<Self> {
        let (orders, inbox) = sync_channel(16);
        let board = Board::default();
        let stop = Arc::new(AtomicBool::new(false));
        let (board_thread, stop_thread) = (board.clone(), Arc::clone(&stop));
        let join = thread::Builder::new()
            .name("gateway-station".into())
            .spawn(move || {
                while !stop_thread.load(Ordering::SeqCst) {
                    if let Some(mut session) = connect(addr) {
                        serve(&mut session, &inbox, &board_thread, &stop_thread);
                        // Whatever goes out by our wish ends with us. When the
                        // station itself is gone, the app that sends stops.
                        if let Some(request_id) = board_thread.end(Phase::Stopped, GONE) {
                            let _ = session.send(&halt(request_id));
                        }
                    }
                    *lock(&board_thread.newest) = None;
                    let again = Instant::now() + RETRY;
                    // Orders given while there was no station are not kept.
                    while Instant::now() < again && !stop_thread.load(Ordering::SeqCst) {
                        let _ = inbox.recv_timeout(Duration::from_millis(100));
                    }
                }
            })?;
        Ok(Self {
            board,
            orders,
            stop,
            join: Some(join),
        })
    }

    /// None when the station is not answering.
    pub(crate) fn view(&self, callsign: Option<String>) -> Option<View> {
        lock(&self.board.newest)
            .as_ref()
            .filter(|(at, _)| at.elapsed() < OLD)
            .map(|(_, report)| view(report, callsign))
    }

    pub(crate) fn aerial(&self) -> Option<AerialView> {
        lock(&self.board.newest)
            .as_ref()
            .filter(|(at, _)| at.elapsed() < OLD)
            .and_then(|(_, report)| aerial(report))
    }

    /// Stop the whole station at once, for the device called `by`. It goes
    /// before every order, and is not kept while there is no station.
    pub(crate) fn stop(&self, by: &str) -> Result<(), String> {
        self.view(None).ok_or("The station is not answering")?;
        *lock(&self.board.halt) = Some((Instant::now(), by.to_string()));
        Ok(())
    }

    /// Ask the station's apps to send `text`. One at a time, and nothing is
    /// asked twice. What became of it is in [`Station::message`].
    pub(crate) fn send(&self, text: Text, allowed: StillAllowed) -> Result<(), String> {
        self.free()?;
        if let Some(problem) = text.clone().request().problem() {
            return Err(problem.into());
        }
        self.queue(Wish::Send(text), allowed)
    }

    /// Whether something new may be sent now, or why not.
    fn free(&self) -> Result<(), String> {
        let now = self.view(None).ok_or("The station is not answering")?;
        if now.stopped {
            return Err("The station is stopped".into());
        }
        if now.transmitting {
            return Err("The radio is transmitting".into());
        }
        let open = |m: &Message| m.phase.is_open();
        if lock(&self.board.message).as_ref().is_some_and(open) {
            return Err("Something is being sent already".into());
        }
        Ok(())
    }

    /// A program of the station sends the live voice of a device.
    pub(crate) fn takes_voice(&self) -> bool {
        lock(&self.board.voice).is_some_and(|at| at.elapsed() < VOICE_GONE)
    }

    /// Hand a piece of a voice to the program that sends it. The first piece
    /// is a press and has to pass everything a text has to. The others only
    /// follow while that one is on its way or on the air.
    pub(crate) fn talk(&self, piece: Piece, allowed: StillAllowed) -> Result<(), String> {
        if let Some(problem) = piece.clone().sound("press".into()).problem() {
            return Err(problem.into());
        }
        if piece.n == 0 {
            self.free()?;
            if !self.takes_voice() {
                return Err("No program at the station sends a live voice".into());
            }
        } else {
            let own = |m: &Message| {
                m.phase.is_open()
                    && m.device == piece.device
                    && m.press.as_ref() == Some(&piece.press)
            };
            // The first piece may still be on its way to the station.
            let waits = piece.n < 5 && lock(&self.board.press).as_ref() == Some(&piece.press);
            if !waits && !lock(&self.board.message).as_ref().is_some_and(own) {
                return Err("This is over. Press again to talk".into());
            }
        }
        if piece.n == 0 {
            *lock(&self.board.press) = Some(piece.press.clone());
        }
        self.queue(Wish::Talk(piece), allowed)
    }

    /// Ask the logger, and wait for it.
    pub(crate) fn log(&self, ask: LogAsk, allowed: StillAllowed) -> Result<LogAnswer, String> {
        let request = LogRequest {
            request_id: new_event_id(),
            ask,
        };
        if let Some(problem) = request.problem() {
            return Err(problem.into());
        }
        self.view(None).ok_or("The station is not answering")?;
        let (answer, comes) = sync_channel(1);
        self.queue(Wish::Log(request, answer), allowed)?;
        let answer = comes
            .recv_timeout(LOG_LIFE)
            .map_err(|_| "FathomLogger did not answer")?;
        if answer.problem.is_empty() {
            Ok(answer)
        } else {
            Err(answer.problem)
        }
    }

    /// End what `device` sends. Returns whether there was anything.
    pub(crate) fn hush(&self, device: &str) -> bool {
        let own = |m: &Message| m.device == device && m.phase.is_open();
        let open = lock(&self.board.message).as_ref().is_some_and(own);
        if open {
            *lock(&self.board.hush) = true;
        }
        open
    }

    /// The last text of `device`, for its page only.
    pub(crate) fn message(&self, device: &str) -> Option<Message> {
        lock(&self.board.message)
            .as_ref()
            .filter(|m| m.device == device)
            .cloned()
    }

    /// The last texts that the station's apps read, newest first.
    pub(crate) fn heard(&self) -> Vec<Heard> {
        lock(&self.board.heard).iter().cloned().collect()
    }

    fn queue(&self, wish: Wish, allowed: StillAllowed) -> Result<(), String> {
        self.orders
            .try_send(Queued {
                wish,
                at: Instant::now(),
                allowed,
            })
            .map_err(|_| "The station is busy".into())
    }

    pub(crate) fn tune(&self, mut order: Order, allowed: StillAllowed) -> Result<(), String> {
        let now = self.view(None).ok_or("The station is not answering")?;
        if !now.radio {
            return Err("The radio is not answering".into());
        }
        if now.transmitting {
            return Err("The radio is transmitting".into());
        }
        if order.filter_hz.is_some() {
            if now.filter_hz.is_none() {
                return Err("The filter of this radio cannot be set from here".into());
            }
            // The radio takes a filter only together with a mode.
            if order.mode.is_none() {
                order.mode = Some(known(&now.mode).ok_or("Choose a mode with the filter")?);
            }
        }
        self.queue(Wish::Tune(order), allowed)
    }
}

impl Drop for Station {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn connect(addr: SocketAddr) -> Option<Session> {
    let link = open(&ConnectOptions {
        addr,
        peer: SuitePeer::Station,
        version: env!("CARGO_PKG_VERSION").into(),
        client: "gateway".into(),
        ..ConnectOptions::default()
    });
    match link {
        Ok(StationLink::Live(session)) => Some(session),
        _ => None,
    }
}

/// Until the station goes away or the gateway stops.
fn serve(session: &mut Session, inbox: &Receiver<Queued>, board: &Board, stop: &AtomicBool) {
    let mut next = Instant::now();
    // Whether the device that sends may go on, and when it asked.
    let mut sending: Option<(StillAllowed, Instant)> = None;
    while !stop.load(Ordering::SeqCst) {
        let wanted = lock(&board.halt).take();
        if let Some((_, by)) = wanted.filter(|(at, _)| at.elapsed() <= STOP_LIFE) {
            let client = String::new();
            if session
                .send(&SuiteEvent::StationStop { client, by })
                .is_err()
            {
                return;
            }
            // Orders given before the stop are dropped, and the page hears of
            // it at once.
            while inbox.try_recv().is_ok() {}
            next = Instant::now();
        }
        if let Some((allowed, asked)) = &sending {
            let waits = lock(&board.message)
                .as_ref()
                .is_some_and(|m| m.phase == Phase::Asked);
            let why = if std::mem::take(&mut *lock(&board.hush)) {
                Some((Phase::Stopped, "You stopped it"))
            } else if !allowed() {
                Some((Phase::Stopped, GONE))
            } else if waits && asked.elapsed() > UNANSWERED {
                Some((
                    Phase::Refused,
                    "No app took it. The app that sends has to run at the station, and transmitting has to be allowed in it",
                ))
            } else {
                None
            };
            if let Some((phase, note)) = why {
                sending = None;
                if let Some(request_id) = board.end(phase, note) {
                    if session.send(&halt(request_id)).is_err() {
                        return;
                    }
                }
            }
        }
        if Instant::now() >= next {
            next = Instant::now() + REFRESH;
            let Ok(report) = session.report(ORDER_LIFE) else {
                return;
            };
            *lock(&board.newest) = Some((Instant::now(), report));
            lock(&board.asks).retain(|a| a.at.elapsed() < LOG_LIFE);
            let Ok(events) = session.drain() else {
                return;
            };
            for event in events {
                hear(event, board);
            }
            let open = |m: &Message| m.phase.is_open();
            if !lock(&board.message).as_ref().is_some_and(open) {
                sending = None;
            }
        }
        // Somebody looks at an empty page meanwhile.
        if !lock(&board.asks).is_empty() {
            next = next.min(Instant::now() + Duration::from_millis(50));
        }
        let left = next.saturating_duration_since(Instant::now());
        match inbox.recv_timeout(left.min(Duration::from_millis(100))) {
            Ok(queued) => {
                let life = match queued.wish {
                    Wish::Talk(_) => PIECE_LIFE,
                    _ => ORDER_LIFE,
                };
                // Without a piece the voice sender ends the over by itself.
                if queued.at.elapsed() > life || !(queued.allowed)() {
                    continue;
                }
                let event = match queued.wish {
                    Wish::Tune(order) => order.event(),
                    Wish::Send(_) if sending.is_some() => continue,
                    Wish::Talk(piece) if piece.n == 0 => {
                        if sending.is_some() {
                            continue;
                        }
                        let request_id = new_event_id();
                        *lock(&board.hush) = false;
                        *lock(&board.message) = Some(Message {
                            id: request_id.clone(),
                            device: piece.device.clone(),
                            press: Some(piece.press.clone()),
                            text: "Your voice".into(),
                            phase: Phase::Asked,
                            note: String::new(),
                        });
                        *lock(&board.press) = None;
                        sending = Some((queued.allowed, Instant::now()));
                        let sound = piece.sound(request_id);
                        SuiteEvent::VoiceSound { sound }
                    }
                    Wish::Talk(piece) => {
                        let own = |m: &&Message| {
                            m.phase.is_open() && m.press.as_ref() == Some(&piece.press)
                        };
                        let id = lock(&board.message)
                            .as_ref()
                            .filter(own)
                            .map(|m| m.id.clone());
                        let Some(id) = id else {
                            continue;
                        };
                        let sound = piece.sound(id);
                        SuiteEvent::VoiceSound { sound }
                    }
                    Wish::Log(request, answer) => {
                        let mut asks = lock(&board.asks);
                        asks.retain(|a| a.at.elapsed() < LOG_LIFE);
                        asks.push(Ask {
                            request_id: request.request_id.clone(),
                            at: Instant::now(),
                            answer,
                        });
                        SuiteEvent::LogRequest { request }
                    }
                    Wish::Send(text) => {
                        let (device, words) = (text.device.clone(), text.text.clone());
                        let request = text.request();
                        *lock(&board.hush) = false;
                        *lock(&board.message) = Some(Message {
                            id: request.request_id.clone(),
                            device,
                            press: None,
                            text: words,
                            phase: Phase::Asked,
                            note: String::new(),
                        });
                        sending = Some((queued.allowed, Instant::now()));
                        SuiteEvent::MessageRequest { request }
                    }
                };
                if session.send(&event).is_err() {
                    return;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn halt(request_id: String) -> SuiteEvent {
    let client = String::new();
    SuiteEvent::MessageStop {
        stop: MessageStop { request_id, client },
    }
}

/// Keep what the pages may show: what became of our own text, and what the
/// station's apps read off the air. Everything else of other apps is not for
/// the gateway.
fn hear(event: SuiteEvent, board: &Board) {
    match event {
        SuiteEvent::MessageState { state } => {
            let mut message = lock(&board.message);
            let own = |m: &&mut Message| m.id == state.request_id && m.phase.is_open();
            let Some(message) = message.as_mut().filter(own) else {
                return;
            };
            message.phase = match state.phase {
                MessagePhase::Sending => Phase::Sending,
                MessagePhase::Sent => Phase::Sent,
                MessagePhase::Stopped => Phase::Stopped,
                MessagePhase::Refused => Phase::Refused,
            };
            message.note = state.note;
        }
        SuiteEvent::LogAnswer { answer } => {
            let mut asks = lock(&board.asks);
            let own = |a: &Ask| a.request_id == answer.request_id;
            if let Some(at) = asks.iter().position(own) {
                let _ = asks.remove(at).answer.try_send(answer);
            }
        }
        SuiteEvent::VoiceState { state } => {
            // Of several, the one that can counts until it is silent.
            if state.takes_sound {
                *lock(&board.voice) = Some(Instant::now());
            }
        }
        SuiteEvent::Decode { decode } if !decode.playback && !decode.repeated => {
            let mut heard = lock(&board.heard);
            heard.truncate(HEARD - 1);
            heard.push_front(Heard {
                at_ms: decode.utc_ms,
                program: decode.program,
                mode: decode.mode,
                text: decode.message,
            });
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathom_ipc::{ApiVersion, CatHealth, ClientReport, LeaseReport, RigSnapshot};

    #[test]
    fn an_order_is_a_known_dial_and_mode() {
        let order = Order::new(14_025_000, Some("CW"), None).unwrap();
        assert!(matches!(
            order.event(),
            SuiteEvent::SetDial { freq_hz: 14_025_000, mode: Some(m), passband_hz: None } if m == "CW"
        ));
        assert!(Order::new(0, None, None).is_err());
        assert!(Order::new(u64::MAX, None, None).is_err());
        for width in [i32::MIN, 0, 49, 20_001] {
            assert!(Order::new(14_025_000, None, Some(width)).is_err());
        }
        assert!(Order::new(14_025_000, None, Some(500)).is_ok());
        for mode in ["", "cw", "CW\nT 1", "T"] {
            assert!(
                Order::new(14_025_000, Some(mode), None).is_err(),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn a_view_leaves_out_names_and_devices() {
        let report = StationReport {
            api: ApiVersion::CURRENT,
            version: "secret-version".into(),
            uptime_ms: 1,
            armed: true,
            max_key_ms: 1,
            watchdog_trips: 0,
            radio_reason: "secret-reason".into(),
            cat: CatHealth {
                radio: "secret-radio".into(),
                answering: true,
                last_answer_ms: Some(1),
                stale: false,
            },
            rig: RigSnapshot {
                freq_hz: 14_025_000,
                mode: "CW".into(),
                radio: "secret-radio".into(),
                ..RigSnapshot::default()
            },
            lease: Some(LeaseReport {
                client: "secret-laptop-tx".into(),
                lease: 1,
                keyed: true,
            }),
            clients: vec![ClientReport {
                client: "secret-laptop-tx".into(),
                peer: SuitePeer::FathomCw,
                version: "1".into(),
                api: ApiVersion::CURRENT,
                health: Vec::new(),
            }],
            audio: Vec::new(),
            audio_fault: Some("secret-card".into()),
            clock: None,
            tracking: None,
            rotator: None,
            pointing: None,
            setup: None,
            tx_stopped: false,
            forwards: Vec::new(),
            decoders: Vec::new(),
            events: Vec::new(),
            radios: Vec::new(),
            second: None,
            extras: None,
            interlocks: Vec::new(),
            meters: None,
            amplifier: None,
        };
        let shown = view(&report, None);
        assert_eq!((shown.dial_hz, shown.by), (14_025_000, Some("FathomCW")));
        assert!(shown.transmitting && shown.radio);
        let text = serde_json::to_string(&shown).unwrap();
        assert!(!text.contains("secret"), "{text}");
        assert!(text.contains("\"callsign\":null"));
    }
}
