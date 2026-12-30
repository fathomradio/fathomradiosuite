// SPDX-License-Identifier: GPL-2.0-or-later

#![deny(unsafe_op_in_unsafe_fn)]

//! Sound card capture and playback.
//!
//! A [`Capture`] hands out mono samples at the device's rate as they
//! arrive, and a [`Playback`] plays mono samples. Both block, so each
//! runs on its own thread in the runtime. Samples are `f32` in -1 to 1.
//!
//! # Devices
//!
//! On Linux, devices are ALSA PCM names. ALSA is loaded when a device is
//! opened, so building FathomModem needs no audio library and a machine
//! without one can still run the simulator. The usual names:
//!
//! - `default`: the desktop's sound server. On a current desktop this is
//!   PipeWire, through its ALSA plugin; on older ones PulseAudio.
//! - `pipewire`, `pulse`, `jack`: a sound server by name, where its ALSA
//!   plugin is installed.
//! - `plughw:CARD=Device,DEV=0`: a card directly, past any sound server.
//!   ALSA converts the sample format and channel count.
//!
//! [`devices`] lists what ALSA knows.
//!
//! On macOS (Core Audio) and Windows (WASAPI), devices come from the
//! suite's shared `fathom-audio`. `default` is the system default device,
//! and any other name is a device name as [`devices`] lists it. The device
//! runs at its own rate, which the opened stream reports, and a
//! multichannel device is mixed to mono on input and fed the same sample
//! on every channel on output. The device callback only pushes into or
//! pops from a lock-free ring.
//!
//! On every system, `stream:NAME` is an input: the receive stream with that
//! name, which another Fathom program on this computer offers. It has its
//! own rate.
//!
//! [`fake`] holds devices for tests: an audio cable between two stations
//! that runs against the wall clock, a silent input, and a recorder.

use std::io;
use std::time::Duration;

#[cfg(target_os = "linux")]
mod alsa;
pub mod fake;
#[cfg(any(test, not(target_os = "linux")))]
mod lost;
#[cfg(not(target_os = "linux"))]
mod shared;
mod stream;

/// Where audio comes from: a sound card input or a receive stream.
pub trait Capture: Send {
    /// Sample rate in hertz.
    fn rate(&self) -> u32;

    /// Wait for the next samples and write them to the start of `out`.
    /// Returns how many were written: none when a receive stream is quiet
    /// for a while, so that the caller can stop.
    ///
    /// # Errors
    ///
    /// [`io::ErrorKind::Interrupted`] if samples were lost before this
    /// call; the next call goes on. Any other error if the device fails or
    /// goes away.
    fn read(&mut self, out: &mut [f32]) -> io::Result<usize>;
}

/// Where audio goes: a sound card output.
pub trait Playback: Send {
    /// Sample rate in hertz.
    fn rate(&self) -> u32;

    /// Queue `samples` to play, waiting while the device's buffer is
    /// full.
    ///
    /// # Errors
    ///
    /// If the device fails or goes away.
    fn write(&mut self, samples: &[f32]) -> io::Result<()>;

    /// Wait until everything written so far has been played.
    ///
    /// # Errors
    ///
    /// If the device fails or goes away.
    fn drain(&mut self) -> io::Result<()>;
}

/// A device that can be opened by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    /// Name to open it by.
    pub name: String,
    /// What the system says it is.
    pub description: String,
    /// Whether it records.
    pub input: bool,
    /// Whether it plays.
    pub output: bool,
}

/// How a device is opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceConfig {
    /// Device name, such as `default`.
    pub name: String,
    /// Sample rate in hertz. 48000 suits nearly every card; the modem
    /// converts to its own rate.
    pub rate: u32,
    /// How much audio the device buffers. Longer survives a busy system
    /// better and adds delay to each change between sending and
    /// receiving.
    pub latency: Duration,
}

impl DeviceConfig {
    /// `name` at 48000 Hz with 100 ms of buffering.
    #[must_use]
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            rate: 48_000,
            latency: Duration::from_millis(100),
        }
    }
}

/// Whether `name` names a receive stream, which only receives.
#[must_use]
pub fn is_stream(name: &str) -> bool {
    name.starts_with(stream::PREFIX)
}

/// The receive streams with audio that run on this computer now.
#[must_use]
pub fn streams() -> Vec<DeviceInfo> {
    stream::devices()
}

/// Every device the system lists. Empty where there is no sound card
/// support.
///
/// # Errors
///
/// If the audio system cannot be loaded or asked.
pub fn devices() -> io::Result<Vec<DeviceInfo>> {
    #[cfg(target_os = "linux")]
    {
        alsa::devices()
    }
    #[cfg(not(target_os = "linux"))]
    {
        shared::devices()
    }
}

/// Open a sound card input, or a receive stream.
///
/// # Errors
///
/// If no such stream runs, the device cannot be opened at that rate, or there is no sound
/// card support on this system.
pub fn open_capture(config: &DeviceConfig) -> io::Result<Box<dyn Capture>> {
    if let Some(name) = config.name.strip_prefix(stream::PREFIX) {
        return Ok(Box::new(stream::StreamCapture::open(name)?));
    }
    #[cfg(target_os = "linux")]
    {
        Ok(Box::new(alsa::Pcm::open(config, alsa::Direction::Capture)?))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Ok(Box::new(shared::SharedCapture::open(config)?))
    }
}

/// Open a sound card output.
///
/// # Errors
///
/// If the device cannot be opened at that rate, or there is no sound
/// card support on this system.
pub fn open_playback(config: &DeviceConfig) -> io::Result<Box<dyn Playback>> {
    if is_stream(&config.name) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a receive stream cannot be played to; choose the card with --audio-out",
        ));
    }
    #[cfg(target_os = "linux")]
    {
        Ok(Box::new(alsa::Pcm::open(
            config,
            alsa::Direction::Playback,
        )?))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Ok(Box::new(shared::SharedPlayback::open(config)?))
    }
}
