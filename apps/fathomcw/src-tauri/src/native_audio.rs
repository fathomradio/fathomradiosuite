//! Sound-card capture done by the shell, for the Linux window.
//!
//! WebKitGTK gives `getUserMedia` a mono track at the page's rate. A stereo I/Q
//! input then arrives with Q equal to I, so every station shows twice, mirrored
//! about the dial, and a 96 or 192 kHz card is cut to 48 kHz. On Linux the
//! shell opens the card through ALSA itself, at the exact rate asked for, and
//! streams interleaved `f32` frames to the page over a Tauri channel.
//!
//! Elsewhere the list is empty and the page keeps using the browser input.

use serde::Serialize;
use tauri::ipc::{Channel, InvokeResponseBody};

/// One capture device, as the input menu lists it.
#[derive(Clone, Debug, Serialize)]
pub struct NativeInput {
    /// ALSA name, e.g. `plughw:CARD=PCH,DEV=0`.
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeStarted {
    /// Pass back to `native_capture_stop`, so a late stop cannot end a newer capture.
    pub token: u64,
    pub sample_rate: u32,
    pub channels: u32,
}

/// Sent on the status channel. The sample channel carries only audio.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum NativeStatus {
    /// The card stopped delivering (unplugged, or taken by another program).
    Fault { message: String },
}

/// The one capture the window may have open.
#[derive(Default)]
pub struct NativeCapture {
    #[cfg(target_os = "linux")]
    running: parking_lot::Mutex<Option<linux::Running>>,
    #[cfg(target_os = "linux")]
    next_token: std::sync::atomic::AtomicU64,
}

impl NativeCapture {
    /// Stop the capture with this token. `None` stops whatever is running.
    pub fn stop(&self, token: Option<u64>) {
        #[cfg(target_os = "linux")]
        {
            let mut running = self.running.lock();
            if token.is_none() || running.as_ref().map(|run| run.token) == token {
                if let Some(run) = running.take() {
                    run.halt();
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = token;
    }

    pub fn start(
        &self,
        device: &str,
        rate: u32,
        channels: u32,
        samples: Channel<InvokeResponseBody>,
        status: Channel<NativeStatus>,
    ) -> Result<NativeStarted, String> {
        #[cfg(target_os = "linux")]
        {
            self.stop(None);
            let token = self
                .next_token
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                + 1;
            let run = linux::open(device, rate, channels, token, samples, status)?;
            let started = NativeStarted {
                token,
                sample_rate: run.sample_rate,
                channels: run.channels,
            };
            *self.running.lock() = Some(run);
            Ok(started)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (device, rate, channels, samples, status);
            Err("Direct sound-card capture is only built for Linux.".into())
        }
    }
}

/// Capture devices on this machine. Empty off Linux.
pub fn list_inputs() -> Vec<NativeInput> {
    #[cfg(target_os = "linux")]
    {
        linux::list()
    }
    #[cfg(not(target_os = "linux"))]
    {
        Vec::new()
    }
}

/// Frames per read: about 20 ms, so the waterfall moves smoothly and a stop is quick.
fn period_frames(rate: u32) -> usize {
    (rate as usize / 50).clamp(512, 8192)
}

/// Interleaved samples as little-endian bytes, which JavaScript reads as a `Float32Array`.
fn to_le_bytes(samples: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(samples.len() * 4);
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

/// Card labels people recognise; the ALSA name is kept in the id.
fn input_label(card_name: &str, pcm_name: &str) -> String {
    let card_name = card_name.trim();
    let pcm_name = pcm_name.trim();
    if pcm_name.is_empty() || pcm_name == card_name {
        format!("{card_name} (direct)")
    } else {
        format!("{card_name}: {pcm_name} (direct)")
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{input_label, period_frames, to_le_bytes, NativeInput, NativeStatus};
    use alsa::pcm::{Access, Format, HwParams, PCM};
    use alsa::{Direction, ValueOr};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};
    use tauri::ipc::{Channel, InvokeResponseBody};

    pub struct Running {
        pub token: u64,
        pub sample_rate: u32,
        pub channels: u32,
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    impl Running {
        pub fn halt(mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
        }
    }

    pub fn list() -> Vec<NativeInput> {
        let mut inputs = Vec::new();
        for card in alsa::card::Iter::new().flatten() {
            let Ok(ctl) = alsa::Ctl::from_card(&card, false) else {
                continue;
            };
            let Ok(info) = ctl.card_info() else { continue };
            let card_id = info.get_id().unwrap_or_default().to_string();
            let card_name = info
                .get_name()
                .map(str::to_string)
                .unwrap_or_else(|_| card_id.clone());
            if card_id.is_empty() {
                continue;
            }
            for device in alsa::ctl::DeviceIter::new(&ctl) {
                let Ok(device) = u32::try_from(device) else {
                    continue;
                };
                // Only devices with a capture side answer this.
                let Ok(pcm) = ctl.pcm_info(device, 0, Direction::Capture) else {
                    continue;
                };
                inputs.push(NativeInput {
                    id: format!("plughw:CARD={card_id},DEV={device}"),
                    label: input_label(&card_name, pcm.get_name().unwrap_or_default()),
                });
            }
        }
        inputs
    }

    /// PipeWire keeps a card for a few seconds after its last client goes, so a
    /// switch from the browser input to this one can find it busy at first.
    const BUSY_WAIT: Duration = Duration::from_secs(8);

    fn open_pcm(device: &str) -> Result<PCM, String> {
        let started = Instant::now();
        loop {
            match PCM::new(device, Direction::Capture, false) {
                Ok(pcm) => return Ok(pcm),
                Err(err) if err.errno() == EBUSY && started.elapsed() < BUSY_WAIT => {
                    std::thread::sleep(Duration::from_millis(250));
                }
                Err(err) if err.errno() == EBUSY => {
                    return Err(format!(
                        "{device} is busy. Another program (PipeWire, SDR++, a browser tab) has it open; close it there and start again."
                    ));
                }
                Err(err) => return Err(format!("{device} did not open: {err}")),
            }
        }
    }

    /// Linux `EBUSY`.
    const EBUSY: i32 = 16;

    fn configure(pcm: &PCM, device: &str, rate: u32, channels: u32) -> Result<(u32, u32), String> {
        let hwp = HwParams::any(pcm).map_err(|err| err.to_string())?;
        hwp.set_access(Access::RWInterleaved)
            .map_err(|err| err.to_string())?;
        // plughw converts the card's own format; it must not convert the rate,
        // or a 192 kHz request would come back as 48 kHz stretched to look wider.
        hwp.set_format(Format::FloatLE)
            .map_err(|err| err.to_string())?;
        hwp.set_rate_resample(false)
            .map_err(|err| err.to_string())?;
        hwp.set_channels(channels).map_err(|_| {
            let min = hwp.get_channels_min().unwrap_or(0);
            let max = hwp.get_channels_max().unwrap_or(0);
            format!("{device} cannot give {channels} channel(s); it offers {min}–{max}.")
        })?;
        hwp.set_rate(rate, ValueOr::Nearest).map_err(|_| {
            let min = hwp.get_rate_min().unwrap_or(0);
            let max = hwp.get_rate_max().unwrap_or(0);
            format!("{device} cannot run at {rate} Hz; it offers {min}–{max} Hz.")
        })?;
        let period = period_frames(rate) as alsa::pcm::Frames;
        hwp.set_period_size_near(period, ValueOr::Nearest)
            .map_err(|err| err.to_string())?;
        hwp.set_buffer_size_near(period * 8)
            .map_err(|err| err.to_string())?;
        pcm.hw_params(&hwp)
            .map_err(|err| format!("{device}: {err}"))?;
        let current = pcm.hw_params_current().map_err(|err| err.to_string())?;
        let got_rate = current.get_rate().map_err(|err| err.to_string())?;
        let got_channels = current.get_channels().map_err(|err| err.to_string())?;
        if got_rate != rate {
            return Err(format!("{device} opened at {got_rate} Hz, not {rate} Hz."));
        }
        Ok((got_rate, got_channels))
    }

    pub fn open(
        device: &str,
        rate: u32,
        channels: u32,
        token: u64,
        samples: Channel<InvokeResponseBody>,
        status: Channel<NativeStatus>,
    ) -> Result<Running, String> {
        let pcm = open_pcm(device)?;
        let (sample_rate, channels) = configure(&pcm, device, rate, channels)?;
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = stop.clone();
        let name = device.to_string();
        let thread = std::thread::Builder::new()
            .name("fathom-capture".into())
            .spawn(move || {
                read_loop(
                    pcm,
                    &name,
                    channels,
                    sample_rate,
                    &thread_stop,
                    &samples,
                    &status,
                )
            })
            .map_err(|err| err.to_string())?;
        Ok(Running {
            token,
            sample_rate,
            channels,
            stop,
            thread: Some(thread),
        })
    }

    fn read_loop(
        pcm: PCM,
        device: &str,
        channels: u32,
        rate: u32,
        stop: &AtomicBool,
        samples: &Channel<InvokeResponseBody>,
        status: &Channel<NativeStatus>,
    ) {
        let io = match pcm.io_f32() {
            Ok(io) => io,
            Err(err) => {
                let _ = status.send(NativeStatus::Fault {
                    message: format!("{device}: {err}"),
                });
                return;
            }
        };
        let mut buf = vec![0f32; period_frames(rate) * channels as usize];
        while !stop.load(Ordering::Relaxed) {
            match io.readi(&mut buf) {
                Ok(0) => continue,
                Ok(frames) => {
                    let used = frames * channels as usize;
                    // The page is gone or the channel closed: nothing left to feed.
                    if samples
                        .send(InvokeResponseBody::Raw(to_le_bytes(&buf[..used])))
                        .is_err()
                    {
                        break;
                    }
                }
                Err(err) => {
                    // An overrun is recoverable; an unplugged card is not.
                    if pcm.try_recover(err, true).is_err() {
                        if !stop.load(Ordering::Relaxed) {
                            let _ = status.send(NativeStatus::Fault {
                                message: format!("{device} stopped: {err}"),
                            });
                        }
                        break;
                    }
                }
            }
        }
        let _ = pcm.drop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_period_is_about_twenty_milliseconds() {
        assert_eq!(period_frames(48_000), 960);
        assert_eq!(period_frames(192_000), 3840);
        assert_eq!(period_frames(8_000), 512);
    }

    #[test]
    fn samples_cross_as_little_endian_f32() {
        let bytes = to_le_bytes(&[1.0, -0.5]);
        assert_eq!(bytes.len(), 8);
        assert_eq!(f32::from_le_bytes(bytes[0..4].try_into().unwrap()), 1.0);
        assert_eq!(f32::from_le_bytes(bytes[4..8].try_into().unwrap()), -0.5);
    }

    #[test]
    fn labels_drop_a_repeated_device_name() {
        assert_eq!(
            input_label("HDA Intel PCH", "ALC1220 Analog"),
            "HDA Intel PCH: ALC1220 Analog (direct)"
        );
        assert_eq!(
            input_label("USB Audio Device", "USB Audio Device"),
            "USB Audio Device (direct)"
        );
        assert_eq!(
            input_label("USB Audio Device", ""),
            "USB Audio Device (direct)"
        );
    }
}
