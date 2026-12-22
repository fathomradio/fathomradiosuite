// SPDX-License-Identifier: MIT

//! Accept loop. CAT polls and client frames share one thread. Audio callbacks
//! do not: they only move samples through `SpscRing`.

use std::io::{self, ErrorKind};
use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathom_audio::{AudioStream, Direction, SpscRing, StreamFormat};
use fathom_gateway::Gateway;
use fathom_ipc::wsjtx::{self, WsjtxMessage};
use fathom_ipc::{derived_event_id, new_event_id, utc_now_ms};
use fathom_ipc::{
    ApiVersion, AudioDirection, AudioMeta, CatHealth, ClientReport, LeaseReport, QsoNotice,
    QsyRequest, ReleaseReason, RigHub, RigSnapshot, Server, Session, SpotNotice, StationReport,
    SuiteEvent, SuitePeer, VERSION,
};
use fathom_rig::ptt::Ptt;

use crate::arbiter::{Arbiter, AuthError};
use crate::clock::{self, ClockState};
use crate::panel::{self, Panel};
use crate::radio::{Radio, RadioPtt};
use crate::signal;
use crate::tx::{KeyView, Tx};
use crate::worker::{Done, Job, Worker};
use crate::ClockConfig;
use crate::Config;

const MAX_CLIENTS: usize = 16;

/// The dial is stale once the radio has not answered for this long: four
/// missed polls.
const STALE_AFTER: Duration = Duration::from_secs(2);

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

    /// Block until SIGINT, SIGTERM, or the accept loop ends.
    ///
    /// Installs the panic hook and the signal release. Tests use [`Drop`]
    /// instead, so a test does not replace the process signal handlers.
    ///
    /// # Errors
    ///
    /// The signal pipe could not be created.
    pub fn serve_until_signal(self) -> io::Result<()> {
        signal::install()?;
        while !signal::stop_requested() && !self.done.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(50));
        }
        Ok(())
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
    let server = Server::bind(config.listen)?;
    let addr = server.local_addr()?;
    // Before the radio: an address it cannot have must not touch the rig.
    let panel = config.panel.map(Panel::start).transpose()?;
    let shown = panel.as_ref().map(Panel::shared);
    let radio = Radio::open(&config)?;
    let reason = radio.reason().to_string();
    let first_snap = radio.snapshot();
    let radio_reason = reason.clone();
    let cat = CatTrack::new(&first_snap.radio);
    let radio = Arc::new(Mutex::new(radio));
    let worker = Worker::start(Arc::clone(&radio), Duration::from_millis(500))?;
    let (tx, view) = if config.passive_rx {
        (None, KeyView::detached())
    } else {
        let ptt = match ptt {
            Some(ptt) => ptt,
            None => Box::new(RadioPtt {
                radio: Arc::clone(&radio),
            }) as Box<dyn Ptt>,
        };
        let tx = Tx::start(ptt, config.max_key)?;
        let view = tx.view();
        (Some(tx), view)
    };
    let wsjtx = match config.wsjtx {
        Some(udp) => {
            let socket = wsjtx::bind(udp)?;
            socket.set_nonblocking(true)?;
            Some(socket)
        }
        None => None,
    };
    let wsjtx_addr = wsjtx.as_ref().map(UdpSocket::local_addr).transpose()?;
    let clock = start_clock(&config.clock);
    let audio_config = config.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let stop_thread = Arc::clone(&stop);
    let done_thread = Arc::clone(&done);
    let passive = config.passive_rx;
    let max_lease = config.max_lease;
    let max_key = config.max_key;
    let view_thread = view.clone();
    let join = thread::Builder::new()
        .name("fathom-stationd".into())
        .spawn(move || {
            let _finish = DoneFlag(done_thread);
            let (streams, audio, audio_fault) = open_audio(&audio_config);
            let world = World {
                hub: RigHub::new(),
                arbiter: Arbiter::new(max_lease),
                worker,
                snap: first_snap,
                tx,
                view: view_thread,
                passive,
                audio,
                audio_fault,
                wsjtx,
                streams,
                trips_at_key: 0,
                udp_hz: 0,
                started: Instant::now(),
                max_key,
                radio_reason,
                cat,
                clock,
                shown,
                shown_at: None,
            };
            run(server, stop_thread, world);
        })?;
    let gateway = config
        .gateway
        .map(|options| Gateway::start(&options, addr).map_err(|e| e.to_string()));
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
    wsjtx: Option<UdpSocket>,
    streams: Vec<AudioStream>,
    trips_at_key: u64,
    udp_hz: u64,
    started: Instant,
    max_key: Duration,
    radio_reason: String,
    cat: CatTrack,
    /// The clock reference, when one is configured.
    clock: Option<Arc<Mutex<ClockState>>>,
    /// Where the panel reads the report, when there is one.
    shown: Option<panel::Shared>,
    shown_at: Option<Instant>,
}

/// Start following the configured clock reference. A GPS receiver that
/// will not open is still reported, with the reason as its note.
fn start_clock(config: &ClockConfig) -> Option<Arc<Mutex<ClockState>>> {
    match config {
        ClockConfig::None => None,
        ClockConfig::Manual { offset_ms } => {
            Some(Arc::new(Mutex::new(ClockState::manual(*offset_ms))))
        }
        ClockConfig::Gps { device, baud } => {
            let state = Arc::new(Mutex::new(ClockState::gps()));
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

struct Client {
    session: Session,
    id: String,
    peer: Option<SuitePeer>,
    version: String,
    api: ApiVersion,
    // Grants are broadcast. Only the requesting connection owns the grant.
    last_grant: Option<u64>,
    dead: bool,
    /// Said bye or was turned away: nothing more from it is handled.
    left: bool,
}

fn run(server: Server, stop: Arc<AtomicBool>, mut world: World) {
    let _ = world.hub.claim(SuitePeer::Station);
    let _ = server.listener().set_nonblocking(true);
    let mut clients = Vec::new();
    let mut last_snap = None;
    let mut was_keyed = false;
    while !stop.load(Ordering::SeqCst) && !signal::stop_requested() {
        accept(&server, &mut clients);
        let mut index = 0;
        while index < clients.len() {
            if clients[index].dead {
                index += 1;
                continue;
            }
            match clients[index].session.drain() {
                Ok(events) => {
                    for event in events {
                        // A client that went away mid-batch (a failed write to
                        // it, such as the echo of its own spot) still gets its
                        // remaining reports relayed. Nothing that controls the
                        // radio runs for it.
                        if clients[index].left {
                            break;
                        }
                        if clients[index].dead && !is_report(&event) {
                            continue;
                        }
                        on_event(index, event, &mut clients, &mut world);
                    }
                }
                Err(_) => {
                    clients[index].session.silence();
                    clients[index].dead = true;
                }
            }
            index += 1;
        }
        release_dead(&mut clients, &mut world);
        if let Some((client, lease)) = world.arbiter.expire(Instant::now()) {
            release_ptt(&world);
            let reason = if world.view.trips() > world.trips_at_key {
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
        let keyed_now = world.view.is_keyed();
        // Only a watchdog trip ends the lease here. A client's own unkey keeps it.
        if was_keyed && !keyed_now && world.view.trips() > world.trips_at_key {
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
        was_keyed = world.view.is_keyed();
        for done in world.worker.drain() {
            match done {
                Done::PollFailed => world.cat.answering = false,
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
                Done::Tuned(outcome) => apply_tune(&mut clients, &mut world, outcome),
            }
        }
        publish_cat(&mut clients, &mut world);
        show(&clients, &mut world);
        read_udp(&mut world, &mut clients);
        let _open_streams = world.streams.len();
        thread::sleep(Duration::from_millis(5));
    }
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
    for client in &mut clients {
        client.session.silence();
    }
}

fn accept(server: &Server, clients: &mut Vec<Client>) {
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
                clients.push(Client {
                    session,
                    id: String::new(),
                    peer: None,
                    version: String::new(),
                    api: ApiVersion::ORIGINAL,
                    last_grant: None,
                    dead: false,
                    left: false,
                });
            }
            Err(err) if would_block(&err) => break,
            Err(_) => break,
        }
    }
}

fn on_event(index: usize, event: SuiteEvent, clients: &mut [Client], world: &mut World) {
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
        } => tune(clients, world, freq_hz, mode.as_deref(), passband_hz),
        SuiteEvent::SetSplit {
            enabled,
            tx_freq_hz,
        } => {
            world.worker.send(Job::SetSplit {
                enabled,
                tx_freq_hz,
            });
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
            match world.arbiter.request(&client, Instant::now(), hold) {
                Ok(grant) => {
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
            if client != &clients[index].id || clients[index].last_grant != Some(lease) =>
        {
            send_one(
                clients,
                index,
                &SuiteEvent::Fault {
                    text: "lease belongs to another session".into(),
                },
            );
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
                    world.trips_at_key = world.view.trips();
                    let keyed = world.tx.as_ref().and_then(|tx| tx.key().err());
                    match keyed {
                        None => broadcast(
                            clients,
                            &SuiteEvent::PttState {
                                client,
                                lease,
                                keyed: true,
                            },
                        ),
                        Some(err) => send_one(
                            clients,
                            index,
                            &SuiteEvent::Fault {
                                text: err.to_string(),
                            },
                        ),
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
        // Relayed only. The station never moves equipment for a request; the
        // sender's id comes from its connection, not from the request.
        SuiteEvent::PointRequest { mut request } => match request.problem() {
            None => {
                request.client = clients[index].id.clone();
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
                broadcast_since(
                    clients,
                    &SuiteEvent::MessageRequest { request },
                    ApiVersion::MESSAGES,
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
        SuiteEvent::MessageStop { mut stop } => {
            stop.client = clients[index].id.clone();
            broadcast_since(
                clients,
                &SuiteEvent::MessageStop { stop },
                ApiVersion::MESSAGES,
            );
        }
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
    }
}

/// Hand the panel a new copy of the report.
fn show(clients: &[Client], world: &mut World) {
    let Some(shown) = world.shown.clone() else {
        return;
    };
    let now = Instant::now();
    if world.shown_at.is_some_and(|at| now - at < panel::REFRESH) {
        return;
    }
    world.shown_at = Some(now);
    let report = report(clients, world);
    *shown
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((now, report));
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
    match outcome {
        Ok(snap) => {
            world.snap = snap.clone();
            let _ = world.hub.update(snap.clone());
            broadcast(clients, &SuiteEvent::RigState { snapshot: snap });
        }
        Err(text) => broadcast(clients, &SuiteEvent::Fault { text }),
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
                        packets.push(message);
                    }
                }
                Err(err) if would_block(&err) => break,
                Err(_) => break,
            }
        }
    }
    for message in packets {
        apply_udp(world, clients, message);
    }
}

fn apply_udp(world: &mut World, clients: &mut [Client], message: WsjtxMessage) {
    match message {
        WsjtxMessage::Status(status) => {
            world.udp_hz = status.dial_hz;
            broadcast(
                clients,
                &SuiteEvent::Dial {
                    freq_hz: status.dial_hz,
                    mode: status.mode,
                    passband_hz: 0,
                    split: false,
                    tx_freq_hz: 0,
                    source: SuitePeer::WsjtX,
                },
            );
        }
        WsjtxMessage::Decode(decode) => relay_spot(
            world,
            clients,
            decode.message,
            decode.delta_freq,
            decode.mode,
            decode.snr,
        ),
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
        WsjtxMessage::Reply(reply) => relay_spot(
            world,
            clients,
            reply.message,
            reply.delta_freq,
            reply.mode,
            reply.snr,
        ),
        // Halt Tx, Free Text, Location, Highlight Callsign, Replay, Switch
        // Configuration and Configure ask a decoder program to change its own
        // state. The station is not that program, so it acts on none of them.
        _ => {}
    }
}

fn relay_spot(
    world: &World,
    clients: &mut [Client],
    message: String,
    delta_freq: u32,
    mode: String,
    snr: i32,
) {
    // A decode with no callsign in it, such as free text, names no station.
    let Some(call) = wsjtx::sender_call(&message) else {
        return;
    };
    broadcast(
        clients,
        &SuiteEvent::Spot {
            spot: SpotNotice {
                call,
                freq_hz: world.udp_hz.saturating_add(u64::from(delta_freq)),
                mode,
                snr,
                grid: String::new(),
                comment: message,
                peer: SuitePeer::WsjtX,
                event_id: new_event_id(),
                utc_ms: Some(utc_now_ms()),
            },
        },
    );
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
