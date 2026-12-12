//! Audio waiting for the live decoder.
//!
//! A reader thread pushes samples as they arrive, so the sound card, pipe or
//! socket never backs up. The decoder takes everything queued at once and
//! hands it to the monitor in one push, which rescans once per push: when a
//! rescan takes longer, the next push simply carries more audio. If the
//! decoder still falls more than [`LiveQueue::max_behind_sec`] behind, the
//! oldest audio is dropped so spots never describe audio from long ago.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};

/// Default limit on undecoded audio, in seconds.
pub const MAX_BEHIND_SEC: f32 = 2.0;

/// Audio taken from the queue in one go.
#[derive(Debug, Default)]
pub struct Taken {
    pub i: Vec<f32>,
    /// Empty for real audio.
    pub q: Vec<f32>,
    /// Samples dropped since the last take, before the first sample of `i`.
    pub dropped: u64,
}

#[derive(Default)]
struct Inner {
    i: VecDeque<f32>,
    q: VecDeque<f32>,
    dropped_pending: u64,
    dropped_total: u64,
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
}

pub struct LiveQueue {
    rate: u32,
    max_behind: usize,
    inner: Mutex<Inner>,
    ready: Condvar,
    load: Mutex<f32>,
}

impl LiveQueue {
    #[must_use]
    pub fn new(rate: u32, max_behind_sec: f32) -> Self {
        let max_behind = (f64::from(rate.max(1)) * f64::from(max_behind_sec.max(0.1))) as usize;
        Self {
            rate: rate.max(1),
            max_behind,
            inner: Mutex::new(Inner::default()),
            ready: Condvar::new(),
            load: Mutex::new(0.0),
        }
    }

    #[must_use]
    pub fn max_behind_sec(&self) -> f32 {
        self.max_behind as f32 / self.rate as f32
    }

    /// Queue real audio.
    pub fn push_real(&self, samples: &[f32]) {
        self.push(samples, None);
    }

    /// Queue complex baseband.
    pub fn push_iq(&self, i: &[f32], q: &[f32]) {
        let n = i.len().min(q.len());
        self.push(&i[..n], Some(&q[..n]));
    }

    fn push(&self, i: &[f32], q: Option<&[f32]>) {
        if i.is_empty() {
            return;
        }
        let mut inner = self.inner.lock();
        inner.i.extend(i.iter().copied());
        if let Some(q) = q {
            inner.q.extend(q.iter().copied());
        }
        let over = inner.i.len().saturating_sub(self.max_behind);
        if over > 0 {
            inner.i.drain(..over);
            let q_over = over.min(inner.q.len());
            inner.q.drain(..q_over);
            inner.dropped_pending += over as u64;
            inner.dropped_total += over as u64;
        }
        drop(inner);
        self.ready.notify_one();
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
        while inner.i.is_empty() {
            if inner.closed {
                return None;
            }
            if self.ready.wait_until(&mut inner, deadline).timed_out() && inner.i.is_empty() {
                return None;
            }
        }
        let taken = Taken {
            i: inner.i.drain(..).collect(),
            q: inner.q.drain(..).collect(),
            dropped: std::mem::take(&mut inner.dropped_pending),
        };
        Some(taken)
    }

    /// Whether the reader has closed the queue.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.inner.lock().closed
    }

    /// Record how long decoding `samples` took.
    pub fn note_decode(&self, samples: usize, took: Duration) {
        if samples == 0 {
            return;
        }
        let audio = samples as f32 / self.rate as f32;
        let ratio = took.as_secs_f32() / audio;
        let mut load = self.load.lock();
        // About the last ten seconds of audio.
        let weight = (audio / 10.0).min(1.0);
        *load = if *load == 0.0 {
            ratio
        } else {
            *load * (1.0 - weight) + ratio * weight
        };
    }

    #[must_use]
    pub fn stats(&self) -> LagStats {
        let inner = self.inner.lock();
        LagStats {
            behind_sec: inner.i.len() as f32 / self.rate as f32,
            dropped_sec: inner.dropped_total as f32 / self.rate as f32,
            load: *self.load.lock(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_take_returns_everything_queued() {
        let queue = LiveQueue::new(1000, 2.0);
        queue.push_real(&[0.1; 300]);
        queue.push_real(&[0.2; 200]);
        let taken = queue.take(Duration::ZERO).expect("audio");
        assert_eq!(taken.i.len(), 500);
        assert!(taken.q.is_empty());
        assert_eq!(taken.dropped, 0);
        assert!(queue.take(Duration::ZERO).is_none());
    }

    #[test]
    fn the_oldest_audio_goes_when_the_decoder_falls_behind() {
        let queue = LiveQueue::new(1000, 2.0);
        for k in 0..5 {
            queue.push_real(&[k as f32; 1000]);
        }
        let stats = queue.stats();
        assert!((stats.behind_sec - 2.0).abs() < 1e-6);
        assert!((stats.dropped_sec - 3.0).abs() < 1e-6);
        let taken = queue.take(Duration::ZERO).expect("audio");
        assert_eq!(taken.i.len(), 2000);
        assert_eq!(taken.dropped, 3000);
        // The newest two seconds are the ones kept.
        assert_eq!(taken.i[0], 3.0);
        assert_eq!(taken.i[1999], 4.0);
        queue.push_real(&[9.0; 10]);
        assert_eq!(queue.take(Duration::ZERO).expect("audio").dropped, 0);
    }

    #[test]
    fn iq_drops_both_halves_together() {
        let queue = LiveQueue::new(100, 1.0);
        queue.push_iq(&[1.0; 150], &[2.0; 150]);
        let taken = queue.take(Duration::ZERO).expect("audio");
        assert_eq!(taken.i.len(), 100);
        assert_eq!(taken.q.len(), 100);
        assert_eq!(taken.dropped, 50);
    }

    #[test]
    fn a_closed_queue_hands_over_what_is_left() {
        let queue = std::sync::Arc::new(LiveQueue::new(1000, 2.0));
        let reader = {
            let queue = queue.clone();
            std::thread::spawn(move || {
                queue.push_real(&[0.5; 100]);
                queue.close();
            })
        };
        reader.join().unwrap();
        assert_eq!(
            queue.take(Duration::from_secs(1)).expect("audio").i.len(),
            100
        );
        assert!(queue.take(Duration::from_secs(1)).is_none());
        assert!(queue.is_closed());
    }

    #[test]
    fn load_follows_recent_decode_times() {
        let queue = LiveQueue::new(1000, 2.0);
        queue.note_decode(1000, Duration::from_millis(500));
        assert!((queue.stats().load - 0.5).abs() < 1e-3);
        for _ in 0..50 {
            queue.note_decode(1000, Duration::from_millis(1500));
        }
        assert!(queue.stats().load > 1.4);
    }
}
