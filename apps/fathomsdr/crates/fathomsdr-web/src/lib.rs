//! Recordings, waterfall lines and receivers for the app view.
//!
//! The page reads the recording's data file a piece at a time and passes
//! the bytes with the capture sample they start at. Nothing here opens a
//! device, uses the network or sends anything to a radio.

use fathom_dsp::Resampler;
use fathomsdr_core::{
    decode, BlockReader, Demod, ListenEvent, Listener, ReceiverConfig, Recording, Spectrum,
    Squelch, VirtualReceiver,
};
use serde_json::{json, Value};
use wasm_bindgen::prelude::wasm_bindgen;

/// Samples handed to the receivers at once.
const BLOCK: usize = 16_384;
/// Audio rate asked of every receiver, Hz.
const AUDIO_RATE: f64 = 16_000.0;

/// One recording and the receivers listening to it.
#[wasm_bindgen]
pub struct Workspace {
    recording: Recording,
    spectrum: Option<Spectrum>,
    receivers: Vec<Receiver>,
}

struct Receiver {
    id: u32,
    settings: Settings,
    listener: Listener,
    audio: Vec<f32>,
    /// To the output rate, made when the receiver's own rate is known.
    resampler: Option<Resampler>,
}

#[derive(Clone, Copy)]
struct Settings {
    config: ReceiverConfig,
    squelch: bool,
    blanker: bool,
    reduce_db: f64,
}

impl Settings {
    fn listener(self) -> Listener {
        let mut listener = Listener::new(self.config, self.squelch.then(|| Squelch::new(8.0, 5.0)));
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
        })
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
        let settings = Settings {
            config,
            squelch,
            blanker,
            reduce_db,
        };
        let listener = settings.listener();
        match self.receivers.iter_mut().find(|r| r.id == id) {
            Some(r) => {
                r.settings = settings;
                r.listener = listener;
                r.resampler = None;
            }
            None => self.receivers.push(Receiver {
                id,
                settings,
                listener,
                audio: Vec::new(),
                resampler: None,
            }),
        }
        Ok(())
    }

    pub fn remove_receiver(&mut self, id: u32) {
        self.receivers.retain(|r| r.id != id);
    }

    /// Start every receiver afresh, before playing from another place.
    pub fn restart(&mut self) {
        for r in &mut self.receivers {
            r.listener = r.settings.listener();
            r.audio.clear();
            r.resampler = None;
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
                let noticed = r
                    .listener
                    .process_block(&block, &mut r.audio)
                    .map_err(|e| e.to_string())?;
                events.extend(noticed.iter().map(|event| describe(r.id, event)));
            }
        }
        Ok(Value::Array(events).to_string())
    }

    /// Receiver `id`'s audio since this was last called, at `rate` Hz.
    pub fn take_audio(&mut self, id: u32, rate: u32) -> Vec<f32> {
        let Some(r) = self.receivers.iter_mut().find(|r| r.id == id) else {
            return Vec::new();
        };
        let native = r.listener.audio_rate().unwrap_or(0.0).round() as u32;
        let audio = std::mem::take(&mut r.audio);
        if native == rate {
            return audio;
        }
        if r.resampler.is_none() {
            r.resampler = Resampler::new(native, rate).ok();
        }
        let mut out = Vec::new();
        if let Some(resampler) = &mut r.resampler {
            resampler.process(&audio, &mut out);
        }
        out
    }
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
