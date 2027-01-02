// SPDX-License-Identifier: GPL-2.0-or-later

//! Sound cards through the suite's shared `fathom-audio`, where ALSA is not
//! the system's audio (Core Audio on macOS, WASAPI on Windows).
//!
//! The device callback only pushes into or pops from a lock-free ring. The
//! blocking [`Capture`] and [`Playback`] calls wait on that ring from the
//! modem's own threads. The device runs at its own rate, which
//! [`Capture::rate`] and [`Playback::rate`] report; the modem converts.

use std::io;
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathom_audio::{AudioError, AudioStream, SpscRing, StreamHealth};

use crate::lost::Lost;
use crate::{Capture, DeviceConfig, DeviceInfo, Playback};

/// How long a blocking call sleeps between looks at the ring.
const POLL: Duration = Duration::from_millis(2);

/// The name the operator gives for the system default device.
const DEFAULT: &str = "default";

fn device_name(config: &DeviceConfig) -> Option<&str> {
    let name = config.name.trim();
    (!name.is_empty() && name != DEFAULT).then_some(name)
}

fn ring_len(rate: u32, latency: Duration) -> usize {
    let samples = f64::from(rate) * latency.as_secs_f64() * 4.0;
    (samples as usize).max(4_096)
}

fn io_error(err: AudioError) -> io::Error {
    match err {
        AudioError::Device(_) => io::Error::new(io::ErrorKind::NotFound, err.to_string()),
        AudioError::Format(_) => io::Error::new(io::ErrorKind::Unsupported, err.to_string()),
        AudioError::Host(_) | AudioError::Stream(_) => io::Error::other(err.to_string()),
    }
}

/// A device stream kept on its own thread, because a stream handle may not
/// move between threads on every platform. Dropping this stops the stream.
struct Holder {
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Holder {
    fn start(
        open: impl FnOnce() -> Result<AudioStream, AudioError> + Send + 'static,
    ) -> io::Result<(Self, StreamHealth)> {
        let (ready_tx, ready_rx) = mpsc::channel();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let thread =
            thread::Builder::new()
                .name("audio-stream".into())
                .spawn(move || match open() {
                    Ok(stream) => {
                        let _ = ready_tx.send(Ok(stream.health()));
                        let _ = stop_rx.recv();
                        drop(stream);
                    }
                    Err(err) => {
                        let _ = ready_tx.send(Err(err));
                    }
                })?;
        match ready_rx.recv() {
            Ok(Ok(health)) => Ok((
                Self {
                    stop: Some(stop_tx),
                    thread: Some(thread),
                },
                health,
            )),
            Ok(Err(err)) => {
                let _ = thread.join();
                Err(io_error(err))
            }
            Err(_) => {
                let _ = thread.join();
                Err(io::Error::other("the audio stream thread stopped"))
            }
        }
    }
}

impl Drop for Holder {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub(crate) fn devices() -> io::Result<Vec<DeviceInfo>> {
    let mut out: Vec<DeviceInfo> = Vec::new();
    for device in fathom_audio::input_devices().map_err(io_error)? {
        out.push(DeviceInfo {
            name: device.name,
            description: String::new(),
            input: true,
            output: false,
        });
    }
    for device in fathom_audio::output_devices().map_err(io_error)? {
        match out.iter_mut().find(|known| known.name == device.name) {
            Some(known) => known.output = true,
            None => out.push(DeviceInfo {
                name: device.name,
                description: String::new(),
                input: false,
                output: true,
            }),
        }
    }
    Ok(out)
}

/// A sound card input.
pub(crate) struct SharedCapture {
    ring: Arc<SpscRing<f32>>,
    rate: u32,
    health: StreamHealth,
    lost: Lost,
    _stream: Holder,
}

impl SharedCapture {
    pub(crate) fn open(config: &DeviceConfig) -> io::Result<Self> {
        let name = device_name(config);
        let format = fathom_audio::input_format(name).map_err(io_error)?;
        let ring = Arc::new(SpscRing::new(ring_len(
            format.sample_rate_hz,
            config.latency,
        )));
        let (owned, shared) = (name.map(str::to_owned), Arc::clone(&ring));
        let (stream, health) =
            Holder::start(move || fathom_audio::open_input(owned.as_deref(), shared))?;
        Ok(Self {
            ring,
            rate: format.sample_rate_hz,
            health,
            lost: Lost::default(),
            _stream: stream,
        })
    }
}

impl Capture for SharedCapture {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn read(&mut self, out: &mut [f32]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        self.lost.check(self.health.dropped())?;
        loop {
            let n = self.ring.pop_slice(out);
            if n > 0 {
                return Ok(n);
            }
            thread::sleep(POLL);
        }
    }
}

/// A sound card output.
pub(crate) struct SharedPlayback {
    ring: Arc<SpscRing<f32>>,
    rate: u32,
    _stream: Holder,
}

impl SharedPlayback {
    pub(crate) fn open(config: &DeviceConfig) -> io::Result<Self> {
        let name = device_name(config);
        let format = fathom_audio::output_format(name).map_err(io_error)?;
        let ring = Arc::new(SpscRing::new(ring_len(
            format.sample_rate_hz,
            config.latency,
        )));
        let (owned, shared) = (name.map(str::to_owned), Arc::clone(&ring));
        let (stream, _) =
            Holder::start(move || fathom_audio::open_output(owned.as_deref(), shared))?;
        Ok(Self {
            ring,
            rate: format.sample_rate_hz,
            _stream: stream,
        })
    }
}

impl Playback for SharedPlayback {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn write(&mut self, samples: &[f32]) -> io::Result<()> {
        let mut sent = 0;
        while sent < samples.len() {
            sent += self.ring.push_slice(&samples[sent..]);
            if sent < samples.len() {
                thread::sleep(POLL);
            }
        }
        Ok(())
    }

    fn drain(&mut self) -> io::Result<()> {
        // Wait for the ring to empty, then for the device's own buffer.
        let limit = Instant::now()
            + Duration::from_secs_f64(self.ring.capacity() as f64 / f64::from(self.rate.max(1)))
            + Duration::from_secs(1);
        while !self.ring.is_empty() {
            if Instant::now() >= limit {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "the sound card stopped taking samples",
                ));
            }
            thread::sleep(POLL);
        }
        thread::sleep(Duration::from_millis(50));
        Ok(())
    }
}
