//! Audio waiting for the live decoder.
//!
//! A reader thread pushes samples as they arrive, so the sound card, pipe or
//! socket never backs up. The decoder takes everything queued at once and
//! hands it to the monitor in one push, which rescans once per push: when a
//! rescan takes longer, the next push simply carries more audio. If the
//! decoder still falls more than [`LiveQueue::max_behind_sec`] behind, the
//! oldest audio is dropped so spots never describe audio from long ago.
//!
//! Each block is stamped with the dial and tune in effect when it arrived,
//! so audio heard before a retune is decoded against the old dial even when
//! the decoder reaches it after the retune. Around a retune the audio is
//! uncertain for a moment either way: the dial is read about once a second,
//! and audio from before the change can still be on its way. The first
//! [`LiveQueue::settle_sec`] after a change is skipped, and the decoder is
//! told to forget the same span before it.

use std::collections::VecDeque;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fathom_core::Tune;
use parking_lot::{Condvar, Mutex};

use crate::recent::Recent;

/// Default limit on undecoded audio, in seconds.
pub const MAX_BEHIND_SEC: f32 = 2.0;
/// Default span around a retune that is not decoded, in seconds.
pub const SETTLE_SEC: f32 = 1.5;

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

/// The dial and tune audio was heard on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub dial_khz: f64,
    pub tune: Tune,
}

impl Heard {
    pub(crate) fn same(&self, other: &Self) -> bool {
        (self.dial_khz - other.dial_khz).abs() <= 1e-4 && self.tune == other.tune
    }
}

/// A run of audio heard on one dial.
#[derive(Debug)]
pub struct Segment {
    pub heard: Heard,
    pub i: Vec<f32>,
    /// Empty for real audio.
    pub q: Vec<f32>,
    /// The first audio after a retune (and its settle time).
    pub retuned: bool,
}

/// Audio taken from the queue in one go.
#[derive(Debug, Default)]
pub struct Taken {
    pub segments: Vec<Segment>,
    /// Samples dropped since the last take, before the first segment.
    pub dropped: u64,
}

impl Taken {
    #[must_use]
    pub fn samples(&self) -> usize {
        self.segments.iter().map(|segment| segment.i.len()).sum()
    }
}

#[derive(Default)]
struct Inner {
    segments: VecDeque<Segment>,
    queued: usize,
    last: Option<Heard>,
    /// Samples still to skip after the last retune.
    settle_left: usize,
    /// The next audio kept starts a segment marked `retuned`.
    retune_pending: bool,
    dropped_pending: u64,
    dropped_total: u64,
    retunes: u64,
    closed: bool,
}

/// Lag figures for health reports.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LagStats {
    /// Undecoded audio right now, in seconds.
    pub behind_sec: f32,
    /// Audio dropped since the queue started, in seconds.
    pub dropped_sec: f32,
    /// Decode time over audio time for recent pushes. Above 1.0 the decoder
    /// cannot keep up and audio is being dropped.
    pub load: f32,
    /// Retunes seen in the audio stream.
    pub retunes: u64,
    /// Time the last block of queued audio took to decode, in milliseconds.
    pub block_ms: f32,
    /// The same, averaged over recent blocks.
    pub block_ms_avg: f32,
    /// Audio in the last block, in seconds.
    pub block_sec: f32,
    /// The slowest block over about the last ten seconds of audio, in
    /// milliseconds: the blocks that end in a rescan.
    pub block_ms_peak: f32,
    /// Channels the decoder followed after the last block.
    pub channels: usize,
}

/// Decode figures for recent blocks.
#[derive(Clone, Debug, Default)]
struct Decoded {
    /// (audio seconds, milliseconds) of recent blocks.
    recent: VecDeque<(f32, f32)>,
    load: f32,
    block_ms: f32,
    block_ms_avg: f32,
    block_sec: f32,
    channels: usize,
}

pub struct LiveQueue {
    rate: u32,
    max_behind: usize,
    settle: usize,
    inner: Mutex<Inner>,
    ready: Condvar,
    decoded: Mutex<Decoded>,
    recent: Option<Recent>,
}

impl LiveQueue {
    #[must_use]
    pub fn new(rate: u32, max_behind_sec: f32) -> Self {
        let rate = rate.max(1);
        let max_behind = (f64::from(rate) * f64::from(max_behind_sec.max(0.1))) as usize;
        Self {
            rate,
            max_behind,
            settle: (f64::from(rate) * f64::from(SETTLE_SEC)) as usize,
            inner: Mutex::new(Inner::default()),
            ready: Condvar::new(),
            decoded: Mutex::new(Decoded::default()),
            recent: None,
        }
    }

    /// Also keep the audio for a replay, before anything is skipped or
    /// dropped.
    #[must_use]
    pub fn with_recent(mut self, recent: Recent) -> Self {
        self.recent = Some(recent);
        self
    }

    /// The audio kept for a replay.
    #[must_use]
    pub fn recent(&self) -> Option<&Recent> {
        self.recent.as_ref()
    }

    /// Change the span skipped around a retune.
    #[must_use]
    pub fn with_settle_sec(mut self, settle_sec: f32) -> Self {
        self.settle = (f64::from(self.rate) * f64::from(settle_sec.max(0.0))) as usize;
        self
    }

    #[must_use]
    pub fn max_behind_sec(&self) -> f32 {
        self.max_behind as f32 / self.rate as f32
    }

    #[must_use]
    pub fn settle_sec(&self) -> f32 {
        self.settle as f32 / self.rate as f32
    }

    /// Queue real audio heard on `heard`.
    pub fn push_real(&self, heard: Heard, samples: &[f32]) {
        self.push(heard, samples, None);
    }

    /// Queue complex baseband heard on `heard`.
    pub fn push_iq(&self, heard: Heard, i: &[f32], q: &[f32]) {
        let n = i.len().min(q.len());
        self.push(heard, &i[..n], Some(&q[..n]));
    }

    fn push(&self, heard: Heard, mut i: &[f32], mut q: Option<&[f32]>) {
        if let Some(recent) = &self.recent {
            recent.push(heard, i, q, unix_ms());
        }
        let mut inner = self.inner.lock();
        if inner.last.is_some_and(|last| !last.same(&heard)) {
            inner.settle_left = self.settle;
            inner.retune_pending = true;
            inner.retunes += 1;
        }
        inner.last = Some(heard);
        let skip = inner.settle_left.min(i.len());
        inner.settle_left -= skip;
        i = &i[skip..];
        q = q.map(|q| &q[skip.min(q.len())..]);
        if i.is_empty() {
            return;
        }
        let retuned = std::mem::take(&mut inner.retune_pending);
        let joins = !retuned
            && inner
                .segments
                .back()
                .is_some_and(|tail| tail.heard.same(&heard));
        if joins {
            let tail = inner.segments.back_mut().expect("tail");
            tail.i.extend_from_slice(i);
            if let Some(q) = q {
                tail.q.extend_from_slice(q);
            }
        } else {
            inner.segments.push_back(Segment {
                heard,
                i: i.to_vec(),
                q: q.map(<[f32]>::to_vec).unwrap_or_default(),
                retuned,
            });
        }
        inner.queued += i.len();
        let mut over = inner.queued.saturating_sub(self.max_behind);
        while over > 0 {
            let Some(head) = inner.segments.front_mut() else {
                break;
            };
            let cut = over.min(head.i.len());
            head.i.drain(..cut);
            let q_cut = cut.min(head.q.len());
            head.q.drain(..q_cut);
            if head.i.is_empty() {
                inner.segments.pop_front();
            }
            inner.queued -= cut;
            inner.dropped_pending += cut as u64;
            inner.dropped_total += cut as u64;
            over -= cut;
        }
        drop(inner);
        self.ready.notify_one();
    }

    /// The source lost `samples` before the audio queued next. The decoder
    /// is told not to read across the hole, however short.
    pub fn note_lost(&self, samples: u64) {
        if let Some(recent) = &self.recent {
            recent.note_lost(samples);
        }
        let mut inner = self.inner.lock();
        inner.dropped_pending += samples.max(1);
        inner.dropped_total += samples;
    }

    /// No more audio is coming. A waiting [`take`](Self::take) returns what
    /// is left, then `None`.
    pub fn close(&self) {
        self.inner.lock().closed = true;
        self.ready.notify_all();
    }

    /// Everything queued, waiting up to `wait` for audio to arrive. `None`
    /// when the queue was closed and is empty, or nothing arrived in time.
    pub fn take(&self, wait: Duration) -> Option<Taken> {
        let deadline = Instant::now() + wait;
        let mut inner = self.inner.lock();
        while inner.segments.is_empty() {
            if inner.closed {
                return None;
            }
            if self.ready.wait_until(&mut inner, deadline).timed_out() && inner.segments.is_empty()
            {
                return None;
            }
        }
        inner.queued = 0;
        Some(Taken {
            segments: inner.segments.drain(..).collect(),
            dropped: std::mem::take(&mut inner.dropped_pending),
        })
    }

    /// Whether the reader has closed the queue.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.inner.lock().closed
    }

    /// Record how long decoding a block of `samples` took, and how many
    /// channels the decoder followed after it.
    pub fn note_decode(&self, samples: usize, took: Duration, channels: usize) {
        if samples == 0 {
            return;
        }
        let audio = samples as f32 / self.rate as f32;
        let ratio = took.as_secs_f32() / audio;
        let ms = took.as_secs_f32() * 1000.0;
        let mut decoded = self.decoded.lock();
        // About the last ten seconds of audio.
        let weight = (audio / 10.0).min(1.0);
        let blend = |old: f32, new: f32| {
            if old == 0.0 {
                new
            } else {
                old * (1.0 - weight) + new * weight
            }
        };
        decoded.load = blend(decoded.load, ratio);
        decoded.block_ms_avg = blend(decoded.block_ms_avg, ms);
        decoded.block_ms = ms;
        decoded.block_sec = audio;
        decoded.channels = channels;
        decoded.recent.push_back((audio, ms));
        let mut kept: f32 = decoded.recent.iter().map(|(sec, _)| sec).sum();
        while kept - decoded.recent.front().map_or(0.0, |(sec, _)| *sec) >= 10.0 {
            if let Some((sec, _)) = decoded.recent.pop_front() {
                kept -= sec;
            }
        }
    }

    #[must_use]
    pub fn stats(&self) -> LagStats {
        let inner = self.inner.lock();
        let decoded = self.decoded.lock();
        let peak = decoded
            .recent
            .iter()
            .map(|(_, ms)| *ms)
            .fold(0.0f32, f32::max);
        LagStats {
            behind_sec: inner.queued as f32 / self.rate as f32,
            dropped_sec: inner.dropped_total as f32 / self.rate as f32,
            load: decoded.load,
            retunes: inner.retunes,
            block_ms: decoded.block_ms,
            block_ms_avg: decoded.block_ms_avg,
            block_sec: decoded.block_sec,
            block_ms_peak: peak,
            channels: decoded.channels,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(dial_khz: f64) -> Heard {
        Heard {
            dial_khz,
            tune: Tune::cw_audio(),
        }
    }

    fn all_i(taken: &Taken) -> Vec<f32> {
        taken
            .segments
            .iter()
            .flat_map(|s| s.i.iter().copied())
            .collect()
    }

    #[test]
    fn a_take_returns_everything_queued() {
        let queue = LiveQueue::new(1000, 2.0);
        queue.push_real(on(7000.0), &[0.1; 300]);
        queue.push_real(on(7000.0), &[0.2; 200]);
        let taken = queue.take(Duration::ZERO).expect("audio");
        assert_eq!(taken.segments.len(), 1);
        assert_eq!(taken.samples(), 500);
        assert!(taken.segments[0].q.is_empty());
        assert!(!taken.segments[0].retuned);
        assert_eq!(taken.dropped, 0);
        assert!(queue.take(Duration::ZERO).is_none());
    }

    #[test]
    fn the_oldest_audio_goes_when_the_decoder_falls_behind() {
        let queue = LiveQueue::new(1000, 2.0);
        for k in 0..5 {
            queue.push_real(on(7000.0), &[k as f32; 1000]);
        }
        let stats = queue.stats();
        assert!((stats.behind_sec - 2.0).abs() < 1e-6);
        assert!((stats.dropped_sec - 3.0).abs() < 1e-6);
        let taken = queue.take(Duration::ZERO).expect("audio");
        let audio = all_i(&taken);
        assert_eq!(audio.len(), 2000);
        assert_eq!(taken.dropped, 3000);
        // The newest two seconds are the ones kept.
        assert_eq!(audio[0], 3.0);
        assert_eq!(audio[1999], 4.0);
        assert_eq!(queue.stats().behind_sec, 0.0);
        queue.push_real(on(7000.0), &[9.0; 10]);
        assert_eq!(queue.take(Duration::ZERO).expect("audio").dropped, 0);
    }

    #[test]
    fn iq_drops_both_halves_together() {
        let queue = LiveQueue::new(100, 1.0);
        queue.push_iq(on(7000.0), &[1.0; 150], &[2.0; 150]);
        let taken = queue.take(Duration::ZERO).expect("audio");
        assert_eq!(taken.segments[0].i.len(), 100);
        assert_eq!(taken.segments[0].q.len(), 100);
        assert_eq!(taken.dropped, 50);
    }

    #[test]
    fn a_hole_in_the_source_reaches_the_decoder() {
        let queue = LiveQueue::new(1000, 2.0);
        queue.note_lost(0);
        queue.push_iq(on(7000.0), &[1.0; 100], &[1.0; 100]);
        assert_eq!(queue.take(Duration::ZERO).expect("audio").dropped, 1);
        queue.note_lost(500);
        queue.push_iq(on(7000.0), &[1.0; 100], &[1.0; 100]);
        assert_eq!(queue.take(Duration::ZERO).expect("audio").dropped, 500);
        assert!((queue.stats().dropped_sec - 0.5).abs() < 1e-6);
    }

    #[test]
    fn audio_keeps_the_dial_it_was_heard_on() {
        let queue = LiveQueue::new(1000, 10.0).with_settle_sec(0.5);
        queue.push_real(on(28_019.0), &[1.0; 800]);
        // The dial moves while that audio is still queued.
        queue.push_real(on(28_030.0), &[2.0; 300]);
        queue.push_real(on(28_030.0), &[3.0; 400]);
        let taken = queue.take(Duration::ZERO).expect("audio");
        assert_eq!(taken.segments.len(), 2);
        let (old, new) = (&taken.segments[0], &taken.segments[1]);
        assert_eq!(old.heard.dial_khz, 28_019.0);
        assert_eq!(old.i.len(), 800);
        assert!(!old.retuned);
        // The first half second on the new dial is skipped.
        assert_eq!(new.heard.dial_khz, 28_030.0);
        assert!(new.retuned);
        assert_eq!(new.i.len(), 200);
        assert!(new.i.iter().all(|&x| x == 3.0));
        assert_eq!(queue.stats().retunes, 1);
    }

    #[test]
    fn a_mode_change_is_a_retune_too() {
        let queue = LiveQueue::new(1000, 10.0).with_settle_sec(0.1);
        queue.push_real(on(7_023.5), &[1.0; 500]);
        let mut lsb = on(7_023.5);
        lsb.tune.sideband = fathom_core::Sideband::Lsb;
        queue.push_real(lsb, &[2.0; 500]);
        let taken = queue.take(Duration::ZERO).expect("audio");
        assert_eq!(taken.segments.len(), 2);
        assert!(taken.segments[1].retuned);
        assert_eq!(taken.segments[1].i.len(), 400);
    }

    #[test]
    fn a_closed_queue_hands_over_what_is_left() {
        let queue = std::sync::Arc::new(LiveQueue::new(1000, 2.0));
        let reader = {
            let queue = queue.clone();
            std::thread::spawn(move || {
                queue.push_real(on(7000.0), &[0.5; 100]);
                queue.close();
            })
        };
        reader.join().unwrap();
        assert_eq!(
            queue.take(Duration::from_secs(1)).expect("audio").samples(),
            100
        );
        assert!(queue.take(Duration::from_secs(1)).is_none());
        assert!(queue.is_closed());
    }

    #[test]
    fn load_follows_recent_decode_times() {
        let queue = LiveQueue::new(1000, 2.0);
        queue.note_decode(1000, Duration::from_millis(500), 3);
        let stats = queue.stats();
        assert!((stats.load - 0.5).abs() < 1e-3);
        assert!((stats.block_ms - 500.0).abs() < 1e-3);
        assert!((stats.block_sec - 1.0).abs() < 1e-6);
        assert_eq!(stats.channels, 3);
        for _ in 0..50 {
            queue.note_decode(1000, Duration::from_millis(1500), 5);
        }
        let stats = queue.stats();
        assert!(stats.load > 1.4);
        assert!(stats.block_ms_avg > 1400.0);
        assert_eq!(stats.channels, 5);
        assert!((stats.block_ms_peak - 1500.0).abs() < 1e-3);
        // A slow block leaves the peak once ten seconds of audio follow it.
        queue.note_decode(1000, Duration::from_millis(3000), 5);
        assert!((queue.stats().block_ms_peak - 3000.0).abs() < 1e-3);
        for _ in 0..10 {
            queue.note_decode(1000, Duration::from_millis(100), 5);
        }
        assert!((queue.stats().block_ms_peak - 100.0).abs() < 1e-3);
    }
}
