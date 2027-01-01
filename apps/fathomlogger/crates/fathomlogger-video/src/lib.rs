// SPDX-License-Identifier: GPL-2.0-or-later

//! The map and the spot list as a video stream, for programs that play one.
//!
//! The window hands over a picture now and then. While somebody watches, it is
//! encoded as H.264 and sent in two forms: one endless MPEG transport stream,
//! and HTTP Live Streaming, a list of short pieces. While nobody does, nothing
//! is encoded.
//!
//! It listens on loopback, or on one private address when the operator wants a
//! TV to play it. There it is not encrypted, because a TV takes no certificate
//! that this computer makes, and it answers private addresses only. The address
//! has a secret part that cannot be guessed. It answers requests for the picture
//! and for nothing else, and takes nothing in.

pub mod dlna;
mod http;
mod ts;

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::net::{IpAddr, SocketAddr, TcpListener};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use openh264::encoder::{
    BitRate, Complexity, Encoder, EncoderConfig, FrameRate, IntraFramePeriod, UsageType, VuiConfig,
};
use openh264::formats::{RgbSliceU8, YUVBuffer};
use openh264::OpenH264API;
use serde::{Deserialize, Serialize};

/// The port, unless the operator chooses another.
pub const DEFAULT_PORT: u16 = 7350;
/// Width and height the operator can choose, all 16 to 9.
pub const SIZES: [(usize, usize); 5] = [
    (854, 480),
    (1280, 720),
    (1920, 1080),
    (2560, 1440),
    (3840, 2160),
];
/// Pictures in a second, at most.
pub const MOST_RATE: u32 = 30;
/// Seconds in a piece of the list. Each starts with a whole picture.
const PIECE_S: u32 = 2;
/// Pieces in the list, and pieces kept for a player that is late.
const LISTED: usize = 4;
const KEPT: usize = 8;
/// A player that asks for pieces comes back within this time.
const AWAY: Duration = Duration::from_secs(12);
/// Pictures that may wait for a slow player. It is let go when there are more.
const WAITING: usize = 90;

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// This computer, or one on a private network.
fn near(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback(),
    }
}

/// What the operator chose.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setup {
    /// Lines of the picture, one of [`SIZES`].
    pub lines: usize,
    /// Pictures in a second, 1 to [`MOST_RATE`].
    pub rate: u32,
}

impl Setup {
    /// Width and height.
    ///
    /// # Errors
    ///
    /// The size or the rate is none that is offered.
    pub fn size(self) -> Result<(usize, usize), String> {
        if !(1..=MOST_RATE).contains(&self.rate) {
            return Err(format!("choose 1 to {MOST_RATE} pictures in a second"));
        }
        SIZES
            .into_iter()
            .find(|s| s.1 == self.lines)
            .ok_or_else(|| "this size of video is not offered".into())
    }
}

/// How it stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct View {
    /// The endless stream.
    pub stream: String,
    /// The list of pieces.
    pub list: String,
    /// Players that watch now.
    pub watching: usize,
    pub problem: Option<String>,
}

#[derive(Default)]
struct Pieces {
    /// Number, and what it holds.
    all: VecDeque<(u64, Arc<Vec<u8>>)>,
    next: u64,
}

struct Inner {
    size: (usize, usize),
    rate: u32,
    key: String,
    addr: SocketAddr,
    picture: Mutex<Option<Arc<YUVBuffer>>>,
    players: Mutex<Vec<SyncSender<Arc<Vec<u8>>>>>,
    pieces: Mutex<Pieces>,
    came: Condvar,
    /// When a piece or the list was asked for last.
    asked: Mutex<Option<Instant>>,
    streaming: AtomicUsize,
    stop: AtomicBool,
    problem: Mutex<Option<String>>,
}

const KEY: usize = 24;

/// A new secret part for the address.
///
/// # Errors
///
/// The system has no random numbers.
pub fn new_key() -> Result<String, String> {
    let mut secret = [0; KEY / 2];
    getrandom::fill(&mut secret).map_err(|e| e.to_string())?;
    Ok(secret.iter().fold(String::new(), |mut key, b| {
        let _ = write!(key, "{b:02x}");
        key
    }))
}

#[must_use]
pub fn is_key(text: &str) -> bool {
    text.len() == KEY && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The stream, for as long as this lives.
pub struct Video {
    inner: Arc<Inner>,
    threads: Vec<JoinHandle<()>>,
}

impl Video {
    /// Listen at `listen`, on loopback or a private address, with the secret part `key` in the address.
    ///
    /// # Errors
    ///
    /// The text says why it cannot.
    pub fn start(listen: SocketAddr, key: &str, setup: Setup) -> Result<Self, String> {
        if !near(listen.ip()) {
            return Err("the video is for this computer or a private address only".into());
        }
        let size = setup.size()?;
        if !is_key(key) {
            return Err("the secret part of the address is damaged".into());
        }
        let listener = TcpListener::bind(listen).map_err(|e| match e.kind() {
            std::io::ErrorKind::AddrInUse => format!("another program uses {listen}"),
            std::io::ErrorKind::AddrNotAvailable => {
                format!("this computer no longer has the address {}", listen.ip())
            }
            _ => format!("{listen}: {e}"),
        })?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let inner = Arc::new(Inner {
            size,
            rate: setup.rate,
            key: key.into(),
            addr: listener.local_addr().map_err(|e| e.to_string())?,
            picture: Mutex::default(),
            players: Mutex::default(),
            pieces: Mutex::default(),
            came: Condvar::new(),
            asked: Mutex::default(),
            streaming: AtomicUsize::new(0),
            stop: AtomicBool::new(false),
            problem: Mutex::default(),
        });
        let spawn = |name: &str, run: Box<dyn FnOnce() + Send>| {
            thread::Builder::new()
                .name(name.into())
                .spawn(run)
                .map_err(|e| e.to_string())
        };
        let (answers, encodes) = (Arc::clone(&inner), Arc::clone(&inner));
        // Before the threads, so that one that cannot start ends the other.
        let mut video = Self {
            inner,
            threads: Vec::new(),
        };
        video.threads.push(spawn(
            "video-http",
            Box::new(move || http::serve(&answers, &listener)),
        )?);
        video
            .threads
            .push(spawn("video-encode", Box::new(move || encode(&encodes)))?);
        Ok(video)
    }

    /// Width and height of the pictures it takes.
    #[must_use]
    pub fn size(&self) -> (usize, usize) {
        self.inner.size
    }

    /// Show this from now on: red, green, blue, red …, row by row.
    ///
    /// # Errors
    ///
    /// It has another size.
    pub fn show(&self, rgb: &[u8]) -> Result<(), String> {
        let (width, height) = self.inner.size;
        if rgb.len() != width * height * 3 {
            return Err("this picture has another size".into());
        }
        let picture = YUVBuffer::from_rgb8_source(RgbSliceU8::new(rgb, (width, height)));
        *lock(&self.inner.picture) = Some(Arc::new(picture));
        Ok(())
    }

    #[must_use]
    pub fn view(&self) -> View {
        let at = format!("http://{}/{}", self.inner.addr, self.inner.key);
        View {
            stream: format!("{at}/map.ts"),
            list: format!("{at}/map.m3u8"),
            watching: self.inner.streaming.load(Ordering::SeqCst)
                + usize::from(self.inner.fetching()),
            problem: lock(&self.inner.problem).clone(),
        }
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        self.inner.stop.store(true, Ordering::SeqCst);
        lock(&self.inner.players).clear();
        self.inner.came.notify_all();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

impl Inner {
    fn over(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Somebody asks for pieces. They cannot be counted, so they are one.
    fn fetching(&self) -> bool {
        lock(&self.asked).is_some_and(|at| at.elapsed() < AWAY)
    }

    /// A player of the endless stream. It starts at the next whole picture.
    fn join(&self) -> Receiver<Arc<Vec<u8>>> {
        let (to, from) = std::sync::mpsc::sync_channel(WAITING);
        lock(&self.players).push(to);
        from
    }

    fn piece(&self, number: u64) -> Option<Arc<Vec<u8>>> {
        let pieces = lock(&self.pieces);
        let found = pieces.all.iter().find(|p| p.0 == number);
        found.map(|p| Arc::clone(&p.1))
    }

    /// The list, once there is something in it.
    fn list(&self) -> Option<String> {
        *lock(&self.asked) = Some(Instant::now());
        let (pieces, _) = self
            .came
            .wait_timeout_while(lock(&self.pieces), Duration::from_secs(8), |p| {
                p.all.is_empty() && !self.over()
            })
            .unwrap_or_else(PoisonError::into_inner);
        let from = pieces.all.len().saturating_sub(LISTED);
        let first = pieces.all.get(from)?.0;
        let mut list = format!(
            "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:{PIECE_S}\n#EXT-X-MEDIA-SEQUENCE:{first}\n"
        );
        for (number, _) in pieces.all.iter().skip(from) {
            let _ = write!(list, "#EXTINF:{PIECE_S}.0,\n{number}.ts\n");
        }
        Some(list)
    }

    fn give(&self, part: &Arc<Vec<u8>>, whole: bool, begun: &mut Vec<SyncSender<Arc<Vec<u8>>>>) {
        if whole {
            begun.append(&mut lock(&self.players));
        }
        begun.retain(|to| match to.try_send(Arc::clone(part)) {
            Ok(()) => true,
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => false,
        });
    }
}

/// Bits in a second that are enough for a map: it hardly moves.
fn bits(size: (usize, usize)) -> u32 {
    u32::try_from(size.0 * size.1 * 2)
        .unwrap_or(u32::MAX)
        .max(1_500_000)
}

fn encoder(size: (usize, usize), rate: u32) -> Result<Encoder, openh264::Error> {
    #[allow(clippy::cast_precision_loss)]
    let hz = rate as f32;
    let config = EncoderConfig::new()
        .usage_type(UsageType::ScreenContentRealTime)
        .max_frame_rate(FrameRate::from_hz(hz))
        .bitrate(BitRate::from_bps(bits(size)))
        .intra_frame_period(IntraFramePeriod::from_num_frames(rate * PIECE_S))
        .complexity(Complexity::Low)
        .scene_change_detect(false)
        .skip_frames(false)
        .vui(VuiConfig::bt601());
    Encoder::with_api_config(OpenH264API::from_source(), config)
}

/// Encodes while somebody watches.
fn encode(inner: &Inner) {
    let mut begun = Vec::new();
    while !inner.over() {
        let wanted = inner.fetching() || !lock(&inner.players).is_empty();
        let picture = lock(&inner.picture).clone();
        if !wanted || picture.is_none() {
            thread::sleep(Duration::from_millis(50));
            continue;
        }
        let said = run(inner, &mut begun).err();
        begun.clear();
        let failed = said.is_some();
        *lock(&inner.problem) = said.map(|e| format!("The video cannot be made: {e}"));
        if failed {
            lock(&inner.players).clear();
            thread::sleep(Duration::from_secs(1));
        }
    }
}

/// From the first player to the last.
fn run(inner: &Inner, begun: &mut Vec<SyncSender<Arc<Vec<u8>>>>) -> Result<(), openh264::Error> {
    let mut encoder = encoder(inner.size, inner.rate)?;
    let mut mux = ts::Mux::default();
    let every = Duration::from_secs(1) / inner.rate;
    let (start, mut count, mut piece) = (Instant::now(), 0_u32, Vec::new());
    let result = loop {
        let whole = count % (inner.rate * PIECE_S) == 0;
        if whole {
            let idle = begun.is_empty() && lock(&inner.players).is_empty() && !inner.fetching();
            if !piece.is_empty() {
                let mut pieces = lock(&inner.pieces);
                let number = pieces.next;
                pieces.next += 1;
                pieces
                    .all
                    .push_back((number, Arc::new(std::mem::take(&mut piece))));
                if pieces.all.len() > KEPT {
                    pieces.all.pop_front();
                }
                drop(pieces);
                inner.came.notify_all();
            }
            if idle {
                break Ok(());
            }
            encoder.force_intra_frame();
        }
        let Some(picture) = lock(&inner.picture).clone() else {
            break Ok(());
        };
        let coded = match encoder.encode(&*picture) {
            Ok(coded) => coded.to_vec(),
            Err(e) => break Err(e),
        };
        let at = u64::from(count) * 90_000 / u64::from(inner.rate);
        let part = Arc::new(mux.picture(&coded, at, whole));
        piece.extend_from_slice(&part);
        inner.give(&part, whole, begun);
        count += 1;
        // By the clock and not from picture to picture, so that it does not drift.
        let due = start + every * count;
        let now = Instant::now();
        if due > now {
            thread::sleep(due - now);
        }
        if inner.over() {
            break Ok(());
        }
    };
    // The next player starts with a list of its own. The numbers go on.
    lock(&inner.pieces).all.clear();
    result
}

#[cfg(test)]
mod tests;
