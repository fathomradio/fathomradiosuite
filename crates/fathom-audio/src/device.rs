// SPDX-License-Identifier: MIT

//! `cpal` capture and playback. The stream callback only moves samples
//! through an [`SpscRing`](crate::SpscRing).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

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
    format: StreamFormat,
    health: Arc<Health>,
}

/// A handle on a stream's drop count and fault that another thread can hold.
/// The stream itself may not be `Send` on every platform; this is.
#[derive(Clone)]
pub struct StreamHealth(Arc<Health>);

impl StreamHealth {
    /// Mono samples that did not fit the ring since the stream opened.
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.0.dropped.load(Ordering::Relaxed)
    }

    /// The error the backend last reported, such as a device that was
    /// unplugged. A stream with a fault has usually stopped delivering
    /// samples; open it again.
    #[must_use]
    pub fn fault(&self) -> Option<String> {
        self.0
            .fault
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

/// What the callbacks report without taking a lock in the data path.
#[derive(Default)]
struct Health {
    /// Samples that did not fit the ring. Counted in the data callback with
    /// an atomic add.
    dropped: AtomicU64,
    /// The backend's last error. Set from the error callback, which is not
    /// the real-time data callback.
    fault: Mutex<Option<String>>,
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
    /// The rate, channels and sample format the stream opened with.
    #[must_use]
    pub fn format(&self) -> &StreamFormat {
        &self.format
    }

    /// Mono samples that did not fit the ring since the stream opened.
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.health().dropped()
    }

    /// The error the backend last reported. See [`StreamHealth::fault`].
    #[must_use]
    pub fn fault(&self) -> Option<String> {
        self.health().fault()
    }

    /// A handle on [`Self::dropped`] and [`Self::fault`] for another thread.
    #[must_use]
    pub fn health(&self) -> StreamHealth {
        StreamHealth(Arc::clone(&self.health))
    }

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

/// Open the default input, or the named one, and push mono f32 samples into `ring`.
///
/// The ring runs at the device's rate ([`input_format`]). A device with more
/// than one channel is averaged to one sample per frame. Samples that do not
/// fit are dropped and counted ([`AudioStream::dropped`]). The callback
/// allocates nothing.
///
/// # Errors
///
/// Returns [`AudioError`] when the device or the format cannot be opened.
pub fn open_input(name: Option<&str>, ring: Arc<SpscRing<f32>>) -> Result<AudioStream, AudioError> {
    open_input_at(name, None, ring)
}

/// [`open_input`] at `sample_rate_hz`, when given, instead of the device's
/// default rate. The device must offer that rate; it is not resampled.
///
/// # Errors
///
/// Returns [`AudioError::Format`] when the device does not offer the rate,
/// and [`AudioError`] when the device or the format cannot be opened.
pub fn open_input_at(
    name: Option<&str>,
    sample_rate_hz: Option<u32>,
    ring: Arc<SpscRing<f32>>,
) -> Result<AudioStream, AudioError> {
    let device = find(Direction::Input, name)?;
    let device_name = device.name().unwrap_or_else(|_| "audio device".to_string());
    let supported = match sample_rate_hz.filter(|rate| *rate > 0) {
        Some(rate) => input_config_at(&device, &device_name, rate)?,
        None => device
            .default_input_config()
            .map_err(|err| AudioError::Device(err.to_string()))?,
    };
    let sample_format = supported.sample_format();
    let config: StreamConfig = supported.into();
    let channels = usize::from(config.channels.max(1));
    let health = Arc::new(Health::default());
    let counted = {
        let health = Arc::clone(&health);
        move |wanted: usize, stored: usize| {
            if stored < wanted {
                health
                    .dropped
                    .fetch_add((wanted - stored) as u64, Ordering::Relaxed);
            }
        }
    };
    let frames = move |len: usize| len / channels;
    let stream = match sample_format {
        SampleFormat::F32 => build_input::<f32, _>(&device, &config, &health, move |data| {
            counted(
                frames(data.len()),
                capture_frames(&ring, data, channels, |sample| sample),
            );
        })?,
        SampleFormat::I16 => build_input::<i16, _>(&device, &config, &health, move |data| {
            let stored = capture_frames(&ring, data, channels, |sample| {
                f32::from(sample) / f32::from(i16::MAX)
            });
            counted(frames(data.len()), stored);
        })?,
        SampleFormat::U16 => build_input::<u16, _>(&device, &config, &health, move |data| {
            let stored = capture_frames(&ring, data, channels, |sample| {
                (f32::from(sample) / f32::from(u16::MAX)) * 2.0 - 1.0
            });
            counted(frames(data.len()), stored);
        })?,
        other => return Err(AudioError::Format(other.to_string())),
    };
    stream
        .play()
        .map_err(|err| AudioError::Stream(err.to_string()))?;
    Ok(AudioStream {
        stream,
        format: StreamFormat {
            device: device_name,
            direction: Direction::Input,
            sample_rate_hz: config.sample_rate.0,
            channels: config.channels,
            sample_format: sample_format.to_string(),
        },
        health,
    })
}

/// The device's input configuration at `rate`, if any range offers it.
fn input_config_at(
    device: &cpal::Device,
    device_name: &str,
    rate: u32,
) -> Result<cpal::SupportedStreamConfig, AudioError> {
    let ranges = device
        .supported_input_configs()
        .map_err(|err| AudioError::Device(err.to_string()))?;
    ranges
        .filter(|range| (range.min_sample_rate().0..=range.max_sample_rate().0).contains(&rate))
        .filter_map(|range| format_rank(range.sample_format()).map(|rank| (rank, range)))
        .min_by_key(|(rank, range)| (*rank, range.channels()))
        .map(|(_, range)| range.with_sample_rate(cpal::SampleRate(rate)))
        .ok_or_else(|| {
            AudioError::Format(format!(
                "{rate} Hz is not offered in f32, i16 or u16 by {device_name}"
            ))
        })
}

/// The formats the callbacks read, best first. Others are skipped.
fn format_rank(format: SampleFormat) -> Option<u8> {
    match format {
        SampleFormat::F32 => Some(0),
        SampleFormat::I16 => Some(1),
        SampleFormat::U16 => Some(2),
        _ => None,
    }
}

/// Open the default output, or the named one, and play mono f32 samples from `ring`.
///
/// The ring runs at the device's rate ([`output_format`]). Each sample is
/// written to every channel of its frame. Missing samples are silence. The callback allocates nothing.
///
/// # Errors
///
/// Returns [`AudioError`] when the device or the format cannot be opened.
pub fn open_output(
    name: Option<&str>,
    ring: Arc<SpscRing<f32>>,
) -> Result<AudioStream, AudioError> {
    let device = find(Direction::Output, name)?;
    let device_name = device.name().unwrap_or_else(|_| "audio device".to_string());
    let supported = device
        .default_output_config()
        .map_err(|err| AudioError::Device(err.to_string()))?;
    let format = supported.sample_format();
    let config: StreamConfig = supported.into();
    let channels = usize::from(config.channels.max(1));
    let health = Arc::new(Health::default());
    let stream = match format {
        SampleFormat::F32 => build_output::<f32, _>(&device, &config, &health, move |data| {
            let _ = render_frames(&ring, data, channels, |sample| sample);
        })?,
        SampleFormat::I16 => build_output::<i16, _>(&device, &config, &health, move |data| {
            let _ = render_frames(&ring, data, channels, |sample| {
                (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16
            });
        })?,
        SampleFormat::U16 => build_output::<u16, _>(&device, &config, &health, move |data| {
            let _ = render_frames(&ring, data, channels, |sample| {
                ((sample.clamp(-1.0, 1.0) + 1.0) * 0.5 * f32::from(u16::MAX)) as u16
            });
        })?,
        other => return Err(AudioError::Format(other.to_string())),
    };
    stream
        .play()
        .map_err(|err| AudioError::Stream(err.to_string()))?;
    Ok(AudioStream {
        stream,
        format: StreamFormat {
            device: device_name,
            direction: Direction::Output,
            sample_rate_hz: config.sample_rate.0,
            channels: config.channels,
            sample_format: format.to_string(),
        },
        health,
    })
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

/// Average each frame of `channels` interleaved samples to one mono sample and
/// push it into `ring`. Returns how many mono samples were stored. A trailing
/// partial frame is ignored. Allocates nothing.
#[must_use]
pub fn capture_frames<T: Copy>(
    ring: &SpscRing<f32>,
    data: &[T],
    channels: usize,
    convert: impl Fn(T) -> f32,
) -> usize {
    let channels = channels.max(1);
    let scale = 1.0 / channels as f32;
    let mut buf = [0.0_f32; 256];
    let mut stored = 0;
    for block in data.chunks(buf.len() * channels) {
        let mut n = 0;
        for frame in block.chunks_exact(channels) {
            buf[n] = frame.iter().map(|&sample| convert(sample)).sum::<f32>() * scale;
            n += 1;
        }
        stored += ring.push_slice(&buf[..n]);
    }
    stored
}

/// Pop one mono sample per frame from `ring` and write it to every one of
/// `channels` interleaved channels. Frames with no sample are silence.
/// Returns how many mono samples were available. Allocates nothing.
#[must_use]
pub fn render_frames<T: Copy>(
    ring: &SpscRing<f32>,
    data: &mut [T],
    channels: usize,
    convert: impl Fn(f32) -> T,
) -> usize {
    let channels = channels.max(1);
    let mut buf = [0.0_f32; 256];
    let mut played = 0;
    for block in data.chunks_mut(buf.len() * channels) {
        let frames = block.len() / channels;
        let n = ring.pop_slice(&mut buf[..frames]);
        buf[n..frames].fill(0.0);
        played += n;
        for (frame, &sample) in block.chunks_mut(channels).zip(&buf[..frames]) {
            frame.fill(convert(sample));
        }
        // A trailing partial frame is silence.
        let whole = frames * channels;
        block[whole..].fill(convert(0.0));
    }
    played
}

fn build_input<T, F>(
    device: &cpal::Device,
    config: &StreamConfig,
    health: &Arc<Health>,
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
            error_callback(health),
            None,
        )
        .map_err(|err| AudioError::Stream(err.to_string()))
}

fn build_output<T, F>(
    device: &cpal::Device,
    config: &StreamConfig,
    health: &Arc<Health>,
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
            error_callback(health),
            None,
        )
        .map_err(|err| AudioError::Stream(err.to_string()))
}

/// Keep the backend's last error for [`AudioStream::fault`].
fn error_callback(health: &Arc<Health>) -> impl FnMut(cpal::StreamError) + Send + 'static {
    let health = Arc::clone(health);
    move |err| {
        *health
            .fault
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(err.to_string());
    }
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
    fn stereo_capture_is_averaged_to_mono() {
        let ring = SpscRing::new(8);
        let stereo = [0.5_f32, 0.25, -1.0, 1.0, 0.75, 0.25, 0.9];
        assert_eq!(capture_frames(&ring, &stereo, 2, |sample| sample), 3);
        let mut out = [9.0; 4];
        assert_eq!(ring.pop_slice(&mut out), 3);
        assert_eq!(&out[..3], &[0.375, 0.0, 0.5]);
    }

    #[test]
    fn mono_playback_fills_every_channel() {
        let ring = SpscRing::new(8);
        assert_eq!(ring.push_slice(&[0.5, -0.5]), 2);
        let mut out = [1.0_f32; 7];
        assert_eq!(render_frames(&ring, &mut out, 2, |sample| sample), 2);
        assert_eq!(out, [0.5, 0.5, -0.5, -0.5, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn integer_formats_convert_per_frame() {
        let ring = SpscRing::new(8);
        let data = [i16::MAX, i16::MAX, 0, 0];
        assert_eq!(
            capture_frames(&ring, &data, 2, |sample| f32::from(sample)
                / f32::from(i16::MAX)),
            2
        );
        assert_eq!(ring.pop(), Some(1.0));
        assert_eq!(ring.pop(), Some(0.0));
        assert_eq!(ring.push_slice(&[1.0]), 1);
        let mut out = [7_i16; 3];
        let played = render_frames(&ring, &mut out, 3, |sample| {
            (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16
        });
        assert_eq!(played, 1);
        assert_eq!(out, [i16::MAX; 3]);
    }

    #[test]
    fn a_long_block_crosses_the_scratch_buffer() {
        let ring = SpscRing::new(1024);
        let data: Vec<f32> = (0..600).flat_map(|i| [i as f32, i as f32]).collect();
        assert_eq!(capture_frames(&ring, &data, 2, |sample| sample), 600);
        let mut out = vec![0.0; 600];
        assert_eq!(ring.pop_slice(&mut out), 600);
        assert!(out.iter().enumerate().all(|(i, &v)| v == i as f32));
    }

    #[test]
    fn readable_formats_rank_best_first() {
        assert_eq!(format_rank(SampleFormat::F32), Some(0));
        assert!(format_rank(SampleFormat::I16) < format_rank(SampleFormat::U16));
        assert_eq!(format_rank(SampleFormat::I8), None);
    }

    #[test]
    fn an_error_is_kept_as_the_fault() {
        let health = Arc::new(Health::default());
        let mut report = error_callback(&health);
        report(cpal::StreamError::DeviceNotAvailable);
        let fault = StreamHealth(health).fault().unwrap();
        assert!(fault.contains("no longer available"), "{fault}");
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
