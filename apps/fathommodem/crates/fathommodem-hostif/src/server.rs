// SPDX-License-Identifier: GPL-2.0-or-later

//! TCP host interface, over a radio or the simulated channel.
//!
//! Each station gets four TCP ports, numbered up from its base port:
//!
//! | port     | carries                                                  |
//! |----------|----------------------------------------------------------|
//! | base     | command lines ([`crate::command`])                       |
//! | base + 1 | session data, byte for byte                              |
//! | base + 2 | KISS frames ([`crate::kiss`]); data frames are datagrams on port 0 |
//! | base + 3 | the native API ([`crate::native`])                       |
//!
//! A base port of 0 lets the OS pick each port; [`Server::ports`] says
//! which. Ports bind to the address in [`ServerConfig::bind`], which is
//! 127.0.0.1 unless the operator chooses otherwise.
//!
//! # Threads
//!
//! One modem thread owns the [`Air`] (a [`SimNet`], or a radio) and
//! every station, and runs the stations' clock against the wall clock,
//! [`ServerConfig::speed`] times as fast. A radio runs in real time and
//! wakes the modem thread whenever it hears an over or finishes
//! sending one. Each port has an accept thread, and each connection a
//! reader thread, which parses what the client sends and hands it to
//! the modem thread over a bounded channel, and a writer thread, which
//! the modem thread feeds through a bounded queue. A client that lets
//! its queue fill up is dropped, so a stalled client never holds up the
//! modem.

use std::collections::{hash_map::RandomState, BTreeMap};
use std::hash::BuildHasher;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fathommodem_broadcast::SigningKey;
use fathommodem_link::Callsign;
use fathommodem_sim::ChannelConfig;

use crate::air::Air;
use crate::command::{self, Command, LineReader};
use crate::engine::{
    session_id, Addressee, Engine, EngineConfig, EngineError, FileOptions, HostEvent, LinkState,
    Tag,
};
use crate::json::{object, Value};
use crate::kiss;
use crate::known_keys::KnownKeys;
use crate::native::{self, Kept, Request};
use crate::saved::SavedBroadcasts;
use crate::sessions::SavedSessions;
use crate::simnet::SimNet;
use crate::transfer::{Direction, TransferKind, TransferState};

/// Longest command line, in bytes.
const MAX_COMMAND_LINE: usize = 1024;
/// Longest native API line, in bytes: a file of a few megabytes in
/// base64.
const MAX_NATIVE_LINE: usize = 24 << 20;
/// Messages queued for one client before it is dropped.
const CLIENT_QUEUE: usize = 4096;

/// Datagram port that KISS data frames go out on and come in from.
const KISS_PORT: u8 = 0;
/// Requests queued for the modem thread before readers wait.
const INPUT_QUEUE: usize = 1024;
/// How often the channel is looked at while a client monitors it.
const MONITOR_POLL: Duration = Duration::from_millis(100);
/// Time between level reports.
const LEVEL_PERIOD: Duration = Duration::from_secs(1);
/// Read timeout of connections, so readers notice a stop request.
const READ_TIMEOUT: Duration = Duration::from_millis(500);

/// Kinds of port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortKind {
    /// Command lines.
    Command,
    /// Session data.
    Data,
    /// KISS frames.
    Kiss,
    /// The native API.
    Native,
}

impl PortKind {
    const ALL: [Self; 4] = [Self::Command, Self::Data, Self::Kiss, Self::Native];

    fn name(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Data => "data",
            Self::Kiss => "KISS",
            Self::Native => "native",
        }
    }
}

/// One station to serve.
#[derive(Clone, Debug)]
pub struct StationSetup {
    /// Its settings.
    pub engine: EngineConfig,
    /// Key that signs its broadcasts, if any. [`start_on`] takes engines
    /// that have theirs already and does not use this.
    pub signing_key: Option<SigningKey>,
    /// First of its four ports, or 0 for ports the OS picks.
    pub base_port: u16,
}

/// Server settings.
#[derive(Clone, Debug)]
pub struct ServerConfig {
    /// Address to listen on.
    pub bind: IpAddr,
    /// Stations, each on its own ports.
    pub stations: Vec<StationSetup>,
    /// The simulated channel between every pair of stations.
    pub channel: ChannelConfig,
    /// Seed of the channel simulator. Must be non-zero.
    pub seed: u64,
    /// How much faster than real time the simulated clock runs.
    pub speed: f64,
    /// LDPC decoder threads; zero decodes on the modem thread.
    pub decode_workers: usize,
    /// Signing keys the operator knows. With a list, `file` events say
    /// whether a valid signature is by one of them.
    pub known_keys: Option<KnownKeys>,
    /// Directory to keep unfinished received broadcasts in, one file a
    /// station. Without it they are lost when the server stops.
    pub save_broadcasts: Option<PathBuf>,
    /// Directory to keep sessions in, so that they can be resumed, one file
    /// a station. Each station also needs [`StationConfig::resumable`].
    ///
    /// [`StationConfig::resumable`]: fathommodem_link::StationConfig::resumable
    pub save_sessions: Option<PathBuf>,
    /// Print client connections and dropped clients on standard error.
    pub log: bool,
}

impl ServerConfig {
    /// One station on `base_port` of 127.0.0.1, over `channel`, in real
    /// time.
    #[must_use]
    pub fn new(engine: EngineConfig, base_port: u16, channel: ChannelConfig) -> Self {
        Self {
            bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
            stations: vec![StationSetup {
                engine,
                signing_key: None,
                base_port,
            }],
            channel,
            seed: 1,
            speed: 1.0,
            decode_workers: 0,
            known_keys: None,
            save_broadcasts: None,
            save_sessions: None,
            log: false,
        }
    }
}

/// Where a station's ports are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StationPorts {
    /// The station's callsign when the server started.
    pub call: Callsign,
    /// Command port.
    pub command: SocketAddr,
    /// Data port.
    pub data: SocketAddr,
    /// KISS port.
    pub kiss: SocketAddr,
    /// Native API port.
    pub native: SocketAddr,
}

type ClientId = u64;

enum Input {
    Open {
        client: ClientId,
        station: usize,
        kind: PortKind,
        writer: SyncSender<Vec<u8>>,
    },
    Close {
        client: ClientId,
    },
    Line {
        client: ClientId,
        line: String,
    },
    Data {
        client: ClientId,
        bytes: Vec<u8>,
    },
    Kiss {
        client: ClientId,
        frame: kiss::Frame,
    },
    /// The air has something for the modem thread.
    Wake,
    Stop,
}

/// A running server.
pub struct Server {
    ports: Vec<StationPorts>,
    stop: Arc<AtomicBool>,
    input: SyncSender<Input>,
    threads: Vec<JoinHandle<()>>,
}

impl Server {
    /// Where each station's ports are, in the order of
    /// [`ServerConfig::stations`].
    #[must_use]
    pub fn ports(&self) -> &[StationPorts] {
        &self.ports
    }

    /// Stop every thread and close every port.
    pub fn shutdown(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.input.send(Input::Stop);
        // Wake each accept thread with a connection of its own.
        for p in &self.ports {
            for addr in [p.command, p.data, p.kiss, p.native] {
                let _ = TcpStream::connect_timeout(&addr, Duration::from_secs(1));
            }
        }
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }

    /// Run until the process ends.
    pub fn wait(mut self) {
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

/// Start serving stations on the simulated channel.
///
/// # Errors
///
/// If a setting is invalid, two stations share a callsign, or a port
/// cannot be bound.
pub fn start(config: ServerConfig) -> io::Result<Server> {
    let mut net = SimNet::new(config.channel.clone(), config.seed, config.decode_workers)
        .map_err(|e| invalid(e.to_string()))?;
    for setup in &config.stations {
        let mut engine = Engine::new(setup.engine).map_err(|e| invalid(e.to_string()))?;
        engine.set_signing_key(setup.signing_key.clone());
        net.add(engine);
    }
    start_on(config, Box::new(net))
}

/// Start serving the stations of `air`, such as a radio. Station `i` of
/// `air` gets the ports of `config.stations[i]`; the channel, seed and
/// decoder settings of `config` are not used.
///
/// # Errors
///
/// If a setting is invalid, the stations do not match, two stations
/// share a callsign, or a port cannot be bound.
pub fn start_on(config: ServerConfig, mut air: Box<dyn Air>) -> io::Result<Server> {
    if config.stations.is_empty() {
        return Err(invalid("no stations"));
    }
    if air.len() != config.stations.len() {
        return Err(invalid("each station needs its own ports"));
    }
    if !(config.speed.is_finite() && config.speed > 0.0) {
        return Err(invalid("the speed must be above zero"));
    }
    let mut listeners = Vec::new();
    let mut ports = Vec::new();
    for (i, setup) in config.stations.iter().enumerate() {
        let call = air.engine(i).call();
        if (0..i).any(|j| air.engine(j).call() == call) {
            return Err(invalid(format!("{} is listed twice", call.as_str())));
        }
        let mut addrs = Vec::new();
        for (k, kind) in PortKind::ALL.into_iter().enumerate() {
            let port = if setup.base_port == 0 {
                0
            } else {
                setup
                    .base_port
                    .checked_add(k as u16)
                    .ok_or_else(|| invalid("port out of range"))?
            };
            let at = SocketAddr::new(config.bind, port);
            // Four ports are taken in turn, so say which one was refused.
            let listener = TcpListener::bind(at)
                .map_err(|e| io::Error::new(e.kind(), format!("cannot listen on {at}: {e}")))?;
            addrs.push(listener.local_addr()?);
            listeners.push((i, kind, listener));
        }
        ports.push(StationPorts {
            call,
            command: addrs[0],
            data: addrs[1],
            kiss: addrs[2],
            native: addrs[3],
        });
    }
    // After the ports are bound, so that a second server on them fails
    // before it touches the first one's files.
    let mut saved = Vec::new();
    for station in &ports {
        saved.push(match &config.save_broadcasts {
            None => None,
            Some(dir) => {
                let (saved, warning) = SavedBroadcasts::open(dir, station.call.as_str())
                    .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", dir.display())))?;
                if let Some(warning) = warning {
                    eprintln!("{warning}");
                }
                Some(saved)
            }
        });
    }
    let mut sessions = Vec::new();
    for station in 0..air.len() {
        sessions.push(match &config.save_sessions {
            None => None,
            Some(dir) => {
                let (saved, warning) = SavedSessions::open(dir, air.engine_mut(station))
                    .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", dir.display())))?;
                if let Some(warning) = warning {
                    eprintln!("{warning}");
                }
                Some(saved)
            }
        });
    }
    let stop = Arc::new(AtomicBool::new(false));
    let (input, inputs) = mpsc::sync_channel(INPUT_QUEUE);
    let next_client = Arc::new(AtomicU64::new(1));
    let mut threads = Vec::new();
    for (station, kind, listener) in listeners {
        let stop = Arc::clone(&stop);
        let input = input.clone();
        let next_client = Arc::clone(&next_client);
        let log = config.log;
        threads.push(
            thread::Builder::new()
                .name(format!("accept-{}", kind.name()))
                .spawn(move || {
                    accept(&listener, station, kind, &input, &next_client, &stop, log)
                })?,
        );
    }
    // The last run's session may still be up at the other station.
    for station in 0..air.len() {
        air.engine_mut(station).start_sessions_at(random() as u8);
    }
    let waker = input.clone();
    air.set_waker(Box::new(move || {
        // A wake already waiting is enough.
        let _ = waker.try_send(Input::Wake);
    }));
    let hub = Hub {
        net: air,
        clients: BTreeMap::new(),
        stations: saved
            .into_iter()
            .zip(sessions)
            .map(|(saved, sessions)| StationIo {
                saved,
                sessions,
                ..StationIo::default()
            })
            .collect(),
        next_tag: 1,
        known_keys: config.known_keys,
        speed: config.speed,
        log: config.log,
    };
    let modem_stop = Arc::clone(&stop);
    threads.push(
        thread::Builder::new()
            .name("modem".to_string())
            .spawn(move || hub.run(&inputs, &modem_stop))?,
    );
    Ok(Server {
        ports,
        stop,
        input,
        threads,
    })
}

fn accept(
    listener: &TcpListener,
    station: usize,
    kind: PortKind,
    input: &SyncSender<Input>,
    next_client: &AtomicU64,
    stop: &Arc<AtomicBool>,
    log: bool,
) {
    let mut connections = Vec::new();
    loop {
        let accepted = listener.accept();
        if stop.load(Ordering::SeqCst) {
            break;
        }
        match accepted {
            Ok((stream, peer)) => {
                let client = next_client.fetch_add(1, Ordering::SeqCst);
                if log {
                    eprintln!("{} client {client} from {peer}", kind.name());
                }
                let input = input.clone();
                let stop = Arc::clone(stop);
                if let Ok(handle) = thread::Builder::new()
                    .name(format!("client-{client}"))
                    .spawn(move || serve_client(stream, client, station, kind, &input, &stop))
                {
                    connections.push(handle);
                }
            }
            Err(_) => thread::sleep(Duration::from_millis(20)),
        }
        connections.retain(|h| !h.is_finished());
    }
    for h in connections {
        let _ = h.join();
    }
}

fn serve_client(
    stream: TcpStream,
    client: ClientId,
    station: usize,
    kind: PortKind,
    input: &SyncSender<Input>,
    stop: &AtomicBool,
) {
    let Ok(mut writer_stream) = stream.try_clone() else {
        return;
    };
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
    let (writer, queue) = mpsc::sync_channel::<Vec<u8>>(CLIENT_QUEUE);
    let writer_thread = thread::Builder::new()
        .name(format!("client-{client}-tx"))
        .spawn(move || {
            for bytes in queue {
                if writer_stream.write_all(&bytes).is_err() {
                    break;
                }
            }
            let _ = writer_stream.shutdown(Shutdown::Both);
        });
    if input
        .send(Input::Open {
            client,
            station,
            kind,
            writer,
        })
        .is_err()
    {
        return;
    }
    read_client(stream, client, kind, input, stop);
    let _ = input.send(Input::Close { client });
    if let Ok(t) = writer_thread {
        let _ = t.join();
    }
}

fn read_client(
    mut stream: TcpStream,
    client: ClientId,
    kind: PortKind,
    input: &SyncSender<Input>,
    stop: &AtomicBool,
) {
    let mut lines = LineReader::new(if kind == PortKind::Native {
        MAX_NATIVE_LINE
    } else {
        MAX_COMMAND_LINE
    });
    let mut kiss = kiss::Decoder::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut text = Vec::new();
    let mut frames = Vec::new();
    while !stop.load(Ordering::SeqCst) {
        let n = match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e)
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut =>
            {
                continue
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let bytes = &buffer[..n];
        let sent = match kind {
            PortKind::Command | PortKind::Native => {
                lines.push(bytes, &mut text);
                text.drain(..)
                    .all(|line| input.send(Input::Line { client, line }).is_ok())
            }
            PortKind::Data => input
                .send(Input::Data {
                    client,
                    bytes: bytes.to_vec(),
                })
                .is_ok(),
            PortKind::Kiss => {
                kiss.push(bytes, &mut frames);
                frames
                    .drain(..)
                    .all(|frame| input.send(Input::Kiss { client, frame }).is_ok())
            }
        };
        if !sent {
            break;
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
}

/// Wall-clock UTC in Unix milliseconds, or `None` if the clock reads
/// before 1970.
fn utc_ms() -> Option<u64> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(since.as_millis()).ok()
}

/// A number the system picks at random.
fn random() -> u64 {
    RandomState::new().hash_one(0)
}

struct Client {
    station: usize,
    kind: PortKind,
    writer: SyncSender<Vec<u8>>,
    /// Whether this native client asked for `transfer` events.
    transfers: bool,
    /// Whether this native client asked for `busy` and `level` events.
    monitor: bool,
    /// Whether this native client wants callers answered while it is here.
    answers: bool,
}

/// Per-station state of the host side.
#[derive(Default)]
struct StationIo {
    /// Bytes from the data port, not yet handed to a session.
    buffer: Vec<u8>,
    /// Native request ids, by tag.
    ids: BTreeMap<Tag, Option<Value>>,
    /// What clients that monitor the channel were last told.
    busy: bool,
    /// When they last got a level.
    level_at: Option<Instant>,
    /// Unfinished broadcasts on disk, if they are kept.
    saved: Option<SavedBroadcasts>,
    /// Sessions on disk, if they are kept.
    sessions: Option<SavedSessions>,
}

struct Hub {
    net: Box<dyn Air>,
    clients: BTreeMap<ClientId, Client>,
    stations: Vec<StationIo>,
    next_tag: Tag,
    known_keys: Option<KnownKeys>,
    speed: f64,
    log: bool,
}

impl Hub {
    fn run(mut self, inputs: &Receiver<Input>, stop: &AtomicBool) {
        let start = Instant::now();
        let sim_now = |speed: f64| (start.elapsed().as_secs_f64() * 1000.0 * speed) as u64;
        while !stop.load(Ordering::SeqCst) {
            let now = sim_now(self.speed);
            self.answer_for_clients();
            self.net.advance(now);
            for (important, line) in self.net.take_log() {
                if important || self.log {
                    eprintln!("{line}");
                }
            }
            self.dispatch();
            let monitored = self.monitor();
            let wait = match self.net.next_due() {
                Some(due) if due <= now => continue,
                Some(due) => Some(Duration::from_secs_f64(
                    (due - now) as f64 / 1000.0 / self.speed,
                )),
                None => None,
            };
            let wait = [wait, monitored.then_some(MONITOR_POLL), self.save()]
                .into_iter()
                .flatten()
                .min();
            let received = match wait {
                Some(wait) => inputs.recv_timeout(wait),
                // Nothing is due: sleep until a client asks for something.
                None => inputs.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match received {
                Ok(Input::Stop) => break,
                Ok(input) => {
                    self.handle(input);
                    // Take everything else already waiting.
                    while let Ok(input) = inputs.try_recv() {
                        self.handle(input);
                    }
                    self.dispatch();
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        for (station, io) in self.stations.iter_mut().enumerate() {
            if let Some(saved) = io.saved.take() {
                saved.close(self.net.engine(station));
            }
            if let Some(sessions) = io.sessions.take() {
                sessions.close(self.net.engine(station));
            }
        }
    }

    /// Bring the files of sessions and unfinished broadcasts up to date. Returns when
    /// to do it again, if there is more to write.
    fn save(&mut self) -> Option<Duration> {
        for station in 0..self.stations.len() {
            self.save_sessions(station);
        }
        let mut again = None;
        for (station, io) in self.stations.iter_mut().enumerate() {
            let Some(saved) = &mut io.saved else {
                continue;
            };
            let wait = saved.update(self.net.engine(station));
            again = [again, wait].into_iter().flatten().min();
        }
        again
    }

    /// Bring a station's file of sessions up to date.
    fn save_sessions(&mut self, station: usize) {
        let io = &mut self.stations[station];
        let Some(sessions) = &mut io.sessions else {
            return;
        };
        match sessions.update(self.net.engine_mut(station)) {
            Ok(None) => {}
            Ok(Some(warning)) => eprintln!("{warning}"),
            Err(e) => {
                eprintln!("sessions are no longer saved: {e}");
                io.sessions = None;
            }
        }
    }

    /// Change a station's callsign, and turn to the new one's sessions.
    fn set_call(&mut self, station: usize, call: Callsign) -> Result<(), EngineError> {
        self.save_sessions(station);
        self.net.engine_mut(station).set_call(call)?;
        self.save_sessions(station);
        Ok(())
    }

    /// Answer `saved`, `resume` and `discard`.
    fn saved(
        &mut self,
        station: usize,
        request: &Request,
    ) -> Result<Vec<(String, Value)>, &'static str> {
        let sessions = self.stations[station].sessions.is_some().then(|| {
            let kept = self.net.engine(station).saved_sessions().iter();
            let kept = kept.map(|s| {
                object([
                    ("session", session_id(s.remote, s.token).into()),
                    ("peer", s.remote.as_str().into()),
                    ("sent", s.sent().into()),
                    ("received", s.received().into()),
                    ("waiting", s.waiting().into()),
                ])
            });
            ("sessions".to_string(), Value::Array(kept.collect()))
        });
        let Some(saved) = &mut self.stations[station].saved else {
            return match request {
                Request::Saved => Ok([("kept".into(), false.into())]
                    .into_iter()
                    .chain(sessions)
                    .collect()),
                _ => Err("this station does not keep unfinished broadcasts"),
            };
        };
        match request {
            Request::Resume(Kept::Broadcast(transfer)) => saved
                .resume(transfer.as_deref(), self.net.engine_mut(station))
                .map(|count| vec![("transfers".into(), count.into())]),
            Request::Discard(Kept::Broadcast(transfer)) => saved
                .discard(transfer.as_deref())
                .map(|count| vec![("transfers".into(), count.into())]),
            _ => {
                let waiting = saved.waiting().map(|(id, packets)| {
                    object([("transfer", id.into()), ("packets", packets.into())])
                });
                Ok([
                    ("kept".into(), true.into()),
                    ("transfers".into(), Value::Array(waiting.collect())),
                ]
                .into_iter()
                .chain(sessions)
                .collect())
            }
        }
    }

    /// Have each station answer callers while a client that wants it is here.
    fn answer_for_clients(&mut self) {
        for station in 0..self.stations.len() {
            let wanted = self
                .clients
                .values()
                .any(|c| c.station == station && c.answers);
            self.net.engine_mut(station).set_wanted(wanted);
        }
    }

    fn monitoring(&self, station: usize) -> Vec<ClientId> {
        self.clients
            .iter()
            .filter(|(_, c)| c.station == station && c.monitor)
            .map(|(&id, _)| id)
            .collect()
    }

    /// Tell clients that asked when the channel changes, and the level
    /// each second. Returns whether any client asked.
    fn monitor(&mut self) -> bool {
        let mut any = false;
        for station in 0..self.net.len() {
            let clients = self.monitoring(station);
            if clients.is_empty() {
                continue;
            }
            any = true;
            let mut lines = Vec::new();
            let busy = self.net.is_busy(station);
            let io = &mut self.stations[station];
            if busy != io.busy {
                io.busy = busy;
                lines.push(native::busy_event(busy));
            }
            if io.level_at.is_none_or(|t| t.elapsed() >= LEVEL_PERIOD) {
                io.level_at = Some(Instant::now());
                if let Some(level) = self.net.take_level(station) {
                    lines.push(native::level_event(&level));
                }
            }
            for line in lines {
                for &client in &clients {
                    self.send_to(client, Self::json_line(&line));
                }
            }
        }
        any
    }

    fn send_to(&mut self, client: ClientId, bytes: Vec<u8>) {
        let Some(c) = self.clients.get(&client) else {
            return;
        };
        match c.writer.try_send(bytes) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                if self.log {
                    eprintln!("client {client} is not reading; dropped");
                }
                self.clients.remove(&client);
            }
            Err(TrySendError::Disconnected(_)) => {
                self.clients.remove(&client);
            }
        }
    }

    fn broadcast_to(&mut self, station: usize, kind: PortKind, bytes: &[u8]) {
        let ids: Vec<ClientId> = self
            .clients
            .iter()
            .filter(|(_, c)| c.station == station && c.kind == kind)
            .map(|(&id, _)| id)
            .collect();
        for id in ids {
            self.send_to(id, bytes.to_vec());
        }
    }

    fn line(text: &str) -> Vec<u8> {
        let mut bytes = text.as_bytes().to_vec();
        bytes.push(b'\r');
        bytes
    }

    fn notify(&mut self, station: usize, text: &str) {
        self.broadcast_to(station, PortKind::Command, &Self::line(text));
    }

    fn json_line(text: &str) -> Vec<u8> {
        let mut bytes = text.as_bytes().to_vec();
        bytes.push(b'\n');
        bytes
    }

    fn buffer_len(&self, station: usize) -> usize {
        self.stations[station].buffer.len() + self.net.engine(station).unconfirmed()
    }

    fn new_tag(&mut self) -> Tag {
        self.next_tag += 1;
        self.next_tag
    }

    fn handle(&mut self, input: Input) {
        match input {
            Input::Open {
                client,
                station,
                kind,
                writer,
            } => {
                self.clients.insert(
                    client,
                    Client {
                        station,
                        kind,
                        writer,
                        transfers: false,
                        monitor: false,
                        answers: false,
                    },
                );
            }
            Input::Close { client } => {
                if self.log && self.clients.contains_key(&client) {
                    eprintln!("client {client} closed");
                }
                self.clients.remove(&client);
            }
            Input::Line { client, line } => {
                let Some(c) = self.clients.get(&client) else {
                    return;
                };
                let (station, kind) = (c.station, c.kind);
                let reply = match kind {
                    PortKind::Command => Self::line(&self.command(station, &line)),
                    _ => Self::json_line(&self.native(station, client, &line)),
                };
                self.send_to(client, reply);
            }
            Input::Data { client, bytes } => {
                let Some(station) = self.clients.get(&client).map(|c| c.station) else {
                    return;
                };
                let engine = self.net.engine_mut(station);
                if matches!(engine.state(), LinkState::Connecting | LinkState::Connected) {
                    // A session is up: the bytes join its stream.
                    if engine.write(&bytes, None).is_err() {
                        self.notify(station, "FAULT data buffer full");
                    }
                } else {
                    let io = &mut self.stations[station];
                    let room = crate::engine::MAX_SESSION.saturating_sub(io.buffer.len());
                    io.buffer.extend_from_slice(&bytes[..bytes.len().min(room)]);
                    if bytes.len() > room {
                        self.notify(station, "FAULT data buffer full");
                    }
                }
                let n = self.buffer_len(station);
                self.notify(station, &format!("BUFFER {n}"));
            }
            Input::Stop | Input::Wake => {}
            Input::Kiss { client, frame } => {
                let Some(station) = self.clients.get(&client).map(|c| c.station) else {
                    return;
                };
                if frame.command == kiss::DATA {
                    let result = self.net.engine_mut(station).datagram(
                        Addressee::All,
                        KISS_PORT,
                        &frame.payload,
                        None,
                        None,
                    );
                    if result.is_err() && self.log {
                        eprintln!("KISS frame of {} bytes refused", frame.payload.len());
                    }
                }
            }
        }
    }

    /// Run one command line; returns the answer.
    fn command(&mut self, station: usize, line: &str) -> String {
        let command = match command::parse(line) {
            Ok(c) => c,
            Err(e) => return format!("FAULT {e}"),
        };
        let engine = self.net.engine_mut(station);
        match command {
            Command::Version => format!("VERSION {}", env!("CARGO_PKG_VERSION")),
            Command::MyCall(None) => format!("MYCALL {}", engine.call().as_str()),
            Command::MyCall(Some(call)) => match self.set_call(station, call) {
                Ok(()) => format!("MYCALL {}", call.as_str()),
                Err(e) => format!("FAULT {e}"),
            },
            Command::Listen(set) => {
                if let Some(on) = set {
                    engine.set_listen(on);
                }
                format!("LISTEN {}", if engine.listening() { "ON" } else { "OFF" })
            }
            Command::Connect(remote) => {
                if engine.state() != LinkState::Idle || !engine.is_idle() {
                    return "FAULT busy".to_string();
                }
                let data = std::mem::take(&mut self.stations[station].buffer);
                match self.net.engine_mut(station).connect(remote, data, None) {
                    Ok(()) => "PENDING".to_string(),
                    Err(e) => format!("FAULT {e}"),
                }
            }
            Command::Disconnect => {
                if engine.state() == LinkState::Idle && engine.is_idle() {
                    "DISCONNECTED".to_string()
                } else {
                    engine.disconnect();
                    "DISCONNECTING".to_string()
                }
            }
            Command::Abort => {
                engine.abort();
                "ABORT".to_string()
            }
            Command::Buffer => format!("BUFFER {}", self.buffer_len(station)),
            Command::Clear => {
                self.stations[station].buffer.clear();
                format!("BUFFER {}", self.buffer_len(station))
            }
            Command::Broadcast(name) => {
                let data = std::mem::take(&mut self.stations[station].buffer);
                match self.net.engine_mut(station).broadcast_file(
                    &name,
                    &data,
                    FileOptions::default(),
                    None,
                ) {
                    Ok(()) => "PENDING".to_string(),
                    Err(e) => {
                        self.stations[station].buffer = data;
                        format!("FAULT {e}")
                    }
                }
            }
            Command::State => format!("STATE {}", engine.state().word()),
            Command::Bandwidth => "BW 2300".to_string(),
        }
    }

    /// Run one native API line; returns the reply.
    fn native(&mut self, station: usize, client: ClientId, line: &str) -> String {
        let (request, id) = match native::parse_request(line) {
            Ok(r) => r,
            Err(e) => return native::error(e.id.as_ref(), &e.message),
        };
        let op = request.op();
        if matches!(
            request,
            Request::Saved
                | Request::Resume(Kept::Broadcast(_))
                | Request::Discard(Kept::Broadcast(_))
        ) {
            return match self.saved(station, &request) {
                Ok(fields) => native::reply(op, id.as_ref(), fields),
                Err(e) => native::error(id.as_ref(), e),
            };
        }
        let engine = self.net.engine_mut(station);
        let result: Result<Vec<(String, Value)>, EngineError> = match request {
            Request::Saved
            | Request::Resume(Kept::Broadcast(_))
            | Request::Discard(Kept::Broadcast(_)) => Ok(Vec::new()),
            Request::Resume(Kept::Session(session)) => {
                let tag = self.new_tag();
                let engine = self.net.engine_mut(station);
                let r = engine.resume_session(&session, Some(tag));
                if r.is_ok() {
                    self.stations[station].ids.insert(tag, id.clone());
                }
                r.map(|()| vec![("session".into(), session.into())])
            }
            Request::Discard(Kept::Session(session)) => engine
                .discard_session(&session)
                .map(|()| vec![("session".into(), session.into())]),
            Request::Hello => {
                let mut fields = vec![
                    ("version".into(), env!("CARGO_PKG_VERSION").into()),
                    ("call".into(), engine.call().as_str().into()),
                    ("bandwidth_hz".into(), 2300u64.into()),
                    (
                        "broadcast_bandwidth_hz".into(),
                        native::bandwidth_hz(engine.config().broadcast_profile).into(),
                    ),
                    ("max_datagram".into(), crate::engine::MAX_DATAGRAM.into()),
                    ("max_send".into(), crate::engine::MAX_SESSION.into()),
                ];
                if let Some(key) = engine.public_key() {
                    fields.push(("public_key".into(), native::hex(&key).into()));
                }
                Ok(fields)
            }
            Request::Status => Ok(vec![
                ("call".into(), engine.call().as_str().into()),
                ("state".into(), native::state_name(engine.state()).into()),
                ("listen".into(), engine.listening().into()),
                ("queued".into(), engine.queued().into()),
            ]),
            Request::MyCall(call) => self
                .set_call(station, call)
                .map(|()| vec![("call".into(), call.as_str().into())]),
            Request::Listen {
                on,
                while_connected: true,
            } => {
                if let Some(c) = self.clients.get_mut(&client) {
                    c.answers = on;
                }
                self.answer_for_clients();
                Ok(vec![("on".into(), on.into())])
            }
            Request::Listen {
                on,
                while_connected: false,
            } => {
                engine.set_listen(on);
                Ok(vec![("on".into(), on.into())])
            }
            Request::Abort => {
                engine.abort();
                Ok(Vec::new())
            }
            Request::Datagram {
                to,
                port,
                data,
                profile,
            } => {
                let tag = self.new_tag();
                let r = self
                    .net
                    .engine_mut(station)
                    .datagram(to, port, &data, profile, Some(tag));
                if r.is_ok() {
                    self.stations[station].ids.insert(tag, id.clone());
                }
                r.map(|()| Vec::new())
            }
            Request::Send { to, data } => {
                let tag = self.new_tag();
                let r = self.net.engine_mut(station).send(to, data, Some(tag));
                if r.is_ok() {
                    self.stations[station].ids.insert(tag, id.clone());
                }
                r.map(|()| Vec::new())
            }
            Request::Connect {
                to,
                data,
                resumable,
            } => {
                let tag = self.new_tag();
                let engine = self.net.engine_mut(station);
                let r = if resumable {
                    engine
                        .connect_resumable(to, data, random().max(1), Some(tag))
                        .map(|session| vec![("session".into(), session.into())])
                } else {
                    engine.connect(to, data, Some(tag)).map(|()| Vec::new())
                };
                if r.is_ok() {
                    self.stations[station].ids.insert(tag, id.clone());
                }
                r
            }
            Request::Write(data) => {
                let tag = self.new_tag();
                let r = self.net.engine_mut(station).write(&data, Some(tag));
                if r.is_ok() {
                    self.stations[station].ids.insert(tag, id.clone());
                }
                r.map(|()| Vec::new())
            }
            Request::Disconnect => {
                self.net.engine_mut(station).disconnect();
                Ok(Vec::new())
            }
            Request::Transfers(on) => {
                if let Some(c) = self.clients.get_mut(&client) {
                    c.transfers = on;
                }
                Ok(vec![("on".into(), on.into())])
            }
            Request::Monitor(on) => {
                if on && self.monitoring(station).is_empty() {
                    // Start afresh, not from the last time anyone asked.
                    let _ = self.net.take_level(station);
                    self.stations[station].busy = self.net.is_busy(station);
                    self.stations[station].level_at = Some(Instant::now());
                }
                if let Some(c) = self.clients.get_mut(&client) {
                    c.monitor = on;
                }
                let mut fields = vec![("on".into(), on.into())];
                if on {
                    fields.push(("busy".into(), self.stations[station].busy.into()));
                }
                Ok(fields)
            }
            Request::Broadcast {
                name,
                data,
                options,
            } => {
                let tag = self.new_tag();
                let r =
                    self.net
                        .engine_mut(station)
                        .broadcast_file(&name, &data, options, Some(tag));
                if r.is_ok() {
                    self.stations[station].ids.insert(tag, id.clone());
                }
                r.map(|()| Vec::new())
            }
        };
        match result {
            Ok(fields) => native::reply(op, id.as_ref(), fields),
            Err(e) => native::error(id.as_ref(), &e.to_string()),
        }
    }

    /// Pass every station's events to its clients.
    fn dispatch(&mut self) {
        for station in 0..self.net.len() {
            for event in self.net.engine_mut(station).take_events() {
                self.event(station, &event);
            }
            for mut transfer in self.net.engine_mut(station).take_transfers() {
                transfer.utc_ms = utc_ms();
                if transfer.kind == TransferKind::Broadcast
                    && transfer.direction == Direction::Receive
                    && transfer.state == TransferState::Verified
                {
                    if let Some(saved) = &mut self.stations[station].saved {
                        saved.finished(&transfer.id);
                    }
                }
                let line = Self::json_line(&native::transfer_event(&transfer));
                let ids: Vec<ClientId> = self
                    .clients
                    .iter()
                    .filter(|(_, c)| c.station == station && c.kind == PortKind::Native)
                    .filter(|(_, c)| c.transfers)
                    .map(|(&id, _)| id)
                    .collect();
                for id in ids {
                    self.send_to(id, line.clone());
                }
            }
        }
    }

    fn event(&mut self, station: usize, event: &HostEvent) {
        // The request that caused it, and whether this ends the request.
        let (tag, done) = match event {
            HostEvent::Failed { tag, .. } | HostEvent::Aborted { tag } => (*tag, true),
            HostEvent::Delivered { tag, .. } | HostEvent::Sent { tag } => (*tag, true),
            _ => (None, false),
        };
        let id = tag.and_then(|t| self.stations[station].ids.get(&t).cloned().flatten());
        if done {
            if let Some(t) = tag {
                self.stations[station].ids.remove(&t);
            }
        }
        let line = native::event(event, id.as_ref(), self.known_keys.as_ref());
        self.broadcast_to(station, PortKind::Native, &Self::json_line(&line));

        match event {
            HostEvent::State(state) => {
                self.notify(station, &format!("NEWSTATE {}", state.word()));
            }
            HostEvent::Connected { remote, caller } => {
                self.notify(station, &format!("CONNECTED {} 2300", remote.as_str()));
                if !*caller && !self.stations[station].buffer.is_empty() {
                    // Data the host left waiting goes to the station
                    // that called.
                    let data = std::mem::take(&mut self.stations[station].buffer);
                    if self.net.engine_mut(station).write(&data, None).is_err() {
                        self.stations[station].buffer = data;
                    }
                }
            }
            HostEvent::Acknowledged { total, .. } => {
                self.notify(station, &format!("DELIVERED {total}"));
                let n = self.buffer_len(station);
                self.notify(station, &format!("BUFFER {n}"));
            }
            HostEvent::Turn { sending } => {
                self.notify(
                    station,
                    if *sending {
                        "TURN SEND"
                    } else {
                        "TURN RECEIVE"
                    },
                );
            }
            HostEvent::Disconnected { .. } => {
                self.notify(station, "DISCONNECTED");
                let n = self.buffer_len(station);
                self.notify(station, &format!("BUFFER {n}"));
            }
            HostEvent::Failed { remote, reason, .. } => {
                let why = match reason {
                    fathommodem_link::FailReason::NoAnswer => "no answer from",
                    fathommodem_link::FailReason::LinkLost => "link lost with",
                    fathommodem_link::FailReason::Idle => "nothing heard from",
                    fathommodem_link::FailReason::CannotResume => "cannot resume with",
                    fathommodem_link::FailReason::BadData => "bad data from",
                };
                self.notify(station, &format!("FAULT {why} {}", remote.as_str()));
                self.notify(station, "DISCONNECTED");
                let n = self.buffer_len(station);
                self.notify(station, &format!("BUFFER {n}"));
            }
            HostEvent::Aborted { .. } => {
                if self.net.engine(station).state() == LinkState::Idle {
                    self.notify(station, "DISCONNECTED");
                }
                let n = self.buffer_len(station);
                self.notify(station, &format!("BUFFER {n}"));
            }
            HostEvent::Delivered { .. } => {}
            HostEvent::Sent { .. } => self.notify(station, "SENT"),
            HostEvent::Mode(mode) => self.notify(station, &format!("MODE {mode}")),
            HostEvent::Received { data, .. } => {
                self.broadcast_to(station, PortKind::Data, data);
            }
            HostEvent::Datagram { port, data, .. } if *port == KISS_PORT => {
                let mut wire = Vec::new();
                kiss::Frame::data(data.clone()).encode(&mut wire);
                self.broadcast_to(station, PortKind::Kiss, &wire);
            }
            HostEvent::Datagram { .. }
            | HostEvent::File(_)
            | HostEvent::Identified(_)
            | HostEvent::Resumed { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{start, ServerConfig, StationSetup};
    use crate::engine::EngineConfig;
    use fathommodem_link::Callsign;
    use fathommodem_sim::ChannelConfig;

    #[test]
    fn refuses_bad_settings() {
        let config = |calls: &[&str], speed: f64| {
            let channel = ChannelConfig::clean(fathommodem_phy::AUDIO_RATE);
            let first = EngineConfig::new(Callsign::new(calls[0]).unwrap());
            let mut c = ServerConfig::new(first, 0, channel);
            c.stations = calls
                .iter()
                .map(|call| StationSetup {
                    engine: EngineConfig::new(Callsign::new(call).unwrap()),
                    signing_key: None,
                    base_port: 0,
                })
                .collect();
            c.speed = speed;
            c
        };
        assert!(start(config(&["N0CALL", "N0CALL"], 1.0)).is_err());
        assert!(start(config(&["N0CALL"], 0.0)).is_err());
        let server = start(config(&["N0CALL", "K1AMXT"], 1.0)).unwrap();
        let ports = server.ports().to_vec();
        assert_eq!(ports.len(), 2);
        for p in &ports {
            for addr in [p.command, p.data, p.kiss, p.native] {
                assert!(addr.ip().is_loopback());
                assert_ne!(addr.port(), 0);
            }
        }
        // A second server on a port in use names that port.
        let mut second = config(&["N0CALL"], 1.0);
        second.stations[0].base_port = ports[0].command.port();
        let refused = start(second).err().unwrap().to_string();
        assert!(refused.contains(&ports[0].command.to_string()), "{refused}");
        server.shutdown();
    }
}
