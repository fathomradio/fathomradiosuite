// SPDX-License-Identifier: GPL-2.0-or-later

//! `cpal` capture and playback. The stream callback only moves samples
//! through an [`SpscRing`](crate::SpscRing).

use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
    /// The host's own id for the device. It tells two cards with one name
    /// apart, and is the best thing to save and open again.
    pub id: String,
    /// Name reported by the host.
    pub name: String,
    /// Name to show the operator: the host's name, tagged with the sound
    /// server it comes through. See [`device_label`]. This,
    /// [`Self::name`] or [`Self::id`] opens the device.
    pub label: String,
    /// Sound server the device comes through, when it is one.
    pub server: Option<SoundServer>,
    /// Direction this description was listed for.
    pub direction: Direction,
    /// The host opens this device when none is named.
    pub is_default: bool,
}

/// A sound server host, as opposed to a direct sound card host such as ALSA.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundServer {
    /// The PipeWire host.
    PipeWire,
    /// The PulseAudio host.
    PulseAudio,
    /// The JACK host.
    Jack,
}

impl SoundServer {
    /// The server behind a host id from [`hosts`], such as `pipewire`.
    #[must_use]
    pub fn of_host(id: &str) -> Option<Self> {
        match id.to_ascii_lowercase().as_str() {
            "pipewire" => Some(Self::PipeWire),
            "pulseaudio" => Some(Self::PulseAudio),
            "jack" => Some(Self::Jack),
            _ => None,
        }
    }

    /// Name for the operator, such as `PipeWire`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::PipeWire => "PipeWire",
            Self::PulseAudio => "PulseAudio",
            Self::Jack => "JACK",
        }
    }

    /// The server opens a device at any rate asked for and resamples to it.
    ///
    /// For I/Q that shows a band the card never heard, so a device on such a
    /// server is offered and opened at its own rate only.
    #[must_use]
    pub fn resamples_any_rate(self) -> bool {
        matches!(self, Self::PulseAudio)
    }
}

/// The name a device is listed under.
///
/// A JACK host has one device in each direction: this program's own ports,
/// which the operator patches in the JACK graph. A PipeWire default is a
/// stand-in with no card name, so it is called the system default, and its
/// `default_sink` input is the speakers' output as heard. Every other
/// server device keeps its name with the server in brackets. A direct card
/// keeps its name as it is.
#[must_use]
pub fn device_label(
    server: Option<SoundServer>,
    name: &str,
    direction: Direction,
    is_default: bool,
) -> String {
    let Some(server) = server else {
        return name.to_string();
    };
    let shown = match server {
        SoundServer::Jack => match direction {
            Direction::Input => "Fathom input ports".to_string(),
            Direction::Output => "Fathom output ports".to_string(),
        },
        SoundServer::PipeWire if name == "default_sink" && direction == Direction::Input => {
            "System default output, as heard".to_string()
        }
        SoundServer::PipeWire if is_default => "System default".to_string(),
        _ if is_default => format!("System default: {name}"),
        _ => name.to_string(),
    };
    format!("{shown} ({})", server.name())
}

/// An audio host (backend) the platform offers, such as ALSA or JACK on Linux.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioHost {
    /// Lower-case name to pass back as a host choice, such as `alsa`.
    pub id: String,
    /// Name as the backend reports it, such as `ALSA`.
    pub name: String,
    /// Whether this is the host used when none is chosen.
    pub is_default: bool,
}

/// What a capture stream puts in the ring.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InputChannels {
    /// One sample per frame: the average of every channel.
    #[default]
    Mono,
    /// Two samples per frame, interleaved: the first channel as I and the
    /// second as Q. Pairs are stored whole, so the ring never holds an I
    /// without its Q. Needs a device with at least two channels; any more
    /// are ignored.
    Iq,
}

impl InputChannels {
    /// Samples the ring receives for each frame.
    #[must_use]
    pub fn ring_channels(self) -> u16 {
        match self {
            Self::Mono => 1,
            Self::Iq => 2,
        }
    }

    fn device_channels(self) -> u16 {
        self.ring_channels()
    }
}

/// Which input to open and how. `None` fields take the default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InputOptions {
    /// Host id from [`hosts`]. `None` is the platform's default host.
    pub host: Option<String>,
    /// Device name from [`input_devices_on`]. `None` is the host's default input.
    pub device: Option<String>,
    /// Rate from [`input_rates`]. `None` is the device's default rate.
    /// The device must offer the rate; it is not resampled.
    pub sample_rate_hz: Option<u32>,
    /// Mono or I/Q.
    pub channels: InputChannels,
    /// How long to keep trying a device the host reports busy before giving
    /// up. A sound server can hold a card for a few seconds after its last
    /// client goes. Zero tries once.
    pub busy_wait: Duration,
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
    ring_channels: u16,
}

/// A handle on a stream's counters and fault that another thread can hold.
/// The stream itself may not be `Send` on every platform; this is.
#[derive(Clone)]
pub struct StreamHealth(Arc<Health>);

impl StreamHealth {
    #[cfg_attr(
        not(all(target_os = "linux", feature = "alsa-direct")),
        allow(dead_code)
    )]
    pub(crate) fn from_health(health: Arc<Health>) -> Self {
        Self(health)
    }

    /// Samples that did not fit the ring since the stream opened: one per
    /// frame for mono, two for I/Q.
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.0.dropped.load(Ordering::Relaxed)
    }

    /// Frames the device has delivered or asked for since the stream opened.
    /// It stops growing when the stream stalls.
    #[must_use]
    pub fn frames(&self) -> u64 {
        self.0.frames.load(Ordering::Relaxed)
    }

    /// Name of the device the stream runs on.
    #[must_use]
    pub fn device(&self) -> &str {
        &self.0.device
    }

    /// The error the backend last reported, naming the device, such as a
    /// device that was unplugged. A stream with a fault has usually stopped
    /// delivering samples; open it again.
    #[must_use]
    pub fn fault(&self) -> Option<String> {
        self.fault_detail().map(|fault| fault.to_string())
    }

    /// [`Self::fault`] as a value, to tell an unplugged device from another error.
    #[must_use]
    pub fn fault_detail(&self) -> Option<StreamFault> {
        self.0
            .fault
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Whether the stream is paused, so that no frames are expected.
    #[must_use]
    pub fn paused(&self) -> bool {
        self.0.paused.load(Ordering::Relaxed)
    }

    /// A [`StallWatch`] that reports when no frames have arrived for `limit`.
    #[must_use]
    pub fn watch(&self, limit: Duration) -> StallWatch {
        StallWatch::new(self.clone(), limit)
    }

    /// A [`StallWatch`] with a longer limit before the first frame than
    /// between frames, its first-audio clock started now.
    #[must_use]
    pub fn watch_with(&self, limits: StallLimits) -> StallWatch {
        StallWatch::with_limits(self.clone(), limits, Instant::now())
    }
}

/// A fault the backend reported on a running stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamFault {
    /// Name of the device the stream ran on.
    pub device: String,
    /// What went wrong.
    pub kind: FaultKind,
}

/// What kind of fault a stream reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FaultKind {
    /// The device went away, usually unplugged.
    Unplugged,
    /// Any other backend error, as the backend worded it.
    Backend(String),
}

impl fmt::Display for StreamFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            FaultKind::Unplugged => write!(
                f,
                "{} is no longer available; it may have been unplugged",
                self.device
            ),
            FaultKind::Backend(message) => write!(f, "{}: {message}", self.device),
        }
    }
}

/// Watches a stream's frame count from outside the callback and reports a
/// stall: no frames for longer than a limit while the stream is not paused.
///
/// A backend does not always report an unplugged or wedged device. Polling
/// this catches the silence either way. Poll it from a timer, not from the
/// audio callback.
pub struct StallWatch {
    health: StreamHealth,
    limits: StallLimits,
    frames: u64,
    since: Option<Instant>,
    heard: bool,
}

/// How long a stream may be silent before [`StallWatch`] reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StallLimits {
    /// Silence allowed before the first frame. A device can take a few
    /// seconds to start.
    pub first_audio: Duration,
    /// Silence allowed between frames once audio has arrived.
    pub between: Duration,
}

impl StallLimits {
    /// The same limit before and after the first frame.
    #[must_use]
    pub const fn same(limit: Duration) -> Self {
        Self {
            first_audio: limit,
            between: limit,
        }
    }
}

impl Default for StallLimits {
    /// 5 s for the first audio, then 1.5 s between callbacks.
    fn default() -> Self {
        Self {
            first_audio: Duration::from_secs(5),
            between: Duration::from_millis(1500),
        }
    }
}

/// A stream that has delivered no frames for a while.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stall {
    /// Name of the device the stream runs on.
    pub device: String,
    /// How long it has been since the last frame, or since the watch began
    /// when no frame has arrived.
    pub silent_for: Duration,
    /// No frame has arrived yet: the device did not start.
    pub never_started: bool,
}

impl fmt::Display for Stall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.never_started {
            write!(
                f,
                "{} has delivered no audio {:.1} s after opening",
                self.device,
                self.silent_for.as_secs_f32()
            )
        } else {
            write!(
                f,
                "{} has delivered no audio for {:.1} s",
                self.device,
                self.silent_for.as_secs_f32()
            )
        }
    }
}

impl StallWatch {
    /// Watch `health`, reporting a stall after `limit` without frames.
    /// The first poll starts the clock.
    #[must_use]
    pub fn new(health: StreamHealth, limit: Duration) -> Self {
        let frames = health.frames();
        Self {
            health,
            limits: StallLimits::same(limit),
            frames,
            since: None,
            heard: frames > 0,
        }
    }

    /// Watch `health` with separate limits before and after the first frame.
    /// The first-audio clock starts at `opened`, usually when the stream was
    /// opened, so a device that never starts is reported on time.
    #[must_use]
    pub fn with_limits(health: StreamHealth, limits: StallLimits, opened: Instant) -> Self {
        let frames = health.frames();
        Self {
            health,
            limits,
            frames,
            since: Some(opened),
            heard: frames > 0,
        }
    }

    /// [`Self::poll_at`] with the current time.
    pub fn poll(&mut self) -> Option<Stall> {
        self.poll_at(Instant::now())
    }

    /// Check the frame count at `now`. Returns the stall once no frames have
    /// arrived for at least the limit. The first poll, and the first poll
    /// after a pause, only start the clock.
    pub fn poll_at(&mut self, now: Instant) -> Option<Stall> {
        let frames = self.health.frames();
        if self.health.paused() {
            self.since = None;
            self.frames = frames;
            return None;
        }
        if frames != self.frames {
            self.heard = true;
        }
        let since = match self.since {
            Some(since) if frames == self.frames => since,
            _ => {
                self.frames = frames;
                self.since = Some(now);
                return None;
            }
        };
        let limit = if self.heard {
            self.limits.between
        } else {
            self.limits.first_audio
        };
        let silent_for = now.saturating_duration_since(since);
        (silent_for >= limit).then(|| Stall {
            device: self.health.device().to_string(),
            silent_for,
            never_started: !self.heard,
        })
    }
}

/// What the callbacks report without taking a lock in the data path.
pub(crate) struct Health {
    /// Device the stream runs on, for fault and stall reports.
    device: String,
    /// Samples that did not fit the ring. Counted in the data callback with
    /// an atomic add.
    dropped: AtomicU64,
    /// Frames the data callback has handled. Counted with an atomic add.
    frames: AtomicU64,
    /// Set by [`AudioStream::pause`] and cleared by [`AudioStream::play`].
    paused: AtomicBool,
    /// The backend's last error. Set from the error callback, which is not
    /// the real-time data callback.
    fault: Mutex<Option<StreamFault>>,
}

impl Health {
    pub(crate) fn new(device: &str) -> Self {
        Self {
            device: device.to_string(),
            dropped: AtomicU64::new(0),
            frames: AtomicU64::new(0),
            paused: AtomicBool::new(false),
            fault: Mutex::new(None),
        }
    }

    /// Count one callback's frames, and the samples that did not fit.
    pub(crate) fn count(&self, frames: usize, wanted: usize, stored: usize) {
        self.frames.fetch_add(frames as u64, Ordering::Relaxed);
        if stored < wanted {
            self.dropped
                .fetch_add((wanted - stored) as u64, Ordering::Relaxed);
        }
    }

    /// Record a fault. Not for the real-time data path: it takes a lock.
    pub(crate) fn set_fault(&self, fault: StreamFault) {
        *self
            .fault
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(fault);
    }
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

    /// Samples the ring receives for each frame: 1 for mono, 2 for I/Q.
    #[must_use]
    pub fn ring_channels(&self) -> u16 {
        self.ring_channels
    }

    /// Samples that did not fit the ring. See [`StreamHealth::dropped`].
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.health().dropped()
    }

    /// The error the backend last reported. See [`StreamHealth::fault`].
    #[must_use]
    pub fn fault(&self) -> Option<String> {
        self.health().fault()
    }

    /// A handle on the stream's counters and fault for another thread.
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
            .map_err(|err| AudioError::Stream(err.to_string()))?;
        self.health.paused.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Resume the callback.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Stream`] when the backend refuses.
    pub fn play(&self) -> Result<(), AudioError> {
        self.stream
            .play()
            .map_err(|err| AudioError::Stream(err.to_string()))?;
        self.health.paused.store(false, Ordering::Relaxed);
        Ok(())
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

/// The audio hosts this build can use, default first.
///
/// On Linux that is ALSA, plus PipeWire, PulseAudio and JACK when the
/// `pipewire`, `pulseaudio` and `jack` features are on. Without those
/// features the sound servers are still reached through ALSA: their
/// `pipewire` and `pulse` devices appear in the ALSA device list when the
/// server runs.
#[must_use]
pub fn hosts() -> Vec<AudioHost> {
    let default = default_host().id();
    let mut out: Vec<AudioHost> = cpal::available_hosts()
        .into_iter()
        .map(|id| AudioHost {
            id: id.name().to_lowercase(),
            name: id.name().to_string(),
            is_default: id == default,
        })
        .collect();
    out.sort_by_key(|host| !host.is_default);
    out
}

/// The name the host gives `device`, or a placeholder when it gives none.
fn device_name(device: &cpal::Device) -> String {
    device
        .description()
        .map(|description| description.name().to_string())
        .unwrap_or_else(|_| "audio device".to_string())
}

/// The host with `id` (case ignored), or the default host.
fn host(id: Option<&str>) -> Result<Arc<cpal::Host>, AudioError> {
    let Some(wanted) = id else {
        return Ok(default_host());
    };
    let available = cpal::available_hosts();
    let found = available
        .iter()
        .find(|host| host.name().eq_ignore_ascii_case(wanted))
        .ok_or_else(|| {
            let names: Vec<&str> = available.iter().map(|host| host.name()).collect();
            AudioError::Host(format!(
                "no audio host named {wanted}; this build offers {}",
                names.join(", ")
            ))
        })?;
    connect(*found)
}

/// The host used when none is chosen, in cpal's order: PipeWire, PulseAudio,
/// then the platform's own. Asking cpal for it would open a PulseAudio
/// connection each time.
fn default_host() -> Arc<cpal::Host> {
    let up = cpal::available_hosts();
    let server = |wanted| {
        up.iter()
            .find(|id| SoundServer::of_host(id.name()) == Some(wanted))
            .and_then(|id| connect(*id).ok())
    };
    server(SoundServer::PipeWire)
        .or_else(|| server(SoundServer::PulseAudio))
        .unwrap_or_else(|| Arc::new(cpal::default_host()))
}

/// Reach a host. A PulseAudio server is reached over one connection kept for
/// the life of the process: the client library leaves a dropped one open, and
/// a server takes 64 clients in all. It is replaced when the server has gone.
fn connect(id: cpal::HostId) -> Result<Arc<cpal::Host>, AudioError> {
    static PULSEAUDIO: Mutex<Option<Arc<cpal::Host>>> = Mutex::new(None);
    let open = || {
        cpal::host_from_id(id)
            .map(Arc::new)
            .map_err(|err| AudioError::Host(err.to_string()))
    };
    if SoundServer::of_host(id.name()) != Some(SoundServer::PulseAudio) {
        return open();
    }
    let mut kept = PULSEAUDIO
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(host) = kept.as_ref().filter(|host| host.devices().is_ok()) {
        return Ok(Arc::clone(host));
    }
    *kept = None;
    let host = open()?;
    *kept = Some(Arc::clone(&host));
    Ok(host)
}

/// Input devices on the default host.
///
/// # Errors
///
/// Returns [`AudioError`] when the host cannot list devices.
pub fn input_devices() -> Result<Vec<AudioDevice>, AudioError> {
    list(None, Direction::Input)
}

/// Output devices on the default host.
///
/// # Errors
///
/// Returns [`AudioError`] when the host cannot list devices.
pub fn output_devices() -> Result<Vec<AudioDevice>, AudioError> {
    list(None, Direction::Output)
}

/// Input devices on the host with `host` id from [`hosts`], or the default host.
///
/// # Errors
///
/// Returns [`AudioError::Host`] for an unknown host, and [`AudioError`] when
/// the host cannot list devices.
pub fn input_devices_on(host: Option<&str>) -> Result<Vec<AudioDevice>, AudioError> {
    list(host, Direction::Input)
}

/// Output devices on the host with `host` id from [`hosts`], or the default host.
///
/// # Errors
///
/// Returns [`AudioError::Host`] for an unknown host, and [`AudioError`] when
/// the host cannot list devices.
pub fn output_devices_on(host: Option<&str>) -> Result<Vec<AudioDevice>, AudioError> {
    list(host, Direction::Output)
}

fn list(host_id: Option<&str>, direction: Direction) -> Result<Vec<AudioDevice>, AudioError> {
    let host = host(host_id)?;
    let devices = match direction {
        Direction::Input => host.input_devices(),
        Direction::Output => host.output_devices(),
    }
    .map_err(|err| AudioError::Host(err.to_string()))?;
    let default_name = match direction {
        Direction::Input => host.default_input_device(),
        Direction::Output => host.default_output_device(),
    }
    .map(|device| device_name(&device));
    let server = SoundServer::of_host(host.id().name());
    let mut out = Vec::new();
    for device in devices {
        let name = device_name(&device);
        let is_default = default_name.as_deref() == Some(name.as_str());
        out.push(AudioDevice {
            id: device
                .id()
                .map_or_else(|_| name.clone(), |id| id.to_string()),
            label: device_label(server, &name, direction, is_default),
            name,
            server,
            direction,
            is_default,
        });
    }
    Ok(out)
}

/// What an input offers, for a picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputDetails {
    /// Rates to offer, lowest first, as [`input_rates`] gives them for mono.
    pub rates: Vec<u32>,
    /// The rate the device runs at now, when the host knows it.
    pub default_rate_hz: Option<u32>,
    /// Most channels it gives in a sample format that can be read.
    pub max_channels: u16,
}

/// Describe `device` on `host` (each `None` for the default).
///
/// # Errors
///
/// Returns [`AudioError`] when the host or device cannot be found or
/// described, or gives no sample format that can be read.
pub fn describe_input(
    host: Option<&str>,
    device: Option<&str>,
) -> Result<InputDetails, AudioError> {
    let found = find(host, Direction::Input, device)?;
    let max_channels = found
        .supported_input_configs()
        .map_err(|err| AudioError::Device(err.to_string()))?
        .filter(|range| format_rank(range.sample_format()).is_some())
        .map(|range| range.channels())
        .max()
        .ok_or_else(|| {
            AudioError::Format(format!(
                "{} gives no f32, i16 or u16 audio",
                device_name(&found)
            ))
        })?;
    Ok(InputDetails {
        rates: device_rates(&found, server_of(host), InputChannels::Mono)?,
        default_rate_hz: found
            .default_input_config()
            .ok()
            .map(|config| config.sample_rate()),
        max_channels,
    })
}

/// Rates offered by `device` on `host` (each `None` for the default) in a
/// readable sample format with enough channels for `channels`, lowest first.
///
/// # Errors
///
/// Returns [`AudioError`] when the host or device cannot be found or described.
pub fn input_rates(
    host: Option<&str>,
    device: Option<&str>,
    channels: InputChannels,
) -> Result<Vec<u32>, AudioError> {
    let found = find(host, Direction::Input, device)?;
    device_rates(&found, server_of(host), channels)
}

fn device_rates(
    device: &cpal::Device,
    server: Option<SoundServer>,
    channels: InputChannels,
) -> Result<Vec<u32>, AudioError> {
    if server.is_some_and(SoundServer::resamples_any_rate) {
        let native = device
            .default_input_config()
            .map_err(|err| AudioError::Device(err.to_string()))?;
        return Ok(vec![native.sample_rate()]);
    }
    let ranges = device
        .supported_input_configs()
        .map_err(|err| AudioError::Device(err.to_string()))?
        .filter(|range| {
            format_rank(range.sample_format()).is_some()
                && range.channels() >= channels.device_channels()
        })
        .map(|range| (range.min_sample_rate(), range.max_sample_rate()));
    Ok(rates_offered(ranges))
}

/// Rates a picker shows for devices that offer `ranges` of rates, as
/// inclusive (min, max) pairs.
///
/// A range covers the common audio and receiver rates inside it. A device
/// fixed at one rate, such as an I/Q interface at 250 kHz, offers that rate
/// even when it is not a common one. The ends of a wide range are not listed:
/// sound servers report spans such as 1 Hz to 384 kHz.
#[must_use]
pub fn rates_offered(ranges: impl IntoIterator<Item = (u32, u32)>) -> Vec<u32> {
    const COMMON: [u32; 14] = [
        8_000, 11_025, 16_000, 22_050, 24_000, 32_000, 44_100, 48_000, 88_200, 96_000, 176_400,
        192_000, 352_800, 384_000,
    ];
    let mut out = Vec::new();
    for (min, max) in ranges {
        if min == max {
            out.push(min);
        }
        out.extend(
            COMMON
                .iter()
                .copied()
                .filter(|rate| (min..=max).contains(rate)),
        );
    }
    out.sort_unstable();
    out.dedup();
    out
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
    open_input_with(
        &InputOptions {
            device: name.map(str::to_string),
            sample_rate_hz,
            ..InputOptions::default()
        },
        ring,
    )
}

/// Open the input `options` describe and push f32 samples into `ring`:
/// one per frame for [`InputChannels::Mono`], interleaved I/Q pairs for
/// [`InputChannels::Iq`] ([`AudioStream::ring_channels`]).
///
/// The ring runs at the device's rate ([`AudioStream::format`]). Samples that
/// do not fit are dropped and counted ([`AudioStream::dropped`]). The
/// callback allocates nothing and touches only the ring and atomic counters.
///
/// # Errors
///
/// Returns [`AudioError::Host`] for an unknown host, [`AudioError::Format`]
/// when the device does not offer the rate or, for I/Q, two channels, and
/// [`AudioError`] when the device or the format cannot be opened.
pub fn open_input_with(
    options: &InputOptions,
    ring: Arc<SpscRing<f32>>,
) -> Result<AudioStream, AudioError> {
    let layout = options.channels;
    let device = find(
        options.host.as_deref(),
        Direction::Input,
        options.device.as_deref(),
    )?;
    let device_name = device_name(&device);
    let server = server_of(options.host.as_deref());
    if let (Some(server), Some(rate)) = (server, options.sample_rate_hz.filter(|rate| *rate > 0)) {
        if server.resamples_any_rate() {
            let native = device
                .default_input_config()
                .map_err(|err| AudioError::Device(err.to_string()))?
                .sample_rate();
            if native != rate {
                return Err(AudioError::Format(resampled_rate_refusal(
                    &device_name,
                    native,
                    rate,
                )));
            }
        }
    }
    let supported = match options.sample_rate_hz.filter(|rate| *rate > 0) {
        Some(rate) => input_config_at(&device, &device_name, rate, layout)?,
        None => {
            let default = device
                .default_input_config()
                .map_err(|err| AudioError::Device(err.to_string()))?;
            if default.channels() >= layout.device_channels() {
                default
            } else {
                input_config_at(&device, &device_name, default.sample_rate(), layout)?
            }
        }
    };
    let sample_format = supported.sample_format();
    let mut config: StreamConfig = supported.into();
    config.buffer_size = buffer_size(server, config.sample_rate);
    let channels = usize::from(config.channels.max(1));
    let health = Arc::new(Health::new(&device_name));
    if format_rank(sample_format).is_none() {
        return Err(AudioError::Format(sample_format.to_string()));
    }
    let start = || -> Result<Stream, cpal::Error> {
        let ring = Arc::clone(&ring);
        let counter = Arc::clone(&health);
        let stream = match sample_format {
            SampleFormat::F32 => build_input::<f32, _>(
                &device,
                &config,
                &health,
                input_callback(ring, counter, channels, layout, |sample| sample),
            )?,
            SampleFormat::I16 => build_input::<i16, _>(
                &device,
                &config,
                &health,
                input_callback(ring, counter, channels, layout, |sample| {
                    f32::from(sample) / f32::from(i16::MAX)
                }),
            )?,
            _ => build_input::<u16, _>(
                &device,
                &config,
                &health,
                input_callback(ring, counter, channels, layout, |sample| {
                    (f32::from(sample) / f32::from(u16::MAX)) * 2.0 - 1.0
                }),
            )?,
        };
        stream.play()?;
        Ok(stream)
    };
    let stream = retry_while_busy(
        options.busy_wait,
        BUSY_RETRY,
        start,
        |err: &cpal::Error| err.kind() == cpal::ErrorKind::DeviceBusy,
        std::thread::sleep,
    )
    .map_err(|(err, busy)| {
        if busy {
            AudioError::Device(busy_refusal(&device_name, options.busy_wait))
        } else {
            AudioError::Stream(refusal(&device_name, &err))
        }
    })?;
    Ok(AudioStream {
        stream,
        format: StreamFormat {
            device: device_name,
            direction: Direction::Input,
            sample_rate_hz: config.sample_rate,
            channels: config.channels,
            sample_format: sample_format.to_string(),
        },
        health,
        ring_channels: layout.ring_channels(),
    })
}

/// The whole capture data callback: move one buffer of `channels`
/// interleaved samples into `ring` as `layout` says, and count frames and
/// drops. Allocates nothing and takes no lock.
fn input_callback<T: Copy>(
    ring: Arc<SpscRing<f32>>,
    health: Arc<Health>,
    channels: usize,
    layout: InputChannels,
    convert: impl Fn(T) -> f32 + Send + 'static,
) -> impl FnMut(&[T]) + Send + 'static {
    let channels = channels.max(1);
    move |data| {
        let frames = data.len() / channels;
        let (wanted, stored) = match layout {
            InputChannels::Mono => (frames, capture_frames(&ring, data, channels, &convert)),
            InputChannels::Iq => (
                frames * 2,
                capture_iq_frames(&ring, data, channels, &convert),
            ),
        };
        health.count(frames, wanted, stored);
    }
}

/// The device's input configuration at `rate`, if any range offers it.
fn input_config_at(
    device: &cpal::Device,
    device_name: &str,
    rate: u32,
    layout: InputChannels,
) -> Result<cpal::SupportedStreamConfig, AudioError> {
    let ranges = device
        .supported_input_configs()
        .map_err(|err| AudioError::Device(err.to_string()))?;
    let need = layout.device_channels();
    ranges
        .filter(|range| (range.min_sample_rate()..=range.max_sample_rate()).contains(&rate))
        .filter(|range| range.channels() >= need)
        .filter_map(|range| format_rank(range.sample_format()).map(|rank| (rank, range)))
        .min_by_key(|(rank, range)| (*rank, range.channels()))
        .map(|(_, range)| range.with_sample_rate(rate))
        .ok_or_else(|| {
            let what = match layout {
                InputChannels::Mono => String::new(),
                InputChannels::Iq => " with two channels for I/Q".to_string(),
            };
            AudioError::Format(format!(
                "{rate} Hz{what} is not offered in f32, i16 or u16 by {device_name}"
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
    play(name, ring, 1)
}

/// [`open_output`] with a sound of its own for each ear: the ring holds
/// interleaved pairs, left first. See [`render_pairs`].
///
/// # Errors
///
/// Returns [`AudioError`] when the device or the format cannot be opened.
pub fn open_output_pairs(
    name: Option<&str>,
    ring: Arc<SpscRing<f32>>,
) -> Result<AudioStream, AudioError> {
    play(name, ring, 2)
}

fn play(
    name: Option<&str>,
    ring: Arc<SpscRing<f32>>,
    ring_channels: u16,
) -> Result<AudioStream, AudioError> {
    let device = find(None, Direction::Output, name)?;
    let device_name = device_name(&device);
    let supported = device
        .default_output_config()
        .map_err(|err| AudioError::Device(err.to_string()))?;
    let format = supported.sample_format();
    let mut config: StreamConfig = supported.into();
    config.buffer_size = buffer_size(server_of(None), config.sample_rate);
    let channels = usize::from(config.channels.max(1));
    let health = Arc::new(Health::new(&device_name));
    let counter = Arc::clone(&health);
    let frames = move |len: usize| counter.count(len / channels, 0, 0);
    let stream = match format {
        SampleFormat::F32 => build_output::<f32, _>(&device, &config, &health, move |data| {
            render(&ring, data, channels, ring_channels, |sample| sample);
            frames(data.len());
        })?,
        SampleFormat::I16 => build_output::<i16, _>(&device, &config, &health, move |data| {
            render(&ring, data, channels, ring_channels, |sample| {
                (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16
            });
            frames(data.len());
        })?,
        SampleFormat::U16 => build_output::<u16, _>(&device, &config, &health, move |data| {
            render(&ring, data, channels, ring_channels, |sample| {
                ((sample.clamp(-1.0, 1.0) + 1.0) * 0.5 * f32::from(u16::MAX)) as u16
            });
            frames(data.len());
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
            sample_rate_hz: config.sample_rate,
            channels: config.channels,
            sample_format: format.to_string(),
        },
        health,
        ring_channels,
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
    let device = find(None, direction, name)?;
    let device_name = device_name(&device);
    let supported = match direction {
        Direction::Input => device.default_input_config(),
        Direction::Output => device.default_output_config(),
    }
    .map_err(|err| AudioError::Device(err.to_string()))?;
    Ok(StreamFormat {
        device: device_name,
        direction,
        sample_rate_hz: supported.sample_rate(),
        channels: supported.channels(),
        sample_format: supported.sample_format().to_string(),
    })
}

fn find(
    host_id: Option<&str>,
    direction: Direction,
    name: Option<&str>,
) -> Result<cpal::Device, AudioError> {
    let host = host(host_id)?;
    if let Some(name) = name {
        let devices = match direction {
            Direction::Input => host.input_devices(),
            Direction::Output => host.output_devices(),
        }
        .map_err(|err| AudioError::Host(err.to_string()))?;
        let server = SoundServer::of_host(host.id().name());
        let default_name = match direction {
            Direction::Input => host.default_input_device(),
            Direction::Output => host.default_output_device(),
        }
        .map(|device| device_name(&device));
        // An id names one device. A name can fit several, and the first is taken.
        let mut named = None;
        for device in devices {
            if device.id().is_ok_and(|id| id.to_string() == name) {
                return Ok(device);
            }
            let found = device_name(&device);
            let is_default = default_name.as_deref() == Some(found.as_str());
            if named.is_none()
                && (found == name || device_label(server, &found, direction, is_default) == name)
            {
                named = Some(device);
            }
        }
        if let Some(device) = named {
            return Ok(device);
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

/// Push the first two of each frame's `channels` interleaved samples into
/// `ring` as an I/Q pair. Pairs are stored whole: when the ring has room for
/// an odd number of samples, the last pair waits for the next block, so the
/// consumer always reads I before its Q. Returns how many samples (two per
/// stored frame) were stored. Fewer than two channels store nothing. A
/// trailing partial frame is ignored. Allocates nothing.
#[must_use]
pub fn capture_iq_frames<T: Copy>(
    ring: &SpscRing<f32>,
    data: &[T],
    channels: usize,
    convert: impl Fn(T) -> f32,
) -> usize {
    if channels < 2 {
        return 0;
    }
    let mut buf = [0.0_f32; 256];
    let mut stored = 0;
    for block in data.chunks(buf.len() / 2 * channels) {
        let mut n = 0;
        for frame in block.chunks_exact(channels) {
            buf[n] = convert(frame[0]);
            buf[n + 1] = convert(frame[1]);
            n += 2;
        }
        // Only this producer adds samples, so the free space can only grow
        // while it pushes. Rounding it down to whole pairs keeps them whole.
        let free = ring.capacity() - ring.len();
        let pushed = ring.push_slice(&buf[..n.min(free & !1)]);
        stored += pushed;
        if pushed < n {
            break;
        }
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

/// Pop one interleaved pair per frame from `ring` and write it to the first
/// two of `channels` channels. The others are silent, and a device with one
/// channel gets the average. Frames with no pair are silence. The writer must
/// store whole pairs. Returns how many pairs were available. Allocates nothing.
#[must_use]
pub fn render_pairs<T: Copy>(
    ring: &SpscRing<f32>,
    data: &mut [T],
    channels: usize,
    convert: impl Fn(f32) -> T,
) -> usize {
    let channels = channels.max(1);
    let mut buf = [0.0_f32; 256];
    let mut played = 0;
    data.fill(convert(0.0));
    for block in data.chunks_mut(buf.len() / 2 * channels) {
        let frames = block.len() / channels;
        // Never half a pair, which would change the ears over from then on.
        let there = (ring.len() / 2).min(frames);
        let n = ring.pop_slice(&mut buf[..there * 2]) / 2;
        played += n;
        for (frame, pair) in block.chunks_mut(channels).zip(buf[..n * 2].chunks(2)) {
            match frame {
                [one] => *one = convert(0.5 * (pair[0] + pair[1])),
                [left, right, ..] => (*left, *right) = (convert(pair[0]), convert(pair[1])),
                [] => {}
            }
        }
    }
    played
}

fn render<T: Copy>(
    ring: &SpscRing<f32>,
    data: &mut [T],
    channels: usize,
    ring_channels: u16,
    convert: impl Fn(f32) -> T,
) {
    if ring_channels == 2 {
        let _ = render_pairs(ring, data, channels, convert);
    } else {
        let _ = render_frames(ring, data, channels, convert);
    }
}

fn build_input<T, F>(
    device: &cpal::Device,
    config: &StreamConfig,
    health: &Arc<Health>,
    mut on_data: F,
) -> Result<Stream, cpal::Error>
where
    T: cpal::SizedSample,
    F: FnMut(&[T]) + Send + 'static,
{
    device.build_input_stream(
        *config,
        move |data, _| on_data(data),
        error_callback(health),
        None,
    )
}

/// Pause between attempts on a busy device.
const BUSY_RETRY: Duration = Duration::from_millis(250);

/// Call `attempt` until it succeeds, fails for a reason other than `is_busy`,
/// or has been busy for at least `wait`, sleeping `pause` between tries. The
/// error comes back with `true` when the device was still busy.
pub(crate) fn retry_while_busy<T, E>(
    wait: Duration,
    pause: Duration,
    mut attempt: impl FnMut() -> Result<T, E>,
    is_busy: impl Fn(&E) -> bool,
    mut sleep: impl FnMut(Duration),
) -> Result<T, (E, bool)> {
    let mut waited = Duration::ZERO;
    loop {
        match attempt() {
            Ok(value) => return Ok(value),
            Err(err) if is_busy(&err) && waited < wait => {
                sleep(pause);
                waited += pause;
            }
            Err(err) => {
                let busy = is_busy(&err);
                return Err((err, busy));
            }
        }
    }
}

pub(crate) fn busy_refusal(device: &str, waited: Duration) -> String {
    if waited.is_zero() {
        format!("{device} is busy. Another program has it open; close it there and start again.")
    } else {
        format!(
            "{device} is still busy after {:.0} s. Another program has it open; close it there and start again.",
            waited.as_secs_f32()
        )
    }
}

fn resampled_rate_refusal(device: &str, native: u32, asked: u32) -> String {
    format!(
        "{device} runs at {native} Hz. The sound server would resample it to {asked} Hz, which shows a band the card never heard; open it at {native} Hz or open the card directly."
    )
}

/// The sound server behind `host`, or behind the default host.
fn server_of(host_id: Option<&str>) -> Option<SoundServer> {
    match host_id {
        Some(id) => SoundServer::of_host(id),
        None => SoundServer::of_host(default_host().id().name()),
    }
}

/// Frames moved at a time. A PulseAudio server left to choose moves about two
/// seconds at a time, which would unkey a transmitter long before its audio
/// had played and trip the capture stall watch. It is asked for 20 ms, with
/// 40 ms held for playback. Every other host picks its own.
fn buffer_size(server: Option<SoundServer>, rate: u32) -> cpal::BufferSize {
    match server {
        Some(SoundServer::PulseAudio) => cpal::BufferSize::Fixed((rate / 50).max(1)),
        _ => cpal::BufferSize::Default,
    }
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
            *config,
            move |data, _| on_data(data),
            error_callback(health),
            None,
        )
        .map_err(|err| AudioError::Stream(err.to_string()))
}

/// Why an input did not open, with the setting to change when the system
/// blocks audio capture.
fn refusal(device: &str, err: &cpal::Error) -> String {
    if err.kind() != cpal::ErrorKind::PermissionDenied {
        return format!("{device} did not open: {err}");
    }
    let fix = if cfg!(target_os = "windows") {
        "Turn on Settings, Privacy & security, Microphone, \"Let desktop apps access your microphone\""
    } else if cfg!(target_os = "macos") {
        "Allow this app in System Settings, Privacy & Security, Microphone"
    } else {
        "A sandbox or portal may be blocking audio capture"
    };
    format!("the system did not allow {device} to open. {fix}")
}

/// A device that is gone. For a source that was unplugged, a PulseAudio
/// server says "No such entity" and PipeWire says "target not found".
fn unplugged(err: &cpal::Error) -> bool {
    let words = err.to_string().to_ascii_lowercase();
    err.kind() == cpal::ErrorKind::DeviceNotAvailable
        || words.contains("no such entity")
        || words.contains("target not found")
}

/// Keep the backend's last error, with the device's name, for
/// [`AudioStream::fault`]. Notices that leave the stream running are skipped.
fn error_callback(health: &Arc<Health>) -> impl FnMut(cpal::Error) + Send + 'static {
    let health = Arc::clone(health);
    move |err| {
        if matches!(
            err.kind(),
            cpal::ErrorKind::DeviceChanged
                | cpal::ErrorKind::RealtimeDenied
                | cpal::ErrorKind::Xrun
        ) {
            return;
        }
        let kind = if unplugged(&err) {
            FaultKind::Unplugged
        } else {
            FaultKind::Backend(err.to_string())
        };
        health.set_fault(StreamFault {
            device: health.device.clone(),
            kind,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pulseaudio_server_is_asked_for_small_buffers() {
        let ask = |server| buffer_size(server, 48_000);
        assert_eq!(
            ask(Some(SoundServer::PulseAudio)),
            cpal::BufferSize::Fixed(960)
        );
        for other in [Some(SoundServer::PipeWire), Some(SoundServer::Jack), None] {
            assert_eq!(ask(other), cpal::BufferSize::Default);
        }
    }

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
    fn an_unplugged_device_is_named_in_the_fault() {
        let health = Arc::new(Health::new("USB Audio CODEC"));
        let mut report = error_callback(&health);
        report(cpal::ErrorKind::DeviceNotAvailable.into());
        let health = StreamHealth(health);
        let fault = health.fault().unwrap();
        assert!(fault.contains("USB Audio CODEC"), "{fault}");
        assert!(fault.contains("no longer available"), "{fault}");
        assert_eq!(
            health.fault_detail(),
            Some(StreamFault {
                device: "USB Audio CODEC".into(),
                kind: FaultKind::Unplugged,
            })
        );
    }

    #[test]
    fn a_notice_that_leaves_the_stream_running_is_not_a_fault() {
        let health = Arc::new(Health::new("USB Audio CODEC"));
        let mut report = error_callback(&health);
        for kind in [
            cpal::ErrorKind::DeviceChanged,
            cpal::ErrorKind::RealtimeDenied,
            cpal::ErrorKind::Xrun,
        ] {
            report(kind.into());
        }
        let health = StreamHealth(health);
        assert_eq!(health.fault(), None);
        for words in ["No such entity", "target not found"] {
            health.0.fault.lock().unwrap().take();
            report(cpal::Error::with_message(
                cpal::ErrorKind::BackendError,
                words,
            ));
            assert_eq!(health.fault_detail().unwrap().kind, FaultKind::Unplugged);
        }
    }

    #[test]
    fn a_refusal_names_the_device_and_the_setting() {
        let denied = refusal("USB Audio CODEC", &cpal::ErrorKind::PermissionDenied.into());
        assert!(denied.contains("did not allow USB Audio CODEC"), "{denied}");
        let other = refusal("hw:1,0", &cpal::ErrorKind::UnsupportedConfig.into());
        assert!(other.starts_with("hw:1,0 did not open: "), "{other}");
    }

    #[test]
    fn another_backend_error_keeps_its_wording_and_the_device() {
        let health = Arc::new(Health::new("hw:1,0"));
        let mut report = error_callback(&health);
        report(cpal::Error::with_message(
            cpal::ErrorKind::BackendError,
            "poll error",
        ));
        let detail = StreamHealth(health).fault_detail().unwrap();
        assert_eq!(detail.device, "hw:1,0");
        assert!(matches!(&detail.kind, FaultKind::Backend(m) if m.contains("poll error")));
        assert!(detail.to_string().starts_with("hw:1,0: "));
    }

    #[test]
    fn iq_capture_keeps_the_first_two_channels_as_pairs() {
        let ring = SpscRing::new(16);
        // Three channels: I, Q and one more that is ignored. Plus a partial frame.
        let data = [0.1_f32, -0.1, 9.0, 0.2, -0.2, 9.0, 0.3];
        assert_eq!(capture_iq_frames(&ring, &data, 3, |sample| sample), 4);
        let mut out = [0.0; 4];
        assert_eq!(ring.pop_slice(&mut out), 4);
        assert_eq!(out, [0.1, -0.1, 0.2, -0.2]);
        assert_eq!(capture_iq_frames(&ring, &data, 1, |sample| sample), 0);
    }

    #[test]
    fn iq_capture_never_splits_a_pair_when_the_ring_is_nearly_full() {
        let ring = SpscRing::new(8);
        assert_eq!(ring.push_slice(&[0.0; 3]), 3);
        // Five free slots: two pairs fit, the third waits.
        let data = [1.0_f32, -1.0, 2.0, -2.0, 3.0, -3.0];
        assert_eq!(capture_iq_frames(&ring, &data, 2, |sample| sample), 4);
        let mut out = [0.0; 8];
        assert_eq!(ring.pop_slice(&mut out), 7);
        assert_eq!(&out[3..7], &[1.0, -1.0, 2.0, -2.0]);
    }

    #[test]
    fn iq_capture_crosses_the_scratch_buffer_in_whole_pairs() {
        let ring = SpscRing::new(1024);
        let data: Vec<f32> = (0..300).flat_map(|i| [i as f32, -(i as f32)]).collect();
        assert_eq!(capture_iq_frames(&ring, &data, 2, |sample| sample), 600);
        let mut out = vec![0.0; 600];
        assert_eq!(ring.pop_slice(&mut out), 600);
        assert!(out
            .as_chunks::<2>()
            .0
            .iter()
            .enumerate()
            .all(|(i, pair)| *pair == [i as f32, -(i as f32)]));
    }

    #[test]
    fn a_fake_stream_counts_frames_and_drops_per_layout() {
        let health = Arc::new(Health::new("fake"));
        let ring = Arc::new(SpscRing::new(4));
        let mut mono = input_callback(
            Arc::clone(&ring),
            Arc::clone(&health),
            2,
            InputChannels::Mono,
            |sample: i16| f32::from(sample),
        );
        // Three stereo frames into a ring of four: all fit.
        mono(&[1, 1, 2, 2, 3, 3]);
        // Two more: one fits, one is dropped.
        mono(&[4, 4, 5, 5]);
        let view = StreamHealth(Arc::clone(&health));
        assert_eq!(view.frames(), 5);
        assert_eq!(view.dropped(), 1);

        let health = Arc::new(Health::new("fake"));
        let ring = Arc::new(SpscRing::new(4));
        let mut iq = input_callback(
            Arc::clone(&ring),
            Arc::clone(&health),
            2,
            InputChannels::Iq,
            |sample: f32| sample,
        );
        // Three frames, six samples, into four slots: two pairs fit.
        iq(&[1.0, -1.0, 2.0, -2.0, 3.0, -3.0]);
        let view = StreamHealth(health);
        assert_eq!(view.frames(), 3);
        assert_eq!(view.dropped(), 2);
        assert_eq!(ring.len(), 4);
    }

    #[test]
    fn a_stall_is_reported_after_the_limit_and_clears_with_frames() {
        let health = Arc::new(Health::new("USB Audio CODEC"));
        let view = StreamHealth(Arc::clone(&health));
        let mut watch = view.watch(Duration::from_secs(2));
        let t0 = Instant::now();
        let at = |s: f32| t0 + Duration::from_secs_f32(s);
        // The first poll starts the clock.
        assert_eq!(watch.poll_at(at(0.0)), None);
        health.count(480, 0, 0);
        assert_eq!(watch.poll_at(at(1.0)), None);
        // No frames since 1.0 s.
        assert_eq!(watch.poll_at(at(2.5)), None);
        let stall = watch.poll_at(at(3.0)).unwrap();
        assert_eq!(stall.device, "USB Audio CODEC");
        assert_eq!(stall.silent_for, Duration::from_secs(2));
        assert!(stall.to_string().contains("USB Audio CODEC"));
        // Frames again: the stall clears.
        health.count(480, 0, 0);
        assert_eq!(watch.poll_at(at(3.5)), None);
        assert_eq!(watch.poll_at(at(4.0)), None);
    }

    #[test]
    fn a_paused_stream_is_not_a_stall() {
        let health = Arc::new(Health::new("fake"));
        let mut watch = StreamHealth(Arc::clone(&health)).watch(Duration::from_secs(1));
        let t0 = Instant::now();
        assert_eq!(watch.poll_at(t0), None);
        health.paused.store(true, Ordering::Relaxed);
        assert_eq!(watch.poll_at(t0 + Duration::from_secs(5)), None);
        // Resumed: the clock starts again rather than counting the pause.
        health.paused.store(false, Ordering::Relaxed);
        assert_eq!(watch.poll_at(t0 + Duration::from_secs(6)), None);
        assert_eq!(watch.poll_at(t0 + Duration::from_millis(6_500)), None);
        assert!(watch.poll_at(t0 + Duration::from_secs(7)).is_some());
    }

    #[test]
    fn a_device_that_never_starts_gets_the_first_audio_limit() {
        let health = Arc::new(Health::new("hw:1,0"));
        let view = StreamHealth(Arc::clone(&health));
        let t0 = Instant::now();
        let at = |s: f32| t0 + Duration::from_secs_f32(s);
        let limits = StallLimits::default();
        let mut watch = StallWatch::with_limits(view, limits, t0);
        // The clock started when the stream opened, not at the first poll.
        assert_eq!(watch.poll_at(at(1.6)), None);
        assert_eq!(watch.poll_at(at(4.9)), None);
        let stall = watch.poll_at(at(5.0)).unwrap();
        assert!(stall.never_started);
        assert_eq!(stall.silent_for, Duration::from_secs(5));
        assert!(stall.to_string().contains("after opening"), "{stall}");
    }

    #[test]
    fn once_audio_arrives_the_shorter_limit_applies() {
        let health = Arc::new(Health::new("hw:1,0"));
        let view = StreamHealth(Arc::clone(&health));
        let t0 = Instant::now();
        let at = |s: f32| t0 + Duration::from_secs_f32(s);
        let mut watch = StallWatch::with_limits(view, StallLimits::default(), t0);
        assert_eq!(watch.poll_at(at(0.5)), None);
        health.count(480, 0, 0);
        assert_eq!(watch.poll_at(at(3.0)), None);
        // 1.5 s after the last frames, not 5 s.
        assert_eq!(watch.poll_at(at(4.4)), None);
        let stall = watch.poll_at(at(4.5)).unwrap();
        assert!(!stall.never_started);
        assert_eq!(stall.silent_for, Duration::from_millis(1500));
        assert!(stall.to_string().contains("for 1.5 s"), "{stall}");
        assert_eq!(
            StallLimits::same(Duration::from_secs(2)).between,
            Duration::from_secs(2)
        );
    }

    #[test]
    fn server_devices_are_labelled_and_a_direct_card_keeps_its_name() {
        use Direction::{Input, Output};
        assert_eq!(device_label(None, "hw:1,0", Input, true), "hw:1,0");
        let jack = Some(SoundServer::Jack);
        assert_eq!(
            device_label(jack, "cpal_client_in", Input, true),
            "Fathom input ports (JACK)"
        );
        assert_eq!(
            device_label(jack, "cpal_client_out", Output, true),
            "Fathom output ports (JACK)"
        );
        let pw = Some(SoundServer::PipeWire);
        assert_eq!(
            device_label(pw, "default", Input, true),
            "System default (PipeWire)"
        );
        assert_eq!(
            device_label(pw, "default_sink", Input, false),
            "System default output, as heard (PipeWire)"
        );
        assert_eq!(
            device_label(pw, "USB Audio CODEC", Input, false),
            "USB Audio CODEC (PipeWire)"
        );
        let pulse = Some(SoundServer::PulseAudio);
        assert_eq!(
            device_label(pulse, "USB Audio CODEC", Input, true),
            "System default: USB Audio CODEC (PulseAudio)"
        );
        assert_eq!(SoundServer::of_host("PulseAudio"), pulse);
        assert_eq!(SoundServer::of_host("alsa"), None);
        assert!(SoundServer::PulseAudio.resamples_any_rate());
        assert!(!SoundServer::PipeWire.resamples_any_rate());
        assert!(!SoundServer::Jack.resamples_any_rate());
    }

    #[test]
    fn a_resampled_rate_is_refused_with_the_rate_to_use() {
        let text = resampled_rate_refusal("USB Audio CODEC", 48_000, 192_000);
        assert!(
            text.starts_with("USB Audio CODEC runs at 48000 Hz"),
            "{text}"
        );
        assert!(text.contains("open it at 48000 Hz"), "{text}");
    }

    #[test]
    fn a_busy_device_is_retried_until_it_frees_or_the_wait_runs_out() {
        let pause = Duration::from_millis(250);
        // Busy twice, then free.
        let mut tries = 0;
        let mut slept = Duration::ZERO;
        let got = retry_while_busy(
            Duration::from_secs(8),
            pause,
            || {
                tries += 1;
                if tries < 3 {
                    Err("busy")
                } else {
                    Ok(tries)
                }
            },
            |err: &&str| *err == "busy",
            |d| slept += d,
        );
        assert_eq!(got, Ok(3));
        assert_eq!(slept, Duration::from_millis(500));

        // Busy for good: about the wait, then the busy error.
        let mut tries = 0;
        let got: Result<(), _> = retry_while_busy(
            Duration::from_secs(1),
            pause,
            || {
                tries += 1;
                Err("busy")
            },
            |err: &&str| *err == "busy",
            |_| {},
        );
        assert_eq!(got, Err(("busy", true)));
        assert_eq!(tries, 5);

        // Another error is not retried.
        let mut tries = 0;
        let got: Result<(), _> = retry_while_busy(
            Duration::from_secs(8),
            pause,
            || {
                tries += 1;
                Err("gone")
            },
            |err: &&str| *err == "busy",
            |_| panic!("no sleep for a non-busy error"),
        );
        assert_eq!(got, Err(("gone", false)));
        assert_eq!(tries, 1);

        // No wait: one try.
        let got: Result<(), _> = retry_while_busy(
            Duration::ZERO,
            pause,
            || Err("busy"),
            |_: &&str| true,
            |_| panic!("no sleep without a wait"),
        );
        assert_eq!(got, Err(("busy", true)));
        assert!(busy_refusal("hw:1,0", Duration::ZERO).starts_with("hw:1,0 is busy."));
        assert!(busy_refusal("hw:1,0", Duration::from_secs(8)).contains("still busy after 8 s"));
    }

    #[test]
    fn offered_rates_cover_common_rates_and_fixed_ones() {
        // A sound server's wide span, a codec at 44.1 to 48 kHz, and a
        // receiver fixed at 250 kHz.
        let rates = rates_offered([(1, 384_000), (44_100, 48_000), (250_000, 250_000)]);
        assert_eq!(rates.first(), Some(&8_000));
        assert!(rates.contains(&250_000));
        assert!(rates.contains(&48_000));
        assert!(!rates.contains(&1));
        assert!(rates.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(rates_offered([(44_100, 48_000)]), vec![44_100, 48_000]);
        assert!(rates_offered([]).is_empty());
    }

    #[test]
    fn hosts_list_the_default_first() {
        let hosts = hosts();
        if let Some(first) = hosts.first() {
            assert!(first.is_default);
            assert_eq!(first.id, first.name.to_lowercase());
        }
        assert!(hosts.iter().filter(|host| host.is_default).count() <= 1);
    }

    #[test]
    fn an_unknown_host_names_the_ones_on_offer() {
        let err = input_devices_on(Some("no-such-host")).unwrap_err();
        assert!(
            matches!(&err, AudioError::Host(m) if m.contains("no-such-host")),
            "{err}"
        );
    }

    #[test]
    fn iq_needs_two_device_channels() {
        assert_eq!(InputChannels::Mono.ring_channels(), 1);
        assert_eq!(InputChannels::Iq.ring_channels(), 2);
        assert_eq!(InputChannels::default(), InputChannels::Mono);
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

    #[test]
    fn each_ear_gets_its_own_sound() {
        let ring = SpscRing::new(1_024);
        let pairs: Vec<f32> = (0..300).flat_map(|n| [n as f32, -(n as f32)]).collect();
        assert_eq!(ring.push_slice(&pairs), pairs.len());
        let mut out = vec![9.0; 310 * 3];
        assert_eq!(render_pairs(&ring, &mut out, 3, |s| s), 300);
        for (n, frame) in out.chunks(3).enumerate() {
            let n = if n < 300 { n as f32 } else { 0.0 };
            assert_eq!(frame, [n, -n, 0.0]);
        }
        // Half a pair waits for the other half.
        assert_eq!(ring.push_slice(&[1.0]), 1);
        let mut out = [9.0; 2];
        assert_eq!(render_pairs(&ring, &mut out, 2, |s| s), 0);
        assert_eq!(out, [0.0; 2]);
        assert_eq!(ring.push_slice(&[0.5]), 1);
        let mut one = [9.0; 1];
        assert_eq!(render_pairs(&ring, &mut one, 1, |s| s), 1);
        assert_eq!(one, [0.75]);
    }
}
