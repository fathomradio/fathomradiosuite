// SPDX-License-Identifier: MIT

//! The CAT worker: polls the dial and applies tuning on its own thread.
//!
//! A radio that stops answering holds each CAT command for the I/O timeout.
//! Doing that work here keeps the accept loop answering clients while the
//! radio is slow or silent. The worker never keys: PTT stays with the
//! transmit thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use fathom_ipc::{DialStep, RigSnapshot, TrackingStep};
use fathom_rig::BAND_MEMORY_SETTLE;

use crate::radio::Radio;
use crate::tracking::Gate;

/// A tuning request from a client.
#[derive(Debug)]
pub enum Job {
    /// Set the dial, and the mode and passband when given.
    SetDial {
        /// Hertz.
        freq_hz: u64,
        /// Mode token.
        mode: Option<String>,
        /// Passband in hertz.
        passband_hz: Option<i32>,
    },
    /// Move to a station for a bus QSY, following a band memory mode
    /// change ([`Radio::qsy`]).
    Qsy {
        /// Hertz.
        freq_hz: u64,
        /// Mode token.
        mode: Option<String>,
    },
    /// Follow a satellite under a tracking lease.
    Track {
        /// The lease.
        lease: u64,
        /// Where from and where to.
        step: DialStep,
    },
    /// Turn split on or off.
    SetSplit {
        /// On.
        enabled: bool,
        /// Transmit frequency in hertz.
        tx_freq_hz: Option<u64>,
    },
}

/// What the worker finished.
#[derive(Debug)]
pub enum Done {
    /// A poll read the dial.
    Polled(RigSnapshot),
    /// The radio did not answer a poll.
    PollFailed,
    /// A tracking step finished. `None` when it was not taken: the lease is
    /// over or the transmitter is keyed. The dial is the one the radio has
    /// now, moved by the step or by the operator.
    Tracked(Option<Result<RigSnapshot, String>>),
    /// A tuning request finished.
    Tuned(Result<RigSnapshot, String>),
}

/// Handle to the worker thread. Dropping it stops the thread.
pub struct Worker {
    jobs: Sender<Job>,
    done: Receiver<Done>,
    stop: Arc<AtomicBool>,
}

impl Worker {
    /// Start polling `radio` every `every`.
    pub fn start(
        radio: Arc<Mutex<Radio>>,
        every: Duration,
        gate: Arc<Gate>,
    ) -> std::io::Result<Self> {
        let (jobs, job_rx) = mpsc::channel();
        let (done_tx, done) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        thread::Builder::new()
            .name("fathom-stationd-cat".into())
            .spawn(move || run(&radio, &job_rx, &done_tx, &stopped, every, &gate))?;
        Ok(Self { jobs, done, stop })
    }

    /// Queue a tuning request.
    pub fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    /// Everything finished since the last call.
    pub fn drain(&self) -> Vec<Done> {
        self.done.try_iter().collect()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn run(
    radio: &Mutex<Radio>,
    jobs: &Receiver<Job>,
    done: &Sender<Done>,
    stop: &AtomicBool,
    every: Duration,
    gate: &Gate,
) {
    let mut next_poll = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        let wait = next_poll
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(50));
        match jobs.recv_timeout(wait) {
            Ok(Job::Track { lease, step }) => {
                let mut radio = radio.lock().unwrap_or_else(PoisonError::into_inner);
                let outcome = track(&mut radio, lease, &step, gate);
                if done.send(Done::Tracked(outcome)).is_err() {
                    return;
                }
            }
            Ok(job) => {
                let outcome = {
                    let mut radio = radio.lock().unwrap_or_else(PoisonError::into_inner);
                    match job {
                        Job::SetDial {
                            freq_hz,
                            mode,
                            passband_hz,
                        } => radio.set_dial(freq_hz, mode.as_deref(), passband_hz),
                        Job::Qsy { freq_hz, mode } => {
                            radio.qsy(freq_hz, mode.as_deref(), BAND_MEMORY_SETTLE)
                        }
                        Job::SetSplit {
                            enabled,
                            tx_freq_hz,
                        } => radio.set_split(enabled, tx_freq_hz),
                        Job::Track { .. } => unreachable!("handled above"),
                    }
                };
                if done.send(Done::Tuned(outcome)).is_err() {
                    return;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if Instant::now() >= next_poll {
            let polled = radio.lock().unwrap_or_else(PoisonError::into_inner).poll();
            let sent = match polled {
                Some(snap) => done.send(Done::Polled(snap)),
                None => done.send(Done::PollFailed),
            };
            if sent.is_err() {
                return;
            }
            next_poll = Instant::now() + every;
        }
    }
}

/// One tracking step. The dial is read first: when it is not where the app
/// thinks, the operator has turned it, and it stays there.
fn track(
    radio: &mut Radio,
    lease: u64,
    step: &DialStep,
    gate: &Gate,
) -> Option<Result<RigSnapshot, String>> {
    let Some(now) = radio.poll() else {
        return Some(Err("the radio did not answer".into()));
    };
    if now.freq_hz.abs_diff(step.from_hz) > TrackingStep::SAME_DIAL_HZ {
        return Some(Ok(now));
    }
    let mode = step.mode.as_deref().filter(|mode| *mode != now.mode);
    // Keying waits for the lock this thread holds, so nothing can key between
    // this check and the tuning.
    gate.may_tune(lease)
        .then(|| radio.set_dial(step.to_hz, mode, None))
}
