// SPDX-License-Identifier: GPL-2.0-or-later

#![deny(unsafe_code)]

//! Audio capture and playback for the Fathom suite.
//!
//! [`SpscRing`] is the only structure the audio callback touches. That
//! callback pushes or pops samples. It does not take a lock, allocate, or
//! decode. [`device`] opens a `cpal` stream around the ring. On Linux the
//! `alsa-direct` feature adds `direct`, which reads a card through `plughw`
//! without resampling on a reader thread driven by [`capture_loop`].

pub mod capture_loop;
pub mod device;
#[cfg(all(target_os = "linux", feature = "alsa-direct"))]
pub mod direct;
mod gain;
mod ring;

pub use device::{
    capture_frames, capture_into, capture_iq_frames, describe_input, device_label, hosts,
    input_devices, input_devices_on, input_format, input_rates, open_input, open_input_at,
    open_input_with, open_output, open_output_pairs, output_devices, output_devices_on,
    output_format, rates_offered, render_frames, render_from, render_pairs, AudioDevice,
    AudioError, AudioHost, AudioStream, Direction, FaultKind, InputChannels, InputDetails,
    InputOptions, SoundServer, Stall, StallLimits, StallWatch, StreamFault, StreamFormat,
    StreamHealth,
};
pub use gain::{input_gain, set_input_gain, InputGain};
pub use ring::SpscRing;
