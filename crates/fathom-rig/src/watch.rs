// SPDX-License-Identifier: GPL-2.0-or-later

//! A background poller that keeps the last known dial and mode.
//!
//! [`CatWatch`] owns one radio [`Link`] on its own thread. It reads the dial
//! and the mode about once a second, reconnects with a growing delay when
//! the radio stops answering, and lets callers move the dial through the
//! same thread so CAT commands never interleave. [`CatWatch::changes`]
//! gives a feed that receives each new snapshot when it differs from the
//! last one.
//!
//! The watch always opens the radio passive: it never sends PTT or the
//! rigctl `t` command, whatever [`RigOptions::passive_rx`] says. Its link
//! cannot be armed for transmit, so a transmitter keeps its own single PTT
//! owner.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::qsy::QsyRadio;
use crate::{open, Backend, Link, RigOptions};

/// What the watch is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatState {
    /// No radio is configured.
    Off,
    /// A radio is configured and the watch is opening it or waiting to retry.
    Reconnecting,
    /// The last poll was answered.
    Connected,
}

impl CatState {
    /// The state as one lowercase word: `off`, `reconnecting` or `connected`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Reconnecting => "reconnecting",
            Self::Connected => "connected",
        }
    }
}

/// The last known radio state. Reading it never contacts the radio.
#[derive(Clone, Debug, PartialEq)]
pub struct CatSnapshot {
    /// What the watch is doing.
    pub state: CatState,
    /// The transport, such as `rigctld`, once a radio has been opened.
    pub transport: Option<&'static str>,
    /// Dial frequency in hertz from the last poll.
    pub frequency_hz: Option<u64>,
    /// Mode from the last poll.
    pub mode: Option<String>,
    /// Passband in hertz, on transports that report it.
    pub passband_hz: Option<i64>,
    /// Why the radio is not connected. Safe to show the operator.
    pub error: Option<String>,
}

impl CatSnapshot {
    fn off() -> Self {
        Self {
            state: CatState::Off,
            transport: None,
            frequency_hz: None,
            mode: None,
            passband_hz: None,
            error: None,
        }
    }

    fn waiting() -> Self {
        Self {
            state: CatState::Reconnecting,
            ..Self::off()
        }
    }

    fn lost(&mut self, error: String) {
        if self.state == CatState::Off {
            return;
        }
        self.state = CatState::Reconnecting;
        self.error = Some(error);
        self.frequency_hz = None;
        self.mode = None;
        self.passband_hz = None;
    }
}

/// How often the watch polls and how long it waits to reconnect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WatchTiming {
    /// Time between polls of a connected radio. One second by default.
    pub poll: Duration,
    /// First wait after a failed open or poll. One second by default.
    pub retry_first: Duration,
    /// Longest wait between retries. The wait doubles up to this. Thirty
    /// seconds by default.
    pub retry_max: Duration,
}

impl Default for WatchTiming {
    fn default() -> Self {
        Self {
            poll: Duration::from_secs(1),
            retry_first: Duration::from_secs(1),
            retry_max: Duration::from_secs(30),
        }
    }
}

enum Job {
    Stop,
    SetRadio(Option<RigOptions>),
    Mode(Sender<Option<String>>),
    Frequency(Sender<Option<u64>>),
    Tune {
        hz: u64,
        mode: Option<String>,
        reply: Sender<Result<(), String>>,
    },
}

type Feeds = Arc<Mutex<Vec<Sender<CatSnapshot>>>>;

struct Shared {
    jobs: Sender<Job>,
    snap: Arc<Mutex<CatSnapshot>>,
    feeds: Feeds,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Drop for Shared {
    fn drop(&mut self) {
        let _ = self.jobs.send(Job::Stop);
        if let Some(thread) = self.thread.lock().expect("cat thread").take() {
            let _ = thread.join();
        }
    }
}

/// A radio polled on its own thread. Clones share the same thread; it stops
/// when the last clone is dropped.
#[derive(Clone)]
pub struct CatWatch {
    inner: Arc<Shared>,
}

/// How long a caller waits for the watch thread to answer.
const ANSWER_WAIT: Duration = Duration::from_secs(8);

impl CatWatch {
    /// Start watching `radio`, or nothing when it is `None`.
    #[must_use]
    pub fn start(radio: Option<RigOptions>) -> Self {
        Self::with_timing(radio, WatchTiming::default())
    }

    /// [`Self::start`] with other poll and retry times.
    ///
    /// # Panics
    ///
    /// The operating system would not start a thread.
    #[must_use]
    pub fn with_timing(radio: Option<RigOptions>, timing: WatchTiming) -> Self {
        let radio = radio.and_then(configured);
        let (jobs, rx) = mpsc::channel();
        let snap = Arc::new(Mutex::new(if radio.is_some() {
            CatSnapshot::waiting()
        } else {
            CatSnapshot::off()
        }));
        let feeds: Feeds = Arc::default();
        let thread_snap = Arc::clone(&snap);
        let thread_feeds = Arc::clone(&feeds);
        let thread = thread::Builder::new()
            .name("fathom-cat".into())
            .spawn(move || run(&rx, &thread_snap, &thread_feeds, radio, timing))
            .expect("cat thread");
        Self {
            inner: Arc::new(Shared {
                jobs,
                snap,
                feeds,
                thread: Mutex::new(Some(thread)),
            }),
        }
    }

    /// Watch another radio, or none. The old link is closed on the watch
    /// thread and the new one is opened there.
    pub fn set_radio(&self, radio: Option<RigOptions>) {
        let radio = radio.and_then(configured);
        *self.inner.snap.lock().expect("cat snapshot") = if radio.is_some() {
            CatSnapshot::waiting()
        } else {
            CatSnapshot::off()
        };
        let _ = self.inner.jobs.send(Job::SetRadio(radio));
    }

    /// The last known radio state. Never contacts the radio.
    #[must_use]
    pub fn snapshot(&self) -> CatSnapshot {
        self.inner.snap.lock().expect("cat snapshot").clone()
    }

    /// A feed of snapshots. It receives the current snapshot at once, then
    /// each one that differs from the last. A dropped receiver is forgotten.
    #[must_use]
    pub fn changes(&self) -> Receiver<CatSnapshot> {
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(self.snapshot());
        self.inner.feeds.lock().expect("cat feeds").push(tx);
        rx
    }

    fn connected(&self) -> bool {
        self.snapshot().state == CatState::Connected
    }

    /// The mode read from the radio now. `None` when no radio is connected
    /// or it does not answer.
    #[must_use]
    pub fn mode_now(&self) -> Option<String> {
        if !self.connected() {
            return None;
        }
        let (reply, answer) = mpsc::channel();
        self.inner.jobs.send(Job::Mode(reply)).ok()?;
        answer.recv_timeout(ANSWER_WAIT).ok().flatten()
    }

    /// The dial read from the radio now, in hertz.
    #[must_use]
    pub fn frequency_now(&self) -> Option<u64> {
        if !self.connected() {
            return None;
        }
        let (reply, answer) = mpsc::channel();
        self.inner.jobs.send(Job::Frequency(reply)).ok()?;
        answer.recv_timeout(ANSWER_WAIT).ok().flatten()
    }

    /// Set the dial, and the mode when one is given. A radio that is not
    /// connected returns at once. Never keys.
    ///
    /// # Errors
    ///
    /// No radio is connected, or it refused or did not answer.
    pub fn tune(&self, hz: u64, mode: Option<&str>) -> Result<(), String> {
        let snap = self.snapshot();
        if snap.state != CatState::Connected {
            return Err(snap.error.unwrap_or_else(|| "CAT disconnected".into()));
        }
        let (reply, answer) = mpsc::channel();
        self.inner
            .jobs
            .send(Job::Tune {
                hz,
                mode: mode.map(str::to_string),
                reply,
            })
            .map_err(|_| "CAT stopped".to_string())?;
        answer
            .recv_timeout(ANSWER_WAIT)
            .map_err(|_| "CAT did not answer".to_string())?
    }
}

impl QsyRadio for CatWatch {
    fn mode_now(&self) -> Option<String> {
        CatWatch::mode_now(self)
    }

    #[allow(clippy::cast_precision_loss)]
    fn dial_now(&self) -> Option<f64> {
        self.frequency_now().map(|hz| hz as f64)
    }

    #[allow(clippy::cast_precision_loss)]
    fn last_dial(&self) -> Option<f64> {
        self.snapshot().frequency_hz.map(|hz| hz as f64)
    }

    fn set_dial(&self, hz: f64) -> Result<(), String> {
        if !hz.is_finite() || hz < 1.0 {
            return Err(format!("{hz} Hz is not a dial"));
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        self.tune(hz.round() as u64, None)
    }
}

/// A radio to open, forced passive. [`Backend::None`] means no radio.
fn configured(mut options: RigOptions) -> Option<RigOptions> {
    if matches!(options.backend, Backend::None) {
        return None;
    }
    options.passive_rx = true;
    Some(options)
}

/// The wait before the next retry, doubling from `first` up to `max`.
struct Backoff {
    next: Duration,
    first: Duration,
    max: Duration,
}

impl Backoff {
    fn new(timing: WatchTiming) -> Self {
        Self {
            next: timing.retry_first,
            first: timing.retry_first,
            max: timing.retry_max.max(timing.retry_first),
        }
    }

    fn fail(&mut self) -> Duration {
        let wait = self.next;
        self.next = (self.next * 2).min(self.max);
        wait
    }

    fn clear(&mut self) {
        self.next = self.first;
    }
}

#[allow(clippy::needless_pass_by_value)]
fn run(
    rx: &Receiver<Job>,
    snap: &Mutex<CatSnapshot>,
    feeds: &Mutex<Vec<Sender<CatSnapshot>>>,
    mut radio: Option<RigOptions>,
    timing: WatchTiming,
) {
    let mut link: Option<Link> = None;
    let mut sent = snap.lock().expect("cat snapshot").clone();
    let mut backoff = Backoff::new(timing);
    let mut next_poll = Instant::now();
    let lost = |link: &mut Option<Link>, error: String| {
        *link = None;
        snap.lock().expect("cat snapshot").lost(error);
    };
    loop {
        let now = snap.lock().expect("cat snapshot").clone();
        if now != sent {
            feeds
                .lock()
                .expect("cat feeds")
                .retain(|feed| feed.send(now.clone()).is_ok());
            sent = now;
        }
        let wait = next_poll
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(200));
        match rx.recv_timeout(wait) {
            Ok(Job::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(Job::SetRadio(options)) => {
                link = None;
                radio = options;
                backoff.clear();
                next_poll = Instant::now();
                continue;
            }
            Ok(Job::Mode(reply)) => {
                let mode = link.as_mut().and_then(|link| link.mode().ok());
                if let Some(mode) = &mode {
                    snap.lock().expect("cat snapshot").mode = Some(mode.clone());
                }
                let _ = reply.send(mode);
                continue;
            }
            Ok(Job::Frequency(reply)) => {
                let hz = link.as_mut().and_then(|link| link.frequency_hz().ok());
                if let Some(hz) = hz {
                    snap.lock().expect("cat snapshot").frequency_hz = Some(hz);
                }
                let _ = reply.send(hz);
                continue;
            }
            Ok(Job::Tune { hz, mode, reply }) => {
                let result = match link.as_mut() {
                    Some(open) => open.tune(hz, mode.as_deref()),
                    None => Err("CAT disconnected".into()),
                };
                match &result {
                    Ok(()) => {
                        let mut snap = snap.lock().expect("cat snapshot");
                        snap.frequency_hz = Some(hz);
                        if mode.is_some() {
                            snap.mode = mode;
                        }
                    }
                    Err(err)
                        if link
                            .as_mut()
                            .is_some_and(|open| open.frequency_hz().is_err()) =>
                    {
                        lost(&mut link, err.clone());
                        next_poll = Instant::now() + backoff.fail();
                    }
                    // The radio answered but refused this request: keep the link.
                    Err(_) => {}
                }
                let _ = reply.send(result);
                continue;
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        if Instant::now() < next_poll {
            continue;
        }
        let Some(options) = radio.as_ref() else {
            next_poll = Instant::now() + timing.poll;
            continue;
        };
        if link.is_none() {
            match open(options) {
                Ok(opened) if opened.is_open() => {
                    let mut snap = snap.lock().expect("cat snapshot");
                    snap.transport = Some(opened.transport());
                    link = Some(opened);
                }
                Ok(Link::Standalone { reason }) => {
                    lost(&mut link, reason);
                    next_poll = Instant::now() + backoff.fail();
                    continue;
                }
                Ok(_) => unreachable!("an open link is handled above"),
                Err(err) => {
                    // A configuration error, such as a public address. Retrying
                    // will not help until the radio is set again.
                    lost(&mut link, err.to_string());
                    next_poll = Instant::now() + timing.retry_max;
                    continue;
                }
            }
        }
        let Some(open_link) = link.as_mut() else {
            continue;
        };
        match open_link.read() {
            Ok(reading) => {
                let mut snap = snap.lock().expect("cat snapshot");
                snap.state = CatState::Connected;
                snap.frequency_hz = Some(reading.frequency_hz);
                if reading.mode.is_some() {
                    snap.mode = reading.mode;
                }
                if reading.passband_hz.is_some() {
                    snap.passband_hz = reading.passband_hz;
                }
                snap.error = None;
                backoff.clear();
                next_poll = Instant::now() + timing.poll;
            }
            Err(err) => {
                lost(&mut link, err);
                next_poll = Instant::now() + backoff.fail();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::qsy::qsy_radio;
    use crate::rigctld::fake::FakeRigctld;
    use std::net::SocketAddr;

    fn fast() -> WatchTiming {
        WatchTiming {
            poll: Duration::from_millis(20),
            retry_first: Duration::from_millis(20),
            retry_max: Duration::from_millis(80),
        }
    }

    fn rigctld(addr: SocketAddr) -> Option<RigOptions> {
        Some(RigOptions {
            // The watch must open passive even when asked otherwise.
            passive_rx: false,
            backend: Backend::Rigctld { addr },
        })
    }

    fn wait_for(watch: &CatWatch, state: CatState) -> CatSnapshot {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let snap = watch.snapshot();
            if snap.state == state {
                return snap;
            }
            assert!(Instant::now() < deadline, "still {snap:?}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn free_port() -> SocketAddr {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap()
    }

    #[test]
    fn no_radio_is_off_and_refuses_to_tune() {
        let watch = CatWatch::with_timing(None, fast());
        assert_eq!(watch.snapshot().state, CatState::Off);
        assert!(watch.tune(7_074_000, None).is_err());
        assert_eq!(watch.mode_now(), None);

        let none = RigOptions::default();
        watch.set_radio(Some(none));
        assert_eq!(watch.snapshot().state, CatState::Off);
    }

    #[test]
    fn polls_tunes_and_never_keys() {
        let fake = FakeRigctld::start();
        fake.state().mode = "CW".into();
        let watch = CatWatch::with_timing(rigctld(fake.addr()), fast());
        let snap = wait_for(&watch, CatState::Connected);
        assert_eq!(snap.frequency_hz, Some(14_100_000));
        assert_eq!(snap.mode.as_deref(), Some("CW"));
        assert_eq!(snap.transport, Some("rigctld"));

        watch.tune(7_030_000, Some("CWR")).unwrap();
        assert_eq!(watch.frequency_now(), Some(7_030_000));
        assert_eq!(watch.mode_now().as_deref(), Some("CWR"));
        assert_eq!(fake.state().frequency, 7_030_000);

        let done = qsy_radio(&watch, |_| Ok(7_031_500.0), Duration::from_millis(1)).unwrap();
        assert!((done.dial_hz - 7_031_500.0).abs() < 0.5);
        assert_eq!(fake.state().frequency, 7_031_500);

        drop(watch);
        let commands = fake.state().commands.clone();
        assert!(
            commands
                .iter()
                .all(|line| !line.starts_with('T') && line != "t"),
            "{commands:?}"
        );
    }

    #[test]
    fn a_radio_that_goes_away_is_reported_and_retried() {
        let fake = FakeRigctld::start();
        let watch = CatWatch::with_timing(rigctld(fake.addr()), fast());
        wait_for(&watch, CatState::Connected);

        // The client redials a dropped socket by itself, so stop the
        // listener as well: the radio is gone.
        fake.disconnect_all();
        drop(fake);
        let lost = wait_for(&watch, CatState::Reconnecting);
        assert!(lost.error.is_some());
        assert_eq!(lost.frequency_hz, None);
        assert!(watch.tune(7_074_000, None).is_err());

        let fake = FakeRigctld::start();
        watch.set_radio(rigctld(fake.addr()));
        let back = wait_for(&watch, CatState::Connected);
        assert_eq!(back.frequency_hz, Some(14_100_000));
        assert_eq!(back.error, None);
    }

    #[test]
    fn a_missing_radio_keeps_retrying_until_another_is_set() {
        let watch = CatWatch::with_timing(rigctld(free_port()), fast());
        let deadline = Instant::now() + Duration::from_secs(5);
        while watch.snapshot().error.is_none() {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(watch.snapshot().state, CatState::Reconnecting);

        let fake = FakeRigctld::start();
        watch.set_radio(rigctld(fake.addr()));
        wait_for(&watch, CatState::Connected);

        watch.set_radio(None);
        assert_eq!(watch.snapshot().state, CatState::Off);
    }

    #[test]
    fn a_public_address_is_never_contacted() {
        let public = "192.0.2.1:4532".parse().unwrap();
        let watch = CatWatch::with_timing(rigctld(public), fast());
        let deadline = Instant::now() + Duration::from_secs(5);
        let error = loop {
            if let Some(error) = watch.snapshot().error {
                break error;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        };
        assert!(error.contains("loopback"), "{error}");
        assert_eq!(watch.snapshot().state, CatState::Reconnecting);
    }

    #[test]
    fn the_feed_sends_each_change_once() {
        let fake = FakeRigctld::start();
        let watch = CatWatch::with_timing(rigctld(fake.addr()), fast());
        let feed = watch.changes();
        let next = || feed.recv_timeout(Duration::from_secs(5)).unwrap();
        let mut snap = next();
        while snap.state != CatState::Connected {
            snap = next();
        }
        assert_eq!(snap.frequency_hz, Some(14_100_000));

        fake.state().frequency = 7_074_000;
        let moved = next();
        assert_eq!(moved.frequency_hz, Some(7_074_000));

        // Polls that find nothing new send nothing.
        thread::sleep(Duration::from_millis(100));
        assert!(feed.try_recv().is_err());

        drop(feed);
        fake.state().frequency = 7_030_000;
        let deadline = Instant::now() + Duration::from_secs(5);
        while watch.snapshot().frequency_hz != Some(7_030_000) {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_refused_mode_keeps_the_link() {
        let fake = FakeRigctld::start();
        let watch = CatWatch::with_timing(rigctld(fake.addr()), fast());
        wait_for(&watch, CatState::Connected);
        assert!(watch.tune(7_074_000, Some("not a mode")).is_err());
        assert_eq!(watch.snapshot().state, CatState::Connected);
    }

    #[test]
    fn backoff_doubles_to_the_limit_and_resets() {
        let mut backoff = Backoff::new(WatchTiming {
            poll: Duration::from_secs(1),
            retry_first: Duration::from_secs(1),
            retry_max: Duration::from_secs(5),
        });
        let waits: Vec<u64> = (0..5).map(|_| backoff.fail().as_secs()).collect();
        assert_eq!(waits, [1, 2, 4, 5, 5]);
        backoff.clear();
        assert_eq!(backoff.fail().as_secs(), 1);
    }
}
