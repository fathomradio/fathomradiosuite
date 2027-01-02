// SPDX-License-Identifier: GPL-2.0-or-later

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

use fathom_ipc::{
    DialStep, RadioExtras, RadioMeters, RigSnapshot, SecondDial, TrackingStep, TuneAnswer,
    TuneRequest, UplinkStep,
};
use fathom_rig::BAND_MEMORY_SETTLE;

use crate::radio::Radio;
use crate::radios::band;
use crate::rules::{Fired, Meter, Rules};
use crate::scope::{ScopeBoard, Watch};
use crate::tracking::Gate;
use crate::Config;

/// How long another band has to show the mode and the dial it remembers.
const LANDS_WITHIN: Duration = Duration::from_secs(2);

/// A dial that was just set on another band. The radio can load what it
/// remembers of that band afterwards, over what was asked for. Nothing waits
/// for that: the next polls look, and set it again once.
struct Landing {
    freq_hz: u64,
    /// The mode that was asked for.
    asked: Option<String>,
    /// The mode before the move.
    was: String,
    until: Instant,
}

impl Landing {
    /// None when the dial stayed on its band.
    fn after(from: &RigSnapshot, now: &RigSnapshot, asked: bool) -> Option<Self> {
        let left = band(from.freq_hz);
        (left.is_some() && left != band(now.freq_hz)).then(|| Self {
            freq_hz: now.freq_hz,
            asked: asked.then(|| now.mode.clone()),
            was: from.mode.clone(),
            until: Instant::now() + LANDS_WITHIN,
        })
    }

    /// Whether the band brought something else.
    fn is_off(&self, now: &RigSnapshot) -> bool {
        match &self.asked {
            Some(mode) => now.mode != *mode,
            None => now.mode != self.was && now.freq_hz != self.freq_hz,
        }
    }
}

/// Why nothing moves the radio while it is keyed.
pub(crate) const TRANSMITS: &str = "the radio transmits, so it stays where it is";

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
    /// Tune for a client that gets an answer of its own.
    Tune {
        /// The client that asked.
        asker: u64,
        /// Where to.
        request: TuneRequest,
    },
    /// Follow a satellite under a tracking lease.
    Track {
        /// The lease.
        lease: u64,
        /// Where the receiver goes, from and to.
        dial: Option<DialStep>,
        /// Where the radio is to transmit.
        uplink: Option<UplinkStep>,
    },
    /// Set the radio's other dial.
    SetSecond {
        /// Hertz.
        freq_hz: u64,
        /// Mode token.
        mode: Option<String>,
    },
    /// Exchange the two dials.
    Swap,
    /// Step to the next of the operator's frequencies.
    Step {
        /// Hertz.
        freq_hz: u64,
        /// Mode token.
        mode: Option<String>,
    },
    /// Set the clarifier, in hertz.
    SetRit(i32),
    /// Choose the antenna of this name.
    SetAntenna(String),
    /// Put the radio's tuner in the line, or take it out.
    SetTuner(bool),
    /// Read the transmit power, or set it.
    Power {
        /// The client that asked, and its ID for this.
        asker: (u64, String),
        /// None only reads.
        percent: Option<u8>,
    },
    /// The lease is over: put back what the radio had for transmitting.
    RestoreUplink,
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
    /// A radio that was missing is open now: its first report, and why it
    /// takes no uplink.
    Opened(RigSnapshot, Option<&'static str>),
    /// A radio that is missing is still not there, and why.
    StillGone(String),
    /// Whether the radio says that it transmits. Asked only while a tracking
    /// lease lasts.
    Transmits(bool),
    /// A tracking step finished. `None` when it was not taken: the lease is
    /// over or the transmitter is keyed. The dial is the one the radio has
    /// now, moved by the step or by the operator.
    Tracked(Option<Result<RigSnapshot, String>>),
    /// The transmit side is as it was before the lease, or could not be put
    /// back.
    Restored(Result<RigSnapshot, String>),
    /// The meter, the clarifier and the antenna were read.
    Extras(RadioExtras),
    /// The meters were read.
    Meters(RadioMeters),
    /// A rule of the operator did something, or wants to stop transmitting.
    Fired(Fired),
    /// The clarifier or the antenna was set.
    ExtraSet(Result<RadioExtras, String>),
    /// The power was read or set.
    Power((u64, String), Result<u8, String>),
    /// A step finished.
    Stepped(Result<RigSnapshot, String>),
    /// The other dial was read or set.
    Second(Option<SecondDial>),
    /// What became of the tuning request of a client. [`Done::Tuned`] tells
    /// the others.
    Answered(u64, TuneAnswer),
    /// A tuning request finished.
    Tuned(Result<RigSnapshot, String>),
}

/// How often putting the uplink back is tried again, and for how long when
/// the radio does not answer. While it transmits there is no limit.
const RESTORE_EVERY: Duration = Duration::from_millis(250);
const RESTORE_WITHIN: Duration = Duration::from_secs(30);

/// How long after a look for a missing radio the next one follows.
const LOOK_AGAIN: Duration = Duration::from_secs(5);

/// How often the meters are read, and how often while the station transmits
/// and a rule watches one of them.
const METERS: Duration = Duration::from_millis(1000);
const METERS_KEYED: Duration = Duration::from_millis(250);

impl Job {
    /// Whether it can move the dial or change the mode.
    fn moves(&self) -> bool {
        matches!(
            self,
            Self::SetDial { .. }
                | Self::Qsy { .. }
                | Self::Tune { .. }
                | Self::Track { .. }
                | Self::Swap
                | Self::Step { .. }
        )
    }
}

/// Handle to the worker thread. Dropping it stops the thread.
pub struct Worker {
    jobs: Sender<Job>,
    done: Receiver<Done>,
    stop: Arc<AtomicBool>,
    /// Waited for when the radio has to be given back: its band scope left as
    /// it was, or its network connection closed.
    waited: Option<thread::JoinHandle<()>>,
}

impl Worker {
    /// Start polling `radio` every `every`.
    pub fn start(
        radio: Arc<Mutex<Radio>>,
        every: Duration,
        gate: Arc<Gate>,
        rules: Arc<Rules>,
        scope: Option<Arc<ScopeBoard>>,
        networked: bool,
    ) -> std::io::Result<Self> {
        let (jobs, job_rx) = mpsc::channel();
        let (done_tx, done) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        // A missing radio may just be opened when the station stops.
        let missing = radio
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .wanted();
        let waits = scope.is_some() || networked || missing.is_some();
        let run = move || {
            run(
                &radio,
                &job_rx,
                &done_tx,
                &stopped,
                every,
                &gate,
                &rules,
                scope.as_deref(),
                missing,
            );
        };
        let thread = thread::Builder::new()
            .name("fathom-stationd-cat".into())
            .spawn(run)?;
        Ok(Self {
            jobs,
            done,
            stop,
            waited: waits.then_some(thread),
        })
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
        if let Some(thread) = self.waited.take() {
            let _ = thread.join();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run(
    radio: &Mutex<Radio>,
    jobs: &Receiver<Job>,
    done: &Sender<Done>,
    stop: &AtomicBool,
    every: Duration,
    gate: &Gate,
    rules: &Rules,
    scope: Option<&ScopeBoard>,
    missing: Option<Config>,
) {
    let mut watch = Watch::default();
    poll(
        radio, jobs, done, stop, every, gate, rules, scope, missing, &mut watch,
    );
    let mut radio = radio.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(source) = radio.scope() {
        watch.stop(source);
    }
}

#[allow(clippy::too_many_arguments)]
fn poll(
    radio: &Mutex<Radio>,
    jobs: &Receiver<Job>,
    done: &Sender<Done>,
    stop: &AtomicBool,
    every: Duration,
    gate: &Gate,
    rules: &Rules,
    scope: Option<&ScopeBoard>,
    mut missing: Option<Config>,
    watch: &mut Watch,
) {
    let mut next_poll = Instant::now();
    let mut landing: Option<Landing> = None;
    let mut next_look = Instant::now() + LOOK_AGAIN;
    // Since when the radio has refused to have its uplink put back.
    let mut restoring: Option<Option<Instant>> = None;
    let mut next_restore = Instant::now();
    let mut next_meters = Instant::now();
    // A radio that does not say whether it transmits is asked once a lease.
    let mut silent_lease = 0;
    let mut answers = false;
    while !stop.load(Ordering::SeqCst) {
        let wait = next_poll
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(50));
        let job = jobs.recv_timeout(wait);
        if job.as_ref().is_ok_and(Job::moves) {
            rules.moving();
            landing = None;
        }
        match job {
            Ok(Job::RestoreUplink) => {
                restoring = Some(None);
                next_restore = Instant::now();
            }
            Ok(Job::Track {
                lease,
                dial,
                uplink,
            }) => {
                let mut radio = radio.lock().unwrap_or_else(PoisonError::into_inner);
                let outcome = track(&mut radio, lease, dial.as_ref(), uplink.as_ref(), gate);
                if done.send(Done::Tracked(outcome)).is_err() {
                    return;
                }
            }
            Ok(Job::Step { freq_hz, mode }) => {
                let mut radio = radio.lock().unwrap_or_else(PoisonError::into_inner);
                let outcome = if gate.is_busy() {
                    Err("the radio is wanted for something else".into())
                } else {
                    radio.set_dial(freq_hz, mode.as_deref(), None)
                };
                if done.send(Done::Stepped(outcome)).is_err() {
                    return;
                }
            }
            Ok(Job::SetRit(hz)) => {
                let mut radio = radio.lock().unwrap_or_else(PoisonError::into_inner);
                let outcome = if gate.is_keyed() {
                    Err("the radio transmits".into())
                } else {
                    radio.set_rit(hz)
                };
                if done.send(Done::ExtraSet(outcome)).is_err() {
                    return;
                }
            }
            Ok(job @ (Job::SetAntenna(_) | Job::SetTuner(_))) => {
                // Keying waits for the lock this thread holds.
                let mut radio = radio.lock().unwrap_or_else(PoisonError::into_inner);
                let outcome = match job {
                    _ if gate.is_busy() => Err("the transmitter is in use".into()),
                    Job::SetAntenna(name) => radio.set_antenna(&name),
                    Job::SetTuner(on) => radio.set_tuner(on),
                    _ => unreachable!("one of the two"),
                };
                if done.send(Done::ExtraSet(outcome)).is_err() {
                    return;
                }
            }
            Ok(Job::Power { asker, percent }) => {
                // Keying waits for the lock this thread holds.
                let mut radio = radio.lock().unwrap_or_else(PoisonError::into_inner);
                let outcome = if gate.is_busy() || gate.is_keyed() {
                    Err("the transmitter is in use".into())
                } else {
                    radio.power(percent)
                };
                if done.send(Done::Power(asker, outcome)).is_err() {
                    return;
                }
            }
            Ok(Job::Tune { asker, request }) => {
                let outcome = {
                    // Keying waits for the lock this thread holds.
                    let mut radio = radio.lock().unwrap_or_else(PoisonError::into_inner);
                    if gate.is_keyed() {
                        Err(TRANSMITS.into())
                    } else {
                        radio.tune(
                            request.freq_hz,
                            request.mode.as_deref(),
                            &|mode| request.dial_for(mode),
                            BAND_MEMORY_SETTLE,
                        )
                    }
                };
                let mut answer = TuneAnswer {
                    request_id: request.request_id,
                    ..TuneAnswer::default()
                };
                match &outcome {
                    Ok(now) => {
                        answer.freq_hz = now.freq_hz;
                        answer.mode.clone_from(&now.mode);
                    }
                    Err(why) => answer.problem.clone_from(why),
                }
                if done.send(Done::Tuned(outcome)).is_err()
                    || done.send(Done::Answered(asker, answer)).is_err()
                {
                    return;
                }
            }
            Ok(job) => {
                let (outcome, second) = {
                    let mut radio = radio.lock().unwrap_or_else(PoisonError::into_inner);
                    let outcome = match job {
                        // Keying waits for the lock this thread holds.
                        Job::SetDial { .. } | Job::Qsy { .. } | Job::SetSplit { .. }
                            if gate.is_keyed() =>
                        {
                            Err(TRANSMITS.into())
                        }
                        Job::SetSecond { freq_hz, mode } => {
                            radio.set_second(freq_hz, mode.as_deref())
                        }
                        Job::Swap => radio.swap_dials(),
                        Job::SetDial {
                            freq_hz,
                            mode,
                            passband_hz,
                        } => {
                            let from = radio.snapshot();
                            let set = radio.set_dial(freq_hz, mode.as_deref(), passband_hz);
                            if let Ok(now) = &set {
                                landing = Landing::after(&from, now, mode.is_some());
                            }
                            set
                        }
                        Job::Qsy { freq_hz, mode } => {
                            radio.qsy(freq_hz, mode.as_deref(), BAND_MEMORY_SETTLE)
                        }
                        Job::SetSplit {
                            enabled,
                            tx_freq_hz,
                        } => radio.set_split(enabled, tx_freq_hz),
                        Job::Track { .. }
                        | Job::RestoreUplink
                        | Job::Step { .. }
                        | Job::Tune { .. }
                        | Job::SetRit(_)
                        | Job::Power { .. }
                        | Job::SetTuner(_)
                        | Job::SetAntenna(_) => unreachable!("handled above"),
                    };
                    (outcome, radio.second())
                };
                if done.send(Done::Second(second)).is_err()
                    || done.send(Done::Tuned(outcome)).is_err()
                {
                    return;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if let Some(config) = missing.as_ref().filter(|_| Instant::now() >= next_look) {
            let found = Radio::look_for(config);
            let mut radio = radio.lock().unwrap_or_else(PoisonError::into_inner);
            let told = match found.and_then(|found| radio.adopt(found)) {
                Ok(()) => {
                    missing = None;
                    next_poll = Instant::now();
                    Done::Opened(radio.snapshot(), radio.no_uplink())
                }
                Err(why) => {
                    radio.still_gone(why.clone());
                    Done::StillGone(why)
                }
            };
            if done.send(told).is_err() {
                return;
            }
            next_look = Instant::now() + LOOK_AGAIN;
        }
        if let Some(since) = restoring.filter(|_| Instant::now() >= next_restore) {
            next_restore = Instant::now() + RESTORE_EVERY;
            let mut radio = radio.lock().unwrap_or_else(PoisonError::into_inner);
            let outcome = if radio.uplink_is_set() && gate.is_keyed() {
                Ok(false)
            } else {
                radio.restore_uplink()
            };
            let ended = match outcome {
                Ok(true) => Some(Ok(radio.snapshot())),
                Ok(false) => {
                    restoring = Some(None);
                    None
                }
                Err(text) => {
                    let since = since.unwrap_or_else(Instant::now);
                    restoring = Some(Some(since));
                    (since.elapsed() >= RESTORE_WITHIN).then(|| {
                        radio.forget_uplink();
                        Err(text)
                    })
                }
            };
            if let Some(ended) = ended {
                restoring = None;
                if done.send(Done::Restored(ended)).is_err() {
                    return;
                }
            }
        }
        if answers {
            for fired in rules.work(radio) {
                if done.send(Done::Fired(fired)).is_err() {
                    return;
                }
            }
        }
        if let Some(board) = scope.filter(|_| answers) {
            let mut radio = radio.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(source) = radio.scope() {
                watch.work(source, gate.looks() > 0, board);
            }
        }
        if answers && Instant::now() >= next_meters {
            let watched = rules.watches();
            let keyed = gate.is_keyed();
            next_meters = Instant::now()
                + if keyed && watched.iter().any(|m| m.needs_key()) {
                    METERS_KEYED
                } else {
                    METERS
                };
            let looked = gate.looks() > 0;
            let ask = |m: &Meter| (keyed || !m.needs_key()) && (looked || watched.contains(m));
            let asked: Vec<Meter> = Meter::ALL.into_iter().filter(ask).collect();
            // Between a grant and the key nothing may hold up the keying.
            if !asked.is_empty() && (keyed || !gate.is_busy()) {
                let mut held = radio.lock().unwrap_or_else(PoisonError::into_inner);
                let read = held.look_meters(&asked);
                let has: Vec<Meter> = asked
                    .iter()
                    .copied()
                    .filter(|m| held.has_meter(*m))
                    .collect();
                drop(held);
                let fired = rules.judge(&asked, &read, |m| has.contains(&m));
                if done.send(Done::Meters(read)).is_err()
                    || fired
                        .into_iter()
                        .any(|f| done.send(Done::Fired(f)).is_err())
                {
                    return;
                }
            }
        }
        if Instant::now() >= next_poll {
            let mut held = radio.lock().unwrap_or_else(PoisonError::into_inner);
            let before = held.snapshot();
            let mut polled = held.poll();
            landing = landing.filter(|l| Instant::now() < l.until);
            // Keying waits for the lock this thread holds.
            if let Some(off) = landing
                .take_if(|l| polled.as_ref().is_some_and(|now| l.is_off(now)))
                .filter(|_| !gate.is_keyed())
            {
                if let Ok(now) = held.set_dial(off.freq_hz, off.asked.as_deref(), None) {
                    polled = Some(now);
                }
            }
            let extras = if polled.is_some() && gate.is_busy() {
                // Nothing may hold up the keying.
                None
            } else if polled.is_some() {
                held.look_extras(gate.looks())
            } else {
                held.forget_extras();
                None
            };
            if extras.is_some_and(|e| done.send(Done::Extras(e)).is_err()) {
                return;
            }
            let lease = gate.lease();
            if polled.is_some() && lease != 0 && lease != silent_lease {
                match held.transmits() {
                    Some(on) if done.send(Done::Transmits(on)).is_err() => return,
                    Some(_) => {}
                    None => silent_lease = lease,
                }
            }
            drop(held);
            match &polled {
                Some(now) if (now.freq_hz, &now.mode) != (before.freq_hz, &before.mode) => {
                    rules.moving();
                }
                Some(_) => {}
                None => rules.forget(),
            }
            answers = polled.is_some();
            let sent = match polled {
                Some(snap) => done.send(Done::Polled(snap)),
                None => done.send(Done::PollFailed),
            };
            if sent.is_err() {
                return;
            }
            next_poll = Instant::now() + every;
            if !gate.is_busy() && restoring.is_none() {
                let mut held = radio.lock().unwrap_or_else(PoisonError::into_inner);
                if held.look_second() && done.send(Done::Second(held.second())).is_err() {
                    return;
                }
            }
        }
    }
}

/// One tracking step. The dial is read first: when it is not where the app
/// thinks, the operator has turned it, and it stays there.
fn track(
    radio: &mut Radio,
    lease: u64,
    dial: Option<&DialStep>,
    uplink: Option<&UplinkStep>,
    gate: &Gate,
) -> Option<Result<RigSnapshot, String>> {
    let Some(now) = radio.poll() else {
        return Some(Err("the radio did not answer".into()));
    };
    let turned =
        dial.is_some_and(|step| now.freq_hz.abs_diff(step.from_hz) > TrackingStep::SAME_DIAL_HZ);
    if turned {
        return Some(Ok(now));
    }
    // Keying waits for the lock this thread holds, so nothing can key between
    // this check and the tuning.
    if !gate.may_tune(lease) {
        return None;
    }
    if let Some(step) = dial {
        let mode = step.mode.as_deref().filter(|mode| *mode != now.mode);
        if let Err(text) = radio.set_dial(step.to_hz, mode, None) {
            return Some(Err(text));
        }
    }
    if let Some(step) = uplink {
        match radio.step_uplink(step) {
            Ok(false) if dial.is_none() => return None,
            Ok(_) => {}
            Err(text) => return Some(Err(text)),
        }
    }
    Some(Ok(radio.snapshot()))
}
