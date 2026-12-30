// SPDX-License-Identifier: GPL-2.0-or-later

//! The source side: one listener, a thread and a bounded queue per client.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::client::{read_line, Answer};
use crate::frame::{encode, Block, Event, FrameError};
use crate::negotiate::{negotiate, Agreement, Payload, StreamOffer};
use crate::require_loopback;

/// Most clients at once, those still introducing themselves included.
pub const MAX_CLIENTS: usize = 16;

/// How long a new connection has to say what it wants.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);

/// How often a client's thread looks for a closed connection.
const IDLE_CHECK: Duration = Duration::from_millis(200);

/// One client, for display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientStatus {
    pub agreement: Agreement,
    /// Blocks waiting for it.
    pub queued: usize,
    /// Blocks dropped for it so far.
    pub dropped_blocks: u64,
}

#[derive(Debug)]
struct Queue {
    id: u64,
    agreement: Agreement,
    frames: VecDeque<(u64, Arc<Vec<u8>>)>,
    gap_blocks: u64,
    gap_samples: u64,
    dropped_blocks: u64,
}

#[derive(Debug, Default)]
struct State {
    queues: Vec<Queue>,
    /// Every open connection, so stopping can end a blocked write.
    sockets: Vec<(u64, TcpStream)>,
    next_id: u64,
    ended: Option<String>,
}

#[derive(Debug)]
struct Shared {
    offers: Vec<StreamOffer>,
    state: Mutex<State>,
    changed: Condvar,
    stopping: AtomicBool,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Serves blocks to clients on loopback until dropped.
#[derive(Debug)]
pub struct StreamServer {
    addr: SocketAddr,
    shared: Arc<Shared>,
    accept: Option<JoinHandle<()>>,
}

impl StreamServer {
    /// Listen on `addr`, which must be loopback, and offer `offers`: at most
    /// one of each payload. Port 0 picks a free one.
    pub fn bind(addr: SocketAddr, offers: Vec<StreamOffer>) -> io::Result<Self> {
        require_loopback(addr)?;
        let repeated = offers
            .iter()
            .enumerate()
            .any(|(n, offer)| offers[..n].iter().any(|o| o.payload == offer.payload));
        if offers.is_empty() || repeated || offers.iter().any(|o| o.sample_rate == 0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "offer one stream of each payload, with a sample rate",
            ));
        }
        let listener = TcpListener::bind(addr)?;
        let addr = listener.local_addr()?;
        let shared = Arc::new(Shared {
            offers,
            state: Mutex::default(),
            changed: Condvar::new(),
            stopping: AtomicBool::new(false),
        });
        let accept = std::thread::Builder::new()
            .name("stream-accept".into())
            .spawn({
                let shared = Arc::clone(&shared);
                move || accept_clients(&listener, &shared)
            })?;
        Ok(Self {
            addr,
            shared,
            accept: Some(accept),
        })
    }

    /// Where it listens.
    #[must_use]
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// The rate `payload` is offered at.
    #[must_use]
    pub fn offered(&self, payload: Payload) -> Option<u32> {
        let mut offers = self.shared.offers.iter();
        offers
            .find(|offer| offer.payload == payload)
            .map(|offer| offer.sample_rate)
    }

    /// Clients receiving a stream now.
    #[must_use]
    pub fn clients(&self) -> Vec<ClientStatus> {
        self.shared
            .state()
            .queues
            .iter()
            .map(|queue| ClientStatus {
                agreement: queue.agreement.clone(),
                queued: queue.frames.len(),
                dropped_blocks: queue.dropped_blocks,
            })
            .collect()
    }

    /// Whether anyone receives `payload`, so a source can skip making it.
    #[must_use]
    pub fn wanted(&self, payload: Payload) -> bool {
        self.shared
            .state()
            .queues
            .iter()
            .any(|queue| queue.agreement.payload == payload)
    }

    /// Wait until `count` clients are connected, or `timeout`. For a source
    /// that has nothing to lose by waiting, such as a recording.
    pub fn wait_for_clients(&self, count: usize, timeout: Duration) -> bool {
        let until = Instant::now() + timeout;
        let mut state = self.shared.state();
        while state.queues.len() < count {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            state = self
                .shared
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        true
    }

    /// Queue `block` for every client of its payload. Never waits for a
    /// client: a full queue loses its oldest block. An error means the block
    /// itself cannot be sent. Ignored after [`StreamServer::end`].
    pub fn publish(&self, block: Block) -> Result<(), FrameError> {
        let payload = block.payload;
        let samples = block.samples() as u64;
        let wanted = |state: &State| {
            state.ended.is_none() && state.queues.iter().any(|q| q.agreement.payload == payload)
        };
        if !wanted(&self.shared.state()) {
            return Ok(());
        }
        let frame = Arc::new(encode(&Event::Block(block))?);
        let mut state = self.shared.state();
        if state.ended.is_some() {
            return Ok(());
        }
        for queue in &mut state.queues {
            if queue.agreement.payload != payload {
                continue;
            }
            if queue.frames.len() == queue.agreement.queue_blocks {
                if let Some((lost, _)) = queue.frames.pop_front() {
                    queue.gap_blocks += 1;
                    queue.gap_samples += lost;
                    queue.dropped_blocks += 1;
                }
            }
            queue.frames.push_back((samples, Arc::clone(&frame)));
        }
        drop(state);
        self.shared.changed.notify_all();
        Ok(())
    }

    /// Say that the source ended. Clients receive what is queued for them,
    /// then the reason, and are disconnected.
    pub fn end(&self, reason: impl Into<String>) {
        self.shared
            .state()
            .ended
            .get_or_insert_with(|| reason.into());
        self.shared.changed.notify_all();
    }

    /// Wait for every client to be told the end, or for `timeout`. Returns
    /// whether they all were.
    pub fn drain(&self, timeout: Duration) -> bool {
        let until = Instant::now() + timeout;
        let mut state = self.shared.state();
        while !state.queues.is_empty() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            state = self
                .shared
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        true
    }
}

impl Drop for StreamServer {
    fn drop(&mut self) {
        self.shared.stopping.store(true, Ordering::SeqCst);
        for (_, socket) in &self.shared.state().sockets {
            let _ = socket.shutdown(Shutdown::Both);
        }
        self.shared.changed.notify_all();
        // Wake the accept call.
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(500));
        if let Some(accept) = self.accept.take() {
            let _ = accept.join();
        }
    }
}

fn accept_clients(listener: &TcpListener, shared: &Arc<Shared>) {
    loop {
        let accepted = listener.accept();
        if shared.stopping.load(Ordering::SeqCst) {
            return;
        }
        let Ok((socket, _)) = accepted else {
            // Out of descriptors, for example. Try again shortly.
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        let Ok(held) = socket.try_clone() else {
            continue;
        };
        let id = {
            let mut state = shared.state();
            if state.sockets.len() >= MAX_CLIENTS {
                drop(state);
                let _ = answer(&socket, &Answer::Refused("too many clients".into()));
                continue;
            }
            let id = state.next_id;
            state.next_id += 1;
            state.sockets.push((id, held));
            id
        };
        let spawned = std::thread::Builder::new()
            .name("stream-client".into())
            .spawn({
                let shared = Arc::clone(shared);
                move || {
                    let _ = serve(id, &socket, &shared);
                    let _ = socket.shutdown(Shutdown::Both);
                    forget(id, &shared);
                }
            });
        if spawned.is_err() {
            forget(id, shared);
        }
    }
}

fn forget(id: u64, shared: &Shared) {
    let mut state = shared.state();
    state.queues.retain(|queue| queue.id != id);
    state.sockets.retain(|(socket, _)| *socket != id);
    drop(state);
    shared.changed.notify_all();
}

fn answer(mut socket: &TcpStream, answer: &Answer) -> io::Result<()> {
    let mut line = serde_json::to_vec(answer)?;
    line.push(b'\n');
    socket.set_write_timeout(Some(REQUEST_TIMEOUT))?;
    socket.write_all(&line)
}

/// A reader that gives up at a fixed time however slowly bytes trickle in.
struct Until<'a>(&'a TcpStream, Instant);

impl Read for Until<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.1.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.0.set_read_timeout(Some(left))?;
        self.0.read(buf)
    }
}

fn serve(id: u64, socket: &TcpStream, shared: &Shared) -> io::Result<()> {
    socket.set_nodelay(true)?;
    let line = read_line(&mut Until(socket, Instant::now() + REQUEST_TIMEOUT))?;
    let agreed = serde_json::from_slice(&line)
        .map_err(|err| format!("unreadable request: {err}"))
        .and_then(|request| negotiate(&shared.offers, &request).map_err(|err| err.to_string()));
    let agreement = match agreed {
        Ok(agreement) => agreement,
        Err(why) => return answer(socket, &Answer::Refused(why)),
    };
    // Queue first, so nothing published after the client reads its answer is
    // missed.
    shared.state().queues.push(Queue {
        id,
        agreement: agreement.clone(),
        frames: VecDeque::new(),
        gap_blocks: 0,
        gap_samples: 0,
        dropped_blocks: 0,
    });
    shared.changed.notify_all();
    answer(socket, &Answer::Agreed(agreement))?;
    // From here a write waits as long as this client needs. Only its own
    // queue fills, and dropping the server ends the wait.
    socket.set_write_timeout(None)?;
    let mut to = socket;
    loop {
        match next_frame(id, shared) {
            Next::Send(frame) => to.write_all(&frame)?,
            Next::Last(frame) => return to.write_all(&frame),
            Next::Idle => {}
            Next::Stop => return Ok(()),
        }
        if !still_listening(socket)? {
            return Ok(());
        }
    }
}

enum Next {
    Send(Arc<Vec<u8>>),
    Last(Vec<u8>),
    Idle,
    Stop,
}

fn next_frame(id: u64, shared: &Shared) -> Next {
    let mut state = shared.state();
    let until = Instant::now() + IDLE_CHECK;
    loop {
        if shared.stopping.load(Ordering::SeqCst) {
            return Next::Stop;
        }
        let ended = state.ended.clone();
        let Some(queue) = state.queues.iter_mut().find(|queue| queue.id == id) else {
            return Next::Stop;
        };
        if queue.gap_blocks > 0 {
            let gap = Event::Gap {
                blocks: std::mem::take(&mut queue.gap_blocks),
                samples: std::mem::take(&mut queue.gap_samples),
            };
            return Next::Send(Arc::new(encode(&gap).expect("a gap always fits")));
        }
        if let Some((_, frame)) = queue.frames.pop_front() {
            return Next::Send(frame);
        }
        if let Some(reason) = ended {
            return Next::Last(encode(&Event::Ended(reason)).expect("a reason always fits"));
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Next::Idle;
        }
        state = shared
            .changed
            .wait_timeout(state, left)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
}

/// False once the client has closed, or has sent anything after its request:
/// a stream carries nothing in that direction.
fn still_listening(socket: &TcpStream) -> io::Result<bool> {
    socket.set_nonblocking(true)?;
    let peeked = socket.peek(&mut [0]);
    socket.set_nonblocking(false)?;
    match peeked {
        Ok(_) => Ok(false),
        Err(err) if err.kind() == io::ErrorKind::WouldBlock => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::Interrupted => Ok(true),
        Err(err) => Err(err),
    }
}
