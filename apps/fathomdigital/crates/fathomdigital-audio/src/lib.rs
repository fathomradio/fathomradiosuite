//! Real-time audio boundary.
//!
//! The rings are the shared [`fathom_audio::SpscRing`]. Device streams come
//! from [`fathom_audio`] as well: [`fathom_audio::open_input`] and
//! [`fathom_audio::open_output`] run a `cpal` callback that only pushes or
//! pops a ring.
//!
//! The capture callback calls [`AudioPipeline::push_capture`] and returns.
//! The playback callback calls [`AudioPipeline::pop_playback`] and returns.
//! The DSP thread is the other end of each ring.

#![deny(unsafe_code)]

mod pipeline;

pub use fathom_audio::{
    input_devices, input_gain, open_input, open_output, output_devices, set_input_gain, InputGain,
};
pub use fathom_audio::{AudioError, AudioStream, SpscRing};
pub use pipeline::AudioPipeline;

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
