// SPDX-License-Identifier: MIT

//! `cpal` capture and playback. The stream callback only moves samples
//! through an [`SpscRing`](crate::SpscRing).

use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};
use thiserror::Error;

use crate::SpscRing;

/// Which direction a device runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Samples from the radio or the sound card into the ring.
    Input,
    /// Samples from the ring out to the sound card.
    Output,
}

/// A sound device the host reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDevice {
    /// Name reported by the host.
    pub name: String,
    /// Direction this description was listed for.
    pub direction: Direction,
}

/// Opening a stream failed, or the host has no matching device.
#[derive(Debug, Error)]
pub enum AudioError {
    /// The host backend could not be asked for devices.
    #[error("audio host: {0}")]
    Host(String),
    /// No device matched the request.
    #[error("audio device: {0}")]
    Device(String),
    /// The device's sample format is not f32, i16, or u16.
    #[error("unsupported sample format {0}")]
    Format(String),
    /// The backend refused to build or start the stream.
    #[error("audio stream: {0}")]
    Stream(String),
}

/// A running stream. Dropping it stops the device callback.
pub struct AudioStream {
    stream: Stream,
}

/// Rate and layout reported by the host for a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamFormat {
    /// Name reported by the host.
    pub device: String,
    /// Capture or playback.
    pub direction: Direction,
    /// Frames per second.
    pub sample_rate_hz: u32,
    /// Channels in one frame.
    pub channels: u16,
    /// Host sample format, such as `f32`.
    pub sample_format: String,
}

impl AudioStream {
    /// Pause the callback.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Stream`] when the backend refuses.
    pub fn pause(&self) -> Result<(), AudioError> {
        self.stream
            .pause()
            .map_err(|err| AudioError::Stream(err.to_string()))
    }

    /// Resume the callback.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Stream`] when the backend refuses.
    pub fn play(&self) -> Result<(), AudioError> {
        self.stream
            .play()
            .map_err(|err| AudioError::Stream(err.to_string()))
    }
}

/// Push `samples` into `ring`. This is the whole capture callback.
#[must_use]
pub fn capture_into(ring: &SpscRing<f32>, samples: &[f32]) -> usize {
    ring.push_slice(samples)
}

/// Pop into `out` and fill the rest with silence. This is the whole playback callback.
#[must_use]
pub fn render_from(ring: &SpscRing<f32>, out: &mut [f32]) -> usize {
    let n = ring.pop_slice(out);
    out[n..].fill(0.0);
    n
}

/// Input devices on the default host.
///
/// # Errors
///
/// Returns [`AudioError`] when the host cannot list devices.
pub fn input_devices() -> Result<Vec<AudioDevice>, AudioError> {
    list(Direction::Input)
}

/// Output devices on the default host.
///
/// # Errors
///
/// Returns [`AudioError`] when the host cannot list devices.
pub fn output_devices() -> Result<Vec<AudioDevice>, AudioError> {
    list(Direction::Output)
}

fn list(direction: Direction) -> Result<Vec<AudioDevice>, AudioError> {
    let host = cpal::default_host();
    let devices = match direction {
        Direction::Input => host.input_devices(),
        Direction::Output => host.output_devices(),
    }
    .map_err(|err| AudioError::Host(err.to_string()))?;
    let mut out = Vec::new();
    for device in devices {
        let name = device.name().unwrap_or_else(|_| "audio device".to_string());
        out.push(AudioDevice { name, direction });
    }
    Ok(out)
}

/// Open the default input, or the named one, and push f32 samples into `ring`.
///
/// Samples that do not fit are dropped. The callback allocates nothing.
///
/// # Errors
///
/// Returns [`AudioError`] when the device or the format cannot be opened.
pub fn open_input(name: Option<&str>, ring: Arc<SpscRing<f32>>) -> Result<AudioStream, AudioError> {
    let device = find(Direction::Input, name)?;
    let supported = device
        .default_input_config()
        .map_err(|err| AudioError::Device(err.to_string()))?;
    let format = supported.sample_format();
    let config: StreamConfig = supported.into();
    let stream = match format {
        SampleFormat::F32 => build_input::<f32, _>(&device, &config, move |data| {
            let _ = capture_into(&ring, data);
        })?,
        SampleFormat::I16 => build_input::<i16, _>(&device, &config, move |data| {
            push_converted(&ring, data, |sample| {
                f32::from(sample) / f32::from(i16::MAX)
            });
        })?,
        SampleFormat::U16 => build_input::<u16, _>(&device, &config, move |data| {
            push_converted(&ring, data, |sample| {
                (f32::from(sample) / f32::from(u16::MAX)) * 2.0 - 1.0
            });
        })?,
        other => return Err(AudioError::Format(other.to_string())),
    };
    stream
        .play()
        .map_err(|err| AudioError::Stream(err.to_string()))?;
    Ok(AudioStream { stream })
}

/// Open the default output, or the named one, and play f32 samples from `ring`.
///
/// Missing samples are silence. The callback allocates nothing.
///
/// # Errors
///
/// Returns [`AudioError`] when the device or the format cannot be opened.
pub fn open_output(
    name: Option<&str>,
    ring: Arc<SpscRing<f32>>,
) -> Result<AudioStream, AudioError> {
    let device = find(Direction::Output, name)?;
    let supported = device
        .default_output_config()
        .map_err(|err| AudioError::Device(err.to_string()))?;
    let format = supported.sample_format();
    let config: StreamConfig = supported.into();
    let stream = match format {
        SampleFormat::F32 => build_output::<f32, _>(&device, &config, move |data| {
            let _ = render_from(&ring, data);
        })?,
        SampleFormat::I16 => build_output::<i16, _>(&device, &config, move |data| {
            pull_converted(&ring, data, |sample| (sample * f32::from(i16::MAX)) as i16);
        })?,
        SampleFormat::U16 => build_output::<u16, _>(&device, &config, move |data| {
            pull_converted(&ring, data, |sample| {
                ((sample.clamp(-1.0, 1.0) + 1.0) * 0.5 * f32::from(u16::MAX)) as u16
            });
        })?,
        other => return Err(AudioError::Format(other.to_string())),
    };
    stream
        .play()
        .map_err(|err| AudioError::Stream(err.to_string()))?;
    Ok(AudioStream { stream })
}

/// Format of the default input, or of the named input.
///
/// # Errors
///
/// Returns [`AudioError`] when the host cannot describe the device.
pub fn input_format(name: Option<&str>) -> Result<StreamFormat, AudioError> {
    describe(Direction::Input, name)
}

/// Format of the default output, or of the named output.
///
/// # Errors
///
/// Returns [`AudioError`] when the host cannot describe the device.
pub fn output_format(name: Option<&str>) -> Result<StreamFormat, AudioError> {
    describe(Direction::Output, name)
}

fn describe(direction: Direction, name: Option<&str>) -> Result<StreamFormat, AudioError> {
    let device = find(direction, name)?;
    let device_name = device.name().unwrap_or_else(|_| "audio device".to_string());
    let supported = match direction {
        Direction::Input => device.default_input_config(),
        Direction::Output => device.default_output_config(),
    }
    .map_err(|err| AudioError::Device(err.to_string()))?;
    Ok(StreamFormat {
        device: device_name,
        direction,
        sample_rate_hz: supported.sample_rate().0,
        channels: supported.channels(),
        sample_format: supported.sample_format().to_string(),
    })
}

fn find(direction: Direction, name: Option<&str>) -> Result<cpal::Device, AudioError> {
    let host = cpal::default_host();
    if let Some(name) = name {
        let devices = match direction {
            Direction::Input => host.input_devices(),
            Direction::Output => host.output_devices(),
        }
        .map_err(|err| AudioError::Host(err.to_string()))?;
        for device in devices {
            if device.name().ok().as_deref() == Some(name) {
                return Ok(device);
            }
        }
        return Err(AudioError::Device(format!("no device named {name}")));
    }
    match direction {
        Direction::Input => host.default_input_device(),
        Direction::Output => host.default_output_device(),
    }
    .ok_or_else(|| AudioError::Device("no default device".into()))
}

fn push_converted<T>(ring: &SpscRing<f32>, data: &[T], convert: impl Fn(T) -> f32)
where
    T: Copy,
{
    let mut buf = [0.0_f32; 256];
    for chunk in data.chunks(buf.len()) {
        for (slot, sample) in buf.iter_mut().zip(chunk) {
            *slot = convert(*sample);
        }
        let _ = ring.push_slice(&buf[..chunk.len()]);
    }
}

fn pull_converted<T>(ring: &SpscRing<f32>, data: &mut [T], convert: impl Fn(f32) -> T) {
    let mut buf = [0.0_f32; 256];
    for chunk in data.chunks_mut(buf.len()) {
        let n = ring.pop_slice(&mut buf[..chunk.len()]);
        buf[n..chunk.len()].fill(0.0);
        for (slot, sample) in chunk.iter_mut().zip(buf) {
            *slot = convert(sample);
        }
    }
}

fn build_input<T, F>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut on_data: F,
) -> Result<Stream, AudioError>
where
    T: cpal::SizedSample,
    F: FnMut(&[T]) + Send + 'static,
{
    device
        .build_input_stream(
            config,
            move |data, _| on_data(data),
            |err| {
                let _ = err;
            },
            None,
        )
        .map_err(|err| AudioError::Stream(err.to_string()))
}

fn build_output<T, F>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut on_data: F,
) -> Result<Stream, AudioError>
where
    T: cpal::SizedSample,
    F: FnMut(&mut [T]) + Send + 'static,
{
    device
        .build_output_stream(
            config,
            move |data, _| on_data(data),
            |err| {
                let _ = err;
            },
            None,
        )
        .map_err(|err| AudioError::Stream(err.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_callback_only_moves_samples() {
        let ring = SpscRing::new(8);
        assert_eq!(capture_into(&ring, &[0.25, -0.5, 0.75]), 3);
        let mut out = [1.0; 4];
        assert_eq!(render_from(&ring, &mut out), 3);
        assert_eq!(&out[..3], &[0.25, -0.5, 0.75]);
        assert_eq!(out[3], 0.0);
    }

    #[test]
    fn listing_devices_does_not_panic_without_a_card() {
        match input_devices() {
            Ok(devices) => {
                assert!(devices
                    .iter()
                    .all(|device| device.direction == Direction::Input));
            }
            Err(err) => {
                let _ = err;
            }
        }
    }
}
