// SPDX-License-Identifier: MIT

#![deny(unsafe_code)]

//! Audio capture and playback for the Fathom suite.
//!
//! [`SpscRing`] is the only structure the audio callback touches. That
//! callback pushes or pops samples. It does not take a lock, allocate, or
//! decode. [`device`] opens a `cpal` stream around the ring.

pub mod device;
mod ring;

pub use device::{
    capture_frames, capture_into, input_devices, input_format, open_input, open_input_at,
    open_output, output_devices, output_format, render_frames, render_from, AudioDevice,
    AudioError, AudioStream, Direction, StreamFormat, StreamHealth,
};
pub use ring::SpscRing;
