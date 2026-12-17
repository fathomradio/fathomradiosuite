use std::sync::atomic::{AtomicU64, Ordering};

use fathomdigital_core::AudioRingBuffer;

use crate::SpscRing;

/// Capture ring plus playback ring, with the counters the audio thread owns.
///
/// The capture callback only calls [`push_capture`](Self::push_capture).
/// If the ring is full, the new samples that do not fit are dropped and
/// `capture_overruns` increases by one. The playback callback only calls
/// [`pop_playback`](Self::pop_playback). A short read is filled with silence
/// and counted as an underrun. The DSP thread uses [`capture`](Self::capture)
/// and [`playback`](Self::playback) directly, where a short pop just means
/// no new audio yet.
pub struct AudioPipeline {
    capture: SpscRing<f32>,
    playback: SpscRing<f32>,
    capture_overruns: AtomicU64,
    playback_underruns: AtomicU64,
}

impl AudioPipeline {
    /// Both rings hold at least the requested number of samples.
    #[must_use]
    pub fn new(capture_samples: usize, playback_samples: usize) -> Self {
        Self {
            capture: SpscRing::new(capture_samples),
            playback: SpscRing::new(playback_samples),
            capture_overruns: AtomicU64::new(0),
            playback_underruns: AtomicU64::new(0),
        }
    }

    /// Ring the DSP thread reads.
    #[must_use]
    pub fn capture(&self) -> &SpscRing<f32> {
        &self.capture
    }

    /// Ring the DSP thread writes.
    #[must_use]
    pub fn playback(&self) -> &SpscRing<f32> {
        &self.playback
    }

    /// Audio-thread capture push. Returns how many samples were stored.
    #[must_use]
    pub fn push_capture(&self, samples: &[f32]) -> usize {
        let n = self.capture.push_samples(samples);
        if n < samples.len() {
            self.capture_overruns.fetch_add(1, Ordering::Relaxed);
        }
        n
    }

    /// Audio-thread playback pop. Fills any missing tail with silence.
    /// Returns how many real samples were available.
    #[must_use]
    pub fn pop_playback(&self, out: &mut [f32]) -> usize {
        let n = self.playback.pop_samples(out);
        if n < out.len() {
            out[n..].fill(0.0);
            self.playback_underruns.fetch_add(1, Ordering::Relaxed);
        }
        n
    }

    /// Times the capture ring refused a full block.
    #[must_use]
    pub fn capture_overruns(&self) -> u64 {
        self.capture_overruns.load(Ordering::Relaxed)
    }

    /// Times the playback callback had to play silence.
    #[must_use]
    pub fn playback_underruns(&self) -> u64 {
        self.playback_underruns.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrun_and_underrun_are_counted_on_the_audio_side_only() {
        let pipe = AudioPipeline::new(4, 4);
        assert_eq!(pipe.push_capture(&[1.0, 2.0, 3.0, 4.0, 5.0]), 4);
        assert_eq!(pipe.capture_overruns(), 1);
        let mut heard = [1.0; 4];
        assert_eq!(pipe.pop_playback(&mut heard), 0);
        assert_eq!(heard, [0.0; 4]);
        assert_eq!(pipe.playback_underruns(), 1);

        let mut dsp = [0.0; 4];
        assert_eq!(pipe.capture().pop_slice(&mut dsp), 4);
        assert_eq!(dsp, [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(pipe.playback_underruns(), 1);
    }
}
