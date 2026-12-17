//! Real-time audio boundary.
//!
//! The capture callback calls [`AudioPipeline::push_capture`] and returns.
//! The playback callback calls [`AudioPipeline::pop_playback`] and returns.
//! The DSP thread is the other end of each ring. Device backends (the
//! sound-server clients) are not linked in this scaffold; they will call
//! these two methods and nothing else in the callback.

#![deny(unsafe_code)]

mod pipeline;
mod ring;

pub use pipeline::AudioPipeline;
pub use ring::SpscRing;

use fathomdigital_core::SampleRate;

/// Power-of-two ring capacity that holds about `latency_ms` of `rate`.
#[must_use]
pub fn samples_for(rate: SampleRate, latency_ms: u32) -> usize {
    let samples = u64::from(rate.hz()) * u64::from(latency_ms) / 1_000;
    usize::try_from(samples.max(2))
        .unwrap_or(usize::MAX)
        .next_power_of_two()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latency_rounds_up_to_a_power_of_two() {
        assert_eq!(samples_for(SampleRate::HZ_48K, 100), 8_192);
        assert_eq!(samples_for(SampleRate::HZ_8K, 0), 2);
    }
}
