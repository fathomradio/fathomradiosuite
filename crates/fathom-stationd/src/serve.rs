// SPDX-License-Identifier: GPL-2.0-or-later

//! Accept loop. CAT polls and client frames share one thread. Audio callbacks
//! do not: they only move samples through `SpscRing`.

use std::collections::BTreeMap;
use std::io::{self, ErrorKind};
use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathom_audio::{AudioStream, Direction, SpscRing, StreamFormat};
use fathom_gateway::{AerialOrder, Aerials, Gateway};
use fathom_instance::Instance;
use fathom_ipc::wsjtx::{self, WsjtxMessage};
use fathom_ipc::{derived_event_id, new_event_id, utc_now_ms, MessageKind, PointRequest};
use fathom_ipc::{
    ApiVersion, AudioDirection, AudioMeta, CatHealth, ClientReport, DecodeNotice, DecoderReport,
    DecoderSetup, DecoderState, EventKind, HealthItem, LeaseReport, LogAnswer, LogRequest,
    LookupAnswer, LookupRequest, PowerAnswer, QsoNotice, QsyRequest, RadioExtras, RadioMeters,
    ReleaseReason, RigHub, RigSnapshot, RotatorState, SecondDial, Server, Session, SetupReport,
    SpotNotice, StationReport, SuiteEvent, SuitePeer, TrackingEnd, TrackingGrant, TrackingRequest,
    TrackingStep, TuneAnswer, TuneRequest, TxAudio, VERSION,
};
use fathom_rig::ptt::Ptt;

use crate::amplifier::Amplifier;
use crate::arbiter::{Arbiter, AuthError};
use crate::clock::{self, ClockState};
use crate::follow::Follow;
use crate::forward::Forwarder;
use crate::interlock::Interlocks;
use crate::journal::Journal;
use crate::memories::{Memory, Next, Scan, Seen};
use crate::owner;
use crate::panel::{self, Beside, Order, Panel};
use crate::pointing::{Pointing, Wish};
use crate::radio::{self, Radio, RadioPtt};
use crate::radios::{Now, Radios};
use crate::rotator::Rotator;
use crate::rules::{Fired, Rules};
use crate::signal;
use crate::tracking::{Answer, Tracking};
use crate::tx::{KeyView, Tx};
use crate::worker::{Done, Job, Worker, TRANSMITS};
use crate::ClockConfig;
use crate::Config;

const MAX_CLIENTS: usize = 16;
const MAX_DECODERS: usize = 16;
/// A decoder program sends something at least every 15 seconds. One quiet
/// for this long has gone.
const DECODER_GONE: Duration = Duration::from_secs(60);

/// The dial is stale once the radio has not answered for this long: four
/// missed polls.
const STALE_AFTER: Duration = Duration::from_secs(2);
/// Older than this, the meter is not shown any more.
const METERS_OLD: Duration = Duration::from_secs(3);
const EXTRAS_OLD: Duration = Duration::from_secs(5);
/// How often the meter is read, in milliseconds. The radio is asked for its
/// dial every half second, and the meter with it.
const LOOK_WATCHED_MS: u64 = 900;
const LOOK_SCANNING_MS: u64 = 400;

/// A running station. Drop stops the accept loop and unkeys.
#[must_use]
pub struct Running {
    stop: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
    addr: std::net::SocketAddr,
    reason: String,
    view: KeyView,
    wsjtx: Option<std::net::SocketAddr>,
    panel: Option<Panel>,
    gateway: Option<Result<Gateway, String>>,
}

impl Running {
    /// Bound TCP address.
    #[must_use]
    pub fn addr(&self) -> std::net::SocketAddr {
        self.addr
    }

    /// Why the radio is or is not open.
    #[must_use]
    pub fn radio_reason(&self) -> &str {
        &self.reason
    }

    /// Whether the transmitter is keyed.
    #[must_use]
    pub fn is_keyed(&self) -> bool {
        self.view.is_keyed()
    }

    /// Keys the watchdog has ended.
    #[must_use]
    pub fn watchdog_trips(&self) -> u64 {
        self.view.trips()
    }

    /// Bound WSJT-X UDP address, when that socket was opened.
    #[must_use]
    pub fn wsjtx_addr(&self) -> Option<std::net::SocketAddr> {
        self.wsjtx
    }

    /// Where the panel is served, when it was asked for.
    #[must_use]
    pub fn panel_addr(&self) -> Option<std::net::SocketAddr> {
        self.panel.as_ref().map(Panel::addr)
    }

    /// The gateway, or why it did not start. `None` when it was not asked for.
    /// The station runs without it.
    #[must_use]
    pub fn gateway(&self) -> Option<Result<&Gateway, &str>> {
        self.gateway
            .as_ref()
            .map(|g| g.as_ref().map_err(String::as_str))
    }

    /// Block until the process is told to end or the accept loop ends.
    ///
    /// Installs the panic hook and the signal release. Tests use [`Drop`]
    /// instead, so a test does not replace the process signal handlers.
    ///
    /// # Errors
    ///
    /// The signal pipe could not be created.
    pub fn serve_until_signal(self) -> io::Result<()> {
        self.serve().map(|_| ())
    }

    /// The same, and it also returns when the operator chose another radio on
    /// the panel. Then it gives the name of the setup to start with, and the
    /// transmitter is released.
    ///
    /// # Errors
    ///
    /// The signal pipe could not be created.
    pub fn serve(&self) -> io::Result<Option<String>> {
        signal::install()?;
        while !signal::stop_requested() && !self.done.load(Ordering::SeqCst) {
            if let Some(name) = self.panel.as_ref().and_then(|p| p.shared().chosen()) {
                fathom_rig::shutdown();
                return Ok(Some(name));
            }
            thread::sleep(Duration::from_millis(50));
        }
        Ok(None)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.gateway = None;
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

/// Start with the default PTT path. Passive receive does not build a keyer.
///
/// # Errors
///
/// The listen address is not loopback, or a radio the operator asked for
/// refused a non-loopback address.
pub fn start(config: Config) -> io::Result<Running> {
    start_with(config, None)
}

/// Start the station. `ptt` replaces the radio keyer and is ignored while passive.
///
/// # Errors
///
/// The listen address is not loopback, the WSJT-X UDP address is not loopback,
/// or the opening unkey failed.
pub fn start_with(mut config: Config, ptt: Option<Box<dyn Ptt>>) -> io::Result<Running> {
    if config.max_key.is_zero() {
        config.max_key = Duration::from_secs(120);
    }
    if config.max_lease.is_zero() {
        config.max_lease = config.max_key;
    }
    if let Some(text) = config.gateway.as_ref().and_then(|g| g.problem()) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, text));
    }
    if config.passive_rx {
        config.interlocks.clear();
    }
    if let Some(text) = crate::radio::wire_twice(&config) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, text));
    }
    let server = Server::bind(config.listen)?;
    let addr = server.local_addr()?;
    // Before the radio: an address it cannot have must not touch the rig.
    let panel = config.panel.map(Panel::start).transpose()?;
    let shown = panel.as_ref().map(Panel::shared);
    // Before the radio as well: another station may own the port.
    let radios = config
        .radios
        .as_ref()
        .map(|radios| {
            let panel = panel.as_ref().map(Panel::addr);
            Radios::join(
                radios,
                radio::uses(&config),
                !config.passive_rx,
                addr,
                panel,
            )
        })
        .transpose()?;
    if let (Some(shown), Some(setups)) = (&shown, &config.setups) {
        shown.follow_setups(setups.clone(), config.restart.clone());
    }
    if let (Some(shown), Some(file)) = (&shown, &config.identity) {
        shown.follow_identity(file.clone());
    }
    if let (Some(shown), Some(dir)) = (&shown, &config.streams) {
        shown.follow_streams(dir.clone());
    }
    if let (Some(shown), Some(dir)) = (&shown, &config.recordings) {
        shown.follow_recordings(dir.clone());
    }
    if let (Some(shown), Some(file)) = (&shown, &config.memories) {
        shown.follow_memories(file.clone());
    }
    if let (Some(shown), Some(radios)) = (&shown, &radios) {
        shown.follow_radios(radios.board());
    }
    if let (Some(file), fathom_rig::Backend::Rigctld { addr }) =
        (&config.rigctld_password, &config.rig.backend)
    {
        let text = std::fs::read_to_string(file)
            .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", file.display())))?;
        fathom_rig::rigctld::use_password(*addr, text.lines().next().unwrap_or_default());
    }
    // Before the radio too: without its interlock it must not be armed.
    let interlocks = Interlocks::start(&config.interlocks)?;
    let amplifier = match config.ampctld {
        Some(addr) => Some(Amplifier::start(addr, !config.passive_rx)?),
        None => None,
    };
    let rules = Rules::open(
        config.rules.clone(),
        amplifier.as_ref().map(Amplifier::board),
    )?;
    if let Some(shown) = &shown {
        shown.follow_rules(Arc::clone(&rules));
        shown.follow_apps(config.apps.clone());
    }
    let radio = Radio::open(&config)?;
    let reason = radio.reason().to_string();
    let keyed_by = if ptt.is_some() {
        String::new()
    } else {
        crate::radio::keyed_by(&config)
    };
    let first_snap = radio.snapshot();
    let no_uplink = radio.no_uplink();
    let second = radio.second().map(|second| (Instant::now(), second));
    let radio_reason = reason.clone();
    let cat = CatTrack::new(&first_snap.radio);
    let radio = Arc::new(Mutex::new(radio));
    let tracking = Tracking::default();
    let gate = Arc::clone(&tracking.gate);
    let rotator = match &config.rotator {
        Some(rotator) => Some(Rotator::start(rotator, Arc::clone(&gate))?),
        None => None,
    };
    let every = Duration::from_millis(500);
    let scope = config.scope.then(Arc::default);
    if let (Some(shown), Some(scope)) = (&shown, &scope) {
        shown.follow_scope(Arc::clone(scope));
    }
    let networked = matches!(
        config.native.as_ref().map(|n| &n.port),
        Some(fathom_rig::native::Port::Network(_))
    );
    let worker = Worker::start(
        Arc::clone(&radio),
        every,
        gate,
        Arc::clone(&rules),
        scope,
        networked,
    )?;
    // Whether an unkey reaches a radio. One that is missing may still come.
    let there = Arc::new(AtomicBool::new(false));
    let data_audio = Arc::new(AtomicBool::new(false));
    let (tx, view) = if config.passive_rx {
        (None, KeyView::detached())
    } else {
        there.store(
            ptt.is_some() || first_snap.radio != "none",
            Ordering::SeqCst,
        );
        let ptt = match ptt {
            Some(ptt) => ptt,
            None => Box::new(RadioPtt {
                radio: Arc::clone(&radio),
                data: Arc::clone(&data_audio),
            }) as Box<dyn Ptt>,
        };
        let ptt = interlocks.guard(ptt, Arc::clone(&there));
        let ptt = match &radios {
            Some(radios) => radios.guard(ptt, Arc::clone(&there)),
            None => ptt,
        };
        let ptt = rules.guard(ptt);
        let tx = Tx::start(ptt, config.max_key)?;
        let view = tx.view();
        (Some(tx), view)
    };
    let wsjtx = match config.wsjtx {
        Some(udp) => {
            let socket = crate::datagrams::bind(udp)?;
            socket.set_nonblocking(true)?;
            Some(socket)
        }
        None => None,
    };
    let wsjtx_addr = wsjtx.as_ref().map(UdpSocket::local_addr).transpose()?;
    let forwarder = Forwarder::new(&config.forward, wsjtx_addr)?;
    let clock = start_clock(&config.clock);
    if let (Some(shown), Some(clock)) = (&shown, &clock) {
        shown.follow_clock(Arc::clone(clock));
    }
    let audio_config = config.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let stop_thread = Arc::clone(&stop);
    let aerials = Arc::new(Aerials::default());
    let aerials_loop = Arc::clone(&aerials);
    let done_thread = Arc::clone(&done);
    let passive = config.passive_rx;
    let max_lease = config.max_lease;
    let max_key = config.max_key;
    let setup = Some(config.setup.clone()).filter(|s| *s != SetupReport::default());
    let follow = config
        .radios
        .as_ref()
        .and_then(|r| r.follow.as_deref())
        .map(Follow::new);
    let view_thread = view.clone();
    let join = thread::Builder::new()
        .name("fathom-stationd".into())
        .spawn(move || {
            let _finish = DoneFlag(done_thread);
            let (streams, audio, audio_fault) = open_audio(&audio_config);
            let world = World {
                lookups: Vec::new(),
                keyed_by,
                hub: RigHub::new(),
                arbiter: Arbiter::new(max_lease),
                worker,
                snap: first_snap,
                tx,
                view: view_thread,
                passive,
                audio,
                audio_fault,
                setup,
                wsjtx,
                forwarder,
                streams,
                trips_at_grant: 0,
                decoders: BTreeMap::new(),
                journal: Journal::default(),
                started: Instant::now(),
                max_key,
                radio_reason,
                there,
                data_audio,
                cat,
                clock,
                grid_told: None,
                owner: config.identity.clone().map(owner::Watch::new),
                shown,
                shown_at: None,
                halted: false,
                aerials: aerials_loop,
                tracking,
                rotator,
                rotator_told: None,
                amplifier,
                keyed_told: false,
                pointing: Pointing::default(),
                no_uplink,
                restoring: false,
                connections: 0,
                radios,
                interlocks,
                follow,
                decoded_at: None,
                second,
                extras: None,
                meters: None,
                scan: None,
                stepping: false,
                said: String::new(),
            };
            run(server, stop_thread, world);
        })?;
    let gateway = config
        .gateway
        .map(|options| Gateway::start(&options, addr, aerials).map_err(|e| e.to_string()));
    Ok(Running {
        stop,
        done,
        join: Some(join),
        addr,
        reason,
        view,
        wsjtx: wsjtx_addr,
        panel,
        gateway,
    })
}

struct DoneFlag(Arc<AtomicBool>);

impl Drop for DoneFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

struct Program {
    state: DecoderState,
    heard: Instant,
    /// When it last read a message.
    decoded: Option<Instant>,
    from: Reach,
}

/// How a decoder program reaches the station.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// By datagrams from this address. Always loopback.
    Datagrams(std::net::SocketAddr),
    /// It is an app on this connection.
    App(u64),
}

struct World {
    hub: RigHub,
    arbiter: Arbiter,
    /// Polls and tunes the radio off this thread.
    worker: Worker,
    /// Last dial read or set, for the welcome.
    snap: RigSnapshot,
    tx: Option<Tx>,
    view: KeyView,
    passive: bool,
    audio: Vec<AudioMeta>,
    audio_fault: Option<String>,
    setup: Option<SetupReport>,
    wsjtx: Option<UdpSocket>,
    forwarder: Forwarder,
    streams: Vec<AudioStream>,
    /// How often the watchdog had ended a key when the lease was granted.
    trips_at_grant: u64,
    /// The decoder programs that told their state, by the name each gave.
    decoders: BTreeMap<String, Program>,
    /// What changed lately.
    journal: Journal,
    /// Questions that a logger works on.
    lookups: Vec<Lookup>,
    /// How the radio is keyed, in words. Empty when it is not.
    keyed_by: String,
    started: Instant,
    max_key: Duration,
    radio_reason: String,
    /// An unkey reaches a radio.
    there: Arc<AtomicBool>,
    /// The holder of the lease sends audio to the radio's data input.
    data_audio: Arc<AtomicBool>,
    cat: CatTrack,
    /// The clock reference, when one is configured.
    clock: Option<Arc<Mutex<ClockState>>>,
    /// The grid square and whether there is a fix, as last sent.
    grid_told: Option<(String, bool)>,
    /// Whose station this is.
    owner: Option<owner::Watch>,
    /// Where the panel reads the report, when there is one.
    shown: Option<panel::Shared>,
    shown_at: Option<Instant>,
    /// What paired devices want of the antenna.
    aerials: Arc<Aerials>,
    /// Stopped by an app of a station without a panel, until it starts again.
    halted: bool,
    tracking: Tracking,
    rotator: Option<Rotator>,
    amplifier: Option<Amplifier>,
    /// What the clients last heard of the rotator.
    rotator_told: Option<RotatorState>,
    /// The apps know that the radio transmits.
    keyed_told: bool,
    /// A pointing request for the operator, or the turn it became.
    pointing: Pointing,
    /// Why no app can set the uplink here.
    no_uplink: Option<&'static str>,
    /// The radio's uplink is being put back after a lease.
    restoring: bool,
    /// Connections so far, to number the next one.
    connections: u64,
    /// The other radios of this computer, when this one takes part.
    radios: Option<Radios>,
    /// The wires that must say yes.
    interlocks: Arc<Interlocks>,
    /// The radio whose dial this one follows.
    follow: Option<Follow>,
    /// When a decoder last read a message, by both clocks.
    decoded_at: Option<(Instant, i64)>,
    /// The radio's other dial, and when it was told.
    second: Option<(Instant, SecondDial)>,
    /// The meter, the clarifier and the antenna, and when they were read.
    extras: Option<(Instant, RadioExtras)>,
    /// The other meters, and when they were read.
    meters: Option<(Instant, RadioMeters)>,
    /// Stepping through the operator's frequencies.
    scan: Option<Scan>,
    /// A step is under way.
    stepping: bool,
    /// Why something asked for on the panel was not done.
    said: String,
}

/// Start following the configured clock reference. A GPS receiver that
/// will not open is still reported, with the reason as its note.
fn start_clock(config: &ClockConfig) -> Option<Arc<Mutex<ClockState>>> {
    match config {
        ClockConfig::None => None,
        ClockConfig::Manual { offset_ms } => {
            Some(Arc::new(Mutex::new(ClockState::manual(*offset_ms))))
        }
        ClockConfig::Broadcast { audio } => {
            let state = Arc::new(Mutex::new(ClockState::broadcast()));
            clock::listen(audio.clone(), Arc::clone(&state));
            Some(state)
        }
        ClockConfig::Gps {
            device,
            baud,
            delay_ms,
            grid,
        } => {
            let state = ClockState::gps().delayed(*delay_ms);
            let state = Arc::new(Mutex::new(if *grid { state.with_place() } else { state }));
            match serial2::SerialPort::open(device, *baud) {
                Ok(mut port) => {
                    // A quiet receiver must not end the reader: wait long.
                    let _ = port.set_read_timeout(Duration::from_secs(3600));
                    clock::follow(std::io::BufReader::new(port), Arc::clone(&state));
                }
                Err(err) => state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .set_note(format!("{device} did not open: {err}")),
            }
            Some(state)
        }
    }
}

/// When the radio last answered a poll.
struct CatTrack {
    radio: String,
    last_ok: Option<Instant>,
    answering: bool,
    /// What was last published, so a change is sent once.
    published: Option<(bool, bool)>,
}

impl CatTrack {
    fn new(radio: &str) -> Self {
        Self {
            radio: radio.to_string(),
            last_ok: None,
            answering: false,
            published: None,
        }
    }

    fn health(&self, now: Instant) -> CatHealth {
        // With no radio open there is no dial to trust.
        let live = self.radio != "none";
        let age = self.last_ok.map(|at| now.saturating_duration_since(at));
        let stale = !live || age.is_none_or(|a| a > STALE_AFTER);
        CatHealth {
            radio: self.radio.clone(),
            // A poll still waiting on a silent radio is not an answer.
            answering: live && self.answering && !stale,
            last_answer_ms: age.map(|a| u64::try_from(a.as_millis()).unwrap_or(u64::MAX)),
            stale,
        }
    }
}

/// How long an answer is waited for, and how many can wait.
const LOOKUP_KEPT: Duration = Duration::from_secs(60);
const MOST_LOOKUPS: usize = 16;

struct Client {
    /// No other connection has this, though it may use the same id.
    serial: u64,
    session: Session,
    id: String,
    peer: Option<SuitePeer>,
    version: String,
    api: ApiVersion,
    health: Vec<HealthItem>,
    // Grants are broadcast. Only the requesting connection owns the grant.
    last_grant: Option<u64>,
    dead: bool,
    /// Said bye or was turned away: nothing more from it is handled.
    left: bool,
    /// Gone, and what it sent before was read.
    heard_out: bool,
}

fn run(server: Server, stop: Arc<AtomicBool>, mut world: World) {
    let _ = world.hub.claim(SuitePeer::Station);
    let _ = server.listener().set_nonblocking(true);
    let mut clients = Vec::new();
    let mut last_snap = None;
    while !stop.load(Ordering::SeqCst) && !signal::stop_requested() {
        accept(&server, &mut clients, &mut world.connections);
        let mut index = 0;
        while index < clients.len() {
            if clients[index].dead {
                index += 1;
                continue;
            }
            hear(index, &mut clients, &mut world);
            index += 1;
        }
        hear_out(&mut clients, &mut world);
        release_dead(&mut clients, &mut world);
        stop_transmit(&mut clients, &mut world);
        make_way(&mut clients, &mut world);
        if let Some((client, lease)) = world.arbiter.expire(Instant::now()) {
            release_ptt(&world);
            let reason = if world.view.trips() > world.trips_at_grant {
                ReleaseReason::Watchdog
            } else {
                ReleaseReason::Timeout
            };
            broadcast(
                &mut clients,
                &SuiteEvent::PttReleased {
                    client: client.clone(),
                    lease,
                    reason,
                },
            );
            broadcast(
                &mut clients,
                &SuiteEvent::PttState {
                    client,
                    lease,
                    keyed: false,
                },
            );
        }
        // Only a watchdog trip ends the lease here. A client's own unkey keeps it.
        if world.view.trips() > world.trips_at_grant {
            if let Some((client, lease)) = world.arbiter.take() {
                release_ptt(&world);
                broadcast(
                    &mut clients,
                    &SuiteEvent::PttReleased {
                        client: client.clone(),
                        lease,
                        reason: ReleaseReason::Watchdog,
                    },
                );
            }
        }
        world.tracking.gate.set_keyed(world.view.is_keyed());
        let busy = world.arbiter.holder().is_some();
        world.tracking.gate.set_busy(busy);
        for done in world.worker.drain() {
            match done {
                Done::PollFailed => world.cat.answering = false,
                Done::Opened(snap, no_uplink) => {
                    world.cat.radio.clone_from(&snap.radio);
                    world.radio_reason.clone_from(&snap.radio);
                    world.no_uplink = no_uplink;
                    world.there.store(true, Ordering::SeqCst);
                    if let Some(tx) = &world.tx {
                        tx.opened();
                    }
                }
                Done::StillGone(why) => world.radio_reason = why,
                Done::Transmits(on) => {
                    // An answer that was on its way when the lease ended.
                    let on = on && world.tracking.gate.lease() != 0;
                    tell_keyed(&mut clients, &mut world, on);
                }
                Done::Extras(extras) => world.extras = Some((Instant::now(), extras)),
                Done::Meters(meters) => world.meters = Some((Instant::now(), meters)),
                Done::Fired(fired) => on_fired(&mut clients, &mut world, &fired),
                Done::ExtraSet(Ok(extras)) => {
                    world.said.clear();
                    world.extras = Some((Instant::now(), extras));
                }
                Done::ExtraSet(Err(text)) => {
                    world.aerials.say(&text);
                    world.said = text;
                }
                Done::Power((serial, request_id), outcome) => {
                    let (percent, problem) = match outcome {
                        Ok(percent) => (Some(percent), String::new()),
                        Err(text) => (None, text),
                    };
                    let answer = PowerAnswer {
                        request_id,
                        percent,
                        keyed_by: world.keyed_by.clone(),
                        problem,
                    };
                    if let Some(to) = clients.iter().position(|c| c.serial == serial) {
                        send_one(&mut clients, to, &SuiteEvent::PowerAnswer { answer });
                    }
                }
                Done::Answered(serial, answer) => {
                    if let Some(to) = clients.iter().position(|c| c.serial == serial) {
                        send_one(&mut clients, to, &SuiteEvent::TuneAnswer { answer });
                    }
                }
                Done::Stepped(outcome) => on_stepped(&mut clients, &mut world, outcome),
                Done::Second(second) => world.second = second.map(|s| (Instant::now(), s)),
                Done::Polled(snap) => {
                    world.cat.answering = true;
                    world.cat.last_ok = Some(Instant::now());
                    world.snap = snap.clone();
                    if last_snap.as_ref() != Some(&snap) {
                        last_snap = Some(snap.clone());
                        let _ = world.hub.update(snap.clone());
                        broadcast(&mut clients, &SuiteEvent::RigState { snapshot: snap });
                    }
                }
                Done::Tracked(outcome) => on_tracked(&mut clients, &mut world, outcome),
                Done::Restored(outcome) => on_restored(&mut clients, &mut world, outcome),
                Done::Tuned(outcome) => apply_tune(&mut clients, &mut world, outcome),
            }
        }
        if world.shown.as_ref().is_some_and(|s| s.take_swap()) {
            if let Err(text) = swap(&mut clients, &mut world) {
                if let Some((_, second)) = &mut world.second {
                    second.problem = Some(text);
                }
            }
        }
        tell_radios(&mut world);
        follow(&mut world);
        obey(&mut clients, &mut world);
        scan(&mut world);
        publish_cat(&mut clients, &mut world);
        publish_grid(&mut clients, &mut world);
        publish_owner(&mut clients, &mut world);
        watch_tracking(&mut clients, &mut world);
        obey_devices(&mut world);
        watch_pointing(&mut world);
        show(&clients, &mut world);
        read_udp(&mut world, &mut clients);
        let _open_streams = world.streams.len();
        thread::sleep(Duration::from_millis(5));
    }
    end_tracking(&mut clients, &mut world, "the station is stopping");
    end_turn(&mut world, "The station is stopping");
    if world.arbiter.holder().is_some() {
        if let Some((client, lease)) = world.arbiter.take() {
            unkey(&world);
            broadcast(
                &mut clients,
                &SuiteEvent::PttReleased {
                    client,
                    lease,
                    reason: ReleaseReason::Shutdown,
                },
            );
        }
    }
    // Not before the key is up, and not for long: a radio that is gone must
    // not keep the station from stopping.
    let until = Instant::now() + Duration::from_secs(3);
    while world.restoring && Instant::now() < until {
        world.tracking.gate.set_keyed(world.view.is_keyed());
        for done in world.worker.drain() {
            if let Done::Restored(outcome) = done {
                on_restored(&mut clients, &mut world, outcome);
            }
        }
        thread::sleep(Duration::from_millis(5));
    }
    for client in &mut clients {
        client.session.silence();
    }
}

fn accept(server: &Server, clients: &mut Vec<Client>, connections: &mut u64) {
    loop {
        match server.accept() {
            Ok(mut session) => {
                if clients.len() >= MAX_CLIENTS {
                    let _ = session.send(&SuiteEvent::Fault {
                        text: "too many clients".into(),
                    });
                    session.silence();
                    continue;
                }
                let _ = session.set_nonblocking(true);
                *connections += 1;
                clients.push(Client {
                    serial: *connections,
                    session,
                    id: String::new(),
                    peer: None,
                    version: String::new(),
                    api: ApiVersion::ORIGINAL,
                    health: Vec::new(),
                    last_grant: None,
                    dead: false,
                    left: false,
                    heard_out: false,
                });
            }
            Err(err) if would_block(&err) => break,
            Err(_) => break,
        }
    }
}

/// Longest name of a plugin in what it publishes.
const NAME_MAX: usize = 32;

/// The same for a decoder program, of which several instances can run. One that
/// calls itself by its usual name and the name of its instance keeps both.
fn decoder_name(client: &Client, said: &str) -> String {
    let own = publisher(client);
    let instance = said
        .strip_prefix(&own)
        .and_then(|rest| rest.strip_prefix(' '))
        .is_some_and(|name| Instance::named(name).is_ok_and(|i| i.name() == Some(name)));
    if instance {
        said.into()
    } else {
        own
    }
}

/// What a client is called in what it publishes. Plugins share one peer
/// name, so their own name tells them apart.
fn publisher(client: &Client) -> String {
    match client.peer {
        Some(SuitePeer::Plugin) => {
            // One lowercase word, as an activity's source has to be.
            let name = client.id.to_ascii_lowercase();
            let words: Vec<&str> = name
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|w| !w.is_empty())
                .collect();
            let mut name = format!("plugin_{}", words.join("_"));
            name.truncate(NAME_MAX);
            name
        }
        peer => peer.unwrap_or(SuitePeer::Station).as_str().into(),
    }
}

/// A plugin cannot publish in the name of an app.
fn sign(event: &mut SuiteEvent, client: &Client) {
    if client.peer != Some(SuitePeer::Plugin) {
        return;
    }
    match event {
        SuiteEvent::Spot { spot } => spot.peer = SuitePeer::Plugin,
        SuiteEvent::MapObservation { observation } => observation.source = publisher(client),
        SuiteEvent::Activity { activity } => activity.source = publisher(client),
        _ => {}
    }
}

fn on_event(index: usize, mut event: SuiteEvent, clients: &mut [Client], world: &mut World) {
    if clients[index].peer.is_some_and(|p| !p.may_send(&event)) {
        send_one(
            clients,
            index,
            &SuiteEvent::Fault {
                text: "a plugin may not ask for this; see docs/plugins.md".into(),
            },
        );
        return;
    }
    sign(&mut event, &clients[index]);
    match event {
        SuiteEvent::Hello { .. } if !clients[index].id.is_empty() => {
            send_one(
                clients,
                index,
                &SuiteEvent::Fault {
                    text: "already connected".into(),
                },
            );
        }
        SuiteEvent::Hello {
            client,
            peer,
            version,
            api,
        } => {
            let api = api.unwrap_or(ApiVersion::ORIGINAL);
            if !ApiVersion::CURRENT.compatible_with(api) {
                send_one(
                    clients,
                    index,
                    &SuiteEvent::Fault {
                        text: format!(
                            "this station speaks API {}; the client speaks {api}",
                            ApiVersion::CURRENT
                        ),
                    },
                );
                clients[index].session.silence();
                clients[index].dead = true;
                clients[index].left = true;
                return;
            }
            let client = if client.is_empty() {
                format!("client-{index}")
            } else {
                client
            };
            clients[index].id = client.clone();
            clients[index].peer = Some(peer);
            clients[index].version = version;
            clients[index].api = api;
            clients[index].session.set_client(&client);
            clients[index].session.set_peer_api(api);
            let snap = world.snap.clone();
            send_one(
                clients,
                index,
                &SuiteEvent::Welcome {
                    version: VERSION.into(),
                    api: Some(ApiVersion::CURRENT),
                },
            );
            send_one(clients, index, &SuiteEvent::RigState { snapshot: snap });
            if api.supports(ApiVersion::DIAGNOSTICS) {
                let health = world.cat.health(Instant::now());
                send_one(clients, index, &SuiteEvent::CatHealth { health });
            }
            if api.supports(ApiVersion::TRACKING) {
                if let Some(state) = world.rotator_told {
                    send_one(clients, index, &SuiteEvent::RotatorState { state });
                }
            }
            if api.supports(ApiVersion::DECODES) {
                for program in world.decoders.values() {
                    let state = program.state.clone();
                    send_one(clients, index, &SuiteEvent::DecoderState { state });
                }
            }
            if api.supports(ApiVersion::GRID) {
                if let Some((grid, fixed)) = world.grid_told.clone() {
                    send_one(clients, index, &SuiteEvent::StationGrid { grid, fixed });
                }
            }
            if api.supports(ApiVersion::IDENTITY) {
                let owner = world.owner.as_ref().map(|o| o.now().clone());
                if let Some(identity) = owner.filter(|o| !o.is_empty()) {
                    send_one(clients, index, &SuiteEvent::StationIdentity { identity });
                }
            }
            for audio in world.audio.clone() {
                send_one(clients, index, &SuiteEvent::Audio { audio });
            }
            if let Some(text) = world.audio_fault.clone() {
                send_one(clients, index, &SuiteEvent::Fault { text });
            }
        }
        SuiteEvent::Bye { .. } => {
            clients[index].session.silence();
            clients[index].dead = true;
            clients[index].left = true;
        }
        SuiteEvent::Claim { peer, .. } => {
            send_one(
                clients,
                index,
                &SuiteEvent::ClaimDenied {
                    owner: SuitePeer::Station,
                    peer,
                },
            );
        }
        SuiteEvent::Release { .. } | SuiteEvent::RigState { .. } => {
            send_one(
                clients,
                index,
                &SuiteEvent::Fault {
                    text: "the station owns the radio".into(),
                },
            );
        }
        SuiteEvent::Qsy {
            freq_hz,
            mode,
            call,
        } => {
            if refuse_move(index, clients, world, freq_hz) {
                return;
            }
            taken_over(clients, world);
            world.hub.queue_qsy(QsyRequest {
                freq_hz,
                mode: mode.clone(),
                call: call.clone(),
            });
            world.worker.send(Job::Qsy {
                freq_hz,
                mode: mode.clone(),
            });
            broadcast(
                clients,
                &SuiteEvent::Qsy {
                    freq_hz,
                    mode,
                    call,
                },
            );
        }
        SuiteEvent::SetDial {
            freq_hz,
            mode,
            passband_hz,
        } => {
            if refuse_move(index, clients, world, freq_hz) {
                return;
            }
            taken_over(clients, world);
            tune(clients, world, freq_hz, mode.as_deref(), passband_hz);
        }
        SuiteEvent::SetSplit {
            enabled,
            tx_freq_hz,
        } => {
            let to = tx_freq_hz.filter(|_| enabled).unwrap_or(world.snap.freq_hz);
            if refuse_move(index, clients, world, to) {
                return;
            }
            taken_over(clients, world);
            world.worker.send(Job::SetSplit {
                enabled,
                tx_freq_hz,
            });
        }
        SuiteEvent::SetSecond { freq_hz, mode } => {
            if let Err(text) = second_is_free(world, freq_hz) {
                send_one(clients, index, &SuiteEvent::Fault { text });
                return;
            }
            world.worker.send(Job::SetSecond { freq_hz, mode });
        }
        SuiteEvent::SwapDials => {
            if let Err(text) = swap(clients, world) {
                send_one(clients, index, &SuiteEvent::Fault { text });
            }
        }
        SuiteEvent::PttRequest { client, hold_ms } => {
            if client.is_empty() || client != clients[index].id {
                send_one(
                    clients,
                    index,
                    &SuiteEvent::Fault {
                        text: "hello required".into(),
                    },
                );
                return;
            }
            if world.passive {
                send_one(
                    clients,
                    index,
                    &SuiteEvent::PttDeny {
                        client,
                        holder: "passive receive".into(),
                    },
                );
                return;
            }
            if tx_stopped(world) {
                send_one(
                    clients,
                    index,
                    &SuiteEvent::PttDeny {
                        client,
                        holder: "the operator stopped it, and allows it on the station panel"
                            .into(),
                    },
                );
                return;
            }
            if world.arbiter.holder() == Some(client.as_str())
                && clients[index].last_grant != world.arbiter.current_id()
            {
                send_one(
                    clients,
                    index,
                    &SuiteEvent::PttDeny {
                        holder: client.clone(),
                        client,
                    },
                );
                return;
            }
            let hold = Duration::from_millis(hold_ms.min(3_600_000));
            let before = world.arbiter.current_id();
            match world.arbiter.request(&client, Instant::now(), hold) {
                Ok(grant) => {
                    // A longer hold on the same lease does not forget a trip.
                    if before != Some(grant.id) {
                        world.trips_at_grant = world.view.trips();
                        world.data_audio.store(false, Ordering::SeqCst);
                    }
                    clients[index].last_grant = Some(grant.id);
                    broadcast(
                        clients,
                        &SuiteEvent::PttGrant {
                            client,
                            lease: grant.id,
                            hold_ms: grant.hold_ms,
                        },
                    );
                }
                Err(holder) => send_one(clients, index, &SuiteEvent::PttDeny { client, holder }),
            }
        }
        SuiteEvent::PttKey { ref client, lease }
        | SuiteEvent::PttUnkey { ref client, lease }
        | SuiteEvent::PttRelease { ref client, lease }
        | SuiteEvent::PttAudio {
            ref client, lease, ..
        } if client != &clients[index].id || clients[index].last_grant != Some(lease) => {
            send_one(
                clients,
                index,
                &SuiteEvent::Fault {
                    text: "lease belongs to another session".into(),
                },
            );
        }
        // For the next key. The one that lasts goes on as it began.
        SuiteEvent::PttAudio {
            client,
            lease,
            audio,
        } => {
            let holds = world.arbiter.authorize(&client, lease, Instant::now());
            if holds.is_ok() {
                let data = audio == TxAudio::Data;
                world.data_audio.store(data, Ordering::SeqCst);
            }
        }
        SuiteEvent::PttKey { client, lease } => {
            if world.passive || world.tx.is_none() {
                send_one(
                    clients,
                    index,
                    &SuiteEvent::PttDeny {
                        client,
                        holder: "passive receive".into(),
                    },
                );
                return;
            }
            match world.arbiter.authorize(&client, lease, Instant::now()) {
                Ok(()) => {
                    // Before the key, so a tracking step cannot move the dial under it.
                    world.tracking.gate.set_keyed(true);
                    let keyed = world
                        .tx
                        .as_ref()
                        .and_then(|tx| tx.key(world.trips_at_grant).err());
                    match keyed {
                        None => broadcast(
                            clients,
                            &SuiteEvent::PttState {
                                client,
                                lease,
                                keyed: true,
                            },
                        ),
                        Some(err) => {
                            let text = err.to_string();
                            if err.kind() == ErrorKind::ResourceBusy {
                                let peer = clients[index].peer;
                                world.journal.note(
                                    Instant::now(),
                                    EventKind::RadioInTheWay,
                                    peer,
                                    &text,
                                );
                            }
                            send_one(clients, index, &SuiteEvent::Fault { text });
                        }
                    }
                }
                Err(AuthError::Busy(holder)) => {
                    send_one(clients, index, &SuiteEvent::PttDeny { client, holder });
                }
                Err(AuthError::None) => send_one(
                    clients,
                    index,
                    &SuiteEvent::PttDeny {
                        client,
                        holder: "none".into(),
                    },
                ),
                Err(AuthError::Expired) => send_one(
                    clients,
                    index,
                    &SuiteEvent::Fault {
                        text: "lease expired".into(),
                    },
                ),
            }
        }
        SuiteEvent::PttUnkey { client, lease } => {
            if world.passive {
                send_one(
                    clients,
                    index,
                    &SuiteEvent::PttDeny {
                        client,
                        holder: "passive receive".into(),
                    },
                );
                return;
            }
            match world.arbiter.authorize(&client, lease, Instant::now()) {
                Ok(()) => {
                    unkey(world);
                    broadcast(
                        clients,
                        &SuiteEvent::PttState {
                            client,
                            lease,
                            keyed: false,
                        },
                    );
                }
                // The lease has ended, so this client is not keyed. Say so.
                Err(AuthError::Busy(holder)) => {
                    send_one(clients, index, &SuiteEvent::PttDeny { client, holder });
                }
                Err(AuthError::None | AuthError::Expired) => send_one(
                    clients,
                    index,
                    &SuiteEvent::PttDeny {
                        client,
                        holder: "none".into(),
                    },
                ),
            }
        }
        SuiteEvent::PttRelease { client, lease } => {
            if world.arbiter.release(&client, lease).is_some() {
                unkey(world);
                broadcast(
                    clients,
                    &SuiteEvent::PttReleased {
                        client: client.clone(),
                        lease,
                        reason: ReleaseReason::Client,
                    },
                );
                broadcast(
                    clients,
                    &SuiteEvent::PttState {
                        client,
                        lease,
                        keyed: false,
                    },
                );
            }
        }
        SuiteEvent::Dial { .. }
        | SuiteEvent::Spot { .. }
        | SuiteEvent::QsoLogged { .. }
        | SuiteEvent::Audio { .. }
        | SuiteEvent::ClearDecodes { .. } => broadcast(clients, &event),
        SuiteEvent::MapObservation { ref observation } => match observation.problem() {
            None => broadcast_since(clients, &event, ApiVersion::MAP),
            Some(text) => send_one(
                clients,
                index,
                &SuiteEvent::Fault {
                    text: text.to_string(),
                },
            ),
        },
        // Relayed, and put before the operator when the station has a rotator
        // and a panel. The request itself never moves anything. The sender's
        // id comes from its connection, not from the request.
        SuiteEvent::PointRequest { mut request } => match request.problem() {
            None => {
                request.client = clients[index].id.clone();
                let busy = world.tracking.loan().is_some_and(|l| l.request.rotator);
                if world.rotator.is_some() && world.shown.is_some() && !busy {
                    let id = world.tracking.number();
                    world.pointing.ask(id, request.clone(), Instant::now());
                    world.shown_at = None;
                }
                broadcast_since(
                    clients,
                    &SuiteEvent::PointRequest { request },
                    ApiVersion::POINTING,
                );
            }
            Some(text) => send_one(
                clients,
                index,
                &SuiteEvent::Fault {
                    text: text.to_string(),
                },
            ),
        },
        // Relayed only. The station keys nothing for a message: the app that
        // sends for the owner takes the PTT lease. Nothing is queued, so a
        // client that connects later never sees an earlier request.
        SuiteEvent::MessageRequest { mut request } => match request.problem() {
            None => {
                request.client = clients[index].id.clone();
                let since = match request.kind {
                    MessageKind::Digital => ApiVersion::DIGITAL_MESSAGES,
                    MessageKind::Cw | MessageKind::Voice => ApiVersion::MESSAGES,
                };
                broadcast_since(clients, &SuiteEvent::MessageRequest { request }, since);
            }
            Some(text) => send_one(
                clients,
                index,
                &SuiteEvent::Fault {
                    text: text.to_string(),
                },
            ),
        },
        // Relayed only. The logger opens it for review; nothing is saved here.
        SuiteEvent::DraftRequest { mut request } => match request.problem() {
            None => {
                request.client = clients[index].id.clone();
                broadcast_since(
                    clients,
                    &SuiteEvent::DraftRequest { request },
                    ApiVersion::DRAFTS,
                );
            }
            Some(text) => send_one(
                clients,
                index,
                &SuiteEvent::Fault {
                    text: text.to_string(),
                },
            ),
        },
        SuiteEvent::LookupRequest { request } => ask_logger(index, request, clients, world),
        SuiteEvent::PowerRequest { request } => match request.problem() {
            Some(text) => {
                let text = text.to_string();
                send_one(clients, index, &SuiteEvent::Fault { text });
            }
            None => world.worker.send(Job::Power {
                asker: (clients[index].serial, request.request_id),
                percent: request.percent,
            }),
        },
        SuiteEvent::TuneRequest { request } => ask_tune(index, request, clients, world),
        SuiteEvent::LogRequest { request } => ask_log(index, request, clients, world),
        // Only the logger that was asked can answer, and only once.
        SuiteEvent::LookupAnswer { answer } if answer.invalid().is_none() => {
            if let Some(to) = asker(index, &answer.request_id, clients, world) {
                send_one(clients, to, &SuiteEvent::LookupAnswer { answer });
            }
        }
        SuiteEvent::LogAnswer { answer } if answer.invalid().is_none() => {
            if let Some(to) = asker(index, &answer.request_id, clients, world) {
                send_one(clients, to, &SuiteEvent::LogAnswer { answer });
            }
        }
        // It fills in the program's own form and never asks it to send.
        // An app that decodes by itself (API 1.15). Its name is the one it
        // connected with.
        SuiteEvent::Decode { mut decode } => match decode.problem() {
            None => {
                let peer = clients[index].peer.unwrap_or(SuitePeer::Station);
                decode.program = decoder_name(&clients[index], &decode.program);
                world.has_decoded(&decode.program);
                if !decode.playback {
                    relay_spot(clients, &decode, peer);
                }
                broadcast_since(clients, &SuiteEvent::Decode { decode }, ApiVersion::DECODES);
            }
            Some(text) => send_one(
                clients,
                index,
                &SuiteEvent::Fault {
                    text: text.to_string(),
                },
            ),
        },
        SuiteEvent::DecoderState { mut state } => {
            let from = Reach::App(clients[index].serial);
            state.program = decoder_name(&clients[index], &state.program);
            if state.closed {
                if let Some(program) = world.decoders.remove(&state.program) {
                    told_closed(clients, program.state);
                }
            } else {
                told_state(world, clients, state, from);
            }
        }
        SuiteEvent::AppHealth { items } => match HealthItem::problem_with(&items) {
            None => clients[index].health = items,
            Some(text) => send_one(
                clients,
                index,
                &SuiteEvent::Fault {
                    text: text.to_string(),
                },
            ),
        },
        SuiteEvent::DecoderSetup { request } => {
            if let Err(text) = fill_decoder(world, &request) {
                send_one(clients, index, &SuiteEvent::Fault { text });
            }
        }
        SuiteEvent::DecoderWanted { ref wanted } => match wanted.problem() {
            None => broadcast_since(clients, &event, ApiVersion::DECODER_WANTED),
            Some(text) => send_one(
                clients,
                index,
                &SuiteEvent::Fault {
                    text: text.to_string(),
                },
            ),
        },
        SuiteEvent::Activity { ref activity } => match activity.problem() {
            None => {
                if let Some(peer) = clients[index].peer {
                    world.journal.line(Instant::now(), peer, activity);
                }
                broadcast_since(clients, &event, ApiVersion::ACTIVITY);
            }
            Some(text) => send_one(
                clients,
                index,
                &SuiteEvent::Fault {
                    text: text.to_string(),
                },
            ),
        },
        SuiteEvent::TrackingRequest { request } => ask_tracking(index, request, clients, world),
        SuiteEvent::TrackingStep { step } => step_tracking(index, step, clients, world),
        SuiteEvent::TrackingRelease { request_id } => {
            let serial = clients[index].serial;
            if world
                .tracking
                .loan()
                .is_some_and(|l| l.from == serial && l.request.request_id == request_id)
            {
                end_tracking(clients, world, "the app gave it back");
            }
        }
        SuiteEvent::MessageChange { mut change } => match change.problem() {
            None => {
                change.client = clients[index].id.clone();
                broadcast_since(
                    clients,
                    &SuiteEvent::MessageChange { change },
                    ApiVersion::MESSAGE_CHANGE,
                );
            }
            Some(text) => send_one(
                clients,
                index,
                &SuiteEvent::Fault {
                    text: text.to_string(),
                },
            ),
        },
        SuiteEvent::MessageStop { mut stop } => {
            stop.client = clients[index].id.clone();
            broadcast_since(
                clients,
                &SuiteEvent::MessageStop { stop },
                ApiVersion::MESSAGES,
            );
        }
        // Relayed only. The program that sends it takes the lease and holds
        // the key, and ends when the pieces stop coming.
        SuiteEvent::VoiceSound { mut sound } => match sound.problem() {
            None => {
                sound.client = clients[index].id.clone();
                broadcast_since(
                    clients,
                    &SuiteEvent::VoiceSound { sound },
                    ApiVersion::VOICE_SOUND,
                );
            }
            Some(text) => send_one(
                clients,
                index,
                &SuiteEvent::Fault {
                    text: text.to_string(),
                },
            ),
        },
        // Relayed only, like message requests. The sender takes the lease.
        SuiteEvent::VoiceState { mut state } => match state.problem() {
            None => {
                state.client = clients[index].id.clone();
                broadcast_since(
                    clients,
                    &SuiteEvent::VoiceState { state },
                    ApiVersion::VOICE,
                );
            }
            Some(text) => send_one(
                clients,
                index,
                &SuiteEvent::Fault {
                    text: text.to_string(),
                },
            ),
        },
        // Relayed only. It says what an app did under its own lease.
        SuiteEvent::MessageState { mut state } => match state.problem() {
            None => {
                state.client = clients[index].id.clone();
                broadcast_since(
                    clients,
                    &SuiteEvent::MessageState { state },
                    ApiVersion::MESSAGE_STATE,
                );
            }
            Some(text) => send_one(
                clients,
                index,
                &SuiteEvent::Fault {
                    text: text.to_string(),
                },
            ),
        },
        // Relayed only, and only from the logger: another app must not say
        // which contest the operator is in.
        SuiteEvent::ContestState { mut state } => {
            let foreign = clients[index].peer != Some(SuitePeer::FathomLogger);
            let problem = if foreign {
                Some("only the logger says which contest this is")
            } else {
                state.problem()
            };
            if let Some(text) = problem {
                let text = text.to_string();
                send_one(clients, index, &SuiteEvent::Fault { text });
            } else {
                state.client = clients[index].id.clone();
                broadcast_since(
                    clients,
                    &SuiteEvent::ContestState { state },
                    ApiVersion::CONTEST,
                );
            }
        }
        // The same: only the logger has the spots and the log to judge them by.
        SuiteEvent::BandMarkers { mut list } => {
            let foreign = clients[index].peer != Some(SuitePeer::FathomLogger);
            let problem = if foreign {
                Some("only the logger says which stations to mark")
            } else {
                list.problem()
            };
            if let Some(text) = problem {
                let text = text.to_string();
                send_one(clients, index, &SuiteEvent::Fault { text });
            } else {
                list.client = clients[index].id.clone();
                broadcast_since(
                    clients,
                    &SuiteEvent::BandMarkers { list },
                    ApiVersion::BAND_MARKERS,
                );
            }
        }
        SuiteEvent::SignalsHeard { mut heard } => match heard.problem() {
            Some(text) => {
                let text = text.to_string();
                send_one(clients, index, &SuiteEvent::Fault { text });
            }
            None => {
                heard.client = clients[index].id.clone();
                let event = SuiteEvent::SignalsHeard { heard };
                broadcast_since(clients, &event, ApiVersion::SIGNALS);
            }
        },
        SuiteEvent::StationSelected { mut selection } => {
            if let Some(text) = selection.problem() {
                let text = text.to_string();
                send_one(clients, index, &SuiteEvent::Fault { text });
            } else {
                selection.client = clients[index].id.clone();
                let event = SuiteEvent::StationSelected { selection };
                // The app that says it knows it already.
                for other in (0..clients.len()).filter(|other| *other != index) {
                    if clients[other].api.supports(ApiVersion::SELECTIONS) {
                        send_one(clients, other, &event);
                    }
                }
            }
        }
        // It can only make things stop, so any app may ask, also while it has
        // no name yet.
        SuiteEvent::StationStop { by, .. } => stop_all(index, &by, clients, world),
        SuiteEvent::VoxArm { mut arm } => match arm.problem() {
            None => {
                arm.client = clients[index].id.clone();
                broadcast_since(clients, &SuiteEvent::VoxArm { arm }, ApiVersion::VOICE);
            }
            Some(text) => send_one(
                clients,
                index,
                &SuiteEvent::Fault {
                    text: text.to_string(),
                },
            ),
        },
        SuiteEvent::DiagnosticsRequest { .. } => {
            let mut report = report(clients, world);
            // Leave out clients whose names the asking client cannot read.
            let api = clients[index].api;
            report.clients.retain(|c| api.supports(c.peer.since()));
            send_one(
                clients,
                index,
                &SuiteEvent::Diagnostics {
                    report: Box::new(report),
                },
            );
        }
        // Station-to-client events, and events from a later API.
        _ => {}
    }
}

fn report(clients: &[Client], world: &World) -> StationReport {
    let now = Instant::now();
    let lease = world.arbiter.holder().map(|client| LeaseReport {
        client: client.to_string(),
        lease: world.arbiter.current_id().unwrap_or(0),
        keyed: world.view.is_keyed(),
    });
    StationReport {
        api: ApiVersion::CURRENT,
        version: VERSION.into(),
        uptime_ms: millis(now.saturating_duration_since(world.started)),
        armed: !world.passive,
        max_key_ms: millis(world.max_key),
        watchdog_trips: world.view.trips(),
        radio_reason: world.radio_reason.clone(),
        cat: world.cat.health(now),
        rig: world.snap.clone(),
        lease,
        clients: clients
            .iter()
            .filter(|c| !c.dead)
            .filter_map(|c| {
                Some(ClientReport {
                    client: c.id.clone(),
                    peer: c.peer?,
                    version: c.version.clone(),
                    api: c.api,
                    health: c.health.clone(),
                })
            })
            .collect(),
        audio: world.audio.clone(),
        audio_fault: world.audio_fault.clone(),
        clock: world.clock.as_ref().map(|clock| {
            clock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .report(now)
        }),
        tracking: world.tracking.report(now),
        rotator: world.rotator.as_ref().and_then(|r| r.state(now)),
        pointing: world.pointing.report(
            world.rotator.as_ref().map(Rotator::limits),
            world.rotator.as_ref().and_then(|r| r.state(now)),
            now,
        ),
        setup: world.setup.clone(),
        tx_stopped: tx_stopped(world),
        forwards: world.forwarder.report(now),
        decoders: world
            .decoders
            .values()
            .map(|p| DecoderReport {
                program: p.state.program.clone(),
                dial_hz: p.state.dial_hz,
                mode: p.state.mode.clone(),
                transmitting: p.state.transmitting,
                tx_enabled: p.state.tx_enabled,
                heard_ms: millis(now.saturating_duration_since(p.heard)),
                decoded_ms: p
                    .decoded
                    .map(|at| millis(now.saturating_duration_since(at))),
            })
            .collect(),
        events: world.journal.newest(now),
        radios: world.radios.as_ref().map(Radios::seen).unwrap_or_default(),
        interlocks: world.interlocks.report(),
        meters: world
            .meters
            .as_ref()
            .filter(|(at, m)| {
                now.saturating_duration_since(*at) < METERS_OLD && *m != RadioMeters::default()
            })
            .map(|(_, meters)| meters.clone()),
        amplifier: world.amplifier.as_ref().map(|a| a.board().report()),
        extras: world
            .extras
            .as_ref()
            .filter(|(at, _)| now.saturating_duration_since(*at) < EXTRAS_OLD)
            .map(|(_, extras)| extras.clone()),
        second: world.second.clone().map(|(told, second)| SecondDial {
            age_ms: second
                .age_ms
                .map(|age| age.saturating_add(millis(now.saturating_duration_since(told)))),
            ..second
        }),
    }
}

/// Tell the apps whose station this is when that changed.
fn publish_owner(clients: &mut [Client], world: &mut World) {
    let changed = world.owner.as_mut().and_then(|o| o.changed(Instant::now()));
    if let Some(identity) = changed.cloned() {
        let event = SuiteEvent::StationIdentity { identity };
        broadcast_since(clients, &event, ApiVersion::IDENTITY);
    }
}

/// Tell the apps where the station is when that changed.
fn publish_grid(clients: &mut [Client], world: &mut World) {
    let Some(clock) = world.clock.as_ref() else {
        return;
    };
    let now = clock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .grid(Instant::now());
    if now == world.grid_told {
        return;
    }
    world.grid_told.clone_from(&now);
    if let Some((grid, fixed)) = now {
        let event = SuiteEvent::StationGrid { grid, fixed };
        broadcast_since(clients, &event, ApiVersion::GRID);
    }
}

fn tx_stopped(world: &World) -> bool {
    world.halted || world.shown.as_ref().is_some_and(|s| s.tx_stopped())
}

/// Stop the transmitter, the antenna and tracking. Transmitting stays stopped
/// until the operator allows it on the panel or starts the station again.
fn stop_all(from: usize, by: &str, clients: &mut [Client], world: &mut World) {
    let by: String = by.chars().filter(|c| !c.is_control()).take(40).collect();
    let by = match by.trim() {
        "" => publisher(&clients[from]),
        name => name.to_string(),
    };
    if !tx_stopped(world) {
        world.journal.stopped_by.clone_from(&by);
        match &world.shown {
            Some(shown) => shown.stop_tx(),
            None => world.halted = true,
        }
    }
    stop_transmit(clients, world);
    end_turn(world, "It was stopped from another program");
    end_tracking(clients, world, "the station was stopped");
    world.shown_at = None;
    let client = clients[from].id.clone();
    broadcast_since(
        clients,
        &SuiteEvent::StationStop { client, by },
        ApiVersion::STATION_STOP,
    );
}

/// Note what a rule did, and stop transmitting when it says so. It stays
/// stopped until the operator allows it, as after a press on the panel.
fn on_fired(clients: &mut [Client], world: &mut World, fired: &Fired) {
    let kind = if fired.stop {
        EventKind::RuleStopped
    } else {
        EventKind::RuleDone
    };
    let now = Instant::now();
    world.journal.note(now, kind, None, &fired.said);
    if !fired.stop || world.passive {
        return;
    }
    if !tx_stopped(world) {
        world.journal.stopped_by = "a rule".into();
        match &world.shown {
            Some(shown) => shown.stop_tx(),
            None => world.halted = true,
        }
    }
    stop_transmit(clients, world);
    let text = format!("stopped transmitting: rule {}", fired.said);
    broadcast(clients, &SuiteEvent::Fault { text });
}

/// End the transmit lease when the operator stopped transmitting. Clients are
/// told that the station ended it, which every version knows.
fn stop_transmit(clients: &mut [Client], world: &mut World) {
    if tx_stopped(world) {
        end_lease(clients, world);
    }
}

/// Unkey and end the lease by the station's own decision.
fn end_lease(clients: &mut [Client], world: &mut World) {
    let Some((client, lease)) = world.arbiter.take() else {
        return;
    };
    unkey(world);
    broadcast(
        clients,
        &SuiteEvent::PttReleased {
            client: client.clone(),
            lease,
            reason: ReleaseReason::Shutdown,
        },
    );
    broadcast(
        clients,
        &SuiteEvent::PttState {
            client,
            lease,
            keyed: false,
        },
    );
}

/// Stop transmitting when this radio got in the way of another one, or an
/// interlock ended the key.
fn make_way(clients: &mut [Client], world: &mut World) {
    let ended = world.interlocks.take_ended();
    let Some(why) = ended.or_else(|| world.radios.as_ref().and_then(Radios::clash)) else {
        return;
    };
    let kind = EventKind::RadioInTheWay;
    world.journal.note(Instant::now(), kind, None, &why);
    end_lease(clients, world);
    let text = format!("stopped transmitting: {why}");
    broadcast(clients, &SuiteEvent::Fault { text });
}

/// Tune for an app that gets an answer of its own.
fn ask_tune(index: usize, request: TuneRequest, clients: &mut [Client], world: &mut World) {
    if let Some(text) = request.problem() {
        let text = text.to_string();
        send_one(clients, index, &SuiteEvent::Fault { text });
        return;
    }
    if let Err(problem) = may_move(world, request.freq_hz) {
        let answer = TuneAnswer {
            request_id: request.request_id,
            problem,
            ..TuneAnswer::default()
        };
        send_one(clients, index, &SuiteEvent::TuneAnswer { answer });
        return;
    }
    taken_over(clients, world);
    world.worker.send(Job::Tune {
        asker: clients[index].serial,
        request,
    });
}

/// Note that the radio is about to move, and refuse it while it transmits.
fn may_move(world: &World, hz: u64) -> Result<(), String> {
    if world.view.is_keyed() {
        return Err(TRANSMITS.into());
    }
    world.radios.as_ref().map_or(Ok(()), |r| r.moving(hz))
}

/// Say why the radio may not move now, if so.
fn refuse_move(index: usize, clients: &mut [Client], world: &World, hz: u64) -> bool {
    let Err(text) = may_move(world, hz) else {
        return false;
    };
    send_one(clients, index, &SuiteEvent::Fault { text });
    true
}

/// Whether the radio's other dial may be moved to `hz` now.
fn second_is_free(world: &World, hz: u64) -> Result<(), String> {
    if world.second.is_none() {
        return Err("the station was not told about a second dial (--second-vfo)".into());
    }
    if world.arbiter.holder().is_some() || world.view.is_keyed() {
        return Err("the transmitter is in use".into());
    }
    if world.tracking.loan().is_some_and(|l| l.granted) || world.restoring {
        return Err("the radio is lent to an app that follows a satellite".into());
    }
    // With split it may be where the radio transmits.
    match &world.radios {
        Some(radios) => radios.moving(hz),
        None => Ok(()),
    }
}

/// Exchange the two dials, for an app or from the panel.
fn swap(clients: &mut [Client], world: &mut World) -> Result<(), String> {
    let to = world.second.as_ref().map_or(0, |(_, s)| s.freq_hz);
    if world.second.is_some() && to == 0 {
        return Err("the second dial has not been read yet".into());
    }
    second_is_free(world, to)?;
    taken_over(clients, world);
    world.worker.send(Job::Swap);
    Ok(())
}

/// Whether the station may tune the radio by itself now.
fn is_free(world: &World) -> bool {
    world.arbiter.holder().is_none()
        && !world.view.is_keyed()
        && !world.restoring
        && !world.tracking.loan().is_some_and(|l| l.granted)
}

/// Put the amplifier in the line or past it. Past it is always allowed. Into
/// it needs a quiet transmitter, because relays do not like to switch power.
fn amplify(world: &World, operate: bool) -> Result<(), String> {
    let amplifier = world.amplifier.as_ref().ok_or("there is no amplifier")?;
    if operate && world.passive {
        return Err("this station only receives".into());
    }
    if operate && world.view.is_keyed() {
        return Err("the radio transmits".into());
    }
    amplifier.operate(operate);
    Ok(())
}

/// Do what was pressed under the radio on the panel.
fn obey(clients: &mut [Client], world: &mut World) {
    let orders = world.shown.as_ref().map(|s| s.take_orders());
    for order in orders.unwrap_or_default() {
        world.said.clear();
        let done = match order {
            Order::Rit(hz) => {
                world.worker.send(Job::SetRit(hz));
                Ok(())
            }
            Order::Antenna(name) => {
                world.worker.send(Job::SetAntenna(name));
                Ok(())
            }
            // Either may send with the next key, and the tuner by itself.
            Order::Tuner(true) | Order::Amplifier(true) if tx_stopped(world) => {
                Err("transmitting is stopped. Allow it first".into())
            }
            Order::Tuner(on) => {
                world.worker.send(Job::SetTuner(on));
                Ok(())
            }
            Order::Amplifier(operate) => amplify(world, operate),
            Order::Go(to) => go(clients, world, to),
            Order::Scan(_) if !is_free(world) => Err("the radio is in use".into()),
            Order::Scan(_) if world.follow.as_ref().is_some_and(|f| f.paused().is_none()) => {
                Err("this radio follows another one. Pause that first".into())
            }
            Order::Scan(scan) => {
                world.scan = Some(scan);
                Ok(())
            }
            Order::StopScan => {
                world.scan = None;
                Ok(())
            }
        };
        if let Err(text) = done {
            world.said = text;
        }
    }
}

/// Tune to a kept frequency.
fn go(clients: &mut [Client], world: &mut World, to: Memory) -> Result<(), String> {
    if world.arbiter.holder().is_some() || world.view.is_keyed() {
        return Err("the transmitter is in use".into());
    }
    if let Some(radios) = &world.radios {
        radios.moving(to.freq_hz)?;
    }
    taken_over(clients, world);
    let mode = Some(to.mode).filter(|m| !m.is_empty());
    tune(clients, world, to.freq_hz, mode.as_deref(), None);
    Ok(())
}

/// Step through the operator's frequencies. Whatever else wants the radio
/// ends it.
fn scan(world: &mut World) {
    let free = is_free(world);
    // The meter is read while somebody looks at it.
    let watched =
        world.shown.as_ref().is_some_and(|s| s.is_watched()) || world.aerials.is_watched();
    let looks = if world.scan.is_some() {
        LOOK_SCANNING_MS
    } else if watched {
        LOOK_WATCHED_MS
    } else {
        0
    };
    world.tracking.gate.set_looks(looks);
    if let Some(scan) = &mut world.scan {
        let seen = Seen {
            freq_hz: world.snap.freq_hz,
            moving: world.stepping,
            signal: world
                .extras
                .as_ref()
                .and_then(|(at, e)| Some((e.signal_db?, *at))),
        };
        let next = if free {
            scan.next(seen, Instant::now())
        } else {
            Next::End("the radio is wanted for something else")
        };
        let ends = match next {
            Next::Stay => None,
            Next::End(why) => Some(why.to_string()),
            Next::Tune(freq_hz, mode) => {
                let moves = world.radios.as_ref().map_or(Ok(()), |r| r.moving(freq_hz));
                if moves.is_ok() {
                    world.stepping = true;
                    world.worker.send(Job::Step { freq_hz, mode });
                }
                moves.err()
            }
        };
        if let Some(why) = ends {
            world.scan = None;
            world.said = format!("The scan ended: {why}");
        }
    }
    if let Some(shown) = &world.shown {
        let at = world.scan.as_ref().map(Scan::at);
        shown.show_beside(Beside {
            scan: at.map(|(name, _)| name.to_string()),
            held: at.is_some_and(|(_, held)| held),
            said: world.said.clone(),
        });
    }
}

fn on_stepped(clients: &mut [Client], world: &mut World, outcome: Result<RigSnapshot, String>) {
    world.stepping = false;
    match outcome {
        Ok(snap) => apply_tune(clients, world, Ok(snap)),
        Err(why) => {
            if let Some(radios) = &world.radios {
                radios.arrived();
            }
            if world.scan.take().is_some() {
                world.said = format!("The scan ended: {why}");
            }
        }
    }
}

/// Let the other radios know what this one does.
fn tell_radios(world: &mut World) {
    let Some(radios) = &world.radios else {
        return;
    };
    let newest = world.decoders.values().filter_map(|p| p.decoded).max();
    // Worked out once for each message, or it would change by itself.
    if newest != world.decoded_at.map(|(at, _)| at) {
        world.decoded_at = newest.map(|at| {
            let ago = i64::try_from(at.elapsed().as_millis()).unwrap_or(i64::MAX);
            (at, utc_now_ms() - ago)
        });
    }
    let snap = &world.snap;
    let split = snap.split && snap.tx_freq_hz != 0;
    radios.tell(Now {
        freq_hz: snap.freq_hz,
        tx_hz: if split { snap.tx_freq_hz } else { snap.freq_hz },
        mode: snap.mode.clone(),
        answering: world.cat.health(Instant::now()).answering,
        armed: !world.passive,
        paused: world.follow.as_ref().and_then(Follow::paused),
        decoders: world.decoders.len(),
        decoded: world.decoded_at.map(|(_, utc)| utc),
    });
}

/// Take the dial to where the followed radio is.
fn follow(world: &mut World) {
    let (Some(follow), Some(radios)) = (&mut world.follow, &world.radios) else {
        return;
    };
    match world.shown.as_ref().and_then(|s| s.take_follow()) {
        Some(true) => {
            world.scan = None;
            follow.resume();
        }
        Some(false) => follow.pause("you paused it"),
        None => {}
    }
    let free = world.arbiter.holder().is_none()
        && !world.view.is_keyed()
        && !world.restoring
        && !world.tracking.loan().is_some_and(|l| l.granted)
        && world.cat.health(Instant::now()).answering;
    let at = (world.snap.freq_hz, world.snap.mode.as_str());
    if let Some((freq_hz, mode)) = follow.next(&radios.seen(), at, free) {
        match radios.moving(freq_hz) {
            Ok(()) => world.worker.send(Job::SetDial {
                freq_hz,
                mode,
                passband_hz: None,
            }),
            Err(why) => follow.arrived(Err(&why)),
        }
    }
}

/// An app asks to borrow the receiver or the rotator. The operator answers on
/// the panel, so without one the answer is no.
fn ask_tracking(
    index: usize,
    mut request: TrackingRequest,
    clients: &mut [Client],
    world: &mut World,
) {
    let refused = if clients[index].id.is_empty() {
        Some("say hello first")
    } else if let Some(text) = request.problem() {
        Some(text)
    } else if world.shown.is_none() {
        Some("the operator answers on the station panel, and it is off. Start the station with --panel")
    } else if world.tracking.loan().is_some() {
        Some("another request is waiting or active")
    } else if request.rotator && world.pointing.is_turning() {
        Some("the operator is turning the antenna")
    } else if let Some(text) = request.uplink.and(world.no_uplink) {
        Some(text)
    } else if request.uplink.is_some() && world.restoring {
        Some("the radio is still being put back after the last one. Try again in a moment")
    } else {
        lost(&request, world)
    };
    if let Some(reason) = refused {
        let end = TrackingEnd {
            request_id: request.request_id,
            lease: None,
            reason: reason.to_string(),
        };
        send_one(clients, index, &SuiteEvent::TrackingEnd { end });
        return;
    }
    request.client = clients[index].id.clone();
    let from = clients[index].serial;
    world.tracking.ask(from, request, Instant::now());
    world.shown_at = None;
}

/// What the request needs and the station does not have right now.
fn lost(request: &TrackingRequest, world: &World) -> Option<&'static str> {
    let now = Instant::now();
    if request.receive.is_some() && world.cat.health(now).stale {
        return Some("the radio is not answering");
    }
    if request.rotator {
        return match &world.rotator {
            None => Some("the station has no rotator"),
            Some(r) if r.state(now).is_none_or(|s| s.stale) => Some("the rotator is not answering"),
            Some(_) => None,
        };
    }
    None
}

fn step_tracking(index: usize, step: TrackingStep, clients: &mut [Client], world: &mut World) {
    let limits = world.rotator.as_ref().map(Rotator::limits);
    let from = clients[index].serial;
    match world.tracking.step(from, &step, limits, Instant::now()) {
        Err(reason) => end_tracking(clients, world, reason),
        Ok(false) => {}
        Ok(true) => {
            let keyed = world.view.is_keyed();
            if let (Some(rotator), Some(to)) = (&world.rotator, step.point) {
                rotator.point(step.lease, to);
            }
            let tunes = step.dial.is_some() || step.uplink.is_some();
            if let (true, Some(loan)) = (tunes, world.tracking.loan_mut()) {
                // A radio slower than the steps gets the next one instead.
                if !loan.tuning && !keyed {
                    loan.tuning = true;
                    world.worker.send(Job::Track {
                        lease: step.lease,
                        dial: step.dial,
                        uplink: step.uplink,
                    });
                }
            }
        }
    }
}

/// The radio answered a tracking step.
fn on_tracked(
    clients: &mut [Client],
    world: &mut World,
    outcome: Option<Result<RigSnapshot, String>>,
) {
    let mut current = false;
    if let Some(loan) = world.tracking.loan_mut() {
        current = std::mem::take(&mut loan.tuning);
        loan.tuned |= matches!((&outcome, loan.request.receive), (Some(Ok(snap)), Some(band))
            if band.contains(snap.freq_hz));
    }
    match outcome {
        None => {}
        Some(Ok(snap)) => apply_tune(clients, world, Ok(snap)),
        // Not when it is about a lease that has ended meanwhile.
        Some(Err(text)) if current => end_tracking(clients, world, &text),
        Some(Err(_)) => {}
    }
}

/// Do what someone pressed on a paired device that may use the antenna. The
/// gateway checked the device. What the station checks for its own panel holds
/// here, too: the limits, a rotator that is lent, a transmitter in use.
fn obey_devices(world: &mut World) {
    for (order, by) in world.aerials.take() {
        let done = match order {
            AerialOrder::Stop => {
                end_turn(world, "It was stopped from another device");
                Ok(())
            }
            AerialOrder::Choose(_) if !is_free(world) => Err("The radio is in use".to_string()),
            AerialOrder::Choose(name) => {
                world.worker.send(Job::SetAntenna(name));
                Ok(())
            }
            AerialOrder::Turn(azimuth_deg) => turn_from_device(world, azimuth_deg, by),
        };
        if let Err(text) = done {
            world.aerials.say(&text);
        }
    }
}

fn turn_from_device(world: &mut World, azimuth_deg: f64, by: String) -> Result<(), String> {
    let lent = world
        .tracking
        .loan()
        .is_some_and(|l| l.granted && l.request.rotator);
    if lent {
        return Err("An app has the rotator now".into());
    }
    if world.pointing.is_turning() {
        return Err("The antenna is turning. Stop it first".into());
    }
    let rotator = world.rotator.as_ref().ok_or("There is no rotator")?;
    let request = PointRequest {
        request_id: "device".into(),
        target: by.clone(),
        azimuth_deg,
        client: by,
        ..PointRequest::default()
    };
    if let Some(text) = request.problem() {
        return Err(text.into());
    }
    let (now, id) = (Instant::now(), world.tracking.number());
    let state = rotator.state(now);
    world.pointing.ask(id, request, now);
    if let Some(to) = world.pointing.turn(id, rotator.limits(), state, now) {
        world.tracking.turn_for(id);
        rotator.point(id, to);
    }
    world.shown_at = None;
    Ok(())
}

/// Take the operator's presses about a pointing request, and end the turn when
/// it is there or anything is wrong.
fn watch_pointing(world: &mut World) {
    let Some(rotator) = &world.rotator else {
        return;
    };
    let now = Instant::now();
    let state = rotator.state(now);
    let presses = world.shown.as_ref().map(|board| board.take_wishes());
    for press in presses.unwrap_or_default() {
        world.shown_at = None;
        match press.wish {
            Wish::Turn => {
                // An app may have been lent the rotator since it was shown.
                let lent = world
                    .tracking
                    .loan()
                    .is_some_and(|l| l.granted && l.request.rotator);
                if lent {
                    continue;
                }
                let to = world.pointing.turn(press.id, rotator.limits(), state, now);
                if let Some(to) = to {
                    world.tracking.turn_for(press.id);
                    rotator.point(press.id, to);
                }
            }
            Wish::Ignore => world.pointing.ignore(press.id),
            Wish::Stop if world.pointing.turns(press.id) => {
                end_turn(world, "You stopped it");
                return;
            }
            Wish::Stop => {}
        }
    }
    if let Some(why) = world.pointing.watch(state, now) {
        end_turn(world, why);
    }
}

/// Stop the turn that a pointing request became, if there is one.
fn end_turn(world: &mut World, why: &str) {
    let now = Instant::now();
    if !world.pointing.end(why, now) {
        return;
    }
    world.tracking.turn_for(0);
    if let Some(rotator) = &world.rotator {
        rotator.stop();
    }
    world.shown_at = None;
}

/// Take the operator's answers, and end a lease when anything it stands on
/// is gone.
fn watch_tracking(clients: &mut [Client], world: &mut World) {
    let now = Instant::now();
    let clicks = world.shown.as_ref().map(|board| board.take_answers());
    for click in clicks.unwrap_or_default() {
        // A click about an earlier request must not answer a later one.
        let Some(granted) = world
            .tracking
            .loan()
            .filter(|l| l.lease == click.lease)
            .map(|l| l.granted)
        else {
            continue;
        };
        match click.answer {
            Answer::Allow if !granted => {
                let missing = world.tracking.loan().and_then(|l| lost(&l.request, world));
                match missing {
                    Some(reason) => end_tracking(clients, world, reason),
                    None => {
                        let turns = world.tracking.loan().is_some_and(|l| l.request.rotator);
                        if turns {
                            end_turn(world, "An app has the rotator now");
                        }
                        grant_tracking(clients, world);
                    }
                }
            }
            Answer::Allow => {}
            Answer::Refuse if !granted => {
                end_tracking(clients, world, "the operator said no");
            }
            Answer::Refuse | Answer::Stop => {
                end_tracking(clients, world, "the operator stopped it");
            }
        }
    }
    if let Some(text) = world.rotator.as_ref().and_then(Rotator::take_fault) {
        end_tracking(clients, world, &text);
        end_turn(world, &text);
        broadcast(clients, &SuiteEvent::Fault { text });
    }
    let reason = world.tracking.over(now).or_else(|| {
        let loan = world.tracking.loan()?;
        if !clients.iter().any(|c| c.serial == loan.from && !c.dead) {
            return Some("the app disconnected");
        }
        if !loan.granted {
            return None;
        }
        let elsewhere = loan.request.receive.is_some_and(|band| {
            let hz = world.snap.freq_hz;
            loan.tuned
                && !band.contains(hz)
                && band.low_hz.abs_diff(hz).min(band.high_hz.abs_diff(hz))
                    > TrackingStep::SAME_DIAL_HZ
        });
        if elsewhere {
            return Some("the radio was tuned somewhere else");
        }
        lost(&loan.request, world)
    });
    if let Some(reason) = reason {
        end_tracking(clients, world, reason);
    }
    publish_rotator(clients, world, now);
}

fn grant_tracking(clients: &mut [Client], world: &mut World) {
    world.tracking.grant(Instant::now());
    world.shown_at = None;
    let Some(loan) = world.tracking.loan() else {
        return;
    };
    let grant = TrackingGrant {
        request_id: loan.request.request_id.clone(),
        lease: loan.lease,
        hold_ms: loan.request.hold_ms,
        limits: world
            .rotator
            .as_ref()
            .filter(|_| loan.request.rotator)
            .map(Rotator::limits),
        uplink: loan.request.uplink,
    };
    if let Some(index) = clients.iter().position(|c| c.serial == loan.from) {
        send_one(clients, index, &SuiteEvent::TrackingGrant { grant });
    }
}

/// Somebody else tunes the radio. That is the operator's choice, so the
/// lease gives way.
fn taken_over(clients: &mut [Client], world: &mut World) {
    if world.scan.take().is_some() {
        world.said = "The scan ended: the radio was tuned".into();
    }
    if world
        .tracking
        .loan()
        .is_some_and(|l| l.granted && l.request.receive.is_some())
    {
        end_tracking(clients, world, "an app tuned the radio");
    }
}

/// End the lease or the waiting request, stop the rotator, and tell the app.
fn end_tracking(clients: &mut [Client], world: &mut World, reason: &str) {
    let Some(loan) = world.tracking.end() else {
        return;
    };
    world.shown_at = None;
    tell_keyed(clients, world, false);
    if let Some(rotator) = world.rotator.as_ref().filter(|_| loan.request.rotator) {
        rotator.stop();
    }
    if loan.granted && loan.request.uplink.is_some() {
        world.restoring = true;
        world.worker.send(Job::RestoreUplink);
    }
    let end = TrackingEnd {
        request_id: loan.request.request_id,
        lease: loan.granted.then_some(loan.lease),
        reason: reason.to_string(),
    };
    let index = clients
        .iter()
        .position(|c| c.serial == loan.from && !c.dead);
    if let Some(index) = index {
        send_one(clients, index, &SuiteEvent::TrackingEnd { end });
    }
}

/// The radio's transmit side is back as it was, or could not be put back.
fn on_restored(clients: &mut [Client], world: &mut World, outcome: Result<RigSnapshot, String>) {
    world.restoring = false;
    match outcome {
        Ok(snap) => apply_tune(clients, world, Ok(snap)),
        Err(text) => broadcast(
            clients,
            &SuiteEvent::Fault {
                text: format!(
                    "the radio's split and transmit frequency could not be put back. Check them before you transmit: {text}"
                ),
            },
        ),
    }
}

/// Tell 1.24 clients when the radio begins and ends to transmit.
fn tell_keyed(clients: &mut [Client], world: &mut World, on: bool) {
    if world.keyed_told != on {
        world.keyed_told = on;
        broadcast_since(
            clients,
            &SuiteEvent::RadioKeyed { on },
            ApiVersion::RADIO_KEYED,
        );
    }
}

/// Tell 1.10 clients where the rotator is, when it moves or goes quiet.
fn publish_rotator(clients: &mut [Client], world: &mut World, now: Instant) {
    let Some(state) = world.rotator.as_ref().and_then(|r| r.state(now)) else {
        return;
    };
    let same = world.rotator_told.is_some_and(|told| {
        told.stale == state.stale
            && (told.azimuth_deg - state.azimuth_deg).abs() < 0.1
            && (told.elevation_deg - state.elevation_deg).abs() < 0.1
    });
    if !same {
        world.rotator_told = Some(state);
        broadcast_since(
            clients,
            &SuiteEvent::RotatorState { state },
            ApiVersion::TRACKING,
        );
    }
}

/// Hand the panel a new copy of the report.
fn show(clients: &[Client], world: &mut World) {
    let now = Instant::now();
    if world.shown_at.is_some_and(|at| now - at < panel::REFRESH) {
        return;
    }
    world.shown_at = Some(now);
    let state = report(clients, world);
    world.journal.watch(&state, now);
    if let Some(shown) = &world.shown {
        shown.show(StationReport {
            events: world.journal.newest(now),
            ..state
        });
    }
}

fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// Tell 1.1 clients when the radio stops or starts answering, or the dial
/// goes stale.
fn publish_cat(clients: &mut [Client], world: &mut World) {
    let health = world.cat.health(Instant::now());
    let state = (health.answering, health.stale);
    if world.cat.published == Some(state) {
        return;
    }
    world.cat.published = Some(state);
    let event = SuiteEvent::CatHealth { health };
    for client in clients.iter_mut() {
        if client.dead || client.id.is_empty() || !client.api.supports(ApiVersion::DIAGNOSTICS) {
            continue;
        }
        if client.session.send(&event).is_err() {
            client.session.silence();
            client.dead = true;
        }
    }
}

fn tune(
    clients: &mut [Client],
    world: &mut World,
    freq_hz: u64,
    mode: Option<&str>,
    passband_hz: Option<i32>,
) {
    let _ = clients;
    world.worker.send(Job::SetDial {
        freq_hz,
        mode: mode.map(str::to_string),
        passband_hz,
    });
}

fn apply_tune(clients: &mut [Client], world: &mut World, outcome: Result<RigSnapshot, String>) {
    if let Some(follow) = world.follow.as_mut().filter(|f| f.is_moving()) {
        follow.arrived(outcome.as_ref().map(|_| ()).map_err(String::as_str));
    }
    if let Ok(snap) = &outcome {
        world.snap = snap.clone();
    }
    tell_radios(world);
    if let Some(radios) = &world.radios {
        radios.arrived();
    }
    match outcome {
        Ok(snap) => {
            world.snap = snap.clone();
            let _ = world.hub.update(snap.clone());
            broadcast(clients, &SuiteEvent::RigState { snapshot: snap });
        }
        Err(text) => broadcast(clients, &SuiteEvent::Fault { text }),
    }
}

/// Handle what a client sent since the last look.
fn hear(index: usize, clients: &mut [Client], world: &mut World) {
    let Ok(events) = clients[index].session.drain() else {
        clients[index].session.silence();
        clients[index].dead = true;
        clients[index].heard_out = true;
        return;
    };
    for event in events {
        // A client that went away (a failed write to it, such as the echo of
        // its own spot) still gets its remaining reports relayed. Nothing that
        // controls the radio runs for it.
        if clients[index].left {
            break;
        }
        if clients[index].dead && !is_report(&event) {
            continue;
        }
        on_event(index, event, clients, world);
    }
}

/// Before a client that went away is let go, relay the reports of it that
/// nobody read yet. A write to it can fail before its turn to be heard.
fn hear_out(clients: &mut [Client], world: &mut World) {
    // Relaying can find another client gone.
    while let Some(index) = clients
        .iter()
        .position(|c| c.dead && !c.left && !c.heard_out)
    {
        clients[index].heard_out = true;
        hear(index, clients, world);
    }
}

fn release_dead(clients: &mut Vec<Client>, world: &mut World) {
    let mut released = Vec::new();
    clients.retain(|client| {
        if client.dead {
            if let Some(lease) = client
                .last_grant
                .and_then(|id| world.arbiter.release(&client.id, id))
            {
                released.push(lease);
            }
            false
        } else {
            true
        }
    });
    if released.is_empty() {
        return;
    }
    release_ptt(world);
    for (client, lease) in released {
        broadcast(
            clients,
            &SuiteEvent::PttReleased {
                client,
                lease,
                reason: ReleaseReason::Disconnect,
            },
        );
    }
}

fn unkey(world: &World) {
    if let Some(tx) = world.tx.as_ref() {
        tx.unkey();
    }
}

/// Unkey without waiting for the transmit thread. Used when a lease ends
/// for a reason other than the holder asking, so a radio that answers
/// slowly does not hold up the other clients.
fn release_ptt(world: &World) {
    if let Some(tx) = world.tx.as_ref() {
        tx.release();
    }
}

fn read_udp(world: &mut World, clients: &mut [Client]) {
    world.forwarder.poll(Instant::now());
    let mut packets = Vec::new();
    if let Some(socket) = world.wsjtx.as_ref() {
        let mut buf = [0u8; 65_536];
        loop {
            match socket.recv_from(&mut buf) {
                Ok((n, from)) => {
                    if !from.ip().is_loopback() {
                        continue;
                    }
                    // A datagram never tunes and never keys.
                    if let Ok(message) = wsjtx::decode(&buf[..n]) {
                        world.forwarder.pass(&buf[..n], &message, Instant::now());
                        packets.push((message, from));
                    }
                }
                Err(err) if would_block(&err) => break,
                Err(_) => break,
            }
        }
    }
    for (message, from) in packets {
        apply_udp(world, clients, message, from);
    }
    world.decoders.retain(|_, program| {
        let here = match program.from {
            Reach::Datagrams(_) => program.heard.elapsed() < DECODER_GONE,
            Reach::App(serial) => clients.iter().any(|c| c.serial == serial && !c.dead),
        };
        if !here {
            told_closed(clients, program.state.clone());
        }
        here
    });
}

fn apply_udp(
    world: &mut World,
    clients: &mut [Client],
    message: WsjtxMessage,
    from: std::net::SocketAddr,
) {
    match message {
        WsjtxMessage::Status(status) => {
            broadcast(
                clients,
                &SuiteEvent::Dial {
                    freq_hz: status.dial_hz,
                    mode: status.mode.clone(),
                    passband_hz: 0,
                    split: false,
                    tx_freq_hz: 0,
                    source: SuitePeer::WsjtX,
                },
            );
            told_state(
                world,
                clients,
                decoder_state(status),
                Reach::Datagrams(from),
            );
        }
        WsjtxMessage::Close { id } => {
            if let Some(program) = world.decoders.remove(&id) {
                told_closed(clients, program.state);
            }
        }
        WsjtxMessage::Heartbeat(beat) => {
            if let Some(program) = world.decoders.get_mut(&beat.id) {
                program.heard = Instant::now();
            }
        }
        WsjtxMessage::Decode(decode) => {
            world.has_decoded(&decode.id);
            let (dial_hz, mode) = world.decoder(&decode.id, decode.mode);
            let notice = DecodeNotice {
                event_id: new_event_id(),
                utc_ms: slot_ms(decode.millis, utc_now_ms()),
                program: decode.id,
                call: wsjtx::sender_call(&decode.message).unwrap_or_default(),
                to: wsjtx::called_call(&decode.message).unwrap_or_default(),
                grid: wsjtx::message_grid(&decode.message).unwrap_or_default(),
                message: decode.message,
                mode,
                freq_hz: signal_hz(dial_hz, decode.delta_freq),
                dial_hz,
                snr: decode.snr,
                dt_ms: dt_ms(decode.delta_time),
                power_dbm: None,
                doubtful: decode.low_confidence,
                playback: decode.off_air,
                repeated: !decode.new,
            };
            relay_spot(clients, &notice, SuitePeer::WsjtX);
            let event = SuiteEvent::Decode { decode: notice };
            broadcast_since(clients, &event, ApiVersion::DECODES);
        }
        // A beacon is not calling anyone, so it is a decode and not a spot.
        WsjtxMessage::WsprDecode(beacon) => {
            world.has_decoded(&beacon.id);
            let (dial_hz, _) = world.decoder(&beacon.id, String::new());
            let event = SuiteEvent::Decode {
                decode: DecodeNotice {
                    event_id: new_event_id(),
                    utc_ms: slot_ms(beacon.millis, utc_now_ms()),
                    program: beacon.id,
                    message: format!("{} {} {}", beacon.call, beacon.grid, beacon.power_dbm),
                    mode: "WSPR".into(),
                    freq_hz: beacon.freq_hz,
                    dial_hz,
                    snr: beacon.snr,
                    dt_ms: dt_ms(beacon.delta_time),
                    call: beacon.call.trim_matches(['<', '>']).to_ascii_uppercase(),
                    grid: beacon.grid,
                    power_dbm: Some(beacon.power_dbm),
                    playback: beacon.off_air,
                    repeated: !beacon.new,
                    ..DecodeNotice::default()
                },
            };
            broadcast_since(clients, &event, ApiVersion::DECODES);
        }
        WsjtxMessage::QsoLogged(qso) => {
            let utc_ms = qso.time_on.unix_millis();
            let time_on = utc_ms.map(utc_stamp).unwrap_or_default();
            let event_id = wsjtx_contact_id(
                &qso.dx_call,
                time_on.get(..8).unwrap_or(""),
                time_on.get(9..13).unwrap_or(""),
                &qso.mode,
            );
            broadcast(
                clients,
                &SuiteEvent::QsoLogged {
                    qso: QsoNotice {
                        call: qso.dx_call,
                        freq_hz: qso.tx_hz,
                        mode: qso.mode,
                        grid: qso.dx_grid,
                        time_on,
                        rst_sent: qso.report_sent,
                        rst_rcvd: qso.report_received,
                        adif: String::new(),
                        event_id,
                        utc_ms,
                    },
                },
            );
        }
        WsjtxMessage::LoggedAdif { adif, .. } => {
            let call = adif_field(&adif, "CALL");
            let mode = adif_field(&adif, "MODE");
            let date = adif_field(&adif, "QSO_DATE");
            let time = adif_field(&adif, "TIME_ON");
            let utc_ms = adif_utc_ms(&date, &time);
            // The contract's time_on is `YYYYMMDD HHMMSS`; ADIF splits it in two.
            let time_on = utc_ms.map(utc_stamp).unwrap_or_default();
            let event_id = wsjtx_contact_id(&call, &date, time.get(..4).unwrap_or(""), &mode);
            broadcast(
                clients,
                &SuiteEvent::QsoLogged {
                    qso: QsoNotice {
                        call,
                        freq_hz: 0,
                        mode,
                        grid: adif_field(&adif, "GRIDSQUARE"),
                        time_on,
                        rst_sent: adif_field(&adif, "RST_SENT"),
                        rst_rcvd: adif_field(&adif, "RST_RCVD"),
                        adif,
                        event_id,
                        utc_ms,
                    },
                },
            );
        }
        WsjtxMessage::Clear(clear) => {
            broadcast(
                clients,
                &SuiteEvent::ClearDecodes {
                    window: clear.window,
                },
            );
        }
        // A companion picked this decode. It reaches the operator as a spot
        // to review; it never tunes, keys or starts transmit.
        WsjtxMessage::Reply(reply) => {
            let (dial_hz, mode) = world.decoder(&reply.id, reply.mode);
            let notice = DecodeNotice {
                event_id: new_event_id(),
                utc_ms: utc_now_ms(),
                call: wsjtx::sender_call(&reply.message).unwrap_or_default(),
                message: reply.message,
                mode,
                freq_hz: signal_hz(dial_hz, reply.delta_freq),
                snr: reply.snr,
                ..DecodeNotice::default()
            };
            relay_spot(clients, &notice, SuitePeer::WsjtX);
        }
        // Halt Tx, Free Text, Location, Highlight Callsign, Replay, Switch
        // Configuration and Configure ask a decoder program to change its own
        // state. The station is not that program, so it acts on none of them.
        _ => {}
    }
}

fn relay_spot(clients: &mut [Client], decode: &DecodeNotice, peer: SuitePeer) {
    // A decode with no callsign in it, such as free text, names no station.
    // A repeated one was a spot when it was new.
    if decode.call.is_empty() || decode.repeated {
        return;
    }
    broadcast(
        clients,
        &SuiteEvent::Spot {
            spot: SpotNotice {
                call: decode.call.clone(),
                freq_hz: decode.freq_hz,
                mode: decode.mode.clone(),
                snr: decode.snr,
                grid: String::new(),
                comment: decode.message.clone(),
                peer,
                event_id: decode.event_id.clone(),
                utc_ms: Some(decode.utc_ms),
            },
        },
    );
}

fn signal_hz(dial_hz: u64, audio_hz: u32) -> u64 {
    match dial_hz {
        0 => 0,
        dial => dial.saturating_add(u64::from(audio_hz)),
    }
}

/// Seconds to whole milliseconds. A number that is not one gives zero.
#[allow(clippy::cast_possible_truncation)]
fn dt_ms(seconds: f64) -> i32 {
    (seconds * 1_000.0).round() as i32
}

/// The UTC time of `millis` after midnight on the day that puts it nearest
/// to now, as a decode just before midnight arrives just after.
fn slot_ms(millis: u32, now_ms: i64) -> i64 {
    const DAY: i64 = 86_400_000;
    let at = now_ms - now_ms.rem_euclid(DAY) + i64::from(millis);
    match at - now_ms {
        ahead if ahead > DAY / 2 => at - DAY,
        behind if behind < -DAY / 2 => at + DAY,
        _ => at,
    }
}

fn decoder_state(status: wsjtx::Status) -> DecoderState {
    DecoderState {
        program: status.id,
        dial_hz: status.dial_hz,
        mode: status.mode,
        my_call: status.de_call,
        my_grid: status.de_grid,
        dx_call: status.dx_call,
        dx_grid: status.dx_grid,
        tx_enabled: status.tx_enabled,
        transmitting: status.transmitting,
        tx_message: status.tx_message,
        // The largest number stands for none.
        period_s: Some(status.tr_period).filter(|s| *s < 86_400).unwrap_or(0),
        closed: false,
    }
}

/// Put a station into a decoder program's form, with its messages ready. A
/// program that transmits, or will in its next turn, is left alone: a new
/// call would change what goes out.
fn fill_decoder(world: &World, request: &DecoderSetup) -> Result<(), String> {
    if let Some(text) = request.problem() {
        return Err(text.into());
    }
    let name = &request.program;
    let (Some(program), Some(socket)) = (world.decoders.get(name), world.wsjtx.as_ref()) else {
        return Err(format!("{name} is not running"));
    };
    if program.state.transmitting || program.state.tx_enabled {
        return Err(format!("{name} is set to transmit. Stop it there first"));
    }
    let Reach::Datagrams(addr) = program.from else {
        return Err(format!("{name} is filled in by its own window"));
    };
    let message = WsjtxMessage::Configure(wsjtx::Configure {
        id: name.clone(),
        mode: String::new(),
        freq_tolerance: u32::MAX,
        submode: String::new(),
        fast_mode: false,
        tr_period: u32::MAX,
        rx_df: u32::MAX,
        dx_call: request.call.to_ascii_uppercase(),
        dx_grid: request.grid.clone(),
        generate_messages: true,
    });
    wsjtx::send_message(socket, addr, &message)
        .map(drop)
        .map_err(|e| format!("{name} was not reached: {e}"))
}

/// Keep a program's state, and tell the clients when it changed.
fn told_state(world: &mut World, clients: &mut [Client], state: DecoderState, from: Reach) {
    if let Some(program) = world.decoders.get_mut(&state.program) {
        program.heard = Instant::now();
        program.from = from;
        if program.state == state {
            return;
        }
    }
    if world.decoders.len() >= MAX_DECODERS && !world.decoders.contains_key(&state.program) {
        return;
    }
    let decoded = world
        .decoders
        .get(&state.program)
        .and_then(|program| program.decoded);
    let program = Program {
        state: state.clone(),
        heard: Instant::now(),
        decoded,
        from,
    };
    world.decoders.insert(state.program.clone(), program);
    broadcast_since(
        clients,
        &SuiteEvent::DecoderState { state },
        ApiVersion::DECODES,
    );
}

fn told_closed(clients: &mut [Client], mut state: DecoderState) {
    state.closed = true;
    (state.transmitting, state.tx_enabled) = (false, false);
    broadcast_since(
        clients,
        &SuiteEvent::DecoderState { state },
        ApiVersion::DECODES,
    );
}

impl World {
    /// The program `id` has read a message.
    fn has_decoded(&mut self, id: &str) {
        if let Some(program) = self.decoders.get_mut(id) {
            program.decoded = Some(Instant::now());
        }
    }

    /// The dial of the program `id`, and the mode's name. A decode carries
    /// only a one-character mark for its mode, so the program's own name for
    /// it is used.
    fn decoder(&self, id: &str, mark: String) -> (u64, String) {
        let known = self.decoders.get(id).map(|p| &p.state);
        let mode = if mark.chars().any(|c| c.is_ascii_alphanumeric()) {
            mark
        } else {
            known.map(|d| d.mode.clone()).unwrap_or_default()
        };
        (known.map_or(0, |d| d.dial_hz), mode)
    }
}

fn send_one(clients: &mut [Client], index: usize, event: &SuiteEvent) {
    if clients[index].dead || !event.readable_by(clients[index].api) {
        return;
    }
    if clients[index].session.send(event).is_err() {
        clients[index].session.silence();
        clients[index].dead = true;
    }
}

fn broadcast(clients: &mut [Client], event: &SuiteEvent) {
    for client in clients.iter_mut() {
        // Welcome and the current snapshot must precede any live updates.
        if client.dead || client.id.is_empty() || !event.readable_by(client.api) {
            continue;
        }
        if client.session.send(event).is_err() {
            client.session.silence();
            client.dead = true;
        }
    }
}

/// Events that only report something heard or logged. They are safe to
/// relay for a client whose connection has already closed.
fn is_report(event: &SuiteEvent) -> bool {
    matches!(
        event,
        SuiteEvent::Spot { .. } | SuiteEvent::QsoLogged { .. } | SuiteEvent::MapObservation { .. }
    )
}

/// A question that a logger works on.
struct Lookup {
    request_id: String,
    asker: u64,
    logger: u64,
    at: Instant,
}

/// Pass a lookup to the logger, or say why it is not.
fn ask_logger(index: usize, request: LookupRequest, clients: &mut [Client], world: &mut World) {
    if let Some(text) = request.problem() {
        let text = text.to_string();
        return send_one(clients, index, &SuiteEvent::Fault { text });
    }
    let id = &request.request_id;
    let answer = match find_logger(index, id, ApiVersion::LOOKUPS, clients, world) {
        Ok(to) => return send_one(clients, to, &SuiteEvent::LookupRequest { request }),
        Err(Refused::Busy) => LookupAnswer::none(&request, "too many lookups wait"),
        Err(Refused::Nobody) => LookupAnswer::none(
            &request,
            "FathomLogger is not open, or it is too old to look up a station",
        ),
    };
    send_one(clients, index, &SuiteEvent::LookupAnswer { answer });
}

/// The same for the log.
fn ask_log(index: usize, request: LogRequest, clients: &mut [Client], world: &mut World) {
    if let Some(text) = request.problem() {
        let text = text.to_string();
        return send_one(clients, index, &SuiteEvent::Fault { text });
    }
    let id = &request.request_id;
    let answer = match find_logger(index, id, ApiVersion::LOGBOOK, clients, world) {
        Ok(to) => return send_one(clients, to, &SuiteEvent::LogRequest { request }),
        Err(Refused::Busy) => LogAnswer::none(&request, "The logger is busy. Try again"),
        Err(Refused::Nobody) => LogAnswer::none(
            &request,
            "FathomLogger is not open, or it is too old to show its log here",
        ),
    };
    send_one(clients, index, &SuiteEvent::LogAnswer { answer });
}

enum Refused {
    Busy,
    Nobody,
}

/// The logger that can answer, which is written down as the one that may.
fn find_logger(
    index: usize,
    request_id: &str,
    since: ApiVersion,
    clients: &[Client],
    world: &mut World,
) -> Result<usize, Refused> {
    world.lookups.retain(|l| l.at.elapsed() < LOOKUP_KEPT);
    if world.lookups.len() >= MOST_LOOKUPS {
        return Err(Refused::Busy);
    }
    let logger = clients
        .iter()
        .position(|c| {
            !c.dead
                && !c.id.is_empty()
                && c.peer == Some(SuitePeer::FathomLogger)
                && c.api.supports(since)
        })
        .ok_or(Refused::Nobody)?;
    world.lookups.push(Lookup {
        request_id: request_id.into(),
        asker: clients[index].serial,
        logger: clients[logger].serial,
        at: Instant::now(),
    });
    Ok(logger)
}

/// Who asked, when the client at `index` is the logger that was asked. It can
/// answer once.
fn asker(index: usize, request_id: &str, clients: &[Client], world: &mut World) -> Option<usize> {
    let from = clients[index].serial;
    let at = world
        .lookups
        .iter()
        .position(|l| l.logger == from && l.request_id == request_id)?;
    let asker = world.lookups.remove(at).asker;
    clients.iter().position(|c| c.serial == asker)
}

/// Send to clients that announced `since` or later; older clients would not
/// know the event.
fn broadcast_since(clients: &mut [Client], event: &SuiteEvent, since: ApiVersion) {
    for client in clients.iter_mut() {
        if client.dead
            || client.id.is_empty()
            || !client.api.supports(since)
            || !event.readable_by(client.api)
        {
            continue;
        }
        if client.session.send(event).is_err() {
            client.session.silence();
            client.dead = true;
        }
    }
}

fn would_block(err: &io::Error) -> bool {
    err.kind() == ErrorKind::WouldBlock || err.kind() == ErrorKind::TimedOut
}

fn open_audio(config: &Config) -> (Vec<AudioStream>, Vec<AudioMeta>, Option<String>) {
    if !config.open_audio {
        return (Vec::new(), Vec::new(), None);
    }
    let mut streams = Vec::new();
    let mut meta = Vec::new();
    let mut faults = Vec::new();
    let input = Arc::new(SpscRing::new(48_000));
    match fathom_audio::device::open_input(config.audio_input.as_deref(), input) {
        Ok(stream) => {
            if let Ok(fmt) = fathom_audio::input_format(config.audio_input.as_deref()) {
                meta.push(map_format(&fmt));
            }
            streams.push(stream);
        }
        Err(err) => faults.push(err.to_string()),
    }
    let output = Arc::new(SpscRing::new(48_000));
    match fathom_audio::device::open_output(config.audio_output.as_deref(), output) {
        Ok(stream) => {
            if let Ok(fmt) = fathom_audio::output_format(config.audio_output.as_deref()) {
                meta.push(map_format(&fmt));
            }
            streams.push(stream);
        }
        Err(err) => faults.push(err.to_string()),
    }
    let fault = if faults.is_empty() {
        None
    } else {
        Some(faults.join("; "))
    };
    (streams, meta, fault)
}

fn map_format(fmt: &StreamFormat) -> AudioMeta {
    AudioMeta {
        device: fmt.device.clone(),
        direction: match fmt.direction {
            Direction::Input => AudioDirection::Capture,
            Direction::Output => AudioDirection::Playback,
        },
        sample_rate_hz: fmt.sample_rate_hz,
        channels: fmt.channels,
        sample_format: fmt.sample_format.clone(),
    }
}

/// `YYYYMMDD HHMMSS` in UTC from milliseconds past 1970-01-01.
/// One ID for a WSJT-X contact, whichever datagram carried it. WSJT-X sends
/// both QSO Logged (type 5) and Logged ADIF (type 12) for the same contact,
/// so both are keyed on the callsign, UTC date, UTC minute and mode.
fn wsjtx_contact_id(call: &str, date: &str, hhmm: &str, mode: &str) -> String {
    derived_event_id(
        "wsjtx-qso",
        &[
            &call.trim().to_ascii_uppercase(),
            date.trim(),
            hhmm.trim(),
            &mode.trim().to_ascii_uppercase(),
        ],
    )
}

/// UTC milliseconds from ADIF `QSO_DATE` (`YYYYMMDD`) and `TIME_ON`
/// (`HHMM` or `HHMMSS`).
fn adif_utc_ms(date: &str, time: &str) -> Option<i64> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if date.len() != 8 || !digits(date) || !(time.len() == 4 || time.len() == 6) || !digits(time) {
        return None;
    }
    let n = |s: &str| s.parse::<i64>().ok();
    let (year, month, day) = (n(&date[..4])?, n(&date[4..6])?, n(&date[6..8])?);
    let (hour, minute) = (n(&time[..2])?, n(&time[2..4])?);
    let second = if time.len() == 6 { n(&time[4..6])? } else { 0 };
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(((days * 86_400) + hour * 3600 + minute * 60 + second) * 1000)
}

fn utc_stamp(unix_millis: i64) -> String {
    let secs = unix_millis.div_euclid(1_000);
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400) as u64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year_of_era = i64::try_from(yoe).unwrap_or(0);
    let mut year = year_of_era + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    let hour = tod / 3_600;
    let minute = (tod % 3_600) / 60;
    let second = tod % 60;
    format!("{year:04}{month:02}{day:02} {hour:02}{minute:02}{second:02}")
}

fn adif_field(adif: &str, name: &str) -> String {
    let upper = adif.to_ascii_uppercase();
    let needle = format!("<{name}:");
    let Some(at) = upper.find(&needle) else {
        return String::new();
    };
    let rest = &adif[at + needle.len()..];
    let Some((len, value)) = rest.split_once('>') else {
        return String::new();
    };
    let Ok(n) = len.parse::<usize>() else {
        return String::new();
    };
    let bytes = value.as_bytes();
    if bytes.len() < n {
        return String::new();
    }
    String::from_utf8_lossy(&bytes[..n]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_epoch_is_the_utc_stamp_the_log_expects() {
        assert_eq!(utc_stamp(0), "19700101 000000");
        assert_eq!(utc_stamp(1_000), "19700101 000001");
        assert_eq!(adif_field("<CALL:6>K1AMXT<MODE:2>CW", "CALL"), "K1AMXT");
        assert_eq!(adif_field("<CALL:6>K1AMXT<MODE:2>CW", "MODE"), "CW");
    }
}
