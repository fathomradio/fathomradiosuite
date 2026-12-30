// SPDX-License-Identifier: GPL-2.0-or-later

//! Capture straight from an ALSA card through `plughw`, without resampling.
//!
//! `plughw` converts the card's sample format and channel count, but rate
//! conversion is turned off, so a request the card cannot run at is refused
//! rather than stretched: a 192 kHz I/Q request never comes back as 48 kHz
//! made to look wider. A reader thread, not a real-time callback, moves the
//! samples into the [`SpscRing`] with [`crate::capture_loop::run`].
//!
//! Built on Linux with the `alsa-direct` feature.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use alsa::pcm::{Access, Format, HwParams, IO, PCM};
use alsa::{Direction as AlsaDirection, ValueOr};

use crate::capture_loop::{self, CaptureStream, LoopLimits, StreamState};
use crate::device::{
    busy_refusal, capture_frames, capture_iq_frames, retry_while_busy, AudioError, Direction,
    FaultKind, Health, InputChannels, StreamFault, StreamFormat, StreamHealth,
};
use crate::SpscRing;

/// Linux `EBUSY`.
const EBUSY: i32 = 16;

/// A card's capture device as `plughw` names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectInput {
    /// Name to open, such as `plughw:CARD=CODEC,DEV=0`.
    pub id: String,
    /// Name to show, such as `USB Audio CODEC (direct)`.
    pub label: String,
}

/// What to open with [`open_direct`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectOptions {
    /// Device id from [`direct_inputs`], or any ALSA PCM name.
    pub device: String,
    /// Rate the card must run at. It is not resampled.
    pub sample_rate_hz: u32,
    /// Mono or I/Q. Mono asks the card for one channel, I/Q for two.
    pub channels: InputChannels,
    /// How long to keep trying a card another program holds.
    pub busy_wait: Duration,
    /// When the reader gives up on a silent card.
    pub limits: LoopLimits,
}

impl DirectOptions {
    /// Open `device` at `sample_rate_hz` as mono, waiting up to 8 s for a
    /// busy card. A sound server can hold a card for a few seconds after its
    /// last client goes.
    #[must_use]
    pub fn new(device: impl Into<String>, sample_rate_hz: u32) -> Self {
        Self {
            device: device.into(),
            sample_rate_hz,
            channels: InputChannels::Mono,
            busy_wait: Duration::from_secs(8),
            limits: LoopLimits::default(),
        }
    }
}

/// A running direct capture. Dropping it stops the reader and waits for it.
pub struct DirectStream {
    health: Arc<Health>,
    format: StreamFormat,
    ring_channels: u16,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl DirectStream {
    /// The rate and channels the card opened with.
    #[must_use]
    pub fn format(&self) -> &StreamFormat {
        &self.format
    }

    /// Samples the ring receives for each frame: 1 for mono, 2 for I/Q.
    #[must_use]
    pub fn ring_channels(&self) -> u16 {
        self.ring_channels
    }

    /// Frames, drops and the fault, for another thread. A card that stops
    /// or never starts sets the fault.
    #[must_use]
    pub fn health(&self) -> StreamHealth {
        StreamHealth::from_health(Arc::clone(&self.health))
    }

    /// Stop the reader and wait for it.
    pub fn stop(mut self) {
        self.halt();
    }

    fn halt(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for DirectStream {
    fn drop(&mut self) {
        self.halt();
    }
}

/// Every card with a capture side, as `plughw` devices.
#[must_use]
pub fn direct_inputs() -> Vec<DirectInput> {
    let mut inputs = Vec::new();
    for card in alsa::card::Iter::new().flatten() {
        let Ok(ctl) = alsa::Ctl::from_card(&card, false) else {
            continue;
        };
        let Ok(info) = ctl.card_info() else { continue };
        let card_id = info.get_id().unwrap_or_default().to_string();
        if card_id.is_empty() {
            continue;
        }
        let card_name = info
            .get_name()
            .map(str::to_string)
            .unwrap_or_else(|_| card_id.clone());
        for device in alsa::ctl::DeviceIter::new(&ctl) {
            let Ok(device) = u32::try_from(device) else {
                continue;
            };
            // Only devices with a capture side answer this.
            let Ok(pcm) = ctl.pcm_info(device, 0, AlsaDirection::Capture) else {
                continue;
            };
            inputs.push(DirectInput {
                id: format!("plughw:CARD={card_id},DEV={device}"),
                label: direct_label(&card_name, pcm.get_name().unwrap_or_default()),
            });
        }
    }
    inputs
}

/// A card's label, with its PCM name when that adds anything.
#[must_use]
pub fn direct_label(card_name: &str, pcm_name: &str) -> String {
    let card_name = card_name.trim();
    let pcm_name = pcm_name.trim();
    if pcm_name.is_empty() || pcm_name == card_name {
        format!("{card_name} (direct)")
    } else {
        format!("{card_name}: {pcm_name} (direct)")
    }
}

/// Frames per read: about 20 ms, at least 512 and at most 8192.
#[must_use]
pub fn period_frames(rate: u32) -> usize {
    (rate as usize / 50).clamp(512, 8192)
}

/// Open a card directly and push its samples into `ring`.
///
/// # Errors
///
/// [`AudioError::Device`] when the card does not open or stays busy, and
/// [`AudioError::Format`] when it cannot run at the rate or channel count.
pub fn open_direct(
    options: &DirectOptions,
    ring: Arc<SpscRing<f32>>,
) -> Result<DirectStream, AudioError> {
    let device = options.device.clone();
    let pcm = retry_while_busy(
        options.busy_wait,
        Duration::from_millis(250),
        || PCM::new(&device, AlsaDirection::Capture, false),
        |err: &alsa::Error| err.errno() == EBUSY,
        std::thread::sleep,
    )
    .map_err(|(err, busy)| {
        if busy {
            AudioError::Device(busy_refusal(&device, options.busy_wait))
        } else {
            AudioError::Device(format!("{device} did not open: {err}"))
        }
    })?;
    let layout = options.channels;
    let channels = u32::from(layout.ring_channels());
    let rate = configure(&pcm, &device, options.sample_rate_hz, channels)?;
    let health = Arc::new(Health::new(&device));
    let stop = Arc::new(AtomicBool::new(false));
    let reader = {
        let health = Arc::clone(&health);
        let stop = Arc::clone(&stop);
        let device = device.clone();
        let limits = options.limits;
        move || read(pcm, &device, layout, rate, limits, &stop, &health, &ring)
    };
    let thread = std::thread::Builder::new()
        .name("fathom-direct-capture".into())
        .spawn(reader)
        .map_err(|err| AudioError::Stream(err.to_string()))?;
    Ok(DirectStream {
        health,
        format: StreamFormat {
            device,
            direction: Direction::Input,
            sample_rate_hz: rate,
            channels: layout.ring_channels(),
            sample_format: "f32".into(),
        },
        ring_channels: layout.ring_channels(),
        stop,
        thread: Some(thread),
    })
}

fn configure(pcm: &PCM, device: &str, rate: u32, channels: u32) -> Result<u32, AudioError> {
    let fail = |err: alsa::Error| AudioError::Device(format!("{device}: {err}"));
    let hwp = HwParams::any(pcm).map_err(fail)?;
    hwp.set_access(Access::RWInterleaved).map_err(fail)?;
    hwp.set_format(Format::float()).map_err(fail)?;
    // plughw may convert the format and channels, never the rate.
    hwp.set_rate_resample(false).map_err(fail)?;
    hwp.set_channels(channels).map_err(|_| {
        let min = hwp.get_channels_min().unwrap_or(0);
        let max = hwp.get_channels_max().unwrap_or(0);
        AudioError::Format(format!(
            "{device} cannot give {channels} channel(s); it offers {min} to {max}"
        ))
    })?;
    hwp.set_rate(rate, ValueOr::Nearest).map_err(|_| {
        let min = hwp.get_rate_min().unwrap_or(0);
        let max = hwp.get_rate_max().unwrap_or(0);
        AudioError::Format(format!(
            "{device} cannot run at {rate} Hz; it offers {min} to {max} Hz"
        ))
    })?;
    let period = period_frames(rate) as alsa::pcm::Frames;
    hwp.set_period_size_near(period, ValueOr::Nearest)
        .map_err(fail)?;
    hwp.set_buffer_size_near(period * 8).map_err(fail)?;
    pcm.hw_params(&hwp).map_err(fail)?;
    let current = pcm.hw_params_current().map_err(fail)?;
    let got = current.get_rate().map_err(fail)?;
    if got != rate {
        return Err(AudioError::Format(format!(
            "{device} opened at {got} Hz, not {rate} Hz"
        )));
    }
    Ok(got)
}

struct AlsaStream<'a> {
    pcm: &'a PCM,
    io: IO<'a, f32>,
}

impl CaptureStream for AlsaStream<'_> {
    type Error = alsa::Error;
    fn state(&self) -> StreamState {
        match self.pcm.state() {
            alsa::pcm::State::Prepared => StreamState::Prepared,
            alsa::pcm::State::Running => StreamState::Running,
            _ => StreamState::Other,
        }
    }
    fn start(&mut self) -> Result<(), alsa::Error> {
        self.pcm.start()
    }
    fn recover(&mut self, err: alsa::Error) -> bool {
        self.pcm.try_recover(err, true).is_ok()
    }
    fn wait(&mut self, timeout: Duration) -> Result<bool, alsa::Error> {
        let ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        self.pcm.wait(Some(ms))
    }
    fn read(&mut self, buf: &mut [f32]) -> Result<usize, alsa::Error> {
        self.io.readi(buf)
    }
}

#[allow(clippy::too_many_arguments)]
fn read(
    pcm: PCM,
    device: &str,
    layout: InputChannels,
    rate: u32,
    limits: LoopLimits,
    stop: &AtomicBool,
    health: &Health,
    ring: &SpscRing<f32>,
) {
    let channels = usize::from(layout.ring_channels());
    let fault = match pcm.io_f32() {
        Ok(io) => {
            let mut buf = vec![0f32; period_frames(rate) * channels];
            let mut stream = AlsaStream { pcm: &pcm, io };
            capture_loop::run(
                &mut stream,
                device,
                channels,
                &mut buf,
                limits,
                &|| stop.load(Ordering::Relaxed),
                &mut |block| {
                    let frames = block.len() / channels;
                    let (wanted, stored) = match layout {
                        InputChannels::Mono => (frames, capture_frames(ring, block, 1, |s| s)),
                        InputChannels::Iq => (frames * 2, capture_iq_frames(ring, block, 2, |s| s)),
                    };
                    health.count(frames, wanted, stored);
                    true
                },
            )
        }
        Err(err) => Some(format!("{device}: {err}")),
    };
    if let Some(message) = fault {
        health.set_fault(StreamFault {
            device: device.to_string(),
            kind: FaultKind::Backend(message),
        });
    }
    let _ = pcm.drop();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_name_the_card_and_the_pcm_once() {
        assert_eq!(
            direct_label("USB Audio CODEC", "USB Audio"),
            "USB Audio CODEC: USB Audio (direct)"
        );
        assert_eq!(
            direct_label("USB Audio CODEC", "USB Audio CODEC"),
            "USB Audio CODEC (direct)"
        );
        assert_eq!(
            direct_label(" HDA Intel PCH ", ""),
            "HDA Intel PCH (direct)"
        );
    }

    #[test]
    fn a_period_is_about_twenty_milliseconds_within_bounds() {
        assert_eq!(period_frames(48_000), 960);
        assert_eq!(period_frames(8_000), 512);
        assert_eq!(period_frames(192_000), 3_840);
        assert_eq!(period_frames(768_000), 8_192);
    }

    #[test]
    fn a_missing_card_is_refused_without_waiting() {
        let mut options = DirectOptions::new("plughw:CARD=NoSuchCard,DEV=0", 48_000);
        options.busy_wait = Duration::from_secs(30);
        let started = std::time::Instant::now();
        let ring = Arc::new(SpscRing::new(1024));
        let Err(err) = open_direct(&options, ring) else {
            panic!("no such card");
        };
        assert!(matches!(err, AudioError::Device(_)), "{err}");
        assert!(err.to_string().contains("NoSuchCard"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(5));
        // Every card this machine has is listed with a plughw name.
        for input in direct_inputs() {
            assert!(input.id.starts_with("plughw:CARD="), "{input:?}");
            assert!(input.label.ends_with("(direct)"), "{input:?}");
        }
    }
}
