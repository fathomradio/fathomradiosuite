// SPDX-License-Identifier: GPL-2.0-or-later

//! A radio: sound card capture and playback, and push-to-talk.
//!
//! [`RadioIo`] runs the receive chain as a live pipeline (see
//! [`crate::run`]): capture, conversion to the modem's rate, the OFDM
//! receivers for every profile (see [`crate::detect`]), and hand-off. Capture never waits for the rest, so a slow
//! decode never loses audio; overruns are reported as
//! [`RadioEvent::Overrun`]. The frames of each over heard are handed on
//! together once the over has ended.
//!
//! Transmitting runs on a thread of its own, which owns the playback
//! device and the [`PttSwitch`]: it keys, waits for the radio to switch
//! over, plays the over, waits for the sound card to empty, and unkeys.
//! The switch's watchdog ends any key that runs past its limit, and the
//! audio stops with it. While transmitting, and briefly after, the
//! receiver hears silence instead of the radio, so it does not decode
//! the station's own signal.
//!
//! The device rate is converted to and from [`AUDIO_RATE`] here, so any
//! rate the card supports works.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathommodem_audio::{Capture, Playback};
use fathommodem_dsp::Resampler;
use fathommodem_phy::tx::frame_len;
use fathommodem_phy::{RxFrame, AUDIO_RATE};
use fathommodem_rig::ptt::PttSwitch;

use crate::activity::Activity;
use crate::cpu::thread_cpu_time;
use crate::detect::ModeDetector;
use crate::pipeline::{run, OverrunEvent, PipelineReport, RuntimeConfig, ThreadReport, Threading};
use crate::stage::{Source, Stage};

/// Audio after the last frame of an over, with no new frame starting,
/// before the over counts as ended, in milliseconds. Longer than the
/// receiver takes to notice the next frame's preamble.
const OVER_GAP_MS: u64 = 250;
/// How long after the last frame another one of the same over may start,
/// in milliseconds. They follow each other at once. What the receiver
/// checks later than that is something else, mostly noise.
const FOLLOWS_MS: u64 = 100;
/// Without audio for this long the station counts as deaf. Longer than any
/// sound card or receive stream takes between two blocks.
const DEAF_AFTER: Duration = Duration::from_secs(1);
/// Overs waiting to be played.
const TX_QUEUE: usize = 4;
/// Playback is written in pieces this long, so a watchdog trip or a stop
/// cuts the audio short.
const TX_CHUNK: Duration = Duration::from_millis(50);

/// Calls the station's modem thread when there is something for it.
pub type Waker = Box<dyn Fn() + Send + Sync>;

/// Radio settings.
pub struct RadioConfig {
    /// Sound card input from the radio.
    pub capture: Box<dyn Capture>,
    /// Sound card output to the radio.
    pub playback: Box<dyn Playback>,
    /// Push-to-talk.
    pub ptt: PttSwitch,
    /// Time from keying to the start of the audio, for the radio to
    /// switch to transmit.
    pub ptt_lead: Duration,
    /// Time from the end of the audio to unkeying.
    pub ptt_tail: Duration,
    /// Time after unkeying that the receiver still hears silence, while
    /// the radio switches back to receive.
    pub rx_holdoff: Duration,
    /// Capture block length.
    pub block: Duration,
    /// Gain applied to the transmitted audio, 0 to 1.
    pub tx_gain: f32,
    /// Threads of the receive chain.
    pub runtime: RuntimeConfig,
}

impl RadioConfig {
    /// Settings with the usual timings: 100 ms lead, 20 ms tail, 150 ms
    /// receive holdoff, 20 ms capture blocks, full transmit level.
    #[must_use]
    pub fn new(capture: Box<dyn Capture>, playback: Box<dyn Playback>, ptt: PttSwitch) -> Self {
        Self {
            capture,
            playback,
            ptt,
            ptt_lead: Duration::from_millis(100),
            ptt_tail: Duration::from_millis(20),
            rx_holdoff: Duration::from_millis(150),
            block: Duration::from_millis(20),
            tx_gain: 1.0,
            runtime: RuntimeConfig::default(),
        }
    }
}

/// Something worth logging.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RadioEvent {
    /// The capture queue filled, or drained again; no audio was lost.
    Overrun(OverrunEvent),
    /// The sound card lost input samples before they could be read.
    CaptureLost(String),
    /// Capture failed and receiving stopped.
    CaptureFailed(String),
    /// The radio could not be keyed or unkeyed, or playback failed.
    TxFailed(String),
    /// The watchdog ended a transmission that ran too long.
    Watchdog,
}

/// The frames of one over heard on the air.
#[derive(Clone, Debug)]
pub struct HeardOver {
    /// The frames, in order.
    pub frames: Vec<RxFrame>,
}

/// The tones of [`two_tone`], in hertz.
pub const TWO_TONE_HZ: [f64; 2] = [700.0, 1900.0];
/// Largest sample of [`two_tone`], about that of a data over.
const TWO_TONE_PEAK: f64 = 0.7;

/// A two-tone test signal at [`AUDIO_RATE`], for setting the transmit drive
/// level: two equal tones whose peaks are as high as those of the modem's
/// own overs.
#[must_use]
pub fn two_tone(length: Duration) -> Vec<f32> {
    let rate = f64::from(AUDIO_RATE);
    let samples = (rate * length.as_secs_f64()) as usize;
    // Rise and fall over 5 ms, so that keying makes no clicks.
    let ramp = rate * 0.005;
    (0..samples)
        .map(|i| {
            let t = i as f64 / rate;
            let edge = ((i.min(samples - 1 - i) as f64 + 0.5) / ramp).min(1.0);
            let sum: f64 = TWO_TONE_HZ
                .iter()
                .map(|f| (std::f64::consts::TAU * f * t).sin())
                .sum();
            (TWO_TONE_PEAK / 2.0 * edge * sum) as f32
        })
        .collect()
}

/// Samples this close to full scale count as clipped.
const CLIP: f32 = 0.9999;
/// Lowest level reported, in dB, so that pure silence has a number.
const LEVEL_FLOOR_DB: f32 = -120.0;

/// Level of the audio from the radio, in dB relative to full scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioLevel {
    /// Largest sample.
    pub peak_db: f32,
    /// Root mean square. A full-scale tone reads -3.
    pub average_db: f32,
    /// Whether any sample reached full scale.
    pub clipped: bool,
}

/// Audio measured since the last report.
#[derive(Default)]
struct LevelMeter {
    peak: f32,
    squares: f64,
    samples: u64,
}

impl LevelMeter {
    fn push(&mut self, samples: &[f32]) {
        let mut squares = 0.0;
        for &x in samples {
            self.peak = self.peak.max(x.abs());
            squares += f64::from(x) * f64::from(x);
        }
        self.squares += squares;
        self.samples += samples.len() as u64;
    }

    fn take(&mut self) -> Option<AudioLevel> {
        let Self {
            peak,
            squares,
            samples,
        } = std::mem::take(self);
        let db = |x: f32| (20.0 * x.log10()).max(LEVEL_FLOOR_DB);
        (samples > 0).then(|| AudioLevel {
            peak_db: db(peak),
            average_db: db((squares / samples as f64).sqrt() as f32),
            clipped: peak >= CLIP,
        })
    }
}

/// State shared by the threads.
#[derive(Default)]
struct Shared {
    /// Audio from the radio since the last [`RadioIo::take_level`].
    level: Mutex<LevelMeter>,
    stop: AtomicBool,
    /// The receiver should hear silence.
    muted: AtomicBool,
    /// The receiver is reading a frame or holds frames of an over.
    receiving: AtomicBool,
    /// Audio samples received, and how many of them are known to hold no
    /// frame that has not been heard.
    pushed: AtomicU64,
    looked: AtomicU64,
    /// A signal of any kind stands out of the noise.
    active: AtomicBool,
    /// When audio last arrived.
    heard_at: Mutex<Option<Instant>>,
    /// Overs queued or on the air.
    queued: AtomicUsize,
    overs_sent: AtomicU64,
    events: Mutex<Vec<RadioEvent>>,
    waker: Mutex<Option<Waker>>,
}

impl Shared {
    fn event(&self, e: RadioEvent) {
        self.events.lock().expect("events lock").push(e);
        self.wake();
    }

    fn wake(&self) {
        if let Some(w) = self.waker.lock().expect("waker lock").as_ref() {
            w();
        }
    }
}

/// What a radio run measured.
#[derive(Clone, Debug)]
pub struct RadioReport {
    /// The receive pipeline: per-thread CPU, overruns.
    pub rx: PipelineReport,
    /// CPU time of the transmit thread, where the OS reports it.
    pub tx_cpu: Option<Duration>,
    /// Overs played.
    pub overs_sent: u64,
    /// Transmissions the watchdog ended.
    pub watchdog_trips: u64,
}

/// A running radio.
pub struct RadioIo {
    shared: Arc<Shared>,
    heard: Receiver<HeardOver>,
    tx: Option<SyncSender<Vec<f32>>>,
    rx_thread: Option<JoinHandle<PipelineReport>>,
    tx_thread: Option<JoinHandle<(Option<Duration>, u64)>>,
}

impl RadioIo {
    /// Start receiving, and be ready to transmit.
    ///
    /// # Errors
    ///
    /// If a rate cannot be converted, or a thread cannot start.
    pub fn start(config: RadioConfig) -> io::Result<Self> {
        let RadioConfig {
            capture,
            playback,
            ptt,
            ptt_lead,
            ptt_tail,
            rx_holdoff,
            block,
            tx_gain,
            runtime,
        } = config;
        let bad_rate = |e| io::Error::new(io::ErrorKind::InvalidInput, format!("{e:?}"));
        let to_modem = Resampler::<f32>::new(capture.rate(), AUDIO_RATE).map_err(bad_rate)?;
        let to_card = Resampler::<f32>::new(AUDIO_RATE, playback.rate()).map_err(bad_rate)?;
        let shared = Arc::new(Shared::default());
        let (heard_tx, heard) = mpsc::channel();
        let block_len = ((f64::from(capture.rate()) * block.as_secs_f64()) as usize).max(16);
        let source = CaptureSource {
            device: capture,
            block: block_len,
            shared: Arc::clone(&shared),
        };
        let convert = ToModemRate {
            resampler: to_modem,
            out: Vec::new(),
            shared: Arc::clone(&shared),
        };
        let demod = Demod::new(runtime.threading == Threading::Threaded, &shared);
        let deliver = Deliver {
            out: heard_tx,
            shared: Arc::clone(&shared),
        };
        let rx_shared = Arc::clone(&shared);
        let rx_thread = thread::Builder::new()
            .name("radio-rx".to_string())
            .spawn(move || {
                let on_overrun = move |e| rx_shared.event(RadioEvent::Overrun(e));
                run(source, convert, demod, deliver, &runtime, &on_overrun).1
            })?;
        let (tx, jobs) = mpsc::sync_channel(TX_QUEUE);
        let mut sender = Sender {
            playback,
            ptt,
            resampler: to_card,
            lead: ptt_lead,
            tail: ptt_tail,
            holdoff: rx_holdoff,
            gain: tx_gain.clamp(0.0, 1.0),
            shared: Arc::clone(&shared),
        };
        let tx_thread = thread::Builder::new()
            .name("radio-tx".to_string())
            .spawn(move || sender.run(&jobs))?;
        Ok(Self {
            shared,
            heard,
            tx: Some(tx),
            rx_thread: Some(rx_thread),
            tx_thread: Some(tx_thread),
        })
    }

    /// Call `waker` whenever an over is heard, a transmission ends, or
    /// there is an event.
    pub fn set_waker(&self, waker: Waker) {
        *self.shared.waker.lock().expect("waker lock") = Some(waker);
    }

    /// The next over heard, if any.
    #[must_use]
    pub fn try_heard(&self) -> Option<HeardOver> {
        self.heard.try_recv().ok()
    }

    /// Whether a signal of any kind is on the frequency, as [`Activity`]
    /// sees it.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.shared.active.load(Ordering::SeqCst)
    }

    /// Whether a frame of this modem is being received.
    #[must_use]
    pub fn is_receiving(&self) -> bool {
        self.shared.receiving.load(Ordering::SeqCst)
    }

    /// Audio samples received so far.
    #[must_use]
    pub fn received(&self) -> u64 {
        self.shared.pushed.load(Ordering::SeqCst)
    }

    /// How many of the audio samples received are known to hold no frame
    /// that has not been heard. What comes after may be the preamble of
    /// one, or noise.
    #[must_use]
    pub fn looked_at(&self) -> u64 {
        self.shared.looked.load(Ordering::SeqCst)
    }

    /// Whether no audio arrives, so nobody knows if the channel is in use.
    #[must_use]
    pub fn is_deaf(&self) -> bool {
        self.shared
            .heard_at
            .lock()
            .expect("heard lock")
            .is_none_or(|at| at.elapsed() > DEAF_AFTER)
    }

    /// Level of the audio from the radio since the last call, leaving out
    /// the station's own transmissions. `None` when there was none.
    #[must_use]
    pub fn take_level(&self) -> Option<AudioLevel> {
        self.shared.level.lock().expect("level lock").take()
    }

    /// Whether an over is queued or on the air.
    #[must_use]
    pub fn is_sending(&self) -> bool {
        self.shared.queued.load(Ordering::SeqCst) > 0
    }

    /// Overs played so far.
    #[must_use]
    pub fn overs_sent(&self) -> u64 {
        self.shared.overs_sent.load(Ordering::SeqCst)
    }

    /// Events since the last call.
    #[must_use]
    pub fn take_events(&self) -> Vec<RadioEvent> {
        std::mem::take(&mut *self.shared.events.lock().expect("events lock"))
    }

    /// Key, play `audio` (at [`AUDIO_RATE`]), and unkey, on the transmit
    /// thread.
    ///
    /// # Errors
    ///
    /// If too many overs are already waiting, or the radio has stopped.
    pub fn transmit(&self, audio: Vec<f32>) -> io::Result<()> {
        let tx = self
            .tx
            .as_ref()
            .ok_or_else(|| io::Error::other("the radio has stopped"))?;
        self.shared.queued.fetch_add(1, Ordering::SeqCst);
        tx.try_send(audio).map_err(|e| {
            self.shared.queued.fetch_sub(1, Ordering::SeqCst);
            match e {
                TrySendError::Full(_) => {
                    io::Error::new(io::ErrorKind::WouldBlock, "transmit queue full")
                }
                TrySendError::Disconnected(_) => io::Error::other("the radio has stopped"),
            }
        })
    }

    /// Stop both directions, unkey, and report.
    #[must_use]
    pub fn stop(mut self) -> RadioReport {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.tx = None;
        let (tx_cpu, watchdog_trips) = self
            .tx_thread
            .take()
            .and_then(|t| t.join().ok())
            .unwrap_or((None, 0));
        let rx = self
            .rx_thread
            .take()
            .and_then(|t| t.join().ok())
            .unwrap_or_else(|| PipelineReport {
                threading: crate::Threading::Single,
                threads: Vec::new(),
                overruns: crate::OverrunStats::default(),
                wall: Duration::ZERO,
            });
        RadioReport {
            rx,
            tx_cpu,
            overs_sent: self.shared.overs_sent.load(Ordering::SeqCst),
            watchdog_trips,
        }
    }
}

impl Drop for RadioIo {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.tx = None;
        if let Some(t) = self.tx_thread.take() {
            let _ = t.join();
        }
        if let Some(t) = self.rx_thread.take() {
            let _ = t.join();
        }
    }
}

/// A block of captured audio at the device rate.
struct Block {
    samples: Vec<f32>,
    muted: bool,
}

struct CaptureSource {
    device: Box<dyn Capture>,
    block: usize,
    shared: Arc<Shared>,
}

impl Source for CaptureSource {
    type Item = Block;

    fn name(&self) -> &'static str {
        "capture"
    }

    fn next_item(&mut self) -> Option<Block> {
        let mut samples = vec![0.0; self.block];
        let mut got = 0;
        while got < samples.len() {
            if self.shared.stop.load(Ordering::SeqCst) {
                return None;
            }
            match self.device.read(&mut samples[got..]) {
                Ok(n) => got += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {
                    self.shared.event(RadioEvent::CaptureLost(e.to_string()));
                }
                Err(e) => {
                    self.shared.event(RadioEvent::CaptureFailed(e.to_string()));
                    return None;
                }
            }
        }
        *self.shared.heard_at.lock().expect("heard lock") = Some(Instant::now());
        Some(Block {
            samples,
            muted: self.shared.muted.load(Ordering::SeqCst),
        })
    }

    fn is_live(&self) -> bool {
        true
    }
}

struct ToModemRate {
    resampler: Resampler<f32>,
    out: Vec<f32>,
    shared: Arc<Shared>,
}

impl Stage for ToModemRate {
    type In = Block;
    type Out = Vec<f32>;

    fn name(&self) -> &'static str {
        "resample"
    }

    fn process(&mut self, mut block: Block, out: &mut Vec<Vec<f32>>) {
        if block.muted {
            block.samples.fill(0.0);
        } else {
            // At the card's own rate, where clipping happens.
            let mut level = self.shared.level.lock().expect("level lock");
            level.push(&block.samples);
        }
        self.out
            .resize(self.resampler.max_output_len(block.samples.len()), 0.0);
        let mut input = block.samples.as_slice();
        let mut produced = Vec::with_capacity(self.out.len());
        while !input.is_empty() {
            let (used, made) = self.resampler.process(input, &mut self.out);
            produced.extend_from_slice(&self.out[..made]);
            input = &input[used..];
            if used == 0 {
                break;
            }
        }
        out.push(produced);
    }
}

struct Demod {
    receiver: ModeDetector,
    activity: Activity,
    /// Samples pushed so far.
    pushed: u64,
    /// Frames of the over being heard.
    held: Vec<RxFrame>,
    /// Sample after the last held frame.
    last_end: u64,
    gap: u64,
    shared: Arc<Shared>,
}

impl Demod {
    fn new(threaded: bool, shared: &Arc<Shared>) -> Self {
        Self {
            receiver: ModeDetector::all(true, threaded),
            activity: Activity::new(),
            pushed: 0,
            held: Vec::new(),
            last_end: 0,
            gap: OVER_GAP_MS * u64::from(AUDIO_RATE) / 1000,
            shared: Arc::clone(shared),
        }
    }
}

impl Stage for Demod {
    type In = Vec<f32>;
    type Out = HeardOver;

    fn name(&self) -> &'static str {
        "demod"
    }

    fn process(&mut self, audio: Vec<f32>, out: &mut Vec<HeardOver>) {
        let before = self.held.len();
        self.receiver.push(&audio, &mut self.held);
        self.activity.push(&audio);
        self.shared
            .active
            .store(self.activity.is_active(), Ordering::SeqCst);
        self.pushed += audio.len() as u64;
        for f in &self.held[before..] {
            self.last_end = self.last_end.max(f.position + frame_len(&f.header) as u64);
        }
        let reading = self.receiver.is_reading();
        let checking = self.receiver.checking_from();
        let follows = FOLLOWS_MS * u64::from(AUDIO_RATE) / 1000;
        let over = !reading && checking.is_none_or(|from| from > self.last_end + follows);
        if !self.held.is_empty() && over && self.pushed >= self.last_end + self.gap {
            out.push(HeardOver {
                frames: std::mem::take(&mut self.held),
            });
        }
        self.shared
            .receiving
            .store(reading || !self.held.is_empty(), Ordering::SeqCst);
        self.shared
            .looked
            .store(checking.unwrap_or(self.pushed), Ordering::SeqCst);
        self.shared.pushed.store(self.pushed, Ordering::SeqCst);
    }

    fn finish(&mut self, out: &mut Vec<HeardOver>) {
        if !self.held.is_empty() {
            out.push(HeardOver {
                frames: std::mem::take(&mut self.held),
            });
        }
    }

    fn worker_reports(&mut self) -> Vec<ThreadReport> {
        self.receiver.shutdown()
    }
}

struct Deliver {
    out: mpsc::Sender<HeardOver>,
    shared: Arc<Shared>,
}

impl Stage for Deliver {
    type In = HeardOver;
    type Out = ();

    fn name(&self) -> &'static str {
        "deliver"
    }

    fn process(&mut self, over: HeardOver, _out: &mut Vec<()>) {
        let _ = self.out.send(over);
        self.shared.wake();
    }
}

struct Sender {
    playback: Box<dyn Playback>,
    ptt: PttSwitch,
    resampler: Resampler<f32>,
    lead: Duration,
    tail: Duration,
    holdoff: Duration,
    gain: f32,
    shared: Arc<Shared>,
}

impl Sender {
    fn run(&mut self, jobs: &Receiver<Vec<f32>>) -> (Option<Duration>, u64) {
        let cpu_start = thread_cpu_time();
        loop {
            if self.shared.stop.load(Ordering::SeqCst) {
                break;
            }
            match jobs.recv_timeout(Duration::from_millis(200)) {
                Ok(audio) => {
                    self.send(&audio);
                    self.shared.queued.fetch_sub(1, Ordering::SeqCst);
                    self.shared.wake();
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        let _ = self.ptt.release();
        let cpu = match (cpu_start, thread_cpu_time()) {
            (Some(a), Some(b)) => Some(b.saturating_sub(a)),
            _ => None,
        };
        (cpu, self.ptt.watchdog_trips())
    }

    fn resample_for_card(&mut self, audio: &[f32]) -> Vec<f32> {
        self.resampler.reset();
        // Pad with silence so the filter's delay is played out too.
        let pad = (self.resampler.delay().ceil() as usize + 2) * 2;
        let mut input: Vec<f32> = audio.iter().map(|&x| x * self.gain).collect();
        input.resize(input.len() + pad, 0.0);
        let mut out = vec![0.0; self.resampler.max_output_len(input.len())];
        let mut produced = Vec::with_capacity(out.len());
        let mut rest = input.as_slice();
        while !rest.is_empty() {
            let (used, made) = self.resampler.process(rest, &mut out);
            produced.extend_from_slice(&out[..made]);
            rest = &rest[used..];
            if used == 0 {
                break;
            }
        }
        produced
    }

    fn send(&mut self, audio: &[f32]) {
        let samples = self.resample_for_card(audio);
        self.shared.muted.store(true, Ordering::SeqCst);
        let shared = Arc::clone(&self.shared);
        let result = (|| -> io::Result<bool> {
            let guard = self.ptt.key()?;
            thread::sleep(self.lead);
            let chunk =
                ((f64::from(self.playback.rate()) * TX_CHUNK.as_secs_f64()) as usize).max(1);
            let mut cut = false;
            for piece in samples.chunks(chunk) {
                if !guard.holds() || shared.stop.load(Ordering::SeqCst) {
                    cut = true;
                    break;
                }
                self.playback.write(piece)?;
            }
            if !cut {
                self.playback.drain()?;
                thread::sleep(self.tail);
            }
            let tripped = !guard.holds();
            guard.release()?;
            Ok(tripped)
        })();
        match result {
            Ok(true) => self.shared.event(RadioEvent::Watchdog),
            Ok(false) => {
                self.shared.overs_sent.fetch_add(1, Ordering::SeqCst);
            }
            Err(e) => {
                // Unkey whatever happened; the guard has already tried.
                let _ = self.ptt.release();
                self.shared.event(RadioEvent::TxFailed(e.to_string()));
            }
        }
        let until = Instant::now() + self.holdoff;
        while Instant::now() < until && !self.shared.stop.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(10));
        }
        self.shared.muted.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathommodem_audio::fake::{cable, Recorder, Silence};
    use fathommodem_phy::{PaprControl, Profile, Transmitter};
    use fathommodem_rig::ptt::FakePtt;

    fn frames_audio(n: usize) -> Vec<f32> {
        use fathommodem_fec::{BlockSize, Rate};
        use fathommodem_phy::{FrameHeader, Modulation, ProfileId};
        let mut tx = Transmitter::new(Profile::WIDE_2300, PaprControl::default());
        let mut audio = Vec::new();
        for seq in 0..n {
            let header = FrameHeader {
                version: fathommodem_phy::VERSION,
                frame_type: fathommodem_phy::FrameType::ArqData,
                profile: ProfileId::Wide2300,
                modulation: Modulation::Qpsk,
                rate: Some(Rate::R1_2),
                block_size: BlockSize::Short,
                blocks: 1,
                sequence: seq as u8,
                redundancy: 0,
            };
            let bits: Vec<bool> = (0..header.payload_bits()).map(|i| i % 3 == 0).collect();
            tx.modulate(&header, &bits, &mut audio).unwrap();
        }
        audio
    }

    /// Noise as a receiver gives it, weaker towards the treble. The
    /// receiver takes it for a preamble over and over.
    fn band_noise(samples: usize, seed: u64) -> Vec<f32> {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut low = [0.0f32; 2];
        (0..samples)
            .map(|_| {
                let mut x = -6.0;
                for _ in 0..12 {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    x += (state >> 40) as f32 / (1u64 << 24) as f32;
                }
                low[0] += 0.4 * (x - low[0]);
                low[1] += 0.4 * (low[0] - low[1]);
                0.02 * low[1]
            })
            .collect()
    }

    #[test]
    fn band_noise_neither_holds_an_over_back_nor_makes_the_channel_busy() {
        for seed in 1..=4 {
            let shared = Arc::new(Shared::default());
            let mut demod = Demod::new(false, &shared);
            let sent = frames_audio(3);
            let mut audio = band_noise(sent.len() + 6 * AUDIO_RATE as usize, seed);
            for (x, s) in audio.iter_mut().zip(&sent) {
                *x += s;
            }
            let (mut heard, mut at) = (Vec::new(), None);
            let (mut busy, mut looks, mut behind) = (0, 0, 0);
            for (n, block) in audio.chunks(160).enumerate() {
                demod.process(block.to_vec(), &mut heard);
                let now = (n + 1) * 160;
                if at.is_none() && !heard.is_empty() {
                    at = Some(now);
                }
                if now > sent.len() + 2 * AUDIO_RATE as usize {
                    looks += 1;
                    busy += usize::from(shared.receiving.load(Ordering::SeqCst));
                    let looked = shared.looked.load(Ordering::SeqCst) as usize;
                    behind = behind.max(now - looked);
                }
            }
            assert_eq!(heard.len(), 1, "seed {seed}");
            assert_eq!(heard[0].frames.len(), 3, "seed {seed}");
            let late = at.expect("heard") - sent.len();
            assert!(late < AUDIO_RATE as usize, "seed {seed}: {late}");
            assert!(looks > 0 && busy == 0, "seed {seed}: {busy} of {looks}");
            assert!(behind < AUDIO_RATE as usize, "seed {seed}: {behind}");
        }
    }

    #[test]
    fn an_over_goes_out_keyed_and_comes_back_whole_through_a_cable() {
        let rate = 48_000;
        let (out, input) = cable(rate, Duration::from_millis(40), 7);
        let ptt = FakePtt::new();
        let switch = PttSwitch::new(Box::new(ptt.clone()), Duration::from_secs(20)).unwrap();
        // One station plays into the cable; another listens.
        let mut sender_config =
            RadioConfig::new(Box::new(Silence::new(rate, 1)), Box::new(out), switch);
        sender_config.ptt_lead = Duration::from_millis(30);
        let sender = RadioIo::start(sender_config).unwrap();
        let listener_ptt =
            PttSwitch::new(Box::new(FakePtt::new()), Duration::from_secs(20)).unwrap();
        let listener = RadioIo::start(RadioConfig::new(
            Box::new(input),
            Box::new(Recorder::new(rate)),
            listener_ptt,
        ))
        .unwrap();
        let audio = frames_audio(3);
        let seconds = audio.len() as f64 / f64::from(AUDIO_RATE);
        let start = Instant::now();
        sender.transmit(audio).unwrap();
        let mut heard = None;
        while start.elapsed() < Duration::from_secs_f64(seconds + 3.0) {
            if let Some(h) = listener.try_heard() {
                heard = Some(h);
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let heard = heard.expect("the over was heard");
        assert_eq!(heard.frames.len(), 3);
        let seqs: Vec<u8> = heard.frames.iter().map(|f| f.header.sequence).collect();
        assert_eq!(seqs, [0, 1, 2]);
        let snrs: Vec<f32> = heard.frames.iter().map(|f| f.snr_db).collect();
        assert!(snrs.iter().all(|&s| s > 20.0), "{snrs:?}");
        // Keyed once, then let go.
        while sender.is_sending() {
            thread::sleep(Duration::from_millis(10));
        }
        let log = ptt.log();
        assert_eq!(log.iter().filter(|e| e.0).count(), 1);
        assert!(!ptt.is_keyed());
        let keyed_for = log[2].1 - log[1].1;
        assert!(keyed_for.as_secs_f64() >= seconds, "{keyed_for:?}");
        let report = sender.stop();
        assert_eq!(report.overs_sent, 1);
        assert_eq!(report.watchdog_trips, 0);
        let report = listener.stop();
        assert_eq!(report.rx.overruns.held, 0);
        assert!(report.rx.threads.len() >= 4);
    }

    #[test]
    fn the_meter_reads_peak_average_and_clipping() {
        let mut meter = LevelMeter::default();
        assert_eq!(meter.take(), None);
        let tone = |a: f32| -> Vec<f32> {
            (0..4800)
                .map(|i| a * (std::f32::consts::TAU * i as f32 / 48.0).sin())
                .collect()
        };
        for half in tone(0.1).chunks(1000) {
            meter.push(half);
        }
        let level = meter.take().unwrap();
        assert!((level.peak_db + 20.0).abs() < 0.01, "{level:?}");
        assert!((level.average_db + 23.01).abs() < 0.01, "{level:?}");
        assert!(!level.clipped);
        // One full-scale sample, as a 16-bit card gives it, is enough.
        let mut samples = tone(0.1);
        samples[7] = 32_767.0 / 32_768.0;
        meter.push(&samples);
        assert!(meter.take().unwrap().clipped);
        meter.push(&[0.0; 100]);
        let level = meter.take().unwrap();
        assert_eq!((level.peak_db, level.average_db), (-120.0, -120.0));
        assert_eq!(meter.take(), None);
    }

    #[test]
    fn the_two_tones_are_equal_clean_and_as_high_as_an_over() {
        let audio = two_tone(Duration::from_secs(1));
        assert_eq!(audio.len(), AUDIO_RATE as usize);
        let peak = |a: &[f32]| a.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let over = peak(&frames_audio(3));
        let ratio_db = 20.0 * (peak(&audio) / over).log10();
        assert!(ratio_db.abs() < 1.0, "{ratio_db} dB, over {over}");
        // Away from the edges, only the two tones.
        let level = |hz: f64| {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, &x) in audio[400..7600].iter().enumerate() {
                let a = std::f64::consts::TAU * hz * i as f64 / f64::from(AUDIO_RATE);
                re += f64::from(x) * a.cos();
                im += f64::from(x) * a.sin();
            }
            (re * re + im * im).sqrt() / 3600.0
        };
        for hz in TWO_TONE_HZ {
            assert!((level(hz) - TWO_TONE_PEAK / 2.0).abs() < 0.001, "{hz}");
        }
        for hz in [500.0, 1200.0, 1300.0, 2600.0, 3100.0] {
            assert!(level(hz) < 0.0005, "{hz}");
        }
        assert!(two_tone(Duration::ZERO).is_empty());
    }

    #[test]
    fn the_watchdog_cuts_a_long_over_short() {
        let rate = 8000;
        let (out, _input) = cable(rate, Duration::from_millis(20), 3);
        let ptt = FakePtt::new();
        let switch = PttSwitch::new(Box::new(ptt.clone()), Duration::from_millis(300)).unwrap();
        let mut config = RadioConfig::new(Box::new(Silence::new(rate, 2)), Box::new(out), switch);
        config.ptt_lead = Duration::from_millis(10);
        let radio = RadioIo::start(config).unwrap();
        let start = Instant::now();
        radio.transmit(vec![0.1; 8000 * 5]).unwrap();
        thread::sleep(Duration::from_millis(50));
        while radio.is_sending() {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "{:?}",
            start.elapsed()
        );
        assert!(!ptt.is_keyed());
        assert!(radio.take_events().contains(&RadioEvent::Watchdog));
        let report = radio.stop();
        assert_eq!(report.watchdog_trips, 1);
        assert_eq!(report.overs_sent, 0);
    }

    #[test]
    fn a_radio_that_will_not_key_sends_nothing() {
        let rate = 8000;
        let rec = Recorder::new(rate);
        let ptt = FakePtt::new();
        let switch = PttSwitch::new(Box::new(ptt.clone()), Duration::from_secs(5)).unwrap();
        ptt.fail_keying(true);
        let radio = RadioIo::start(RadioConfig::new(
            Box::new(Silence::new(rate, 4)),
            Box::new(rec.clone()),
            switch,
        ))
        .unwrap();
        radio.transmit(vec![0.1; 800]).unwrap();
        thread::sleep(Duration::from_millis(50));
        while radio.is_sending() {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(rec.samples().is_empty());
        assert!(matches!(radio.take_events()[..], [RadioEvent::TxFailed(_)]));
        assert!(!ptt.is_keyed());
    }

    #[test]
    fn stopping_unkeys_mid_over() {
        let rate = 8000;
        let (out, _input) = cable(rate, Duration::from_millis(20), 5);
        let ptt = FakePtt::new();
        let switch = PttSwitch::new(Box::new(ptt.clone()), Duration::from_secs(30)).unwrap();
        let radio = RadioIo::start(RadioConfig::new(
            Box::new(Silence::new(rate, 6)),
            Box::new(out),
            switch,
        ))
        .unwrap();
        radio.transmit(vec![0.1; 8000 * 10]).unwrap();
        thread::sleep(Duration::from_millis(400));
        assert!(ptt.is_keyed());
        let start = Instant::now();
        let _ = radio.stop();
        assert!(start.elapsed() < Duration::from_secs(1));
        assert!(!ptt.is_keyed());
    }
}
