//! Sound-card capture done by the shell, so the page never depends on the
//! webview's `getUserMedia`.
//!
//! Every desktop webview has its own limits on browser capture. WebKitGTK
//! (Linux) gives a mono track at the page's rate, so a stereo I/Q input arrives
//! with Q equal to I and every station shows twice, mirrored about the dial.
//! WebView2 (Windows) and WKWebView (macOS) mix to the page's 48 kHz and may
//! fold stereo to mono or run voice processing. The shell opens the card itself
//! at the exact rate asked for and streams interleaved `f32` frames to the page
//! over a Tauri channel:
//!
//! - Linux: PipeWire first: its nodes are every source the desktop has,
//!   virtual ones included. Without PipeWire, a PulseAudio server's sources
//!   and a JACK server's input ports, whichever run. Always, each card
//!   straight through ALSA (`plughw`, no resampling) for when no server runs or the
//!   card should be read past it.
//! - Windows: WASAPI shared mode, through cpal.
//! - macOS: Core Audio, through cpal.
//!
//! Elsewhere the list is empty and the page keeps using the browser input.

use serde::Serialize;
use tauri::ipc::{Channel, InvokeResponseBody};

/// A capture that is running, from whichever backend opened it.
enum Running {
    #[cfg(target_os = "linux")]
    Alsa(linux::Running),
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    Portable(portable::Running),
}

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
impl Running {
    fn token(&self) -> u64 {
        match self {
            #[cfg(target_os = "linux")]
            Running::Alsa(run) => run.token,
            Running::Portable(run) => run.token,
        }
    }

    fn rate_and_channels(&self) -> (u32, u32) {
        match self {
            #[cfg(target_os = "linux")]
            Running::Alsa(run) => (run.sample_rate, run.channels),
            Running::Portable(run) => (run.sample_rate, run.channels),
        }
    }

    fn halt(self) {
        match self {
            #[cfg(target_os = "linux")]
            Running::Alsa(run) => run.halt(),
            Running::Portable(run) => run.halt(),
        }
    }
}

/// ALSA names the Linux list gives cards it reads directly.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn is_alsa_name(device: &str) -> bool {
    device.starts_with("plughw:") || device.starts_with("hw:")
}

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
fn open_backend(
    device: &str,
    rate: u32,
    channels: u32,
    token: u64,
    samples: Channel<InvokeResponseBody>,
    status: Channel<NativeStatus>,
) -> Result<Running, String> {
    #[cfg(target_os = "linux")]
    if is_alsa_name(device) {
        return linux::open(device, rate, channels, token, samples, status).map(Running::Alsa);
    }
    portable::open(device, rate, channels, token, samples, status).map(Running::Portable)
}

/// One capture device, as the input menu lists it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeInput {
    /// Backend name: an ALSA name such as `plughw:CARD=PCH,DEV=0`, a cpal
    /// device id, or `default` for the system's default input.
    pub id: String,
    pub label: String,
    /// Rates the card can run at, from [`OFFERED_RATES`]. Empty when the
    /// backend cannot tell before opening (ALSA): the page offers its own list.
    pub rates: Vec<u32>,
    /// The rate the system runs the card at now, when known.
    pub default_rate: Option<u32>,
    /// Most channels the card gives. Zero when unknown.
    pub max_channels: u32,
    /// The system's default input, which follows the operating system's choice.
    pub is_default: bool,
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
    /// Audio was thrown away because the page fell behind. `frames` counts
    /// every frame lost since the capture began; sent at most once a second.
    Dropped { frames: u64 },
}

/// No audio for this long once it has flowed means the card has gone, even
/// when the sound server says nothing (a hot-unplugged PipeWire node).
const STALL: std::time::Duration = std::time::Duration::from_millis(1500);
/// The first audio may take longer: a server can hold a card a few seconds before it starts.
const FIRST_AUDIO: std::time::Duration = std::time::Duration::from_secs(5);

/// The one capture the window may have open.
#[derive(Default)]
pub struct NativeCapture {
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    running: parking_lot::Mutex<Option<Running>>,
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    next_token: std::sync::atomic::AtomicU64,
}

impl NativeCapture {
    /// Stop the capture with this token. `None` stops whatever is running.
    pub fn stop(&self, token: Option<u64>) {
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        {
            let mut running = self.running.lock();
            if token.is_none() || running.as_ref().map(Running::token) == token {
                if let Some(run) = running.take() {
                    run.halt();
                }
            }
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
        let _ = token;
    }

    /// Start a capture in place of any running one. The lock is held from the
    /// stop to the store, so two starts never both open a card, and a stop
    /// that comes while a start is opening waits for it and then ends it.
    pub fn start(
        &self,
        device: &str,
        rate: u32,
        channels: u32,
        samples: Channel<InvokeResponseBody>,
        status: Channel<NativeStatus>,
    ) -> Result<NativeStarted, String> {
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        {
            let mut running = self.running.lock();
            if let Some(run) = running.take() {
                run.halt();
            }
            let token = self
                .next_token
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                + 1;
            let run = open_backend(device, rate, channels, token, samples, status)?;
            let (sample_rate, channels) = run.rate_and_channels();
            let started = NativeStarted {
                token,
                sample_rate,
                channels,
            };
            *running = Some(run);
            Ok(started)
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
        {
            let _ = (device, rate, channels, samples, status);
            Err("Direct sound-card capture is not built for this system.".into())
        }
    }
}

/// Capture devices on this machine. Empty where there is no backend.
pub fn list_inputs() -> Vec<NativeInput> {
    #[cfg(target_os = "linux")]
    {
        // The sound server's inputs first: they are what the rest of the desktop uses.
        let mut inputs = portable::list();
        inputs.extend(linux::list());
        inputs
    }
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        portable::list()
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        Vec::new()
    }
}

/// Rates the menu offers when the card supports them. With I/Q, the rate is the
/// width of band on screen.
pub const OFFERED_RATES: [u32; 5] = [44_100, 48_000, 96_000, 192_000, 384_000];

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
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn input_label(card_name: &str, pcm_name: &str) -> String {
    let card_name = card_name.trim();
    let pcm_name = pcm_name.trim();
    if pcm_name.is_empty() || pcm_name == card_name {
        format!("{card_name} (direct)")
    } else {
        format!("{card_name}: {pcm_name} (direct)")
    }
}

/// Turn the card's interleaved frames into the page's: one channel for receiver
/// audio (the card's channels averaged, as a browser mixes them), or the first
/// two for I/Q (left I, right Q). A mono card asked for I/Q gives Q = 0.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "windows", target_os = "macos")),
    allow(dead_code)
)]
fn fold_channels<T: Copy>(
    input: &[T],
    card_channels: usize,
    wanted: usize,
    to_f32: impl Fn(T) -> f32,
    out: &mut Vec<f32>,
) {
    let card_channels = card_channels.max(1);
    if card_channels == wanted {
        out.extend(input.iter().map(|&sample| to_f32(sample)));
        return;
    }
    for frame in input.chunks_exact(card_channels) {
        if wanted == 1 {
            let sum: f32 = frame.iter().map(|&sample| to_f32(sample)).sum();
            out.push(sum / card_channels as f32);
        } else {
            for channel in 0..wanted {
                out.push(frame.get(channel).map_or(0.0, |&sample| to_f32(sample)));
            }
        }
    }
}

/// One shape the card offers, as cpal reports it, without the cpal types.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "windows", target_os = "macos")),
    allow(dead_code)
)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Offer {
    channels: u32,
    min_rate: u32,
    max_rate: u32,
    /// Lower is better; `None` is a sample format we do not read.
    format_rank: Option<u8>,
}

/// The offer to open for `rate` with at least `wanted` channels: the fewest
/// channels that will do, then the best sample format.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "windows", target_os = "macos")),
    allow(dead_code)
)]
fn pick_offer(offers: &[Offer], rate: u32, wanted: u32) -> Option<Offer> {
    let usable = |offer: &&Offer| {
        offer.format_rank.is_some() && (offer.min_rate..=offer.max_rate).contains(&rate)
    };
    offers
        .iter()
        .filter(usable)
        .filter(|offer| offer.channels >= wanted)
        .min_by_key(|offer| (offer.channels, offer.format_rank))
        // A mono card can still open for I/Q; the page warns that Q is missing.
        .or_else(|| {
            offers
                .iter()
                .filter(usable)
                .max_by_key(|offer| offer.channels)
        })
        .copied()
}

/// [`OFFERED_RATES`] the card can run at, plus the rate it runs at now.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "windows", target_os = "macos")),
    allow(dead_code)
)]
fn offered_rates(offers: &[Offer], current: Option<u32>) -> Vec<u32> {
    let mut rates: Vec<u32> = OFFERED_RATES
        .iter()
        .copied()
        .chain(current)
        .filter(|&rate| {
            offers.iter().any(|offer| {
                offer.format_rank.is_some() && (offer.min_rate..=offer.max_rate).contains(&rate)
            })
        })
        .collect();
    rates.sort_unstable();
    rates.dedup();
    rates
}

#[cfg_attr(
    not(any(target_os = "linux", target_os = "windows", target_os = "macos")),
    allow(dead_code)
)]
fn describe_offers(offers: &[Offer]) -> String {
    let rates = offered_rates(offers, None);
    let channels = offers.iter().map(|offer| offer.channels).max().unwrap_or(0);
    if rates.is_empty() {
        format!("up to {channels} channel(s)")
    } else {
        let list: Vec<String> = rates
            .iter()
            .map(|rate| format!("{} kHz", *rate as f64 / 1000.0))
            .collect();
        format!("{} with up to {channels} channel(s)", list.join(", "))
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
                    rates: Vec::new(),
                    default_rate: None,
                    max_channels: 0,
                    is_default: false,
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
                        "{device} is busy. Another program (a sound server, an SDR program or a browser tab) has it open; close it there and start again."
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
        let started = Instant::now();
        let mut last_audio: Option<Instant> = None;
        while !stop.load(Ordering::Relaxed) {
            // A capture stream only starts on its first read, and an overrun
            // recovery leaves it prepared again: start it, or the wait below
            // never wakes and a working card looks like it stopped.
            if pcm.state() == alsa::pcm::State::Prepared {
                if let Err(err) = pcm.start() {
                    if pcm.try_recover(err, true).is_err() {
                        if !stop.load(Ordering::Relaxed) {
                            let _ = status.send(NativeStatus::Fault {
                                message: format!("{device} did not start: {err}"),
                            });
                        }
                        break;
                    }
                    continue;
                }
            }
            // Wait with a timeout, so a card that goes quiet without an error
            // is noticed, and a stop is never stuck behind a read.
            match pcm.wait(Some(200)) {
                Ok(false) => {
                    let quiet = last_audio.map_or(started.elapsed() > super::FIRST_AUDIO, |at| {
                        at.elapsed() > super::STALL
                    });
                    if quiet {
                        if !stop.load(Ordering::Relaxed) {
                            let _ = status.send(NativeStatus::Fault {
                                message: format!("{device} stopped sending audio."),
                            });
                        }
                        break;
                    }
                    continue;
                }
                Ok(true) => {}
                Err(err) => {
                    if pcm.try_recover(err, true).is_err() {
                        if !stop.load(Ordering::Relaxed) {
                            let _ = status.send(NativeStatus::Fault {
                                message: format!("{device} stopped: {err}"),
                            });
                        }
                        break;
                    }
                    continue;
                }
            }
            match io.readi(&mut buf) {
                Ok(0) => continue,
                Ok(frames) => {
                    last_audio = Some(Instant::now());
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

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
mod portable {
    use super::{
        describe_offers, fold_channels, offered_rates, period_frames, pick_offer, to_le_bytes,
        NativeInput, NativeStatus, Offer,
    };
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{mpsc, Arc};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};
    use tauri::ipc::{Channel, InvokeResponseBody};

    /// The id of the system's default input. It follows the operating system's
    /// choice, so a Windows or macOS sound setting change is picked up at the next start.
    pub const DEFAULT_ID: &str = "default";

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

    /// Lower is better. Float first, then the deepest integers.
    fn format_rank(format: SampleFormat) -> Option<u8> {
        match format {
            SampleFormat::F32 => Some(0),
            SampleFormat::I32 => Some(1),
            SampleFormat::I24 => Some(2),
            SampleFormat::F64 => Some(3),
            SampleFormat::I16 => Some(4),
            SampleFormat::U16 => Some(5),
            SampleFormat::U8 => Some(6),
            _ => None,
        }
    }

    struct Shape {
        offer: Offer,
        format: SampleFormat,
    }

    fn shapes(device: &cpal::Device) -> Vec<Shape> {
        let Ok(configs) = device.supported_input_configs() else {
            return Vec::new();
        };
        configs
            .map(|range| Shape {
                offer: Offer {
                    channels: u32::from(range.channels()),
                    min_rate: range.min_sample_rate(),
                    max_rate: range.max_sample_rate(),
                    format_rank: format_rank(range.sample_format()),
                },
                format: range.sample_format(),
            })
            .collect()
    }

    /// JACK's one input: Fathom's own ports.
    const JACK_PORTS: &str = "Fathom's input ports";

    fn device_name(device: &cpal::Device) -> String {
        device
            .description()
            .map(|description| description.name().trim().to_string())
            .ok()
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| device.to_string())
    }

    /// A PulseAudio server opens a source at any rate asked for and resamples
    /// to it. For I/Q that fakes a wider band than the card has, so a source is
    /// offered at its own rate only. `Some(rate)` for such a source.
    fn server_resamples(server: cpal::HostId, device: &cpal::Device) -> Option<u32> {
        if server.to_string() != "pulseaudio" {
            return None;
        }
        device
            .default_input_config()
            .ok()
            .map(|config| config.sample_rate())
    }

    fn entry(
        server: cpal::HostId,
        device: &cpal::Device,
        id: String,
        label: String,
        is_default: bool,
    ) -> Option<NativeInput> {
        let shapes = shapes(device);
        let offers: Vec<Offer> = shapes.iter().map(|shape| shape.offer).collect();
        if !offers.iter().any(|offer| offer.format_rank.is_some()) {
            return None;
        }
        let default_rate = device
            .default_input_config()
            .ok()
            .map(|config| config.sample_rate());
        let rates = match server_resamples(server, device) {
            Some(native) => vec![native],
            None => offered_rates(&offers, default_rate),
        };
        Some(NativeInput {
            id,
            label,
            rates,
            default_rate,
            max_channels: offers.iter().map(|offer| offer.channels).max().unwrap_or(0),
            is_default,
        })
    }

    /// The sound servers to list, preferred first: WASAPI or Core Audio; on
    /// Linux PipeWire when it runs (it also serves PulseAudio and JACK
    /// programs, so those are not listed twice), else a PulseAudio server and
    /// a JACK server, whichever run. Empty leaves the direct ALSA cards.
    fn servers() -> Vec<cpal::HostId> {
        #[cfg(target_os = "linux")]
        {
            let up = cpal::available_hosts();
            if up.contains(&cpal::HostId::PipeWire)
                && cpal::host_from_id(cpal::HostId::PipeWire).is_ok()
            {
                return vec![cpal::HostId::PipeWire];
            }
            let mut servers = Vec::new();
            if up.contains(&cpal::HostId::PulseAudio) {
                servers.push(cpal::HostId::PulseAudio);
            }
            // JACK reports itself available whenever it is built in; a server
            // that is not running simply offers no input.
            servers.push(cpal::HostId::Jack);
            servers
        }
        #[cfg(not(target_os = "linux"))]
        {
            vec![cpal::default_host().id()]
        }
    }

    /// The name an input is listed under, so faults use the same words.
    fn shown_name(server: cpal::HostId, device: &cpal::Device) -> String {
        if server.to_string() == "jack" {
            tagged(server, JACK_PORTS)
        } else {
            tagged(server, &device_name(device))
        }
    }

    /// Linux lists several servers beside the direct cards, so say which is which.
    fn tagged(server: cpal::HostId, name: &str) -> String {
        match server_name(server) {
            Some(server) => format!("{name} ({server})"),
            None => name.to_string(),
        }
    }

    fn server_name(server: cpal::HostId) -> Option<&'static str> {
        if !cfg!(target_os = "linux") {
            return None;
        }
        Some(match server.to_string().as_str() {
            "pipewire" => "PipeWire",
            "pulseaudio" => "PulseAudio",
            "jack" => "JACK",
            _ => "ALSA",
        })
    }

    fn list_server(server: cpal::HostId, first: bool, inputs: &mut Vec<NativeInput>) {
        let Ok(host) = cpal::host_from_id(server) else {
            return;
        };
        let name = server.to_string();
        let default = host.default_input_device();
        let default_id = default.as_ref().and_then(|device| device.id().ok());
        if name == "jack" {
            // JACK has one input: Fathom's own ports, joined to the system
            // capture ports and free to patch to any other.
            if let (Some(device), Some(id)) = (&default, &default_id) {
                let label = tagged(server, JACK_PORTS);
                inputs.extend(entry(server, device, id.to_string(), label, false));
            }
            return;
        }
        // The preferred server's default is the system default; it follows
        // the desktop's choice of input.
        if first {
            if let Some(device) = &default {
                let label = if name == "pipewire" {
                    // PipeWire's default is a stand-in with no card name.
                    tagged(server, "System default")
                } else {
                    tagged(server, &format!("System default: {}", device_name(device)))
                };
                inputs.extend(entry(server, device, DEFAULT_ID.into(), label, true));
            }
        }
        if let Ok(devices) = host.input_devices() {
            for device in devices {
                let Ok(id) = device.id() else { continue };
                // The default is listed once, above, under its own id.
                if first && Some(&id) == default_id.as_ref() {
                    continue;
                }
                let id = id.to_string();
                // PipeWire's stand-in for "what the speakers play", named only `default_sink`.
                let label = if id == "pipewire:sink_default" {
                    "System default output, as heard".to_string()
                } else {
                    device_name(&device)
                };
                inputs.extend(entry(server, &device, id, tagged(server, &label), false));
            }
        }
    }

    pub fn list() -> Vec<NativeInput> {
        let mut inputs = Vec::new();
        for (index, server) in servers().into_iter().enumerate() {
            list_server(server, index == 0, &mut inputs);
        }
        // With no PipeWire or PulseAudio, a running JACK server is the default.
        if !inputs.iter().any(|input| input.is_default) {
            if let Some(first) = inputs.first_mut() {
                first.is_default = true;
            }
        }
        inputs
    }

    fn find(device: &str) -> Result<(cpal::HostId, cpal::Device), String> {
        let found = if device == DEFAULT_ID || device.is_empty() {
            servers().into_iter().find_map(|server| {
                cpal::host_from_id(server)
                    .ok()
                    .and_then(|host| host.default_input_device())
                    .map(|found| (server, found))
            })
        } else {
            device.parse::<cpal::DeviceId>().ok().and_then(|id| {
                cpal::host_from_id(id.host())
                    .ok()
                    .and_then(|host| host.device_by_id(&id))
                    .map(|found| (id.host(), found))
            })
        };
        found.ok_or_else(|| {
            if device == DEFAULT_ID {
                "There is no default input. Plug in a sound card or pick one in the system sound settings.".into()
            } else if device.starts_with("jack:") {
                "The JACK server is not running. Start it, then start again.".into()
            } else {
                "That input is not connected now. Plug it back in or pick another.".into()
            }
        })
    }

    /// Words for a refusal, with the fix where the system has one.
    fn explain(name: &str, err: &cpal::Error) -> String {
        match err.kind() {
            ErrorKind::PermissionDenied if cfg!(target_os = "windows") => format!(
                "Windows did not let Fathom open {name}. Turn on Settings › Privacy & security › Microphone › “Let desktop apps access your microphone”."
            ),
            ErrorKind::PermissionDenied if cfg!(target_os = "linux") => format!(
                "The sound server did not let Fathom open {name}. A sandbox or portal may be blocking audio capture."
            ),
            ErrorKind::PermissionDenied => format!(
                "macOS did not let Fathom open {name}. Allow Fathom in System Settings › Privacy & Security › Microphone, then start again."
            ),
            ErrorKind::DeviceBusy => format!(
                "{name} is busy. Another program has it open in exclusive mode; close it there and start again."
            ),
            _ if unplugged(err) => format!("{name} is not connected now."),
            _ => format!("{name} did not open: {err}"),
        }
    }

    /// The input went away. A PulseAudio server reports a source that is gone
    /// as "No such entity" rather than as a missing device.
    fn unplugged(err: &cpal::Error) -> bool {
        matches!(err.kind(), ErrorKind::DeviceNotAvailable)
            || err
                .to_string()
                .to_ascii_lowercase()
                .contains("no such entity")
    }

    /// Words for a fault while running.
    fn stopped(name: &str, err: &cpal::Error) -> String {
        if unplugged(err) {
            format!("{name} is not connected now.")
        } else {
            format!("{name} stopped: {err}")
        }
    }

    /// Faults worth stopping for. A default input that moves to a new card keeps running.
    fn fatal(err: &cpal::Error) -> bool {
        unplugged(err)
            || matches!(
                err.kind(),
                ErrorKind::DeviceNotAvailable
                    | ErrorKind::StreamInvalidated
                    | ErrorKind::PermissionDenied
                    | ErrorKind::DeviceBusy
            )
    }

    enum Event {
        Samples(Vec<f32>),
        Fault(String),
    }

    fn build<T>(
        device: &cpal::Device,
        config: cpal::StreamConfig,
        wanted: usize,
        events: mpsc::SyncSender<Event>,
        dropped: Arc<AtomicU64>,
        name: String,
    ) -> Result<cpal::Stream, cpal::Error>
    where
        T: SizedSample + Send + 'static,
        f32: FromSample<T>,
    {
        let card_channels = usize::from(config.channels);
        let faults = events.clone();
        device.build_input_stream::<T, _, _>(
            config,
            move |data: &[T], _| {
                let mut frames = Vec::with_capacity(data.len() / card_channels.max(1) * wanted);
                fold_channels(data, card_channels, wanted, f32::from_sample_, &mut frames);
                // Never block the audio thread. A full queue means the page has
                // stalled; dropping a block is better than a glitch for everyone.
                // The loss is counted, and the forwarding thread reports it.
                let count = (frames.len() / wanted.max(1)) as u64;
                if events.try_send(Event::Samples(frames)).is_err() {
                    dropped.fetch_add(count, Ordering::Relaxed);
                }
            },
            move |err| {
                if fatal(&err) {
                    let _ = faults.try_send(Event::Fault(stopped(&name, &err)));
                }
            },
            None,
        )
    }

    pub fn open(
        device_id: &str,
        rate: u32,
        channels: u32,
        token: u64,
        samples: Channel<InvokeResponseBody>,
        status: Channel<NativeStatus>,
    ) -> Result<Running, String> {
        let (server, device) = find(device_id)?;
        let name = shown_name(server, &device);
        if let Some(native) = server_resamples(server, &device) {
            if native != rate {
                return Err(format!(
                    "{name} runs at {} kHz. The sound server would resample it to {} kHz, which shows a band the card never heard; pick {} kHz, or the card's direct input.",
                    native as f64 / 1000.0,
                    rate as f64 / 1000.0,
                    native as f64 / 1000.0
                ));
            }
        }
        let shapes = shapes(&device);
        let offers: Vec<Offer> = shapes.iter().map(|shape| shape.offer).collect();
        let Some(offer) = pick_offer(&offers, rate, channels) else {
            return Err(format!(
                "{name} cannot run at {} kHz; it offers {}.",
                rate as f64 / 1000.0,
                describe_offers(&offers)
            ));
        };
        let format = shapes
            .iter()
            .find(|shape| shape.offer == offer)
            .map(|shape| shape.format)
            .unwrap_or(SampleFormat::F32);
        // A PulseAudio server's default record buffer hands audio over in
        // two-second lumps: the waterfall would jump, and the stall watchdog
        // would trip. Ask it for two periods (about 40 ms) at a time instead.
        let buffer_size = if server.to_string() == "pulseaudio" {
            cpal::BufferSize::Fixed((period_frames(rate) * 2) as cpal::FrameCount)
        } else {
            cpal::BufferSize::Default
        };
        let config = cpal::StreamConfig {
            channels: offer.channels as cpal::ChannelCount,
            sample_rate: rate,
            buffer_size,
        };
        let wanted = channels.max(1) as usize;
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = stop.clone();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
        // The stream lives and dies on its own thread, which also forwards the
        // audio, so the sound system's callback never waits on the page.
        let thread = std::thread::Builder::new()
            .name("fathom-capture".into())
            .spawn(move || {
                let (events_tx, events) = mpsc::sync_channel::<Event>(512);
                let dropped = Arc::new(AtomicU64::new(0));
                let lost = dropped.clone();
                let built = match format {
                    SampleFormat::I32 => {
                        build::<i32>(&device, config, wanted, events_tx, lost, name.clone())
                    }
                    SampleFormat::I24 => {
                        build::<cpal::I24>(&device, config, wanted, events_tx, lost, name.clone())
                    }
                    SampleFormat::F64 => {
                        build::<f64>(&device, config, wanted, events_tx, lost, name.clone())
                    }
                    SampleFormat::I16 => {
                        build::<i16>(&device, config, wanted, events_tx, lost, name.clone())
                    }
                    SampleFormat::U16 => {
                        build::<u16>(&device, config, wanted, events_tx, lost, name.clone())
                    }
                    SampleFormat::U8 => {
                        build::<u8>(&device, config, wanted, events_tx, lost, name.clone())
                    }
                    _ => build::<f32>(&device, config, wanted, events_tx, lost, name.clone()),
                };
                let stream = match built.and_then(|stream| stream.play().map(|()| stream)) {
                    Ok(stream) => stream,
                    Err(err) => {
                        let _ = ready_tx.send(Err(explain(&name, &err)));
                        return;
                    }
                };
                let _ = ready_tx.send(Ok(()));
                let feed = Feed {
                    events: &events,
                    dropped: &dropped,
                    name: &name,
                    wanted,
                    rate,
                };
                forward(&feed, &thread_stop, &samples, &status);
                drop(stream);
            })
            .map_err(|err| err.to_string())?;
        match ready_rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(())) => Ok(Running {
                token,
                sample_rate: rate,
                channels: wanted as u32,
                stop,
                thread: Some(thread),
            }),
            Ok(Err(message)) => {
                let _ = thread.join();
                Err(message)
            }
            Err(_) => {
                stop.store(true, Ordering::Relaxed);
                Err("The sound card did not start within 10 seconds.".into())
            }
        }
    }

    /// What the forwarding thread reads from the callback.
    struct Feed<'a> {
        events: &'a mpsc::Receiver<Event>,
        dropped: &'a AtomicU64,
        name: &'a str,
        wanted: usize,
        rate: u32,
    }

    /// Gather the callback's blocks into about 20 ms and send them to the page.
    /// Also the watchdog: a server that stops the stream without a word (a
    /// PipeWire node pulled out) leaves the queue empty, and that is a fault.
    fn forward(
        feed: &Feed,
        stop: &AtomicBool,
        samples: &Channel<InvokeResponseBody>,
        status: &Channel<NativeStatus>,
    ) {
        let block = period_frames(feed.rate) * feed.wanted;
        let mut pending: Vec<f32> = Vec::with_capacity(block * 2);
        let started = Instant::now();
        let mut last_audio: Option<Instant> = None;
        let mut reported = 0u64;
        let mut last_report = Instant::now();
        while !stop.load(Ordering::Relaxed) {
            let lost = feed.dropped.load(Ordering::Relaxed);
            if lost > reported && last_report.elapsed() >= Duration::from_secs(1) {
                reported = lost;
                last_report = Instant::now();
                let _ = status.send(NativeStatus::Dropped { frames: lost });
            }
            match feed.events.recv_timeout(Duration::from_millis(100)) {
                Ok(Event::Samples(frames)) => {
                    last_audio = Some(Instant::now());
                    pending.extend_from_slice(&frames);
                    if pending.len() < block {
                        continue;
                    }
                    // The page is gone or the channel closed: nothing left to feed.
                    if samples
                        .send(InvokeResponseBody::Raw(to_le_bytes(&pending)))
                        .is_err()
                    {
                        break;
                    }
                    pending.clear();
                }
                Ok(Event::Fault(message)) => {
                    if !stop.load(Ordering::Relaxed) {
                        let _ = status.send(NativeStatus::Fault { message });
                    }
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if stalled(started, last_audio) {
                        if !stop.load(Ordering::Relaxed) {
                            let _ = status.send(NativeStatus::Fault {
                                message: format!("{} stopped sending audio.", feed.name),
                            });
                        }
                        break;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    }

    fn stalled(started: Instant, last_audio: Option<Instant>) -> bool {
        match last_audio {
            Some(at) => at.elapsed() > super::STALL,
            None => started.elapsed() > super::FIRST_AUDIO,
        }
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

    fn offer(channels: u32, min_rate: u32, max_rate: u32, format_rank: Option<u8>) -> Offer {
        Offer {
            channels,
            min_rate,
            max_rate,
            format_rank,
        }
    }

    #[test]
    fn receiver_audio_averages_the_card_channels() {
        let mut out = Vec::new();
        fold_channels(&[0.5f32, 0.25, -1.0, 0.0], 2, 1, |s| s, &mut out);
        assert_eq!(out, vec![0.375, -0.5]);
    }

    #[test]
    fn iq_keeps_left_and_right_and_drops_extra_channels() {
        let mut out = Vec::new();
        fold_channels(&[1.0f32, 2.0, 9.0, 3.0, 4.0, 9.0], 3, 2, |s| s, &mut out);
        assert_eq!(out, vec![1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn a_mono_card_asked_for_iq_gives_q_of_zero() {
        let mut out = Vec::new();
        fold_channels(&[1.0f32, 2.0], 1, 2, |s| s, &mut out);
        assert_eq!(out, vec![1.0, 0.0, 2.0, 0.0]);
    }

    #[test]
    fn integer_samples_convert_through_the_given_function() {
        let mut out = Vec::new();
        fold_channels(&[i16::MAX, 0], 1, 1, |s: i16| s as f32 / 32768.0, &mut out);
        assert!((out[0] - 0.99997).abs() < 1e-4);
        assert_eq!(out[1], 0.0);
    }

    #[test]
    fn the_offer_with_the_fewest_channels_and_best_format_wins() {
        let offers = [
            offer(8, 48_000, 48_000, Some(0)),
            offer(2, 48_000, 48_000, Some(4)),
            offer(2, 48_000, 48_000, Some(0)),
            offer(2, 192_000, 192_000, Some(0)),
        ];
        assert_eq!(pick_offer(&offers, 48_000, 1), Some(offers[2]));
        assert_eq!(pick_offer(&offers, 48_000, 2), Some(offers[2]));
        assert_eq!(pick_offer(&offers, 192_000, 2), Some(offers[3]));
        assert_eq!(pick_offer(&offers, 96_000, 2), None);
    }

    #[test]
    fn a_mono_card_still_opens_for_iq() {
        let offers = [offer(1, 8_000, 96_000, Some(4))];
        assert_eq!(pick_offer(&offers, 96_000, 2), Some(offers[0]));
    }

    #[test]
    fn formats_we_cannot_read_are_skipped() {
        let offers = [offer(2, 48_000, 48_000, None)];
        assert_eq!(pick_offer(&offers, 48_000, 2), None);
        assert!(offered_rates(&offers, Some(48_000)).is_empty());
    }

    #[test]
    fn offered_rates_include_the_current_one() {
        let offers = [offer(2, 8_000, 192_000, Some(0))];
        assert_eq!(
            offered_rates(&offers, Some(22_050)),
            vec![22_050, 44_100, 48_000, 96_000, 192_000]
        );
        let fixed = [offer(2, 48_000, 48_000, Some(0))];
        assert_eq!(offered_rates(&fixed, Some(48_000)), vec![48_000]);
        assert_eq!(describe_offers(&fixed), "48 kHz with up to 2 channel(s)");
    }

    /// Needs a running sound server with a source whose label contains
    /// `FATHOM_TEST_SOURCE` and ends with `(FATHOM_TEST_SERVER)`, playing a
    /// steady 700 Hz tone: an I/Q pair (sine left, cosine right) when
    /// `FATHOM_TEST_CHANNELS` is 2 (the default), one channel when it is 1.
    /// With `FATHOM_TEST_UNPLUG` set, the harness removes the source soon after
    /// the capture opens, and the capture must report a fault.
    /// See `scripts/sound-server-capture-check.sh`.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore]
    fn sound_server_source_streams_frames() {
        use std::sync::{Arc, Mutex};
        let var = |name: &str| std::env::var(name).ok();
        let wanted = var("FATHOM_TEST_SOURCE").expect("FATHOM_TEST_SOURCE");
        let server = var("FATHOM_TEST_SERVER").expect("FATHOM_TEST_SERVER");
        let channels: u32 = var("FATHOM_TEST_CHANNELS")
            .and_then(|v| v.parse().ok())
            .unwrap_or(2);
        let inputs = list_inputs();
        for input in &inputs {
            eprintln!(
                "input: {} | {} | rates {:?} | ch {} | default {}",
                input.id, input.label, input.rates, input.max_channels, input.is_default
            );
        }
        let input = inputs
            .iter()
            .find(|input| input.label.contains(&wanted))
            .expect("the source is listed");
        assert!(
            input.label.ends_with(&format!("({server})")),
            "{}",
            input.label
        );
        let rate = var("FATHOM_TEST_RATE")
            .and_then(|v| v.parse().ok())
            .or(input.default_rate)
            .unwrap_or(48_000);
        let got: Arc<Mutex<Vec<f32>>> = Arc::default();
        let sink = got.clone();
        let samples = Channel::new(move |body| {
            if let InvokeResponseBody::Raw(bytes) = body {
                let mut sink = sink.lock().unwrap();
                sink.extend(
                    bytes
                        .chunks_exact(4)
                        .map(|b| f32::from_le_bytes(b.try_into().unwrap())),
                );
            }
            Ok(())
        });
        let faults: Arc<Mutex<Vec<String>>> = Arc::default();
        let fault_sink = faults.clone();
        let status = Channel::new(move |body| {
            eprintln!("status: {body:?}");
            fault_sink.lock().unwrap().push(format!("{body:?}"));
            Ok(())
        });
        if server == "PulseAudio" {
            // The server would resample any other rate, so only the source's own is offered.
            assert_eq!(input.rates.len(), 1, "{:?}", input.rates);
        }
        let capture = NativeCapture::default();
        let started = capture
            .start(&input.id, rate, channels, samples, status)
            .expect("opens");
        assert_eq!((started.sample_rate, started.channels), (rate, channels));
        // The harness may patch a JACK input only once it exists.
        std::fs::write(std::env::temp_dir().join("fathom-capture-open"), b"").ok();
        if var("FATHOM_TEST_UNPLUG").is_some() {
            let waited = std::time::Instant::now();
            while faults.lock().unwrap().is_empty() && waited.elapsed().as_secs() < 8 {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            let got = faults.lock().unwrap().clone();
            eprintln!("after unplug: {got:?}");
            assert!(
                got.iter()
                    .any(|event| event.contains("stopped") || event.contains("not connected")),
                "no fault: {got:?}"
            );
            capture.stop(Some(started.token));
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(2500));
        capture.stop(Some(started.token));
        let frames = got.lock().unwrap().clone();
        let width = channels as usize;
        let seconds = frames.len() as f64 / width as f64 / rate as f64;
        eprintln!("captured {seconds:.2} s at {rate} Hz, {channels} channel(s)");
        assert!(seconds > 1.8, "only {seconds} s arrived");
        // Judge the last second, after any link or patch has settled.
        let tail = &frames[frames.len() - rate as usize * width..];
        let power = |channel: usize| -> f64 {
            tail.chunks_exact(width)
                .map(|frame| (frame[channel] as f64).powi(2))
                .sum::<f64>()
                / rate as f64
        };
        let i_rms = power(0).sqrt();
        eprintln!("I rms {i_rms:.3}");
        assert!(i_rms > 0.05, "too quiet: {i_rms}");
        if width == 2 {
            let q_rms = power(1).sqrt();
            let iq: f64 = tail
                .chunks_exact(2)
                .map(|frame| frame[0] as f64 * frame[1] as f64)
                .sum::<f64>()
                / rate as f64;
            let correlation = iq / (i_rms * q_rms);
            eprintln!("Q rms {q_rms:.3}, I·Q correlation {correlation:.3}");
            // A sine and a cosine: both loud, and independent (Q is not a copy of I).
            assert!(q_rms > 0.05);
            assert!(correlation.abs() < 0.2);
        }
        let crossings = tail
            .chunks_exact(width)
            .map(|frame| frame[0])
            .collect::<Vec<_>>()
            .windows(2)
            .filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0)
            .count();
        eprintln!("tone {crossings} Hz");
        assert!((crossings as f64 - 700.0).abs() < 15.0);
    }
}
