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
//! - Windows: WASAPI shared mode. macOS: Core Audio.
//!
//! `fathom-audio` lists and opens the devices and fills a ring. A thread here
//! empties the ring into the page.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
use fathom_audio::direct::{direct_inputs, open_direct, DirectOptions, DirectStream};
use fathom_audio::{
    describe_input, hosts, input_devices_on, open_input_with, AudioError, AudioStream,
    InputChannels, InputDetails, InputOptions, SpscRing, StallLimits, StreamHealth,
};
use serde::Serialize;
use tauri::ipc::{Channel, InvokeResponseBody};

use crate::native_decode::{DecodeChange, DecodeStart, DecodeUpdate, NativeDecoder};

/// The decoder that a capture feeds, once the page has asked for one.
type Tap = Arc<parking_lot::Mutex<Option<NativeDecoder>>>;

/// One capture device, as the input menu lists it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeInput {
    /// An ALSA name such as `plughw:CARD=PCH,DEV=0`, a `host:device` id, or
    /// `default` for the system's default input.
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

/// The id of the system's default input. It follows the operating system's
/// choice, so a changed sound setting is picked up at the next start.
const DEFAULT_ID: &str = "default";

/// Rates the menu offers when the card supports them. With I/Q, the rate is the
/// width of band on screen.
const OFFERED_RATES: [u32; 5] = [44_100, 48_000, 96_000, 192_000, 384_000];

/// A sound server can hold a card for a few seconds after its last client goes.
const BUSY_WAIT: Duration = Duration::from_secs(8);

/// Audio held while the page is busy. More is dropped and counted.
const RING_SECONDS: usize = 4;

struct Running {
    token: u64,
    sample_rate: u32,
    channels: u32,
    tap: Tap,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Running {
    /// Stop the capture and wait until the card is closed.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        *self.tap.lock() = None;
    }
}

/// The one capture the window may have open.
#[derive(Default)]
pub struct NativeCapture {
    running: parking_lot::Mutex<Option<Running>>,
    next_token: AtomicU64,
    /// The tap of the newest capture and its token. It has a lock of its own,
    /// because `running` is held for as long as a card takes to open.
    tap: parking_lot::Mutex<Option<(u64, Tap)>>,
}

impl NativeCapture {
    /// Stop the capture with this token. `None` stops whatever is running.
    pub fn stop(&self, token: Option<u64>) {
        let mut running = self.running.lock();
        if (token.is_none() || running.as_ref().map(|run| run.token) == token)
            && running.take().is_some()
        {
            log::info!("audio input stopped");
        }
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
        let mut running = self.running.lock();
        drop(running.take());
        let token = self.next_token.fetch_add(1, Ordering::Relaxed) + 1;
        let run = open(device, rate, channels, token, samples, status).map_err(|err| {
            log::warn!("audio input {device} did not open: {err}");
            err
        })?;
        let started = NativeStarted {
            token,
            sample_rate: run.sample_rate,
            channels: run.channels,
        };
        log::info!(
            "audio input {device} started: {} Hz, {} channel(s)",
            started.sample_rate,
            started.channels
        );
        *self.tap.lock() = Some((token, Arc::clone(&run.tap)));
        *running = Some(run);
        Ok(started)
    }

    /// Decode the capture with this token on native threads, from now on.
    pub fn decode(
        &self,
        token: u64,
        settings: DecodeStart,
        updates: Channel<DecodeUpdate>,
    ) -> Result<(), String> {
        let running = self.running.lock();
        let run = running
            .as_ref()
            .filter(|run| run.token == token)
            .ok_or("That input has stopped.")?;
        let send = move |update| updates.send(update).is_ok();
        let decoder =
            NativeDecoder::start(run.sample_rate, run.channels as usize, settings, 0, send)?;
        *run.tap.lock() = Some(decoder);
        Ok(())
    }

    /// Change a decoder setting. A capture that has ended takes none.
    pub fn change_decode(&self, token: u64, change: DecodeChange) {
        let newest = self.tap.lock().clone();
        let Some((_, tap)) = newest.filter(|(newest, _)| *newest == token) else {
            return;
        };
        let decoder = tap.lock();
        if let Some(decoder) = decoder.as_ref() {
            decoder.change(change);
        }
    }
}

/// ALSA names of cards read directly.
#[cfg(target_os = "linux")]
fn is_alsa_name(device: &str) -> bool {
    device.starts_with("plughw:") || device.starts_with("hw:")
}

/// The hosts to list, preferred first: WASAPI or Core Audio; on Linux PipeWire
/// when it runs (it also serves PulseAudio and JACK programs, so those are not
/// listed twice), else a PulseAudio and a JACK server, whichever run.
fn servers() -> Vec<String> {
    let up = hosts();
    if !cfg!(target_os = "linux") {
        return up.into_iter().take(1).map(|host| host.id).collect();
    }
    let has = |id: &str| up.iter().any(|host| host.id == id) && input_devices_on(Some(id)).is_ok();
    if has("pipewire") {
        return vec!["pipewire".into()];
    }
    ["pulseaudio", "jack"]
        .into_iter()
        .filter(|id| has(id))
        .map(str::to_string)
        .collect()
}

fn entry(id: String, label: String, details: InputDetails, is_default: bool) -> NativeInput {
    let current = details.default_rate_hz;
    NativeInput {
        id,
        label,
        rates: details
            .rates
            .into_iter()
            .filter(|rate| OFFERED_RATES.contains(rate) || Some(*rate) == current)
            .collect(),
        default_rate: current,
        max_channels: u32::from(details.max_channels),
        is_default,
    }
}

/// The default input's label. Linux servers already say it is the default.
fn default_label(listed: Option<String>) -> String {
    match listed {
        None => "System default".into(),
        Some(label) if label.starts_with("System default") => label,
        Some(label) => format!("System default: {label}"),
    }
}

/// Capture devices on this machine. The sound server's inputs come first: they
/// are what the rest of the desktop uses.
pub fn list_inputs() -> Vec<NativeInput> {
    let mut inputs = Vec::new();
    for (index, server) in servers().iter().enumerate() {
        let host = Some(server.as_str());
        let mut devices = input_devices_on(host).unwrap_or_else(|err| {
            log::warn!("audio inputs on {server} could not be listed: {err}");
            Vec::new()
        });
        // The preferred server's default is the system default. It is listed
        // once, under an id that follows the desktop's choice.
        if index == 0 && server != "jack" {
            let listed = devices
                .iter()
                .position(|device| device.is_default)
                .map(|at| devices.remove(at));
            // A server that does not answer for its default may still answer
            // for the device it named.
            let details = describe_input(host, None)
                .or_else(|_| describe_input(host, listed.as_ref().map(|d| d.id.as_str())));
            if let Ok(details) = details {
                let label = default_label(listed.map(|device| device.label));
                inputs.push(entry(DEFAULT_ID.into(), label, details, true));
            }
        }
        // JACK also names Fathom's output ports; only the input ones capture.
        devices.retain(|device| server != "jack" || device.is_default);
        for device in devices {
            if let Ok(details) = describe_input(host, Some(&device.id)) {
                inputs.push(entry(device.id, device.label, details, false));
            }
        }
    }
    // With no PipeWire or PulseAudio, a running JACK server is the default.
    if !inputs.iter().any(|input| input.is_default) {
        if let Some(first) = inputs.first_mut() {
            first.is_default = true;
        }
    }
    #[cfg(target_os = "linux")]
    inputs.extend(direct_inputs().into_iter().map(|card| NativeInput {
        id: card.id,
        label: card.label,
        rates: Vec::new(),
        default_rate: None,
        max_channels: 0,
        is_default: false,
    }));
    inputs
}

/// An open card, from whichever side opened it.
enum Card {
    Server(AudioStream),
    #[cfg(target_os = "linux")]
    Direct(DirectStream),
}

impl Card {
    fn open(
        device: &str,
        rate: u32,
        channels: InputChannels,
        ring: &Arc<SpscRing<f32>>,
    ) -> Result<Self, String> {
        #[cfg(target_os = "linux")]
        if is_alsa_name(device) {
            let options = DirectOptions {
                channels,
                busy_wait: BUSY_WAIT,
                ..DirectOptions::new(device, rate)
            };
            return open_direct(&options, Arc::clone(ring))
                .map(Card::Direct)
                .map_err(|err| words(device, err));
        }
        let (host, name) = if device == DEFAULT_ID || device.is_empty() {
            (servers().into_iter().next(), None)
        } else {
            let host = device.split_once(':').map(|(host, _)| host.to_string());
            (host, Some(device.to_string()))
        };
        let options = InputOptions {
            host,
            device: name,
            sample_rate_hz: Some(rate),
            channels,
            busy_wait: BUSY_WAIT,
        };
        open_input_with(&options, Arc::clone(ring))
            .map(Card::Server)
            .map_err(|err| words(device, err))
    }

    fn health(&self) -> StreamHealth {
        match self {
            Card::Server(stream) => stream.health(),
            #[cfg(target_os = "linux")]
            Card::Direct(stream) => stream.health(),
        }
    }

    fn sample_rate(&self) -> u32 {
        match self {
            Card::Server(stream) => stream.format().sample_rate_hz,
            #[cfg(target_os = "linux")]
            Card::Direct(stream) => stream.format().sample_rate_hz,
        }
    }
}

/// Why the input did not open, for the operator.
fn words(device: &str, err: AudioError) -> String {
    match err {
        AudioError::Device(why) if why == "no default device" => {
            "There is no default input. Plug in a sound card or pick one in the system sound settings.".into()
        }
        AudioError::Host(_) | AudioError::Device(_) if device.starts_with("jack:") => {
            "The JACK server is not running. Start it, then start again.".into()
        }
        AudioError::Device(why) if why.starts_with("no device named") => {
            "That input is not connected now. Plug it back in or pick another.".into()
        }
        AudioError::Host(why)
        | AudioError::Device(why)
        | AudioError::Format(why)
        | AudioError::Stream(why) => format!("{}.", why.trim_end_matches('.')),
    }
}

/// Frames sent to the page at a time: about 20 ms, so the waterfall moves
/// smoothly and a stop is quick.
fn period_frames(rate: u32) -> usize {
    (rate as usize / 50).clamp(512, 8192)
}

/// Interleaved samples as little-endian bytes, which JavaScript reads as a `Float32Array`.
fn to_le_bytes(samples: &[f32]) -> Vec<u8> {
    samples.iter().flat_map(|s| s.to_le_bytes()).collect()
}

fn open(
    device: &str,
    rate: u32,
    channels: u32,
    token: u64,
    samples: Channel<InvokeResponseBody>,
    status: Channel<NativeStatus>,
) -> Result<Running, String> {
    let layout = if channels == 2 {
        InputChannels::Iq
    } else {
        InputChannels::Mono
    };
    let width = usize::from(layout.ring_channels());
    let stop = Arc::new(AtomicBool::new(false));
    let tap = Tap::default();
    let (ready_tx, ready) = mpsc::sync_channel::<Result<u32, String>>(1);
    // The stream lives and dies on this thread: on some systems it cannot
    // move to another.
    let thread = {
        let device = device.to_string();
        let stop = Arc::clone(&stop);
        let tap = Arc::clone(&tap);
        std::thread::Builder::new()
            .name("fathom-capture".into())
            .spawn(move || {
                let ring = Arc::new(SpscRing::new(rate as usize * width * RING_SECONDS));
                let card = match Card::open(&device, rate, layout, &ring) {
                    Ok(card) => card,
                    Err(err) => {
                        let _ = ready_tx.send(Err(err));
                        return;
                    }
                };
                let _ = ready_tx.send(Ok(card.sample_rate()));
                let to = Page {
                    samples: &samples,
                    status: &status,
                    tap: &tap,
                };
                forward(&card.health(), &ring, width, rate, &stop, &to);
            })
            .map_err(|err| err.to_string())?
    };
    let mut running = Running {
        token,
        sample_rate: rate,
        channels: width as u32,
        tap,
        stop,
        thread: Some(thread),
    };
    match ready.recv_timeout(BUSY_WAIT + Duration::from_secs(10)) {
        Ok(Ok(rate)) => {
            running.sample_rate = rate;
            Ok(running)
        }
        Ok(Err(message)) => Err(message),
        Err(_) => {
            // The sound system never answered. Leave the thread to it.
            running.thread = None;
            Err("The sound card did not start in time.".into())
        }
    }
}

/// Where captured audio goes.
struct Page<'a> {
    samples: &'a Channel<InvokeResponseBody>,
    status: &'a Channel<NativeStatus>,
    tap: &'a Tap,
}

/// Send the ring to the page and the decoder about 20 ms at a time until stopped, and report
/// lost audio, a fault, or a card that goes quiet without a word (a PipeWire
/// node pulled out).
fn forward(
    health: &StreamHealth,
    ring: &SpscRing<f32>,
    width: usize,
    rate: u32,
    stop: &AtomicBool,
    to: &Page<'_>,
) {
    let mut block = vec![0.0; period_frames(rate) * width];
    let mut stall = health.watch_with(StallLimits::default());
    let mut reported = 0;
    let mut last_report = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let lost = health.dropped() / width as u64;
        if lost > reported && last_report.elapsed() >= Duration::from_secs(1) {
            reported = lost;
            last_report = Instant::now();
            log::warn!("audio input dropped {lost} frames so far: the page fell behind");
            let _ = to.status.send(NativeStatus::Dropped { frames: lost });
        }
        if ring.len() >= block.len() {
            let got = ring.pop_slice(&mut block);
            if let Some(decoder) = to.tap.lock().as_ref() {
                decoder.push(&block[..got]);
            }
            let body = InvokeResponseBody::Raw(to_le_bytes(&block[..got]));
            // The page is gone: nothing left to feed.
            if to.samples.send(body).is_err() {
                return;
            }
            continue;
        }
        let gone = health
            .fault()
            .or_else(|| stall.poll().map(|stall| stall.to_string()));
        if let Some(why) = gone {
            let message = format!("{}.", why.trim_end_matches('.'));
            let _ = to.status.send(NativeStatus::Fault { message });
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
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
    fn the_menu_keeps_the_useful_rates_and_the_current_one() {
        let details = InputDetails {
            rates: vec![8_000, 22_050, 44_100, 48_000, 88_200, 192_000],
            default_rate_hz: Some(22_050),
            max_channels: 2,
        };
        let input = entry("id".into(), "Card".into(), details, false);
        assert_eq!(input.rates, vec![22_050, 44_100, 48_000, 192_000]);
    }

    #[test]
    fn the_default_input_says_so_once() {
        assert_eq!(default_label(None), "System default");
        assert_eq!(
            default_label(Some("Microphone (USB)".into())),
            "System default: Microphone (USB)"
        );
        assert_eq!(
            default_label(Some("System default (PipeWire)".into())),
            "System default (PipeWire)"
        );
    }

    #[test]
    fn a_missing_input_says_what_to_do() {
        let ring = Arc::new(SpscRing::new(16));
        let host = hosts().remove(0).id;
        let missing = format!("{host}:no-such-device");
        let err = Card::open(&missing, 48_000, InputChannels::Mono, &ring)
            .err()
            .expect("opened a device that is not there");
        assert!(
            err.contains("not connected now") || err.contains("JACK server is not running"),
            "{err}"
        );
        let err = words("jack:x", AudioError::Host("down".into()));
        assert!(err.contains("JACK server is not running"), "{err}");
        let err = words("default", AudioError::Device("no default device".into()));
        assert!(err.contains("no default input"), "{err}");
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
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|b| f32::from_le_bytes(*b)),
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
                got.iter().any(
                    |event| event.contains("no longer available") || event.contains("no audio")
                ),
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
                .as_chunks::<2>()
                .0
                .iter()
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
