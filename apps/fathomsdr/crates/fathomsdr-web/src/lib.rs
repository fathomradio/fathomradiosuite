//! Recordings, waterfall lines and receivers for the app view.
//!
//! The page reads the recording's data file a piece at a time and passes
//! the bytes with the capture sample they start at. Nothing here opens a
//! device, uses the network or sends anything to a radio.

use std::io::{Error, Read, Seek, SeekFrom};

use fathom_dsp::Resampler;
use fathomsdr_core::{
    decode, name_tells, Block, BlockReader, Broadcast, DataRegion, DeEmphasis, Demod, ListenEvent,
    Listener, ReceiverConfig, ReceiverError, Recording, RecordingWriter, Scene, Simulation,
    Spectrum, Squelch, StationBand, StationReceiver, StationScan, Tuning, VirtualReceiver, WaveIq,
};
use serde_json::{json, Value};
use wasm_bindgen::prelude::{wasm_bindgen, JsValue};

/// Samples handed to the receivers at once.
const BLOCK: usize = 16_384;
/// Audio rate asked of every receiver, Hz.
const AUDIO_RATE: f64 = 16_000.0;

/// A recording of made-up signals, as its two files. `kind` is `modes` or
/// `fm`.
#[wasm_bindgen]
pub struct MadeUp {
    simulation: Simulation,
    writer: RecordingWriter<Vec<u8>>,
}

#[wasm_bindgen]
impl MadeUp {
    #[wasm_bindgen(constructor)]
    pub fn new(kind: &str) -> Result<MadeUp, String> {
        let scene = Scene::named(kind).ok_or("unknown signals")?;
        let mut writer = RecordingWriter::new(scene.datatype(), scene.sample_rate(), Vec::new())
            .map_err(|e| e.to_string())?;
        let tuning = Tuning {
            frequency_hz: Some(scene.center_hz()),
            ..Tuning::default()
        };
        writer
            .begin_segment(tuning, false)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            simulation: Simulation::new(scene),
            writer,
        })
    }

    pub fn rate(&self) -> f64 {
        self.writer.recording().sample_rate
    }

    /// What there is to hear: `[{hz, widthHz, mode, about}]`.
    pub fn signals(&self) -> String {
        let one = |s: &fathomsdr_core::MadeUp| {
            let mode = match s.demod {
                Demod::Am => "am",
                Demod::Usb => "usb",
                Demod::Lsb => "lsb",
                Demod::Cw { .. } => "cw",
                Demod::Fm { .. } if s.width_hz > 100_000.0 => "wfm",
                Demod::Fm { .. } => "fm",
            };
            json!({ "hz": s.dial_hz, "widthHz": s.width_hz, "mode": mode, "about": s.about })
        };
        let all = self.simulation.scene().signals();
        Value::from_iter(all.iter().map(one)).to_string()
    }

    /// Make this many samples more, so that the page can breathe in between.
    pub fn grow(&mut self, samples: usize) -> Result<(), String> {
        let mut part = vec![[0.0; 2]; samples.min(BLOCK)];
        let mut left = samples;
        while left > 0 {
            let part = &mut part[..left.min(BLOCK)];
            self.simulation.fill(part);
            self.writer.write_iq(part).map_err(|e| e.to_string())?;
            left -= part.len();
        }
        Ok(())
    }

    pub fn meta(&self) -> Result<String, String> {
        let recording = self.writer.recording();
        recording.to_sigmf_meta().map_err(|e| e.to_string())
    }

    /// The samples, once.
    pub fn data(self) -> Result<Vec<u8>, String> {
        let (data, _) = self.writer.finish().map_err(|e| e.to_string())?;
        Ok(data)
    }
}

#[wasm_bindgen]
extern "C" {
    /// A file the page reads for this module: its `size`, and `read` for the
    /// bytes from one place to another.
    pub type PageFile;
    #[wasm_bindgen(method, getter)]
    fn size(this: &PageFile) -> f64;
    #[wasm_bindgen(method, catch)]
    fn read(this: &PageFile, from: f64, to: f64) -> Result<Vec<u8>, JsValue>;
}

/// Reads a [`PageFile`] from a place of its own.
struct Reader {
    file: PageFile,
    at: u64,
}

impl Read for Reader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let to = self.at + out.len() as u64;
        let bytes = self
            .file
            .read(self.at as f64, to as f64)
            .map_err(|_| Error::other("the file could not be read"))?;
        let count = bytes.len().min(out.len());
        out[..count].copy_from_slice(&bytes[..count]);
        self.at += count as u64;
        Ok(count)
    }
}

impl Seek for Reader {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => (self.file.size() as u64).checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        self.at = at.ok_or_else(|| Error::other("no such place in the file"))?;
        Ok(self.at)
    }
}

/// An I/Q recording that another program wrote as a WAV file.
#[wasm_bindgen]
pub struct Wave {
    wave: WaveIq,
    center_hz: Option<f64>,
    utc_ns: Option<i128>,
}

#[wasm_bindgen]
impl Wave {
    /// Read the header. What it does not say is taken from the file's name.
    #[wasm_bindgen(constructor)]
    pub fn new(file: PageFile, name: &str) -> Result<Wave, String> {
        Self::open(&mut Reader { file, at: 0 }, name)
    }

    /// `{centerHz, dataStart, sampleBytes, samples, cutShort}`. The bytes are those
    /// in the file.
    pub fn info(&self) -> String {
        let bytes = self.wave.sample_bytes() as u64;
        json!({
            "centerHz": self.center_hz,
            "dataStart": self.wave.data_start,
            "sampleBytes": bytes,
            "samples": self.wave.data_bytes / bytes,
            "cutShort": self.wave.cut_short,
        })
        .to_string()
    }

    /// `SigMF` metadata for the samples that `convert` gives.
    pub fn meta(&self, center_hz: f64) -> Result<String, String> {
        let wave = &self.wave;
        let mut writer = RecordingWriter::new(wave.datatype(), wave.sample_rate, Vec::new())
            .map_err(|e| e.to_string())?;
        let tuning = Tuning {
            frequency_hz: Some(center_hz),
            utc_ns: self.utc_ns,
            ..Tuning::default()
        };
        writer
            .begin_segment(tuning, false)
            .map_err(|e| e.to_string())?;
        let recording = writer.recording();
        recording.to_sigmf_meta().map_err(|e| e.to_string())
    }

    /// Whole samples of the file as `meta` describes them.
    pub fn convert(&self, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        self.wave.convert(bytes, false, &mut out);
        out
    }
}

impl Wave {
    fn open(file: &mut (impl Read + Seek), name: &str) -> Result<Self, String> {
        let wave = WaveIq::read(file).map_err(|e| e.to_string())?;
        let (center_hz, utc_ns) = name_tells(name);
        Ok(Self {
            center_hz: wave.center_hz.or(center_hz),
            utc_ns: wave.utc_ns.or(utc_ns),
            wave,
        })
    }
}

/// One recording and the receivers listening to it.
#[wasm_bindgen]
pub struct Workspace {
    recording: Recording,
    spectrum: Option<Spectrum>,
    receivers: Vec<Receiver>,
    scan: Option<StationScan>,
}

struct Receiver {
    id: u32,
    settings: Settings,
    engine: Engine,
    /// One channel, or left and right.
    audio: [Vec<f32>; 2],
    /// To the output rate, made when the receiver's own rate is known.
    resamplers: [Option<Resampler>; 2],
}

enum Engine {
    One(Box<Listener>),
    Broadcast(Box<Station>),
}

/// A receiver for a broadcast station, set up when the capture's center is known.
struct Station {
    dial_hz: f64,
    kind: Broadcast,
    mono: bool,
    rx: Option<StationReceiver>,
    outside: bool,
    pairs: Vec<[f32; 2]>,
}

impl Station {
    fn process(&mut self, block: &Block, audio: &mut [Vec<f32>; 2]) -> Vec<ListenEvent> {
        self.pairs.clear();
        let done = match &mut self.rx {
            Some(rx) => rx.process_block(block, &mut self.pairs),
            None => {
                let center = block.center_hz.unwrap_or(f64::NAN);
                StationReceiver::new(self.dial_hz, self.kind, center, block.sample_rate).and_then(
                    |mut rx| {
                        rx.set_mono(self.mono);
                        rx.set_auto_level(true);
                        let done = rx.process_block(block, &mut self.pairs);
                        self.rx = Some(rx);
                        done
                    },
                )
            }
        };
        for pair in &self.pairs {
            audio[0].push(pair[0]);
            audio[1].push(pair[1]);
        }
        match done {
            Ok(()) => self.outside = false,
            Err(error) if !self.outside => {
                self.outside = true;
                return vec![ListenEvent::Unavailable {
                    at_sample: block.start_sample,
                    error,
                }];
            }
            Err(_) => {}
        }
        Vec::new()
    }
}

#[derive(Clone, Copy)]
enum Settings {
    One(OneSettings),
    Broadcast {
        dial_hz: f64,
        kind: Broadcast,
        mono: bool,
    },
}

impl Settings {
    fn engine(self) -> Engine {
        match self {
            Self::One(one) => Engine::One(Box::new(one.listener())),
            Self::Broadcast {
                dial_hz,
                kind,
                mono,
            } => Engine::Broadcast(Box::new(Station {
                dial_hz,
                kind,
                mono,
                rx: None,
                outside: false,
                pairs: Vec::new(),
            })),
        }
    }
}

#[derive(Clone, Copy)]
struct OneSettings {
    config: ReceiverConfig,
    squelch: bool,
    blanker: bool,
    reduce_db: f64,
}

impl OneSettings {
    fn listener(self) -> Listener {
        let squelch = self.squelch.then(|| Squelch::new(8.0, 5.0));
        let mut listener = Listener::new(self.config, squelch).with_auto_level();
        if self.blanker {
            listener = listener.with_blanker();
        }
        if self.reduce_db > 0.0 {
            listener = listener.with_noise_reduction(self.reduce_db);
        }
        listener
    }
}

#[wasm_bindgen]
impl Workspace {
    /// Read a recording's SigMF metadata.
    #[wasm_bindgen(constructor)]
    pub fn new(meta: &str) -> Result<Workspace, String> {
        let recording = Recording::from_sigmf_meta(meta).map_err(|e| e.to_string())?;
        Ok(Self {
            recording,
            spectrum: None,
            receivers: Vec::new(),
            scan: None,
        })
    }

    /// Go on with what a live receiver gave since: the same samples, with
    /// more captures or without the oldest. The receivers stay as they are.
    pub fn follow(&mut self, meta: &str) -> Result<(), String> {
        let new = Recording::from_sigmf_meta(meta).map_err(|e| e.to_string())?;
        let same = |a: &Recording| (a.sample_rate, a.datatype);
        if same(&new) != same(&self.recording) {
            return Err("the receiver gives something else now".into());
        }
        self.recording = new;
        Ok(())
    }

    /// Where a receiver has to go to search all of `band`, in Hz. Nothing
    /// when its capture is too narrow for one channel.
    pub fn tunings(&self, band: &str) -> Result<Vec<f64>, String> {
        Ok(station_band(band)?.tunings(self.recording.sample_rate))
    }

    /// `{rate, format, sampleBytes, segments: [{start, centerHz, utcMs, gainDb, lost}]}`
    pub fn info(&self) -> String {
        let segments: Vec<Value> = self
            .recording
            .segments
            .iter()
            .enumerate()
            .map(|(n, s)| {
                json!({
                    "start": s.sample_start,
                    "centerHz": s.frequency_hz,
                    "utcMs": s.utc_ns.map(|t| (t / 1_000_000) as i64),
                    "gainDb": s.gain_db,
                    "lost": self.recording.starts_discontinuity(n),
                })
            })
            .collect();
        json!({
            "rate": self.recording.sample_rate,
            "format": self.recording.datatype.name(),
            "sampleBytes": self.recording.datatype.sample_bytes(),
            "segments": segments,
        })
        .to_string()
    }

    /// One waterfall line in dBFS from the sample bytes given: `columns`
    /// levels from `low` to `high`, as offsets from the capture centre in
    /// Hz. Each column holds its strongest bin, so a narrow signal is never
    /// lost between columns.
    pub fn line(
        &mut self,
        bytes: &[u8],
        size: usize,
        low: f64,
        high: f64,
        columns: usize,
    ) -> Vec<f32> {
        if self.spectrum.as_ref().map(Spectrum::size) != Some(size) {
            self.spectrum = Spectrum::new(size);
        }
        let Some(spectrum) = &mut self.spectrum else {
            return Vec::new();
        };
        let line = spectrum.line(&decode(self.recording.datatype, bytes).0);
        if line.is_empty() || high <= low {
            return Vec::new();
        }
        let bin = |hz: f64| (hz / self.recording.sample_rate + 0.5) * size as f64;
        let (from, step) = (bin(low), (bin(high) - bin(low)) / columns as f64);
        (0..columns)
            .map(|c| {
                let start = (from + c as f64 * step).round().max(0.0) as usize;
                let end = ((from + (c + 1) as f64 * step).round() as usize).max(start + 1);
                line.get(start..end.min(size))
                    .unwrap_or(&[])
                    .iter()
                    .copied()
                    .fold(-200.0, f32::max)
            })
            .collect()
    }

    /// How many of these samples the receiver could not hold, so that it was
    /// overloaded.
    pub fn clipped(&self, bytes: &[u8]) -> usize {
        decode(self.recording.datatype, bytes).1
    }

    /// Add or change receiver `id`. `mode` is `am`, `fm`, `usb`, `lsb` or
    /// `cw`. Refused when the settings are not usable at `center_hz`.
    #[allow(clippy::too_many_arguments)]
    pub fn set_receiver(
        &mut self,
        id: u32,
        dial_hz: f64,
        width_hz: f64,
        mode: &str,
        squelch: bool,
        blanker: bool,
        reduce_db: f64,
        center_hz: f64,
    ) -> Result<(), String> {
        let demod = match mode {
            "am" => Demod::Am,
            "fm" => Demod::Fm {
                deviation_hz: width_hz / 5.0,
            },
            "usb" => Demod::Usb,
            "lsb" => Demod::Lsb,
            "cw" => Demod::Cw { pitch_hz: 600.0 },
            _ => return Err("unknown mode".into()),
        };
        let config = ReceiverConfig {
            dial_hz,
            bandwidth_hz: width_hz,
            demod,
            audio_rate_hz: AUDIO_RATE,
        };
        VirtualReceiver::new(config, center_hz, self.recording.sample_rate)
            .map_err(|e| e.to_string())?;
        let settings = OneSettings {
            config,
            squelch,
            blanker,
            reduce_db,
        };
        self.put(id, Settings::One(settings));
        Ok(())
    }

    /// Add receiver `id` for an FM broadcast station, or change it to one.
    /// Refused when the station does not fit the capture at `center_hz`.
    pub fn set_broadcast(
        &mut self,
        id: u32,
        dial_hz: f64,
        us75: bool,
        mono: bool,
        center_hz: f64,
    ) -> Result<(), String> {
        let de_emphasis = if us75 {
            DeEmphasis::Us75
        } else {
            DeEmphasis::Us50
        };
        self.put_station(id, dial_hz, Broadcast::Fm(de_emphasis), mono, center_hz)
    }

    /// Add receiver `id` for an AM broadcast station that can send stereo, or
    /// change it to one. Refused as `set_broadcast` does.
    pub fn set_am_stereo(
        &mut self,
        id: u32,
        dial_hz: f64,
        width_hz: f64,
        mono: bool,
        center_hz: f64,
    ) -> Result<(), String> {
        self.put_station(id, dial_hz, Broadcast::Am { width_hz }, mono, center_hz)
    }

    /// How much of the stereo receiver `id` lets through, from 0 to 1. Less
    /// than 0 when the station sends none, or it is no broadcast receiver.
    pub fn stereo(&self, id: u32) -> f32 {
        let receiver = self.receivers.iter().find(|r| r.id == id);
        let Some(Engine::Broadcast(station)) = receiver.map(|r| &r.engine) else {
            return -1.0;
        };
        let stereo = station.rx.as_ref().map(StationReceiver::stereo);
        stereo.filter(|s| s.pilot).map_or(-1.0, |s| s.blend)
    }

    /// What the station of broadcast receiver `id` says about itself, in
    /// JSON. `null` for nothing yet.
    pub fn station(&self, id: u32) -> String {
        let found = self.receivers.iter().find(|r| r.id == id);
        let Some(Engine::Broadcast(station)) = found.map(|r| &r.engine) else {
            return "null".into();
        };
        let Some((rx, data)) = station
            .rx
            .as_ref()
            .and_then(|rx| Some((rx, rx.station()?)))
            .filter(|(_, data)| data.identity().is_some())
        else {
            return "null".into();
        };
        // The Americas have another table, and the other treble.
        let region = match station.kind {
            Broadcast::Fm(DeEmphasis::Us75) => DataRegion::NorthAmerica,
            _ => DataRegion::Elsewhere,
        };
        let call = data
            .call_letters()
            .filter(|_| region == DataRegion::NorthAmerica);
        let text = data.text().filter(|t| !t.text.is_empty());
        json!({
            "identity": data.identity().map(|code| format!("{code:04X}")),
            "call": call,
            "names": data.names(),
            "partialName": data.partial_name(),
            "kind": data.kind(region),
            "text": text.as_ref().map(|t| &t.text),
            "complete": text.is_some_and(|t| t.complete),
            "traffic": data.traffic().1,
            "now": rx.has_data(),
        })
        .to_string()
    }

    /// Samples that a search for stations wants.
    pub fn scan_samples(&self) -> usize {
        StationScan::samples_wanted(self.recording.sample_rate)
    }

    /// Get ready to search the bytes for stations around `center_hz`. `band`
    /// is `fm`, `fm-200`, `am`, `am-10` or `sw`. Returns how many places to check.
    pub fn scan_start(
        &mut self,
        bytes: &[u8],
        center_hz: f64,
        band: &str,
    ) -> Result<usize, String> {
        let band = station_band(band)?;
        let samples = decode(self.recording.datatype, bytes).0;
        let scan = StationScan::new(samples, center_hz, self.recording.sample_rate, band);
        let (_, places) = scan.progress();
        self.scan = Some(scan);
        Ok(places)
    }

    /// Check one place: `{hz, snrDb, stereo, atCenter}`, or `null` for no
    /// station. Empty at the end.
    pub fn scan_step(&mut self) -> String {
        match self.scan.as_mut().and_then(StationScan::step) {
            None => {
                self.scan = None;
                String::new()
            }
            Some(None) => "null".into(),
            Some(Some(s)) => json!({
                "hz": s.hz, "snrDb": s.snr_db, "stereo": s.stereo, "atCenter": s.at_center,
            })
            .to_string(),
        }
    }

    fn put_station(
        &mut self,
        id: u32,
        dial_hz: f64,
        kind: Broadcast,
        mono: bool,
        center_hz: f64,
    ) -> Result<(), String> {
        StationReceiver::new(dial_hz, kind, center_hz, self.recording.sample_rate)
            .map_err(|e: ReceiverError| e.to_string())?;
        let settings = Settings::Broadcast {
            dial_hz,
            kind,
            mono,
        };
        self.put(id, settings);
        Ok(())
    }

    fn put(&mut self, id: u32, settings: Settings) {
        let new = Receiver {
            id,
            settings,
            engine: settings.engine(),
            audio: Default::default(),
            resamplers: [None, None],
        };
        match self.receivers.iter_mut().find(|r| r.id == id) {
            Some(r) => *r = new,
            None => self.receivers.push(new),
        }
    }

    pub fn remove_receiver(&mut self, id: u32) {
        self.receivers.retain(|r| r.id != id);
    }

    /// Start every receiver afresh, before playing from another place.
    pub fn restart(&mut self) {
        for r in &mut self.receivers {
            r.engine = r.settings.engine();
            r.audio = Default::default();
            r.resamplers = [None, None];
        }
    }

    /// Run the receivers over the bytes that start at capture sample
    /// `start`. Returns what each noticed, as
    /// `[{id, sample, state: "open"|"closed"|"outside", snrDb}]`; the audio
    /// is taken with `take_audio`.
    pub fn listen(&mut self, bytes: &[u8], start: f64) -> Result<String, String> {
        let count = (bytes.len() / self.recording.datatype.sample_bytes()) as u64;
        let start = start as u64;
        let end = start + count;
        let mut at = start;
        let mut events = Vec::new();
        let mut blocks = BlockReader::new(self.recording.clone(), bytes, BLOCK).starting_at(start);
        while at < end {
            let Some(block) = blocks.next() else { break };
            let block = block.map_err(|e| e.to_string())?;
            at = block.start_sample + block.samples.len() as u64;
            for r in &mut self.receivers {
                let noticed = match &mut r.engine {
                    Engine::One(listener) => listener
                        .process_block(&block, &mut r.audio[0])
                        .map_err(|e| e.to_string())?,
                    Engine::Broadcast(station) => station.process(&block, &mut r.audio),
                };
                events.extend(noticed.iter().map(|event| describe(r.id, event)));
            }
        }
        Ok(Value::Array(events).to_string())
    }

    /// Receiver `id`'s audio since this was last called, at `rate` Hz. A
    /// broadcast receiver gives all of the left and then all of the right.
    pub fn take_audio(&mut self, id: u32, rate: u32) -> Vec<f32> {
        let Some(r) = self.receivers.iter_mut().find(|r| r.id == id) else {
            return Vec::new();
        };
        let native = match &r.engine {
            Engine::One(listener) => listener.audio_rate(),
            Engine::Broadcast(station) => station.rx.as_ref().map(StationReceiver::audio_rate),
        };
        let native = native.unwrap_or(0.0).round() as u32;
        let mut out = Vec::new();
        for (audio, resampler) in r.audio.iter_mut().zip(&mut r.resamplers) {
            let audio = std::mem::take(audio);
            if native == rate {
                out.extend(audio);
                continue;
            }
            if resampler.is_none() {
                *resampler = Resampler::new(native, rate).ok();
            }
            if let Some(resampler) = resampler {
                resampler.process(&audio, &mut out);
            }
        }
        out
    }
}

fn station_band(name: &str) -> Result<StationBand, String> {
    Ok(match name {
        "fm" => StationBand::Fm100,
        "fm-200" => StationBand::Fm200,
        "am" => StationBand::Am9,
        "am-10" => StationBand::Am10,
        "sw" => StationBand::Shortwave,
        _ => return Err("unknown band".into()),
    })
}

fn describe(id: u32, event: &ListenEvent) -> Value {
    match event {
        ListenEvent::Opened { at_sample, snr_db } => {
            json!({"id": id, "sample": at_sample, "state": "open", "snrDb": snr_db})
        }
        ListenEvent::Closed { at_sample } => {
            json!({"id": id, "sample": at_sample, "state": "closed"})
        }
        ListenEvent::Unavailable { at_sample, .. } => {
            json!({"id": id, "sample": at_sample, "state": "outside"})
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const META: &str = include_str!("../../../examples/scan-net.sigmf-meta");
    const DATA: &[u8] = include_bytes!("../../../examples/scan-net.sigmf-data");
    const MOVED: &str = include_str!("../../../examples/two-captures.sigmf-meta");
    const MOVED_DATA: &[u8] = include_bytes!("../../../examples/two-captures.sigmf-data");
    const CENTER: f64 = 7_100_000.0;

    fn am(w: &mut Workspace, id: u32, squelch: bool) {
        w.set_receiver(id, 7_106_000.0, 3000.0, "am", squelch, false, 0.0, CENTER)
            .unwrap();
    }

    #[test]
    fn info_lists_every_capture() {
        let w = Workspace::new(MOVED).unwrap();
        let info: Value = serde_json::from_str(&w.info()).unwrap();
        assert_eq!(info["rate"], 48_000.0);
        assert_eq!(info["sampleBytes"], 2);
        assert_eq!(info["segments"][1]["start"], 64);
        assert_eq!(info["segments"][1]["centerHz"], 7_100_000.0);
        assert_eq!(info["segments"][1]["lost"], true);
        assert!(Workspace::new("{}").is_err());
    }

    #[test]
    fn a_wav_file_is_heard_like_a_recording() {
        // The example's samples, as 24-bit ones with a WAV header.
        let samples = decode(Workspace::new(META).unwrap().recording.datatype, DATA).0;
        let body: Vec<u8> = samples
            .iter()
            .flatten()
            .flat_map(|v| ((v * 8_388_607.0) as i32).to_le_bytes()[..3].to_vec())
            .collect();
        let mut file = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        file.extend(16u32.to_le_bytes());
        file.extend([1u16, 2].into_iter().flat_map(u16::to_le_bytes));
        file.extend([24_000u32, 144_000].into_iter().flat_map(u32::to_le_bytes));
        file.extend([6u16, 24].into_iter().flat_map(u16::to_le_bytes));
        file.extend(b"data");
        file.extend((body.len() as u32).to_le_bytes());
        file.extend(&body);
        let open = |name| Wave::open(&mut std::io::Cursor::new(&file), name).unwrap();

        let info: Value = serde_json::from_str(&open("evening.wav").info()).unwrap();
        assert_eq!(info["centerHz"], Value::Null);
        assert_eq!(
            (&info["dataStart"], &info["sampleBytes"]),
            (&44.into(), &6.into())
        );
        assert_eq!(info["samples"], samples.len());
        let wave = open("A_20270101_120000Z_7100kHz.wav");
        let info: Value = serde_json::from_str(&wave.info()).unwrap();
        assert_eq!(info["centerHz"], CENTER);

        let mut w = Workspace::new(&wave.meta(CENTER).unwrap()).unwrap();
        let info: Value = serde_json::from_str(&w.info()).unwrap();
        assert_eq!(info["segments"][0]["centerHz"], CENTER);
        assert_eq!(info["segments"][0]["utcMs"], 1_798_804_800_000i64);
        am(&mut w, 1, true);
        let events = w.listen(&wave.convert(&body), 0.0).unwrap();
        assert!(events.contains("\"open\""), "{events}");
        assert!(Wave::open(&mut std::io::Cursor::new(DATA), "a.wav").is_err());
    }

    #[test]
    fn a_live_receiver_goes_on_with_the_same_receivers() {
        // At first only the first capture is there.
        let mut meta: Value = serde_json::from_str(MOVED).unwrap();
        meta["captures"].as_array_mut().unwrap().truncate(1);
        let mut w = Workspace::new(&meta.to_string()).unwrap();
        w.set_receiver(1, 7_074e3, 3_000.0, "usb", false, false, 0.0, 7_074e3)
            .unwrap();
        w.listen(&MOVED_DATA[..2 * 64], 0.0).unwrap();
        w.follow(MOVED).unwrap();
        let events = w.listen(&MOVED_DATA[2 * 64..], 64.0).unwrap();
        assert!(events.contains("\"outside\""), "{events}");
        assert!(w.follow(META).is_err());
        assert_eq!(w.tunings("fm").unwrap(), [0.0; 0]);
        assert!(w.tunings("am").unwrap().len() > 20);
        assert!(w.tunings("dab").is_err());
    }

    #[test]
    fn the_carrier_shows_at_its_frequency() {
        let mut w = Workspace::new(META).unwrap();
        // 0.6 s in, while the carrier 6 kHz above the centre is on.
        let at = 2 * 14_400;
        let bytes = &DATA[at..at + 2 * 4096];
        let line = w.line(bytes, 1024, -12_000.0, 12_000.0, 240);
        let strongest = |line: &[f32]| {
            (0..line.len())
                .max_by(|&a, &b| line[a].total_cmp(&line[b]))
                .unwrap()
        };
        assert_eq!(line.len(), 240);
        assert_eq!(strongest(&line), 180);
        // The same carrier in the middle of a closer view with more bins.
        let close = w.line(bytes, 4096, 5000.0, 7000.0, 100);
        assert_eq!(strongest(&close), 50);
        assert!(w.line(&[], 1024, -1.0, 1.0, 10).is_empty());
        assert!(w.line(bytes, 1000, -1.0, 1.0, 10).is_empty());
        assert!(w.line(bytes, 1024, 1.0, 1.0, 10).is_empty());
    }

    #[test]
    fn samples_at_full_scale_are_counted() {
        // The second capture of this example has three.
        let w = Workspace::new(MOVED).unwrap();
        assert_eq!(w.clipped(MOVED_DATA), 3);
        assert_eq!(w.clipped(&MOVED_DATA[..2 * 64]), 0);
    }

    #[test]
    fn reading_in_pieces_gives_the_same_audio() {
        let play = |piece: usize| {
            let mut w = Workspace::new(META).unwrap();
            am(&mut w, 1, true);
            am(&mut w, 2, false);
            let mut events = Vec::new();
            let (mut gated, mut all) = (Vec::new(), Vec::new());
            for (n, bytes) in DATA.chunks(2 * piece).enumerate() {
                let text = w.listen(bytes, (n * piece) as f64).unwrap();
                let Value::Array(some) = serde_json::from_str(&text).unwrap() else {
                    panic!("{text}")
                };
                events.extend(some);
                gated.extend(w.take_audio(1, 48_000));
                all.extend(w.take_audio(2, 48_000));
            }
            (events, gated, all)
        };
        let whole = play(48_000);
        let pieces = play(2400);
        // The squelch needs the noise floor, which the first 16384 samples
        // give, so with small reads it can open that much later. It closes
        // at the same sample, and without a squelch the audio is the same
        // but for rounding.
        assert_eq!(pieces.0.len(), 2);
        assert_eq!(pieces.0[1], whole.0[1]);
        let late = pieces.0[0]["sample"].as_f64().unwrap() - whole.0[0]["sample"].as_f64().unwrap();
        assert!((0.0..16_384.0).contains(&late), "{late}");
        assert_eq!(pieces.2.len(), whole.2.len());
        let worst = pieces.2.iter().zip(&whole.2).map(|(x, y)| (x - y).abs());
        let worst = worst.fold(0.0, f32::max);
        assert!(worst < 1e-5, "{worst}");
        assert_eq!(whole.0.len(), 2);
        assert_eq!(whole.0[0]["state"], "open");
        assert_eq!(whole.0[1]["state"], "closed");
        // The audio kept is what was heard between opening and closing.
        let at = |n: usize| whole.0[n]["sample"].as_f64().unwrap();
        let open_s = (at(1) - at(0)) / 24_000.0;
        assert!((whole.1.len() as f64 / 48_000.0 - open_s).abs() < 0.001);
        assert!(whole.2.len() > 2 * whole.1.len());
    }

    #[test]
    fn a_broadcast_station_is_found_and_heard_on_two_channels() {
        const RATE: usize = 480_000;
        let meta = r#"{"global": {"core:datatype": "cu8", "core:sample_rate": 480000, "core:version": "1.0.0"},
            "captures": [{"core:sample_start": 0, "core:frequency": 100000000}], "annotations": []}"#;
        let turn = std::f64::consts::TAU;
        let mut phase = 0.0f64;
        let data: Vec<u8> = (0..RATE / 2)
            .flat_map(|n| {
                let t = n as f64 / RATE as f64;
                let (left, theta) = (0.6 * (turn * 1_000.0 * t).sin(), turn * 19_000.0 * t);
                let sent = left / 2.0 * (1.0 + (2.0 * theta).sin()) + 0.09 * theta.sin();
                phase = (phase + 75_000.0 * sent / RATE as f64).fract();
                let (sin, cos) = (turn * phase).sin_cos();
                [cos, sin].map(|v| (127.5 + 100.0 * v).round() as u8)
            })
            .collect();
        let mut w = Workspace::new(meta).unwrap();
        assert!(w.scan_samples() <= RATE / 2);
        assert!(w.scan_start(&data, 100.0e6, "dab").is_err());
        assert_eq!(w.scan_step(), "", "nothing was started");
        let places = w.scan_start(&data, 100.0e6, "fm").unwrap();
        let steps: Vec<String> = (0..places).map(|_| w.scan_step()).collect();
        assert_eq!(w.scan_step(), "");
        let found: Vec<Value> = steps
            .iter()
            .map(|s| serde_json::from_str(s).unwrap())
            .filter(|v: &Value| !v.is_null())
            .collect();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(
            (found[0]["hz"].as_f64(), found[0]["stereo"].as_bool()),
            (Some(100.0e6), Some(true))
        );

        assert!(w.set_broadcast(1, 100.2e6, false, false, 100.0e6).is_err());
        w.set_broadcast(1, 100.0e6, false, false, 100.0e6).unwrap();
        assert_eq!(w.listen(&data, 0.0).unwrap(), "[]");
        assert!(w.stereo(1) > 0.5 && w.stereo(2) < 0.0);
        assert_eq!((w.station(1), w.station(2)), ("null".into(), "null".into()));
        let audio = w.take_audio(1, 48_000);
        assert_eq!(audio.len() % 2, 0);
        let power = |side: &[f32]| side[side.len() / 2..].iter().map(|v| v * v).sum::<f32>();
        let (left, right) = audio.split_at(audio.len() / 2);
        assert!(power(left) > 10.0 * power(right));
        w.restart();
        assert!(w.stereo(1) < 0.0 && w.take_audio(1, 48_000).is_empty());
        w.set_receiver(1, 100.0e6, 8_000.0, "am", false, false, 0.0, 100.0e6)
            .unwrap();
        assert!(w.stereo(1) < 0.0);
    }

    #[test]
    fn an_am_station_is_heard_on_two_channels() {
        const RATE: usize = 48_000;
        let meta = r#"{"global": {"core:datatype": "ci16_le", "core:sample_rate": 48000, "core:version": "1.0.0"},
            "captures": [{"core:sample_start": 0, "core:frequency": 1000000}], "annotations": []}"#;
        let turn = std::f64::consts::TAU;
        let data: Vec<u8> = (0..4 * RATE)
            .flat_map(|n| {
                let t = n as f64 / RATE as f64;
                let left = 0.5 * (turn * 1_000.0 * t).sin();
                let phase = ((left + 0.05 * (turn * 25.0 * t).sin()) / (1.0 + left)).atan();
                let (sin, cos) = (turn * 5_000.0 * t + phase).sin_cos();
                let height = 10_000.0 * (1.0 + left);
                [cos, sin].map(|v| (height * v).round() as i16)
            })
            .flat_map(i16::to_le_bytes)
            .collect();
        let mut w = Workspace::new(meta).unwrap();
        assert!(w
            .set_am_stereo(1, 1_030e3, 10_000.0, false, 1_000e3)
            .is_err());
        for mono in [false, true] {
            w.set_am_stereo(1, 1_005e3, 10_000.0, mono, 1_000e3)
                .unwrap();
            assert_eq!(w.listen(&data, 0.0).unwrap(), "[]");
            assert_eq!(w.stereo(1) > 0.9, !mono);
            assert!(w.stereo(1) >= 0.0);
            assert_eq!(w.station(1), "null");
            let audio = w.take_audio(1, 48_000);
            let power = |side: &[f32]| {
                side[side.len() * 3 / 4..]
                    .iter()
                    .map(|v| v * v)
                    .sum::<f32>()
            };
            let (left, right) = audio.split_at(audio.len() / 2);
            assert_eq!(power(left) > 100.0 * power(right), !mono);
        }
    }

    #[test]
    fn a_receiver_outside_the_capture_is_refused_or_reported() {
        let mut w = Workspace::new(MOVED).unwrap();
        let mut set = |id, dial, width, mode: &str| {
            w.set_receiver(id, dial, width, mode, false, false, 0.0, 7_074_000.0)
        };
        assert!(set(1, 7_200_000.0, 3000.0, "am").is_err());
        assert!(set(1, 7_074_000.0, 0.0, "am").is_err());
        assert!(set(1, 7_074_000.0, 3000.0, "dstar").is_err());
        set(1, 7_074_000.0, 3000.0, "usb").unwrap();
        // The second capture is on 7.1 MHz, where 7.074 MHz does not fit.
        let events = w.listen(MOVED_DATA, 0.0).unwrap();
        assert!(events.contains("\"outside\"") && events.contains("\"sample\":64"));
        w.remove_receiver(1);
        w.restart();
        assert_eq!(w.listen(MOVED_DATA, 0.0).unwrap(), "[]");
        assert!(w.take_audio(1, 48_000).is_empty());
    }
}
