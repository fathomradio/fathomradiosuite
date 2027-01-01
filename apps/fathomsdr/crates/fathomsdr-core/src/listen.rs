//! One receiver's audio for recording, optionally gated by its squelch.
//!
//! A [`Listener`] follows a capture block by block, the way a recorder
//! would. With a squelch it keeps only the audio heard while a signal holds
//! the squelch open. It records where each continuous run of audio came
//! from as an [`AudioSpan`], so a gated or interrupted recording can still
//! be placed in time. [`AudioLog`] writes those spans as the sidecar
//! described in the [architecture](../../../docs/architecture.md#audio-recordings).
//!
//! Like the scanner, time is counted in samples, so a recording gives the
//! same audio every time.

use serde_json::{json, Value};

use crate::recording::format_utc;
use crate::scan::{NoiseFloor, Squelch};
use crate::{
    Block, Demod, Iq, NoiseBlanker, NoiseReducer, ReceiverConfig, ReceiverError, VirtualReceiver,
};

/// Seconds per squelch measurement, as in the scanner.
const WINDOW_S: f64 = 0.02;

/// Where one continuous run of audio came from.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioSpan {
    /// Index of the run's first sample in the audio written.
    pub audio_sample: u64,
    /// Capture sample the run starts at, counted from the start of the
    /// source. The audio lags it by the receiver's filter delay.
    pub source_sample: u64,
    /// UTC of that capture sample, ns since 1970, when the source is timed.
    pub utc_ns: Option<i128>,
    /// Capture samples were lost, or the passband was unavailable, just
    /// before this run.
    pub after_loss: bool,
}

/// Something the listener noticed, at the capture sample where it happened.
#[derive(Debug, Clone, PartialEq)]
pub enum ListenEvent {
    /// A signal opened the squelch; audio is kept until `Closed`.
    Opened {
        at_sample: u64,
        snr_db: f64,
    },
    Closed {
        at_sample: u64,
    },
    /// The passband does not fit the capture at this centre. Reported once
    /// until the capture changes; nothing is recorded meanwhile.
    Unavailable {
        at_sample: u64,
        error: ReceiverError,
    },
}

/// Why a block could not be used.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ListenError {
    /// The block has no RF centre and none came before it.
    UnknownCenter,
    /// The receiver settings are invalid for any capture.
    Settings,
}

impl std::fmt::Display for ListenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::UnknownCenter => "the capture's center frequency is unknown",
            Self::Settings => "receiver settings must be positive numbers",
        })
    }
}

impl std::error::Error for ListenError {}

/// Keeps a receiver's audio for recording.
#[derive(Debug)]
pub struct Listener {
    config: ReceiverConfig,
    squelch: Option<Squelch>,
    rate: Option<f64>,
    center: Option<f64>,
    rx: Option<VirtualReceiver>,
    floor: Option<NoiseFloor>,
    unavailable: bool,
    settle_left: u64,
    window_len: u64,
    window_left: u64,
    chunk: Vec<f32>,
    blank: bool,
    blanker: Option<NoiseBlanker>,
    blanked: Vec<Iq>,
    /// Noise reduction wanted, dB.
    reduce_db: Option<f64>,
    reducer: Option<NoiseReducer>,
    auto_level: bool,
    reduced: Vec<f32>,
    /// Receiver outputs since the filters settled, less those come out of
    /// the reducer.
    held: u64,
    /// Audio to keep after the squelch closes: what the reducer still held.
    tail: u64,
    spans: Vec<AudioSpan>,
    written: u64,
    /// The next audio kept starts a new span.
    need_span: bool,
    /// Samples were lost since the last span.
    pending_loss: bool,
    lost: bool,
    /// The dial was turned since the last block.
    turned: bool,
}

impl Listener {
    /// Listen with `config`. With `squelch`, keep only audio heard while
    /// it is open; without, keep everything.
    pub fn new(config: ReceiverConfig, squelch: Option<Squelch>) -> Self {
        Self {
            config,
            squelch,
            rate: None,
            center: None,
            rx: None,
            floor: None,
            unavailable: false,
            settle_left: 0,
            window_len: 1,
            window_left: 1,
            chunk: Vec::new(),
            blank: false,
            blanker: None,
            blanked: Vec::new(),
            reduce_db: None,
            reducer: None,
            auto_level: false,
            reduced: Vec::new(),
            held: 0,
            tail: 0,
            spans: Vec::new(),
            written: 0,
            need_span: true,
            pending_loss: false,
            lost: false,
            turned: false,
        }
    }

    /// Silence impulses in the capture before the receiver. Off by default,
    /// and best left off for a decoder.
    #[must_use]
    pub fn with_blanker(mut self) -> Self {
        self.blank = true;
        self
    }

    /// Reduce steady noise in the audio by up to `depth_db`. Off by default,
    /// and best left off for a decoder. The squelch still measures the
    /// passband before reduction.
    #[must_use]
    pub fn with_noise_reduction(mut self, depth_db: f64) -> Self {
        self.reduce_db = Some(depth_db);
        self
    }

    /// Bring weak and strong signals to about the same loudness, for a
    /// listener or a file. Off by default. The squelch measures before it.
    #[must_use]
    pub fn with_auto_level(mut self) -> Self {
        self.auto_level = true;
        self
    }

    pub fn config(&self) -> &ReceiverConfig {
        &self.config
    }

    /// Turn the dial, from the next block on. What is heard then starts a new
    /// span, and the squelch opens anew. An [`AudioLog`] has only the last dial.
    pub fn turn(&mut self, dial_hz: f64) {
        self.config.dial_hz = dial_hz;
        self.turned = true;
    }

    pub fn squelch(&self) -> Option<&Squelch> {
        self.squelch.as_ref()
    }

    /// Audio samples per second, once a capture has been seen that the
    /// passband fits.
    pub fn audio_rate(&self) -> Option<f64> {
        self.rx.as_ref().map(VirtualReceiver::audio_rate)
    }

    /// Audio samples kept so far.
    pub fn audio_written(&self) -> u64 {
        self.written
    }

    /// Runs of continuous audio, in order.
    pub fn spans(&self) -> &[AudioSpan] {
        &self.spans
    }

    /// True when no capture sample was lost and the passband always fit.
    pub fn complete(&self) -> bool {
        !self.lost
    }

    /// Note that the source lost samples before the next block, as a
    /// [`Delivery::Gap`](crate::Delivery) reports for a slow consumer.
    pub fn mark_lost(&mut self) {
        self.break_run(true);
        self.reset_noise();
        if let Some(rx) = &mut self.rx {
            rx.reset();
            self.settle_left = rx.settle_samples();
        }
        if let Some(floor) = &mut self.floor {
            floor.reset();
        }
    }

    fn reset_noise(&mut self) {
        if let Some(blanker) = &mut self.blanker {
            blanker.reset();
        }
        if let Some(reducer) = &mut self.reducer {
            reducer.reset();
        }
        self.held = 0;
        self.tail = 0;
    }

    fn break_run(&mut self, loss: bool) {
        self.need_span = true;
        self.pending_loss |= loss;
        self.lost |= loss;
    }

    fn close(&mut self, at_sample: u64, events: &mut Vec<ListenEvent>) {
        if let Some(sq) = &mut self.squelch {
            if sq.is_open() {
                sq.close();
                events.push(ListenEvent::Closed { at_sample });
            }
        }
    }

    /// Take the last audio out of the noise reducer when the source ends.
    /// Without noise reduction there is none.
    pub fn finish(&mut self, audio: &mut Vec<f32>) {
        let open = self.squelch.as_ref().is_none_or(Squelch::is_open);
        let left = if open { self.held } else { self.tail };
        if let Some(reducer) = &mut self.reducer {
            if !self.need_span && left > 0 {
                self.reduced.clear();
                reducer.process(&vec![0.0; reducer.delay()], &mut self.reduced);
                self.reduced.truncate(left as usize);
                audio.extend_from_slice(&self.reduced);
                self.written += self.reduced.len() as u64;
            }
        }
        self.need_span = true;
        self.reset_noise();
    }

    /// Follow one block; kept audio is appended to `audio`.
    pub fn process_block(
        &mut self,
        block: &Block,
        audio: &mut Vec<f32>,
    ) -> Result<Vec<ListenEvent>, ListenError> {
        let center = block
            .center_hz
            .or(self.center)
            .ok_or(ListenError::UnknownCenter)?;
        let mut events = Vec::new();
        let turned = std::mem::take(&mut self.turned);
        let retune = turned || self.rate != Some(block.sample_rate) || self.center != Some(center);
        if retune {
            if self.rate.is_some() {
                // Audio from two tunings is never joined into one run.
                self.close(block.start_sample, &mut events);
                self.break_run(block.discontinuity);
            }
            self.rate = Some(block.sample_rate);
            self.center = Some(center);
            self.floor = Some(NoiseFloor::new(block.sample_rate));
            self.window_len = ((WINDOW_S * block.sample_rate).round() as u64).max(1);
            self.window_left = self.window_len;
            self.reset_noise();
            self.blanker = self.blank.then(|| NoiseBlanker::new(block.sample_rate));
            match VirtualReceiver::new(self.config, center, block.sample_rate) {
                Ok(mut rx) => {
                    rx.set_auto_level(self.auto_level);
                    self.settle_left = rx.settle_samples();
                    self.reducer = self
                        .reduce_db
                        .map(|db| NoiseReducer::new(rx.audio_rate(), db));
                    self.rx = Some(rx);
                    self.unavailable = false;
                }
                Err(ReceiverError::Settings) => return Err(ListenError::Settings),
                Err(error) => {
                    self.rx = None;
                    self.unavailable = true;
                    self.break_run(true);
                    events.push(ListenEvent::Unavailable {
                        at_sample: block.start_sample,
                        error,
                    });
                }
            }
        } else if block.discontinuity {
            self.close(block.start_sample, &mut events);
            self.mark_lost();
        }
        if self.unavailable {
            self.break_run(true);
            return Ok(events);
        }
        let samples = match &mut self.blanker {
            Some(blanker) => {
                self.blanked.clone_from(&block.samples);
                blanker.process(&mut self.blanked);
                &self.blanked
            }
            None => &block.samples,
        };
        if let Some(floor) = &mut self.floor {
            floor.push(samples);
        }
        let rx = self.rx.as_mut().expect("available");
        let mut pos = 0;
        while pos < samples.len() {
            let settling = self.settle_left > 0;
            let step = if settling {
                self.settle_left
            } else {
                self.window_left
            };
            let take = step.min((samples.len() - pos) as u64) as usize;
            self.chunk.clear();
            rx.process(&samples[pos..pos + take], &mut self.chunk);
            let start = pos;
            pos += take;
            if settling {
                self.settle_left -= take as u64;
                if self.settle_left == 0 {
                    rx.take_power();
                }
                continue;
            }
            // What the reducer held before this chunk is what comes out first.
            let held = self.held;
            if let Some(reducer) = &mut self.reducer {
                self.reduced.clear();
                reducer.process(&self.chunk, &mut self.reduced);
                self.held += self.chunk.len() as u64;
                self.held -= self.reduced.len() as u64;
                std::mem::swap(&mut self.chunk, &mut self.reduced);
            }
            let open = self.squelch.as_ref().is_none_or(Squelch::is_open);
            if !open {
                self.chunk.truncate(self.tail as usize);
                self.tail -= self.chunk.len() as u64;
            }
            if !self.chunk.is_empty() {
                if self.need_span {
                    let delay = self.blanker.as_ref().map_or(0, NoiseBlanker::delay) as i128;
                    let start = start as i128 - delay - i128::from(held) * rx.decimation() as i128;
                    let offset_ns = (start as f64 * 1e9 / block.sample_rate).round() as i128;
                    self.spans.push(AudioSpan {
                        audio_sample: self.written,
                        source_sample: (i128::from(block.start_sample) + start).max(0) as u64,
                        utc_ns: block.utc_ns.map(|t| t + offset_ns),
                        after_loss: std::mem::take(&mut self.pending_loss),
                    });
                    self.need_span = false;
                }
                audio.extend_from_slice(&self.chunk);
                self.written += self.chunk.len() as u64;
            }
            if !open && self.tail == 0 {
                self.need_span = true;
            }
            self.window_left -= take as u64;
            if self.window_left > 0 {
                continue;
            }
            self.window_left = self.window_len;
            let at_sample = block.start_sample + pos as u64;
            let power = rx.take_power();
            let Some(sq) = &mut self.squelch else {
                continue;
            };
            let snr = power.and_then(|p| {
                self.floor
                    .as_ref()
                    .and_then(|f| f.snr_db(p, rx.noise_bandwidth_hz()))
            });
            match sq.update(snr) {
                Some(true) => events.push(ListenEvent::Opened {
                    at_sample,
                    snr_db: snr.unwrap_or(f64::NAN),
                }),
                Some(false) => {
                    self.tail = self.held;
                    self.need_span = self.tail == 0;
                    events.push(ListenEvent::Closed { at_sample });
                }
                None => {}
            }
        }
        Ok(events)
    }
}

/// The sidecar that places a recorded audio file in time.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioLog {
    pub audio_rate: u32,
    pub config: ReceiverConfig,
    pub squelch: Option<Squelch>,
    pub samples: u64,
    pub complete: bool,
    /// Impulses were silenced before the receiver.
    pub blanker: bool,
    /// Most noise reduction applied, dB.
    pub noise_reduction_db: Option<f64>,
    /// Weak and strong signals were brought to the same loudness.
    pub auto_level: bool,
    pub spans: Vec<AudioSpan>,
}

impl AudioLog {
    /// Describe what `listener` kept, written at `audio_rate`.
    pub fn from_listener(listener: &Listener, audio_rate: u32) -> Self {
        Self {
            audio_rate,
            config: listener.config,
            squelch: listener.squelch,
            samples: listener.written,
            complete: listener.complete(),
            blanker: listener.blank,
            noise_reduction_db: listener.reduce_db,
            auto_level: listener.auto_level,
            spans: listener.spans.clone(),
        }
    }

    /// The sidecar as JSON, format `fathomsdr-audio` version 1.
    pub fn to_json(&self) -> String {
        let (mode, extra) = match self.config.demod {
            Demod::Am => ("am", Value::Null),
            Demod::Fm { deviation_hz } => ("fm", json!({ "deviation_hz": deviation_hz })),
            Demod::Usb => ("usb", Value::Null),
            Demod::Lsb => ("lsb", Value::Null),
            Demod::Cw { pitch_hz } => ("cw", json!({ "pitch_hz": pitch_hz })),
        };
        let mut receiver = json!({
            "dial_hz": self.config.dial_hz,
            "bandwidth_hz": self.config.bandwidth_hz,
            "mode": mode,
        });
        if let Value::Object(extra) = extra {
            receiver.as_object_mut().expect("object").extend(extra);
        }
        let squelch = self.squelch.map_or(
            Value::Null,
            |s| json!({ "open_db": s.open_db, "close_db": s.close_db }),
        );
        let spans: Vec<Value> = self
            .spans
            .iter()
            .map(|s| {
                json!({
                    "audio_sample": s.audio_sample,
                    "source_sample": s.source_sample,
                    "utc": s.utc_ns.and_then(format_utc),
                    "after_loss": s.after_loss,
                })
            })
            .collect();
        let doc = json!({
            "format": "fathomsdr-audio",
            "version": 1,
            "audio_rate": self.audio_rate,
            "samples": self.samples,
            "complete": self.complete,
            "receiver": receiver,
            "squelch": squelch,
            "blanker": self.blanker,
            "noise_reduction_db": self.noise_reduction_db,
            "auto_level": self.auto_level,
            "spans": spans,
        });
        let mut text = serde_json::to_string_pretty(&doc).expect("plain JSON");
        text.push('\n');
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Iq;

    const RATE: f64 = 24_000.0;
    const CENTER: f64 = 7_100_000.0;

    fn config() -> ReceiverConfig {
        ReceiverConfig {
            dial_hz: 7_106_000.0,
            bandwidth_hz: 3_000.0,
            demod: Demod::Am,
            audio_rate_hz: 8_000.0,
        }
    }

    /// Deterministic noise plus, between `on` and `off` seconds, an AM
    /// carrier 6 kHz above the centre.
    fn samples(start: u64, len: usize, on: f64, off: f64) -> Vec<Iq> {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64 ^ start;
        let mut noise = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 40) as f32 / (1u64 << 24) as f32 - 0.5
        };
        (0..len)
            .map(|i| {
                let n = (start + i as u64) as f64;
                let t = n / RATE;
                let mut s = [noise() * 0.02, noise() * 0.02];
                if (on..off).contains(&t) {
                    let phase = std::f64::consts::TAU * 6_000.0 * t;
                    let env = 0.3 * (1.0 + 0.5 * (std::f64::consts::TAU * 400.0 * t).sin());
                    s[0] += (env * phase.cos()) as f32;
                    s[1] += (env * phase.sin()) as f32;
                }
                s
            })
            .collect()
    }

    fn block(start: u64, len: usize, center: f64, discontinuity: bool) -> Block {
        Block {
            epoch: 0,
            start_sample: start,
            center_hz: Some(center),
            sample_rate: RATE,
            utc_ns: Some(1_767_225_600_000_000_000 + (start as f64 * 1e9 / RATE) as i128),
            gain_db: None,
            discontinuity,
            clipped: 0,
            samples: samples(start, len, 0.5, 1.2),
        }
    }

    fn run(listener: &mut Listener, blocks: &[Block]) -> (Vec<f32>, Vec<ListenEvent>) {
        let mut audio = Vec::new();
        let mut events = Vec::new();
        for b in blocks {
            events.extend(listener.process_block(b, &mut audio).unwrap());
        }
        (audio, events)
    }

    fn two_seconds() -> Vec<Block> {
        (0..20)
            .map(|i| block(i * 2400, 2400, CENTER, false))
            .collect()
    }

    #[test]
    fn ungated_keeps_everything_after_settling() {
        let mut l = Listener::new(config(), None);
        let (audio, events) = run(&mut l, &two_seconds());
        assert!(events.is_empty());
        assert_eq!(l.audio_rate(), Some(8000.0));
        // Two seconds at 8 kHz, less the filter settling time.
        assert!((15_000..16_000).contains(&audio.len()), "{}", audio.len());
        assert_eq!(l.audio_written(), audio.len() as u64);
        assert_eq!(l.spans().len(), 1);
        assert!(!l.spans()[0].after_loss);
        assert!(l.complete());
    }

    #[test]
    fn squelch_keeps_only_the_signal() {
        let mut l = Listener::new(config(), Some(Squelch::new(8.0, 5.0)));
        let (audio, events) = run(&mut l, &two_seconds());
        let opened: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                ListenEvent::Opened { at_sample, .. } => Some(*at_sample as f64 / RATE),
                _ => None,
            })
            .collect();
        let closed: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                ListenEvent::Closed { at_sample } => Some(*at_sample as f64 / RATE),
                _ => None,
            })
            .collect();
        assert_eq!(opened.len(), 1, "{events:?}");
        assert_eq!(closed.len(), 1, "{events:?}");
        // The carrier starts at 0.5 s; the noise floor is first measured
        // about 0.68 s into the capture, after 16 spectrum frames.
        assert!((0.5..0.7).contains(&opened[0]), "{opened:?}");
        assert!((1.2..1.3).contains(&closed[0]), "{closed:?}");
        // About 0.7 s of audio, starting with the run's span.
        let secs = audio.len() as f64 / 8000.0;
        assert!((0.5..0.75).contains(&secs), "{secs}");
        assert_eq!(l.spans().len(), 1);
        let span = &l.spans()[0];
        assert_eq!(span.audio_sample, 0);
        assert!((0.5..0.7).contains(&(span.source_sample as f64 / RATE)));
        assert_eq!(
            span.utc_ns,
            Some(1_767_225_600_000_000_000 + (span.source_sample as f64 * 1e9 / RATE) as i128)
        );
        assert!(l.complete());
    }

    #[test]
    fn noise_reduction_keeps_the_audio_in_place() {
        // Depth 0 changes nothing, so every kept sample must match the
        // plain receiver's audio at the place its span gives.
        let mut l = Listener::new(config(), None);
        let (plain, _) = run(&mut l, &two_seconds());
        let origin = l.spans()[0].source_sample;
        for squelch in [None, Some(Squelch::new(8.0, 5.0))] {
            let mut gated = Listener::new(config(), squelch);
            let (reference, _) = run(&mut gated, &two_seconds());
            let mut l = Listener::new(config(), squelch).with_noise_reduction(0.0);
            let (mut audio, _) = run(&mut l, &two_seconds());
            l.finish(&mut audio);
            assert_eq!(l.audio_written(), audio.len() as u64);
            assert_eq!(l.spans().len(), 1);
            let span = &l.spans()[0];
            assert_eq!(
                span.utc_ns,
                Some(
                    1_767_225_600_000_000_000
                        + (span.source_sample as f64 * 1e9 / RATE).round() as i128
                )
            );
            let at = ((span.source_sample - origin) / 3) as usize;
            for (i, (a, b)) in audio.iter().zip(&plain[at..]).enumerate() {
                assert!((a - b).abs() < 1e-5, "{i}: {a} {b}");
            }
            // It ends where the plain recording ends.
            let end = |l: &Listener| l.spans()[0].source_sample + 3 * l.audio_written();
            assert_eq!(end(&l), end(&gated));
            assert!(audio.len() >= reference.len());
        }
    }

    #[test]
    fn blanker_removes_clicks_from_the_audio() {
        let clean = two_seconds();
        let mut hit = clean.clone();
        for b in &mut hit {
            for at in (100..2_400).step_by(600) {
                b.samples[at][0] += 5.0;
            }
        }
        let audio = |blocks: &[Block], blank: bool| {
            let mut l = Listener::new(config(), None);
            if blank {
                l = l.with_blanker();
            }
            let audio = run(&mut l, blocks).0;
            (audio, l.spans()[0].source_sample as usize / 3)
        };
        let (quiet, from) = audio(&clean, false);
        // Compared after the blanker has learned, by the place each span
        // gives.
        let error = |(got, at): (Vec<f32>, usize)| -> f32 {
            let pairs = got[from - at..].iter().zip(&quiet).skip(400);
            pairs.map(|(a, b)| (a - b).powi(2)).sum()
        };
        let off = error(audio(&hit, false));
        let on = error(audio(&hit, true));
        assert!(on < off / 20.0, "{on} vs {off}");
    }

    #[test]
    fn same_audio_every_time() {
        let a = run(
            &mut Listener::new(config(), Some(Squelch::new(8.0, 5.0))),
            &two_seconds(),
        );
        let b = run(
            &mut Listener::new(config(), Some(Squelch::new(8.0, 5.0))),
            &two_seconds(),
        );
        assert_eq!(a, b);
    }

    #[test]
    fn loss_starts_a_marked_span() {
        let mut l = Listener::new(config(), None);
        let mut blocks = two_seconds();
        blocks[10].discontinuity = true;
        run(&mut l, &blocks);
        assert_eq!(l.spans().len(), 2);
        assert!(!l.spans()[0].after_loss);
        assert!(l.spans()[1].after_loss);
        assert!(l.spans()[1].source_sample >= 24_000);
        assert!(!l.complete());

        let mut l = Listener::new(config(), None);
        let blocks = two_seconds();
        run(&mut l, &blocks[..5]);
        l.mark_lost();
        run(&mut l, &blocks[5..]);
        assert_eq!(l.spans().len(), 2);
        assert!(l.spans()[1].after_loss);
        assert!(!l.complete());
    }

    #[test]
    fn retune_out_of_range_is_reported_once_and_not_recorded() {
        let mut l = Listener::new(config(), None);
        let mut blocks = two_seconds();
        for b in &mut blocks[5..10] {
            b.center_hz = Some(14_074_000.0);
        }
        let (audio, events) = run(&mut l, &blocks);
        let unavailable = events
            .iter()
            .filter(|e| matches!(e, ListenEvent::Unavailable { .. }))
            .count();
        assert_eq!(unavailable, 1, "{events:?}");
        assert_eq!(l.spans().len(), 2);
        assert!(l.spans()[1].after_loss);
        assert!(l.spans()[1].source_sample >= 24_000);
        assert!(!l.complete());
        assert!(audio.len() < 15_000);
    }

    #[test]
    fn untimed_first_block_is_an_error() {
        let mut l = Listener::new(config(), None);
        let mut b = block(0, 100, CENTER, false);
        b.center_hz = None;
        assert_eq!(
            l.process_block(&b, &mut Vec::new()),
            Err(ListenError::UnknownCenter)
        );
    }

    #[test]
    fn sidecar_json() {
        let mut l = Listener::new(config(), Some(Squelch::new(8.0, 5.0)));
        run(&mut l, &two_seconds());
        let log = AudioLog::from_listener(&l, 8000);
        let doc: Value = serde_json::from_str(&log.to_json()).unwrap();
        assert_eq!(doc["format"], "fathomsdr-audio");
        assert_eq!(doc["version"], 1);
        assert_eq!(doc["audio_rate"], 8000);
        assert_eq!(doc["samples"], l.audio_written());
        assert_eq!(doc["complete"], true);
        assert_eq!(doc["receiver"]["mode"], "am");
        assert_eq!(doc["receiver"]["dial_hz"], 7_106_000.0);
        assert_eq!(doc["squelch"]["open_db"], 8.0);
        // Neither changes the audio unless asked.
        assert_eq!(doc["blanker"], false);
        assert_eq!(doc["noise_reduction_db"], Value::Null);
        assert_eq!(doc["spans"][0]["audio_sample"], 0);
        assert!(doc["spans"][0]["utc"]
            .as_str()
            .unwrap()
            .starts_with("2026-01-01T00:00:00.6"));
    }
}
