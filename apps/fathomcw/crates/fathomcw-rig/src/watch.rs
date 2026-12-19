//! Background CAT poller.
//!
//! Opening a radio, especially a TCP port that never answers, can block for the
//! whole connect timeout. That work stays on this thread. `snapshot` and
//! `set_link` only touch memory, so a UI thread can ask for status while a
//! connect is still in SYN-SENT.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::{Radio, RadioLink};

#[derive(Clone, Debug)]
pub struct CatSnapshot {
    pub state: String,
    pub link: Option<String>,
    pub frequency_hz: Option<f64>,
    pub mode: Option<String>,
    /// The radio's CW pitch in hertz, for links that can read it.
    pub cw_pitch_hz: Option<f64>,
    pub error: Option<String>,
    pub detail: Option<String>,
}

impl CatSnapshot {
    fn off() -> Self {
        Self {
            state: "off".into(),
            link: None,
            frequency_hz: None,
            mode: None,
            cw_pitch_hz: None,
            error: None,
            detail: None,
        }
    }
}

enum Job {
    SetLink(Option<String>),
    Qsy {
        hz: f64,
        reply: Sender<Result<(), String>>,
    },
    Mode {
        reply: Sender<Option<String>>,
    },
    Frequency {
        reply: Sender<Option<f64>>,
    },
    Stop,
}

struct Shared {
    jobs: Sender<Job>,
    snap: Arc<Mutex<CatSnapshot>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

#[derive(Clone)]
pub struct CatWatch {
    inner: Arc<Shared>,
}

impl CatWatch {
    pub fn start(link: Option<String>) -> Self {
        let (tx, rx) = mpsc::channel();
        let snap = Arc::new(Mutex::new(match &link {
            Some(link) => CatSnapshot {
                state: "reconnecting".into(),
                link: Some(link.clone()),
                frequency_hz: None,
                mode: None,
                cw_pitch_hz: None,
                error: None,
                detail: None,
            },
            None => CatSnapshot::off(),
        }));
        let snap_for_thread = Arc::clone(&snap);
        let initial = link.clone();
        let thread = thread::Builder::new()
            .name("fathom-cat".into())
            .spawn(move || run(rx, snap_for_thread, initial))
            .expect("cat thread");
        Self {
            inner: Arc::new(Shared {
                jobs: tx,
                snap,
                thread: Mutex::new(Some(thread)),
            }),
        }
    }

    /// Remember a new link. Does not open the radio.
    pub fn set_link(&self, link: Option<String>) {
        {
            let mut snap = self.inner.snap.lock().expect("cat snapshot");
            if snap.link == link && (link.is_none() || snap.state != "off") {
                return;
            }
            snap.link = link.clone();
            snap.frequency_hz = None;
            snap.mode = None;
            snap.cw_pitch_hz = None;
            snap.detail = None;
            if link.is_none() {
                snap.state = "off".into();
                snap.error = None;
            } else {
                snap.state = "reconnecting".into();
                snap.error = None;
            }
        }
        let _ = self.inner.jobs.send(Job::SetLink(link));
    }

    /// Drop the socket and try again now, without waiting out the backoff.
    pub fn reconnect(&self) {
        let link = self.snapshot().link;
        let _ = self.inner.jobs.send(Job::SetLink(link));
    }

    /// Last known radio state. Never dials the radio.
    pub fn snapshot(&self) -> CatSnapshot {
        self.inner.snap.lock().expect("cat snapshot").clone()
    }

    /// The radio's mode read now, not at the last poll, so a click right
    /// after a mode change uses the new sideband. `None` when no radio is
    /// open or it does not answer; callers fall back to [`Self::snapshot`].
    pub fn mode_now(&self) -> Option<String> {
        if self.snapshot().state != "connected" {
            return None;
        }
        let (reply_tx, reply_rx) = mpsc::channel();
        self.inner.jobs.send(Job::Mode { reply: reply_tx }).ok()?;
        reply_rx.recv_timeout(crate::IO_TIMEOUT * 2).ok().flatten()
    }

    /// The dial read from the radio now, not at the last poll.
    pub fn dial_now(&self) -> Option<f64> {
        if self.snapshot().state != "connected" {
            return None;
        }
        let (reply_tx, reply_rx) = mpsc::channel();
        self.inner
            .jobs
            .send(Job::Frequency { reply: reply_tx })
            .ok()?;
        reply_rx.recv_timeout(crate::IO_TIMEOUT * 2).ok().flatten()
    }

    /// Move the VFO if a radio is already open. A down radio returns immediately.
    pub fn qsy(&self, hz: f64) -> Result<(), String> {
        let state = self.snapshot();
        if state.state != "connected" {
            return Err(state.error.unwrap_or_else(|| "CAT disconnected".into()));
        }
        let (reply_tx, reply_rx) = mpsc::channel();
        self.inner
            .jobs
            .send(Job::Qsy {
                hz,
                reply: reply_tx,
            })
            .map_err(|_| "CAT stopped".to_string())?;
        reply_rx
            .recv_timeout(crate::IO_TIMEOUT * 2)
            .map_err(|_| "CAT disconnected".to_string())?
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        let _ = self.jobs.send(Job::Stop);
        if let Some(thread) = self.thread.lock().expect("cat thread").take() {
            let _ = thread.join();
        }
    }
}

fn run(rx: Receiver<Job>, snap: Arc<Mutex<CatSnapshot>>, mut link_text: Option<String>) {
    let mut parsed = link_text
        .as_deref()
        .and_then(|text| RadioLink::parse(text).ok());
    let mut radio: Option<Radio> = None;
    let mut outage = crate::Outage::default();
    let mut next_try = Instant::now();
    // Polls until the CW pitch is read again. It changes rarely.
    let mut pitch_in = 0_u32;
    loop {
        let wait = next_try.saturating_duration_since(Instant::now());
        // Wake often enough that shutdown is not stuck behind a long backoff.
        let slice = if wait.is_zero() {
            Duration::from_millis(20)
        } else {
            wait.min(Duration::from_millis(200))
        };
        let job = match rx.recv_timeout(slice) {
            Ok(job) => Some(job),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if let Some(job) = job {
            match job {
                Job::Stop => return,
                Job::SetLink(text) => {
                    link_text = text;
                    parsed = link_text
                        .as_deref()
                        .and_then(|text| RadioLink::parse(text).ok());
                    radio = None;
                    outage.clear();
                    pitch_in = 0;
                    next_try = Instant::now();
                }
                Job::Mode { reply } => {
                    let mode = radio.as_mut().and_then(|radio| radio.mode().ok());
                    if let Some(mode) = &mode {
                        snap.lock().expect("cat snapshot").mode = Some(mode.clone());
                    }
                    let _ = reply.send(mode);
                    continue;
                }
                Job::Frequency { reply } => {
                    let hz = radio.as_mut().and_then(|radio| radio.frequency_hz().ok());
                    if let Some(hz) = hz {
                        snap.lock().expect("cat snapshot").frequency_hz = Some(hz);
                    }
                    let _ = reply.send(hz);
                    continue;
                }
                Job::Qsy { hz, reply } => {
                    let result = match radio.as_mut() {
                        Some(radio) => radio.set_frequency_hz(hz).map(|()| {
                            let mut snap = snap.lock().expect("cat snapshot");
                            snap.frequency_hz = Some(hz);
                            snap.state = "connected".into();
                            snap.error = None;
                        }),
                        None => Err("CAT disconnected".into()),
                    };
                    if result.is_err() {
                        radio = None;
                        let mut snap = snap.lock().expect("cat snapshot");
                        if snap.state != "off" {
                            snap.state = "reconnecting".into();
                            snap.error = result.as_ref().err().cloned();
                        }
                        next_try = Instant::now() + outage.delay();
                    }
                    let _ = reply.send(result);
                    continue;
                }
            }
        }
        if Instant::now() < next_try {
            continue;
        }
        let Some(link) = parsed.clone() else {
            let mut snap = snap.lock().expect("cat snapshot");
            *snap = CatSnapshot::off();
            next_try = Instant::now() + Duration::from_millis(200);
            continue;
        };
        if radio.is_none() {
            match Radio::open(link) {
                Ok(opened) => {
                    pitch_in = 0;
                    let detail = opened.info().detail.clone();
                    radio = Some(opened);
                    let mut snap = snap.lock().expect("cat snapshot");
                    snap.detail = Some(detail);
                    snap.error = None;
                }
                Err(err) => {
                    let mut snap = snap.lock().expect("cat snapshot");
                    snap.state = "reconnecting".into();
                    snap.error = Some(err);
                    snap.frequency_hz = None;
                    snap.mode = None;
                    snap.cw_pitch_hz = None;
                    next_try = Instant::now() + outage.fail();
                    continue;
                }
            }
        }
        let Some(opened) = radio.as_mut() else {
            continue;
        };
        match opened.frequency_hz() {
            Ok(hz) => match opened.mode() {
                Ok(mode) => {
                    let pitch = if pitch_in == 0 {
                        pitch_in = PITCH_EVERY;
                        Some(opened.cw_pitch_hz().ok().flatten())
                    } else {
                        pitch_in -= 1;
                        None
                    };
                    let mut snap = snap.lock().expect("cat snapshot");
                    if let Some(pitch) = pitch {
                        snap.cw_pitch_hz = pitch;
                    }
                    snap.state = "connected".into();
                    snap.frequency_hz = Some(hz);
                    snap.mode = Some(mode);
                    snap.error = None;
                    outage.clear();
                    next_try = Instant::now() + Duration::from_secs(1);
                }
                Err(err) => {
                    radio = None;
                    note_retry(&snap, err);
                    next_try = Instant::now() + outage.fail();
                }
            },
            Err(err) => {
                radio = None;
                note_retry(&snap, err);
                next_try = Instant::now() + outage.fail();
            }
        }
    }
}

/// The CW pitch is read on connect and then every this many polls (about 10 s).
const PITCH_EVERY: u32 = 10;

fn note_retry(snap: &Mutex<CatSnapshot>, err: String) {
    let mut snap = snap.lock().expect("cat snapshot");
    if snap.state == "off" {
        return;
    }
    snap.state = "reconnecting".into();
    snap.error = Some(err);
    snap.frequency_hz = None;
    snap.mode = None;
    snap.cw_pitch_hz = None;
}

impl crate::qsy::QsyRadio for CatWatch {
    fn mode_now(&self) -> Option<String> {
        CatWatch::mode_now(self).or_else(|| self.snapshot().mode)
    }

    fn dial_now(&self) -> Option<f64> {
        CatWatch::dial_now(self)
    }

    fn last_dial(&self) -> Option<f64> {
        self.snapshot().frequency_hz
    }

    fn set_dial(&self, hz: f64) -> Result<(), String> {
        self.qsy(hz)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn a_blackholed_port_does_not_stall_status_or_a_decoder_loop() {
        let started = Instant::now();
        let opened = Radio::open(RadioLink::parse("flrig:192.0.2.1:12345").unwrap());
        let err = match opened {
            Ok(_) => panic!("a blackholed port must not open"),
            Err(err) => err,
        };
        assert!(
            started.elapsed() < Duration::from_millis(700),
            "connect blocked for {:?}: {err}",
            started.elapsed()
        );

        let watch = CatWatch::start(Some("rigctld:192.0.2.1:4532".into()));
        let ticks = Arc::new(AtomicU32::new(0));
        let ticks_for_decoder = Arc::clone(&ticks);
        let decoder = thread::spawn(move || {
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(700) {
                ticks_for_decoder.fetch_add(1, Ordering::Relaxed);
                thread::sleep(Duration::from_millis(5));
            }
        });
        let start = Instant::now();
        let mut polls = 0_u32;
        while start.elapsed() < Duration::from_millis(700) {
            let began = Instant::now();
            let snap = watch.snapshot();
            assert!(
                began.elapsed() < Duration::from_millis(30),
                "status blocked for {:?}",
                began.elapsed()
            );
            assert!(snap.state == "reconnecting" || snap.state == "off");
            polls += 1;
            thread::sleep(Duration::from_millis(5));
        }
        decoder.join().unwrap();
        assert!(ticks.load(Ordering::Relaxed) > 50, "decoder stalled");
        assert!(polls > 50, "status poll stalled");
        let down = watch.qsy(14_025_000.0).unwrap_err();
        assert!(
            down.contains("CAT") || down.contains("connect") || down.contains("timed"),
            "{down}"
        );
    }
}
