use serde::{Deserialize, Serialize};

/// PCM sample rate in hertz. Zero is not a rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SampleRate(u32);

impl SampleRate {
    /// Narrow digital audio.
    pub const HZ_8K: Self = Self(8_000);
    /// Typical SSB sound-card rate for weak-signal decoders.
    pub const HZ_12K: Self = Self(12_000);
    /// Device rate. DSP resamples down from here.
    pub const HZ_48K: Self = Self(48_000);

    /// `hz` when it is not zero.
    #[must_use]
    pub const fn new(hz: u32) -> Option<Self> {
        if hz == 0 {
            None
        } else {
            Some(Self(hz))
        }
    }

    /// Hertz.
    #[must_use]
    pub const fn hz(self) -> u32 {
        self.0
    }
}

/// One-producer, one-consumer audio path.
///
/// The audio callback and the DSP thread both hold a shared reference.
/// Implementations must not allocate or lock inside `push_samples` or
/// `pop_samples`.
pub trait AudioRingBuffer {
    /// Copy as many samples as fit. Returns how many were stored.
    fn push_samples(&self, samples: &[f32]) -> usize;

    /// Copy available samples into `out`. Returns how many were written.
    /// A short read means the ring is empty, not that playback underran.
    fn pop_samples(&self, out: &mut [f32]) -> usize;

    /// Slot count. Fixed after construction.
    fn capacity(&self) -> usize;

    /// Samples stored. Approximate if called from a thread that is neither
    /// the producer nor the consumer.
    fn len(&self) -> usize;

    /// Whether [`len`](Self::len) is zero.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
