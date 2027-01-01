//! Measured signal detection and memory scanning.
//!
//! [`NoiseFloor`] measures the capture's noise density from its spectrum.
//! A receiver's passband power over that density, times the passband's
//! noise bandwidth, is its SNR. [`Squelch`] opens and closes on that SNR
//! with hysteresis. [`Scanner`] steps through [`Memory`] entries on one
//! capture, dwelling on each until a signal opens the squelch, and staying
//! until it has been closed for the hang time.
//!
//! Time is counted in samples, so a recording scans the same way every
//! time.

use crate::{Block, Demod, Iq, ReceiverConfig, ReceiverError, VirtualReceiver};
use fathom_dsp::{Complex32, Fft, Window};

/// Samples per spectrum frame.
const FRAME: usize = 1024;
/// Frames averaged per noise estimate.
const AVERAGE: usize = 16;
/// The most frames a second the floor analyses; the rest are skipped.
const FRAMES_PER_SECOND: f64 = 100.0;

/// The capture's noise density, from the median bin of an averaged
/// spectrum. Signals do not move the median while they fill less than
/// half the capture.
#[derive(Debug)]
pub struct NoiseFloor {
    sample_rate: f64,
    fft: Fft,
    window: Vec<f32>,
    /// Sum of the squared window: noise of power σ² per sample gives
    /// σ² times this in each bin.
    window_power: f64,
    frame: Vec<Complex32>,
    filled: usize,
    /// Analyse one frame in this many.
    stride: usize,
    skipped: usize,
    sum: Vec<f64>,
    frames: usize,
    density: Option<f64>,
}

impl NoiseFloor {
    /// A floor for a capture of `sample_rate` complex samples per second.
    ///
    /// # Panics
    ///
    /// Never: the frame length is a fixed power of two.
    pub fn new(sample_rate: f64) -> Self {
        let mut window = vec![0.0; FRAME];
        Window::Blackman.periodic(&mut window);
        let window_power = window.iter().map(|&w| f64::from(w).powi(2)).sum();
        let stride = (sample_rate / FRAME as f64 / FRAMES_PER_SECOND)
            .ceil()
            .max(1.0) as usize;
        Self {
            sample_rate,
            fft: Fft::new(FRAME).expect("FRAME is a power of two"),
            window,
            window_power,
            frame: vec![Complex32::default(); FRAME],
            filled: 0,
            stride,
            skipped: 0,
            sum: vec![0.0; FRAME],
            frames: 0,
            density: None,
        }
    }

    /// Forget everything measured, as after a retune or a gain change.
    pub fn reset(&mut self) {
        self.filled = 0;
        self.skipped = 0;
        self.sum.fill(0.0);
        self.frames = 0;
        self.density = None;
    }

    /// Take capture samples. A new estimate is ready every
    /// 16 analysed frames.
    pub fn push(&mut self, samples: &[Iq]) {
        for &[re, im] in samples {
            if self.skipped > 0 {
                // Skip a whole frame's worth of samples.
                self.filled += 1;
                if self.filled == FRAME {
                    self.filled = 0;
                    self.skipped -= 1;
                }
                continue;
            }
            let w = self.window[self.filled];
            self.frame[self.filled] = Complex32::new(re * w, im * w);
            self.filled += 1;
            if self.filled == FRAME {
                self.filled = 0;
                self.skipped = self.stride - 1;
                self.analyse();
            }
        }
    }

    fn analyse(&mut self) {
        self.fft.forward(&mut self.frame);
        for (sum, bin) in self.sum.iter_mut().zip(&self.frame) {
            *sum += f64::from(bin.norm_sqr());
        }
        self.frames += 1;
        if self.frames < AVERAGE {
            return;
        }
        let mut bins: Vec<f64> = self.sum.iter().map(|s| s / AVERAGE as f64).collect();
        let mid = bins.len() / 2;
        let (_, median, _) = bins.select_nth_unstable_by(mid, f64::total_cmp);
        // An average of 16 noise frames per bin follows a gamma law whose
        // median sits just below its mean (Wilson–Hilferty).
        let k = AVERAGE as f64;
        let median_over_mean = (1.0 - 1.0 / (9.0 * k)).powi(3);
        let mean = *median / median_over_mean;
        self.density = Some(mean / (self.window_power * self.sample_rate));
        self.sum.fill(0.0);
        self.frames = 0;
    }

    /// Noise power per Hz, in full-scale units (|s|² per Hz), once 16
    /// frames have been analysed since the last reset.
    pub fn density(&self) -> Option<f64> {
        self.density
    }

    /// SNR in dB of a passband with mean power `power` (|s|²) and the
    /// given noise bandwidth. `None` until the floor is measured, or when
    /// the capture has no noise at all.
    pub fn snr_db(&self, power: f64, noise_bandwidth_hz: f64) -> Option<f64> {
        let noise = self.density? * noise_bandwidth_hz;
        (noise > 0.0 && power.is_finite()).then(|| 10.0 * (power.max(1e-30) / noise).log10())
    }
}

/// Opens when the SNR reaches `open_db` and closes when it falls below
/// `close_db`, so a signal near one threshold does not chatter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Squelch {
    pub open_db: f64,
    pub close_db: f64,
    open: bool,
}

impl Squelch {
    /// A closed squelch. `close_db` above `open_db` is lowered to it.
    pub fn new(open_db: f64, close_db: f64) -> Self {
        Self {
            open_db,
            close_db: close_db.min(open_db),
            open: false,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Take a measurement. Returns the new state when it changes. An
    /// unknown SNR changes nothing.
    pub fn update(&mut self, snr_db: Option<f64>) -> Option<bool> {
        let snr = snr_db?;
        let next = if self.open {
            snr >= self.close_db
        } else {
            snr >= self.open_db
        };
        (next != self.open).then(|| {
            self.open = next;
            next
        })
    }

    pub fn close(&mut self) {
        self.open = false;
    }
}

/// A stored channel to scan.
#[derive(Debug, Clone, PartialEq)]
pub struct Memory {
    pub label: String,
    pub config: ReceiverConfig,
    /// Skipped by the scanner.
    pub lockout: bool,
}

/// The captures at `rate` that hold all of `memories` which are not locked
/// out: each with its center and the memories in it, lowest first. No signal
/// is at a center where that can be avoided, since many receivers make one
/// there themselves.
///
/// # Errors
///
/// The memory that is too wide for the rate.
pub fn captures(memories: &[Memory], rate: f64) -> Result<Vec<(f64, Vec<usize>)>, usize> {
    /// Share of the capture that a receiver's own filter leaves alone.
    const TRUSTED: f64 = 0.9;
    let span = rate * TRUSTED;
    // The mode decides on which side of the dial the signal is. Both are
    // taken, so that it need not be known here.
    let edges = |m: usize| {
        let c = &memories[m].config;
        let room = match c.demod {
            Demod::Usb | Demod::Lsb => c.bandwidth_hz,
            _ => c.bandwidth_hz / 2.0,
        };
        (c.dial_hz - room, c.dial_hz + room)
    };
    let mut order: Vec<usize> = (0..memories.len())
        .filter(|&m| !memories[m].lockout)
        .collect();
    if let Some(&m) = order.iter().find(|&&m| edges(m).1 - edges(m).0 > span) {
        return Err(m);
    }
    order.sort_by(|&a, &b| edges(a).0.total_cmp(&edges(b).0));
    let mut groups: Vec<(f64, f64, Vec<usize>)> = Vec::new();
    for m in order {
        let (low, high) = edges(m);
        match groups.last_mut() {
            Some((from, to, held)) if high.max(*to) - *from <= span => {
                *to = high.max(*to);
                held.push(m);
            }
            _ => groups.push((low, high, vec![m])),
        }
    }
    let center = |from: f64, to: f64, held: &[usize]| {
        // How far a center is from the nearest edge of a passband, less than
        // zero inside one. The first of equally good ones is the middle.
        let clear = |hz: f64| {
            held.iter()
                .map(|&m| (edges(m).0 - hz).max(hz - edges(m).1))
                .fold(f64::INFINITY, f64::min)
        };
        let (middle, play) = (f64::midpoint(from, to), (span - (to - from)) / 2.0);
        let mut best = middle;
        for n in 1..=20 {
            for side in [1.0, -1.0] {
                let hz = middle + side * play * f64::from(n) / 20.0;
                // Enough is enough: the edges of a capture are its worst part.
                if clear(best) < 0.02 * rate && clear(hz) > clear(best) {
                    best = hz;
                }
            }
        }
        best.round()
    };
    Ok(groups
        .into_iter()
        .map(|(from, to, held)| (center(from, to, &held), held))
        .collect())
}

/// Scanner timing and thresholds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScanConfig {
    /// Seconds per measurement.
    pub window_s: f64,
    /// Seconds to listen on a quiet memory, after its filters settle.
    pub dwell_s: f64,
    /// Seconds to stay after the squelch closes, in case the signal
    /// returns (the other side of a contact).
    pub hang_s: f64,
    /// SNR in the passband that opens the squelch, dB.
    pub open_db: f64,
    /// SNR below which an open squelch closes, dB.
    pub close_db: f64,
    /// Listen on each memory for the whole dwell only once the noise is
    /// known, for a capture that moves. Without it the first memories after
    /// a move are passed over unheard.
    pub wait_for_floor: bool,
}

impl Default for ScanConfig {
    fn default() -> Self {
        Self {
            window_s: 0.02,
            dwell_s: 0.15,
            hang_s: 1.5,
            open_db: 8.0,
            close_db: 5.0,
            wait_for_floor: false,
        }
    }
}

/// What the scanner did, at the sample where it happened.
#[derive(Debug, Clone, PartialEq)]
pub enum ScanEvent {
    /// Listening on a memory. Its audio, when the squelch opens, has
    /// `audio_rate` samples per second.
    Tuned {
        memory: usize,
        at_sample: u64,
        audio_rate: f64,
    },
    /// A signal opened the squelch; audio follows until `Closed`.
    Opened {
        memory: usize,
        at_sample: u64,
        snr_db: f64,
    },
    Closed {
        memory: usize,
        at_sample: u64,
    },
    /// The memory does not fit the capture. Reported once until the
    /// capture changes.
    Unavailable {
        memory: usize,
        at_sample: u64,
        error: ReceiverError,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanError {
    /// No memory to scan, or every one locked out.
    NoMemories,
    /// A timing or threshold is not a positive finite number.
    Settings,
    /// A block has no RF centre and none came before it.
    UnknownCenter,
}

impl std::fmt::Display for ScanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoMemories => "no memory to scan",
            Self::Settings => "scan timings and thresholds must be positive",
            Self::UnknownCenter => "the capture's center frequency is unknown",
        })
    }
}

impl std::error::Error for ScanError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Listening,
    Open,
    Hang,
}

#[derive(Debug)]
struct Tune {
    memory: usize,
    rx: VirtualReceiver,
    squelch: Squelch,
    phase: Phase,
    settle_left: u64,
    window_len: u64,
    window_left: u64,
    /// Samples measured since the filters settled.
    listened: u64,
    /// Samples since the squelch closed.
    quiet: u64,
}

/// Steps through memories on one capture.
#[derive(Debug)]
pub struct Scanner {
    memories: Vec<Memory>,
    config: ScanConfig,
    rate: Option<f64>,
    center: Option<f64>,
    floor: Option<NoiseFloor>,
    tune: Option<Tune>,
    next: usize,
    unavailable: Vec<bool>,
    audio: Vec<f32>,
}

impl Scanner {
    /// # Errors
    ///
    /// [`ScanError::NoMemories`] when there is nothing to scan, and
    /// [`ScanError::Settings`] for a bad timing or threshold.
    pub fn new(memories: Vec<Memory>, config: ScanConfig) -> Result<Self, ScanError> {
        let positive = |v: f64| v.is_finite() && v > 0.0;
        if !(positive(config.window_s)
            && positive(config.dwell_s)
            && config.hang_s.is_finite()
            && config.hang_s >= 0.0
            && config.open_db.is_finite()
            && config.close_db.is_finite()
            && config.close_db <= config.open_db)
        {
            return Err(ScanError::Settings);
        }
        if memories.iter().all(|m| m.lockout) {
            return Err(ScanError::NoMemories);
        }
        let count = memories.len();
        Ok(Self {
            memories,
            config,
            rate: None,
            center: None,
            floor: None,
            tune: None,
            next: 0,
            unavailable: vec![false; count],
            audio: Vec::new(),
        })
    }

    pub fn memories(&self) -> &[Memory] {
        &self.memories
    }

    /// The memory being listened to.
    pub fn current(&self) -> Option<usize> {
        self.tune.as_ref().map(|t| t.memory)
    }

    /// The measured noise density, once ready. See [`NoiseFloor::density`].
    pub fn noise_density(&self) -> Option<f64> {
        self.floor.as_ref().and_then(NoiseFloor::density)
    }

    /// Lock a memory out or back in. Locking out the current memory moves
    /// on at the next block.
    ///
    /// # Errors
    ///
    /// [`ScanError::NoMemories`] if that would lock out every memory; the
    /// lockout is not changed then.
    pub fn set_lockout(&mut self, memory: usize, lockout: bool) -> Result<(), ScanError> {
        let Some(entry) = self.memories.get(memory) else {
            return Err(ScanError::NoMemories);
        };
        if lockout
            && !entry.lockout
            && self
                .memories
                .iter()
                .enumerate()
                .all(|(i, m)| i == memory || m.lockout)
        {
            return Err(ScanError::NoMemories);
        }
        self.memories[memory].lockout = lockout;
        if lockout && self.current() == Some(memory) {
            self.tune = None;
            self.next = memory + 1;
        }
        Ok(())
    }

    /// Scan through a block. Audio of an open squelch is appended to
    /// `audio`, at the rate the last `Tuned` event gave.
    ///
    /// A block from a new capture center, or one after a gap, restarts the
    /// noise measurement and the current memory's dwell. A new sample rate
    /// starts over from scratch.
    ///
    /// # Errors
    ///
    /// [`ScanError::UnknownCenter`] when no block so far had a centre.
    pub fn process_block(
        &mut self,
        block: &Block,
        audio: &mut Vec<f32>,
    ) -> Result<Vec<ScanEvent>, ScanError> {
        let center = block
            .center_hz
            .or(self.center)
            .ok_or(ScanError::UnknownCenter)?;
        let mut events = Vec::new();
        if self.rate != Some(block.sample_rate) {
            self.rate = Some(block.sample_rate);
            self.floor = Some(NoiseFloor::new(block.sample_rate));
            self.center = Some(center);
            self.tune = None;
            self.unavailable.fill(false);
        } else if self.center != Some(center) || block.discontinuity {
            if self.center != Some(center) {
                self.unavailable.fill(false);
            }
            self.center = Some(center);
            if let Some(floor) = &mut self.floor {
                floor.reset();
            }
            if let Some(tune) = self.tune.take() {
                if tune.phase == Phase::Open {
                    events.push(ScanEvent::Closed {
                        memory: tune.memory,
                        at_sample: block.start_sample,
                    });
                }
                // Tune it again from scratch on the new capture.
                self.next = tune.memory;
            }
        }
        let rate = block.sample_rate;
        if let Some(floor) = &mut self.floor {
            floor.push(&block.samples);
        }

        let mut pos = 0;
        while pos < block.samples.len() {
            if self.tune.is_none() {
                self.tune_next(center, rate, block.start_sample + pos as u64, &mut events);
                if self.tune.is_none() {
                    // Nothing fits this capture: wait for another.
                    break;
                }
            }
            let tune = self.tune.as_mut().expect("checked above");
            let step = if tune.settle_left > 0 {
                tune.settle_left
            } else {
                tune.window_left
            };
            let take = step.min((block.samples.len() - pos) as u64) as usize;
            self.audio.clear();
            tune.rx
                .process(&block.samples[pos..pos + take], &mut self.audio);
            pos += take;
            if tune.settle_left > 0 {
                tune.settle_left -= take as u64;
                if tune.settle_left == 0 {
                    tune.rx.take_power();
                }
                continue;
            }
            if tune.phase == Phase::Open {
                audio.extend_from_slice(&self.audio);
            }
            tune.window_left -= take as u64;
            if !self.config.wait_for_floor
                || self.floor.as_ref().is_some_and(|f| f.density().is_some())
            {
                tune.listened += take as u64;
            }
            if tune.phase == Phase::Hang {
                tune.quiet += take as u64;
            }
            if tune.window_left > 0 {
                continue;
            }
            tune.window_left = tune.window_len;
            let at_sample = block.start_sample + pos as u64;
            let snr = tune.rx.take_power().and_then(|power| {
                self.floor
                    .as_ref()
                    .and_then(|f| f.snr_db(power, tune.rx.noise_bandwidth_hz()))
            });
            match tune.squelch.update(snr) {
                Some(true) => {
                    tune.phase = Phase::Open;
                    tune.quiet = 0;
                    events.push(ScanEvent::Opened {
                        memory: tune.memory,
                        at_sample,
                        snr_db: snr.unwrap_or(f64::NAN),
                    });
                }
                Some(false) => {
                    tune.phase = Phase::Hang;
                    tune.quiet = 0;
                    events.push(ScanEvent::Closed {
                        memory: tune.memory,
                        at_sample,
                    });
                }
                None => {}
            }
            let leave = match tune.phase {
                Phase::Listening => tune.listened as f64 >= self.config.dwell_s * rate,
                Phase::Hang => tune.quiet as f64 >= self.config.hang_s * rate,
                Phase::Open => false,
            };
            if leave {
                self.next = tune.memory + 1;
                self.tune = None;
            }
        }
        Ok(events)
    }

    /// Tune the next memory that is not locked out. One that does not fit
    /// the capture is reported once and left for the next call.
    fn tune_next(&mut self, center: f64, rate: f64, at_sample: u64, events: &mut Vec<ScanEvent>) {
        let count = self.memories.len();
        for _ in 0..count {
            let memory = self.next % count;
            self.next = memory + 1;
            if self.memories[memory].lockout {
                continue;
            }
            match VirtualReceiver::new(self.memories[memory].config, center, rate) {
                Ok(rx) => {
                    self.unavailable[memory] = false;
                    let decimation = rx.decimation() as u64;
                    let window = (self.config.window_s * rate).ceil() as u64;
                    let window_len = window.div_ceil(decimation).max(1) * decimation;
                    events.push(ScanEvent::Tuned {
                        memory,
                        at_sample,
                        audio_rate: rx.audio_rate(),
                    });
                    self.tune = Some(Tune {
                        memory,
                        settle_left: rx.settle_samples(),
                        rx,
                        squelch: Squelch::new(self.config.open_db, self.config.close_db),
                        phase: Phase::Listening,
                        window_len,
                        window_left: window_len,
                        listened: 0,
                        quiet: 0,
                    });
                    return;
                }
                Err(error) => {
                    if !self.unavailable[memory] {
                        self.unavailable[memory] = true;
                        events.push(ScanEvent::Unavailable {
                            memory,
                            at_sample,
                            error,
                        });
                    }
                }
            }
        }
    }
}
