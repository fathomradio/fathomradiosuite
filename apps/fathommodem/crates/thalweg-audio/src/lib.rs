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
//! opened, so building Thalweg needs no audio library and a machine
//! without one can still run the simulator. The usual names:
//!
//! - `default`: the desktop's sound server. On a current desktop this is
//!   PipeWire, through its ALSA plugin; on older ones PulseAudio.
//! - `pipewire`, `pulse`, `jack`: a sound server by name, where its ALSA
//!   plugin is installed.
//! - `plughw:CARD=Device,DEV=0`: a card directly, past any sound server.
//!   ALSA converts the sample format and channel count.
//!
//! [`devices`] lists what ALSA knows. Sound card support on macOS (Core
//! Audio) and Windows (WASAPI) is not built yet; opening a device there
//! returns [`std::io::ErrorKind::Unsupported`].
//!
//! [`fake`] holds devices for tests: an audio cable between two stations
//! that runs against the wall clock, a silent input, and a recorder.

use std::io;
use std::time::Duration;

#[cfg(target_os = "linux")]
mod alsa;
pub mod fake;

/// Where audio comes from: a sound card input.
pub trait Capture: Send {
    /// Sample rate in hertz.
    fn rate(&self) -> u32;

    /// Wait for the next samples and write them to the start of `out`.
    /// Returns how many were written, at least one unless `out` is
    /// empty.
    ///
    /// # Errors
    ///
    /// If the device fails or goes away.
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
        Ok(Vec::new())
    }
}

/// Open a sound card input.
///
/// # Errors
///
/// If the device cannot be opened at that rate, or there is no sound
/// card support on this system.
pub fn open_capture(config: &DeviceConfig) -> io::Result<Box<dyn Capture>> {
    #[cfg(target_os = "linux")]
    {
        Ok(Box::new(alsa::Pcm::open(config, alsa::Direction::Capture)?))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err(unsupported(config))
    }
}

/// Open a sound card output.
///
/// # Errors
///
/// If the device cannot be opened at that rate, or there is no sound
/// card support on this system.
pub fn open_playback(config: &DeviceConfig) -> io::Result<Box<dyn Playback>> {
    #[cfg(target_os = "linux")]
    {
        Ok(Box::new(alsa::Pcm::open(
            config,
            alsa::Direction::Playback,
        )?))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err(unsupported(config))
    }
}

#[cfg(not(target_os = "linux"))]
fn unsupported(config: &DeviceConfig) -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        format!(
            "cannot open {}: sound card support on this system is not built yet",
            config.name
        ),
    )
}
