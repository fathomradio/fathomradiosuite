//! Decoding of the shell's own sound-card input on native threads.
//!
//! WebAssembly in the window has one thread, so the page's decoder falls
//! behind on a crowded band. Audio the shell reads itself is decoded here
//! instead, on the pool of worker threads that the listener uses. The page
//! gets the channels and spots over a Tauri channel, and the waterfall still
//! comes from the page's own spectrum worker.

use std::sync::Arc;
use std::time::Duration;

use fathom_core::{BlankerLevel, Monitor, MonitorConfig, Tune};
use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

/// Audio handed to the decoder at a time, at least.
const BATCH: Duration = Duration::from_millis(100);
/// Audio held while a rescan runs. The decoder looks at the last 12 s, so
/// older audio is of no use to it.
const HELD_SECONDS: usize = 12;

/// The dial and how a tone on it becomes a frequency on the air.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecodeTune {
    dial_khz: f64,
    pitch_hz: f64,
    sideband: String,
    dial_reference: String,
    /// The dial comes from CAT, so a change means the radio really moved.
    #[serde(default)]
    follows_radio: bool,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct DecodeBand {
    low: f32,
    /// 0 is no upper limit.
    high: f32,
}

/// What the page's live worker is started with, for the decoder here.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecodeStart {
    tune: DecodeTune,
    sensitivity: f32,
    noise_blanker: String,
    band: DecodeBand,
    iq_balance: bool,
    /// Read I/Q frames as Q, I.
    swap_iq: bool,
}

/// A setting that changed. These are the messages the live worker takes.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DecodeChange {
    Tune { tune: DecodeTune },
    Sensitivity { value: f32 },
    Band { low: f32, high: f32 },
    Blanker { level: String },
    IqBalance { on: bool },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct IqState {
    rejection_db: Option<f32>,
    correcting: bool,
}

/// Sent when the copy changed or a spot was made.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecodeUpdate {
    channels: Box<RawValue>,
    spots: Vec<fathom_core::Spot>,
    bins: usize,
    bin_hz: f32,
    freq_min_hz: f32,
    sample_rate: u32,
    dial_khz: f64,
    level_dbfs: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    iq: Option<IqState>,
}

#[derive(Default)]
struct Held {
    audio: Vec<f32>,
    /// Audio was thrown away since the decoder last took some.
    gap: bool,
    changes: Vec<DecodeChange>,
    stop: bool,
}

#[derive(Default)]
struct Shared {
    held: Mutex<Held>,
    wake: Condvar,
}

/// A running decoder. Dropping it ends the decoder after the rescan it is on,
/// without waiting for that.
pub struct NativeDecoder {
    shared: Arc<Shared>,
    /// Values held at most: whole frames.
    limit: usize,
    width: usize,
}

impl Drop for NativeDecoder {
    fn drop(&mut self) {
        self.shared.held.lock().stop = true;
        self.shared.wake.notify_one();
    }
}

impl NativeDecoder {
    /// Decode `width` interleaved channels (2 for I/Q) at `rate`. `workers` 0
    /// is a thread per core less one. `send` returns false once nobody listens.
    pub fn start(
        rate: u32,
        width: usize,
        start: DecodeStart,
        workers: usize,
        mut send: impl FnMut(DecodeUpdate) -> bool + Send + 'static,
    ) -> Result<Self, String> {
        let shared = Arc::new(Shared::default());
        let batch = (rate as usize * BATCH.as_millis() as usize / 1000).max(1) * width;
        let theirs = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("fathom-decode".into())
            .spawn(move || {
                let mut ear = Ear::new(rate, width == 2, start, workers);
                log::info!("decoding on {} threads", ear.monitor.workers());
                while let Some((audio, gap, changes)) = next(&theirs, batch) {
                    for change in changes {
                        ear.change(change);
                    }
                    if ear.push(&audio, gap).is_some_and(|update| !send(update)) {
                        return;
                    }
                }
            })
            .map_err(|err| err.to_string())?;
        Ok(Self {
            shared,
            limit: rate as usize * HELD_SECONDS * width,
            width,
        })
    }

    /// Hand over whole frames. Never waits for the decoder: when that is far
    /// behind, the oldest audio goes.
    pub fn push(&self, frames: &[f32]) {
        let mut held = self.shared.held.lock();
        held.audio.extend_from_slice(frames);
        let over = held.audio.len().saturating_sub(self.limit);
        if over > 0 {
            held.audio.drain(..over.next_multiple_of(self.width));
            held.gap = true;
        }
        drop(held);
        self.shared.wake.notify_one();
    }

    /// Change a setting before the next audio is decoded.
    pub fn change(&self, change: DecodeChange) {
        self.shared.held.lock().changes.push(change);
    }
}

/// Everything held, once that is a batch. `None` when stopped.
fn next(shared: &Shared, batch: usize) -> Option<(Vec<f32>, bool, Vec<DecodeChange>)> {
    let mut held = shared.held.lock();
    while !held.stop && held.audio.len() < batch {
        shared.wake.wait(&mut held);
    }
    (!held.stop).then(|| {
        (
            std::mem::take(&mut held.audio),
            std::mem::take(&mut held.gap),
            std::mem::take(&mut held.changes),
        )
    })
}

/// The decoder with the settings the page gave it. It does what `LiveDecoder`
/// does in the page's live worker.
struct Ear {
    monitor: Monitor,
    iq: bool,
    swap: bool,
    dial_khz: f64,
    /// The channels last sent, as JSON.
    sent: String,
}

impl Ear {
    fn new(rate: u32, iq: bool, start: DecodeStart, workers: usize) -> Self {
        let mut cfg = MonitorConfig::audio(rate.max(1));
        cfg.dial_khz = start.tune.dial_khz;
        cfg.complex = iq;
        cfg.workers = workers;
        let mut ear = Self {
            monitor: Monitor::new(cfg),
            iq,
            swap: start.swap_iq,
            dial_khz: start.tune.dial_khz,
            sent: String::new(),
        };
        // The waterfall has an FFT of its own.
        ear.monitor.set_columns(false);
        for change in [
            DecodeChange::Tune { tune: start.tune },
            DecodeChange::Sensitivity {
                value: start.sensitivity,
            },
            DecodeChange::Band {
                low: start.band.low,
                high: start.band.high,
            },
            DecodeChange::Blanker {
                level: start.noise_blanker,
            },
            DecodeChange::IqBalance {
                on: start.iq_balance,
            },
        ] {
            ear.change(change);
        }
        ear
    }

    fn change(&mut self, change: DecodeChange) {
        match change {
            DecodeChange::Tune { tune } => {
                // The audio already here moves with the stations, or each
                // would be copied twice for the next 12 seconds.
                if tune.follows_radio && tune.dial_khz != self.dial_khz {
                    self.monitor.set_dial_khz(tune.dial_khz);
                }
                self.dial_khz = tune.dial_khz;
                // Labels that say nothing keep the tune there was.
                if let Ok(labels) =
                    Tune::from_labels(tune.pitch_hz, &tune.sideband, &tune.dial_reference, self.iq)
                {
                    self.monitor.set_tune(labels);
                    self.monitor.relabel_dial_khz(tune.dial_khz);
                }
            }
            DecodeChange::Sensitivity { value } => self.monitor.set_sensitivity(value),
            DecodeChange::Band { low, high } => self.monitor.set_band(low, high),
            DecodeChange::Blanker { level } => self
                .monitor
                .set_noise_blanker(BlankerLevel::parse(&level).unwrap_or(BlankerLevel::Off)),
            DecodeChange::IqBalance { on } => self.monitor.set_iq_balance(on),
        }
    }

    /// Decode, and give what changed.
    fn push(&mut self, audio: &[f32], gap: bool) -> Option<DecodeUpdate> {
        if gap {
            self.monitor.note_gap();
        }
        let update = if self.iq {
            let (first, second): (Vec<f32>, Vec<f32>) = audio
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&[a, b]| (a, b))
                .unzip();
            if self.swap {
                self.monitor.push_iq(&second, &first)
            } else {
                self.monitor.push_iq(&first, &second)
            }
        } else {
            self.monitor.push_real(audio)
        };
        let channels = serde_json::to_string(&update.channels).ok()?;
        if update.spots.is_empty() && channels == self.sent {
            return None;
        }
        self.sent.clone_from(&channels);
        Some(DecodeUpdate {
            channels: RawValue::from_string(channels).ok()?,
            spots: update.spots,
            bins: update.bins,
            bin_hz: update.bin_hz,
            freq_min_hz: update.freq_min_hz,
            sample_rate: update.sample_rate,
            dial_khz: update.dial_khz,
            level_dbfs: level_dbfs(audio),
            iq: self.iq.then(|| {
                let seen = self.monitor.iq_imbalance();
                IqState {
                    rejection_db: seen
                        .as_ref()
                        .map(|seen| seen.image_rejection_db)
                        .filter(|db| db.is_finite()),
                    correcting: seen.is_some_and(|seen| seen.correcting),
                }
            }),
        })
    }
}

/// RMS level in dB below full scale. Silence reads -120.
fn level_dbfs(audio: &[f32]) -> f32 {
    let power = audio.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>();
    let rms = (power / audio.len().max(1) as f64).sqrt();
    if rms > 1e-6 {
        (20.0 * rms.log10()) as f32
    } else {
        -120.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathom_core::{render_audio, render_iq, Station};
    use std::sync::mpsc;
    use std::time::Instant;

    const RATE: u32 = 8_000;

    fn settings(json: &str) -> DecodeStart {
        let mut all = serde_json::json!({
            "tune": { "dialKhz": 7025.0, "pitchHz": 600.0, "sideband": "auto", "dialReference": "auto" },
            "sensitivity": 1.0, "noiseBlanker": "off", "band": { "low": 0, "high": 0 },
            "iqBalance": false, "swapIq": false,
        });
        let more: serde_json::Value = serde_json::from_str(json).unwrap();
        all.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        serde_json::from_value(all).unwrap()
    }

    fn band(count: usize) -> Vec<Station> {
        (0..count)
            .map(|k| {
                let call = ["W1AMXY", "K8AXLR", "N7AXZR", "K6AXSS"][k % 4];
                let hz = 380.0 + 2_840.0 * k as f32 / count.max(2) as f32;
                let mut station = Station::new(
                    format!("CQ TEST {call} {call} TEST ").repeat(6),
                    hz,
                    22.0 + (k % 6) as f32 * 3.0,
                    14.0,
                );
                station.seed = 100 + k as u64;
                station
            })
            .collect()
    }

    /// Every update for `audio`, handed over in blocks as the capture does.
    fn heard(audio: &[f32], width: usize, start: DecodeStart, workers: usize) -> Vec<String> {
        let mut ear = Ear::new(RATE, width == 2, start, workers);
        audio
            .chunks(800 * width)
            .filter_map(|block| ear.push(block, false))
            .map(|update| serde_json::to_string(&update).unwrap())
            .map(|text| {
                // The clock may turn a minute between two runs.
                let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
                for spot in value["spots"].as_array_mut().unwrap() {
                    spot.as_object_mut().unwrap().remove("timeUtc");
                }
                value.to_string()
            })
            .collect()
    }

    #[test]
    fn copy_is_the_same_on_one_thread_and_on_three() {
        let audio = render_audio(&band(4), RATE, 9.0, 0.02, 11);
        let one = heard(&audio, 1, settings("{}"), 1);
        assert!(one.last().unwrap().contains("K8AXLR"), "{one:?}");
        assert_eq!(one, heard(&audio, 1, settings("{}"), 3));
    }

    #[test]
    fn an_update_has_what_the_page_reads() {
        let audio = render_audio(&band(2), RATE, 9.0, 0.02, 11);
        let all = heard(&audio, 1, settings("{}"), 1);
        let last: serde_json::Value = serde_json::from_str(all.last().unwrap()).unwrap();
        for name in [
            "channels",
            "spots",
            "bins",
            "binHz",
            "freqMinHz",
            "sampleRate",
            "dialKhz",
            "levelDbfs",
        ] {
            assert!(!last[name].is_null(), "{name} is missing");
        }
        assert!(last["channels"][0]["frequencyHz"].is_number());
        // Only what changed is sent, about once a second.
        assert!(all.len() <= 9, "{} updates in 9 s", all.len());
    }

    #[test]
    fn swapped_iq_is_read_the_other_way_round() {
        let mut station = band(1).remove(0);
        station.freq_hz = 1_500.0;
        let (i, q) = render_iq(&[station], RATE, 8.0, 0.02, 5);
        let pairs: Vec<f32> = i.iter().zip(&q).flat_map(|(i, q)| [*i, *q]).collect();
        let at = |start| {
            let last = heard(&pairs, 2, start, 1).pop().expect("copy");
            let last: serde_json::Value = serde_json::from_str(&last).unwrap();
            last["channels"][0]["frequencyHz"].as_f64().unwrap()
        };
        assert!((at(settings("{}")) - 1_500.0).abs() < 30.0);
        assert!((at(settings(r#"{"swapIq":true}"#)) + 1_500.0).abs() < 30.0);
    }

    #[test]
    fn the_workers_messages_change_the_decoder() {
        let mut ear = Ear::new(RATE, false, settings("{}"), 1);
        for text in [
            r#"{"kind":"tune","tune":{"dialKhz":7030.5,"pitchHz":700,"sideband":"usb","dialReference":"auto","followsRadio":true}}"#,
            r#"{"kind":"sensitivity","value":1.4}"#,
            r#"{"kind":"band","low":300,"high":900}"#,
            r#"{"kind":"blanker","level":"medium"}"#,
            r#"{"kind":"iqBalance","on":true}"#,
        ] {
            ear.change(serde_json::from_str(text).unwrap());
        }
        assert_eq!(ear.monitor.noise_blanker(), BlankerLevel::Medium);
        let audio = render_audio(&band(4), RATE, 6.0, 0.02, 11);
        let update = audio
            .chunks(800)
            .filter_map(|block| ear.push(block, false))
            .last()
            .expect("copy");
        assert_eq!(update.dial_khz, 7030.5);
        let channels: serde_json::Value = serde_json::from_str(update.channels.get()).unwrap();
        let hz = |c: &serde_json::Value| c["frequencyHz"].as_f64().unwrap();
        assert!(channels
            .as_array()
            .unwrap()
            .iter()
            .all(|c| (250.0..950.0).contains(&hz(c))));
    }

    #[test]
    fn the_thread_decodes_and_ends_with_its_owner() {
        let (tell, told) = mpsc::channel();
        let decoder = NativeDecoder::start(RATE, 1, settings("{}"), 0, move |update| {
            tell.send(update).is_ok()
        })
        .unwrap();
        for block in render_audio(&band(2), RATE, 6.0, 0.02, 11).chunks(160) {
            decoder.push(block);
        }
        let first = told.recv_timeout(Duration::from_secs(20)).expect("copy");
        assert_eq!(first.sample_rate, RATE);
        drop(decoder);
        // The sender goes with the thread.
        let waited = Instant::now();
        while told.recv_timeout(Duration::from_secs(20)).is_ok() {}
        assert!(waited.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn a_decoder_far_behind_loses_the_oldest_whole_frames() {
        let decoder = NativeDecoder {
            shared: Arc::default(),
            limit: 8,
            width: 2,
        };
        decoder.push(&[0.0, 1.0, 2.0, 3.0, 4.0, 5.0]);
        decoder.push(&[6.0, 7.0, 8.0, 9.0]);
        let (audio, gap, _) = next(&decoder.shared, 2).unwrap();
        assert_eq!(audio, [2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]);
        assert!(gap);
    }
}
