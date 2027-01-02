//! Browser entry points. The sample math is `fathom-core`; this crate only
//! crosses the JavaScript boundary.

mod practice;

use fathom_core::display::{DisplayConfig, DisplayFft, DisplayNr, DisplayWindow};
use serde_json::json;

use fathom_core::{
    analyze_audio, analyze_iq, copy_filtered, fingering, load_offline, AnalyzeOptions,
    BlankerLevel, ConfirmConfig, CopyLedger, Lengths, MasterList, Monitor, MonitorConfig,
    SampleLayout, Spot, Style, Tune,
};
use wasm_bindgen::prelude::*;

fn browser_hhmm() -> String {
    let date = js_sys::Date::new_0();
    format!("{:02}{:02}", date.get_utc_hours(), date.get_utc_minutes())
}

fn options(
    dial_khz: f64,
    sensitivity: f32,
    pitch_hz: f64,
    sideband: &str,
    dial_reference: &str,
    iq: bool,
) -> Result<AnalyzeOptions, JsValue> {
    let tune = Tune::from_labels(pitch_hz, sideband, dial_reference, iq).map_err(tune_err)?;
    Ok(AnalyzeOptions {
        dial_khz,
        sensitivity: if sensitivity > 0.0 { sensitivity } else { 1.0 },
        time_utc: Some(browser_hhmm()),
        tune,
        ..AnalyzeOptions::default()
    })
}

fn to_json(value: &impl serde::Serialize) -> Result<String, JsValue> {
    serde_json::to_string(value).map_err(|err| JsValue::from_str(&err.to_string()))
}

fn tune_err(err: String) -> JsValue {
    JsValue::from_str(&err)
}

/// Decode a file to native-rate PCM without copying it. Real audio is one
/// sample per frame. IQ stays interleaved, I then Q.
#[wasm_bindgen]
pub struct PreparedAudio {
    sample_rate: u32,
    iq: bool,
    samples: Vec<f32>,
}

#[wasm_bindgen]
impl PreparedAudio {
    #[wasm_bindgen(getter)]
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    #[wasm_bindgen(getter)]
    pub fn iq(&self) -> bool {
        self.iq
    }

    /// Correct gain and phase mismatch between I and Q over the whole
    /// recording. Real audio and an implausible estimate are left alone.
    pub fn balance_iq(&mut self) {
        if !self.iq {
            return;
        }
        let i: Vec<f32> = self.samples.iter().step_by(2).copied().collect();
        let q: Vec<f32> = self.samples.iter().skip(1).step_by(2).copied().collect();
        let (fixed, _) = fathom_core::balance_recording(&i, &q, self.sample_rate);
        for (pair, q) in self.samples.as_chunks_mut::<2>().0.iter_mut().zip(fixed) {
            pair[1] = q;
        }
    }

    pub fn samples(self) -> Vec<f32> {
        self.samples
    }
}

#[wasm_bindgen]
pub fn prepare_offline(
    bytes: &[u8],
    hint: &str,
    sample_rate: u32,
) -> Result<PreparedAudio, JsValue> {
    let recording =
        load_offline(bytes, hint, sample_rate).map_err(|err| JsValue::from_str(&err))?;
    Ok(PreparedAudio {
        sample_rate: recording.sample_rate,
        iq: recording.layout == SampleLayout::Iq,
        samples: recording.samples,
    })
}

/// Offline copy of PCM the browser already decoded (WAV, MP3, FLAC, Ogg, AAC).
#[wasm_bindgen]
pub fn analyze_pcm(
    samples: &[f32],
    sample_rate: u32,
    dial_khz: f64,
    sensitivity: f32,
    pitch_hz: f64,
    sideband: &str,
    dial_reference: &str,
) -> Result<String, JsValue> {
    if samples.is_empty() || sample_rate == 0 {
        return Err(JsValue::from_str("the recording is empty"));
    }
    let opts = options(
        dial_khz,
        sensitivity,
        pitch_hz,
        sideband,
        dial_reference,
        false,
    )?;
    let analysis = analyze_audio(samples, sample_rate, &opts);
    to_json(&analysis)
}

/// Offline copy of one slice of interleaved IQ, I then Q.
#[wasm_bindgen]
pub fn analyze_iq_pcm(
    interleaved: &[f32],
    sample_rate: u32,
    dial_khz: f64,
    sensitivity: f32,
    pitch_hz: f64,
    sideband: &str,
    dial_reference: &str,
) -> Result<String, JsValue> {
    if interleaved.len() < 2 || sample_rate == 0 {
        return Err(JsValue::from_str("the recording is empty"));
    }
    let mut i = Vec::with_capacity(interleaved.len() / 2);
    let mut q = Vec::with_capacity(interleaved.len() / 2);
    for frame in interleaved.as_chunks::<2>().0 {
        i.push(frame[0]);
        q.push(frame[1]);
    }
    let opts = options(
        dial_khz,
        sensitivity,
        pitch_hz,
        sideband,
        dial_reference,
        true,
    )?;
    let analysis = analyze_iq(&i, &q, sample_rate, &opts);
    to_json(&analysis)
}

/// I and Q of interleaved samples.
fn split_iq(samples: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let of = |first: usize| samples.iter().skip(first).step_by(2).copied().collect();
    (of(0), of(1))
}

/// Copy the carrier at `freq_hz` through a filter `width_hz` wide, as the JSON
/// of a channel. Nothing when it reads nothing there.
///
/// # Errors
///
/// The copy cannot be written as JSON.
#[wasm_bindgen]
pub fn copy_at_width(
    samples: &[f32],
    iq: bool,
    sample_rate: u32,
    freq_hz: f32,
    width_hz: f32,
) -> Result<Option<String>, JsValue> {
    let copy = if iq {
        let (i, q) = split_iq(samples);
        copy_filtered(&i, Some(&q), sample_rate, freq_hz, width_hz)
    } else {
        copy_filtered(samples, None, sample_rate, freq_hz, width_hz)
    };
    copy.as_ref().map(to_json).transpose()
}

/// How evenly the carrier at `freq_hz` is keyed, as JSON. Nothing when the
/// audio is too short or the keying does not stand clear of the noise.
#[wasm_bindgen]
pub fn keying(
    samples: &[f32],
    iq: bool,
    sample_rate: u32,
    freq_hz: f32,
    wpm: f32,
) -> Option<String> {
    let found = if iq {
        let (i, q) = split_iq(samples);
        fingering(&i, Some(&q), sample_rate, freq_hz, wpm)
    } else {
        fingering(samples, None, sample_rate, freq_hz, wpm)
    }?;
    let lengths = |l: Lengths| json!({ "count": l.count, "mean": l.mean, "spread": l.spread });
    let marks: Vec<_> = found
        .elements
        .iter()
        .filter(|e| e.key_down)
        .map(|e| [e.at_s, e.seconds])
        .collect();
    Some(
        json!({
            "ditS": found.dit_s,
            "style": found.style().map(Style::label),
            "marks": marks,
            "dits": lengths(found.dits),
            "dahs": lengths(found.dahs),
            "inside": lengths(found.inside),
            "between": lengths(found.between),
            "words": lengths(found.words),
        })
        .to_string(),
    )
}

#[wasm_bindgen]
pub struct LiveDecoder {
    inner: Monitor,
    /// Stereo I/Q from an SDR sound card instead of receiver audio.
    iq: bool,
}

#[wasm_bindgen]
impl LiveDecoder {
    #[wasm_bindgen(constructor)]
    pub fn new(sample_rate: u32, dial_khz: f64) -> LiveDecoder {
        let mut cfg = MonitorConfig::audio(sample_rate.max(1));
        cfg.dial_khz = dial_khz;
        LiveDecoder {
            inner: Monitor::new(cfg),
            iq: false,
        }
    }

    /// Live I/Q: `dial_khz` is the centre of the stream, and stations sit
    /// either side of it.
    pub fn iq(sample_rate: u32, dial_khz: f64) -> LiveDecoder {
        let mut cfg = MonitorConfig::audio(sample_rate.max(1));
        cfg.dial_khz = dial_khz;
        cfg.complex = true;
        if let Ok(tune) = Tune::from_labels(600.0, "auto", "auto", true) {
            cfg.tune = tune;
        }
        LiveDecoder {
            inner: Monitor::new(cfg),
            iq: true,
        }
    }

    /// Interleaved frames `[i0, q0, i1, q1, ...]`. `swap` reads them as Q, I
    /// for cards that wire the channels the other way round (the band shows
    /// mirrored otherwise).
    pub fn push_iq(&mut self, frames: &[f32], swap: bool) -> String {
        self.inner.set_time_utc(browser_hhmm());
        let n = frames.len() / 2;
        let mut i = Vec::with_capacity(n);
        let mut q = Vec::with_capacity(n);
        for pair in frames.as_chunks::<2>().0 {
            let (a, b) = if swap {
                (pair[1], pair[0])
            } else {
                (pair[0], pair[1])
            };
            i.push(a);
            q.push(b);
        }
        let update = self.inner.push_iq(&i, &q);
        serde_json::to_string(&update).unwrap_or_else(|_| "{}".into())
    }

    pub fn push(&mut self, samples: &[f32]) -> String {
        self.inner.set_time_utc(browser_hhmm());
        let update = self.inner.push_real(samples);
        serde_json::to_string(&update).unwrap_or_else(|_| "{}".into())
    }

    /// The radio itself moved to `dial_khz` (CAT reported it). Audio already
    /// buffered is moved with the stations so nothing is decoded twice.
    pub fn radio_moved(&mut self, dial_khz: f64) {
        self.inner.set_dial_khz(dial_khz);
    }

    /// Dial, sidetone, and sideband for the next block. `auto` sideband is CW.
    /// The dial here is a label: a typed correction, not a retune. Use
    /// `radio_moved` when the radio changed frequency.
    pub fn configure(
        &mut self,
        dial_khz: f64,
        pitch_hz: f64,
        sideband: &str,
        dial_reference: &str,
    ) -> Result<(), JsValue> {
        let tune =
            Tune::from_labels(pitch_hz, sideband, dial_reference, self.iq).map_err(tune_err)?;
        self.inner.set_tune(tune);
        self.inner.relabel_dial_khz(dial_khz);
        Ok(())
    }

    /// Decode only carriers between `low_hz` and `high_hz` of audio.
    /// `high_hz` of 0 means no upper limit.
    pub fn set_band(&mut self, low_hz: f32, high_hz: f32) {
        self.inner.set_band(low_hz, high_hz);
    }

    /// Spectrum columns in each update. Off when the waterfall comes from a
    /// [`SpectrumEngine`].
    pub fn set_columns(&mut self, on: bool) {
        self.inner.set_columns(on);
    }

    /// Periodic callsign rescans. Off for a spectrum-only decoder.
    pub fn set_rescan(&mut self, on: bool) {
        self.inner.set_rescan(on);
    }

    /// Impulse noise blanker: `off`, `low`, `medium`, or `high`.
    pub fn set_noise_blanker(&mut self, level: &str) -> Result<(), JsValue> {
        let level = BlankerLevel::parse(level)
            .ok_or_else(|| JsValue::from_str("noise blanker is off, low, medium, or high"))?;
        self.inner.set_noise_blanker(level);
        Ok(())
    }

    /// Detector openness. 1.0 is normal. Higher hears weaker carriers.
    pub fn set_sensitivity(&mut self, sensitivity: f32) {
        self.inner.set_sensitivity(sensitivity);
    }
    /// I/Q gain and phase correction for I/Q input, off by default.
    pub fn set_iq_balance(&mut self, on: bool) {
        self.inner.set_iq_balance(on);
    }

    /// Image rejection of the uncorrected I/Q input in dB, or NaN before
    /// any I/Q input.
    pub fn iq_image_rejection_db(&self) -> f32 {
        self.inner
            .iq_imbalance()
            .map_or(f32::NAN, |e| e.image_rejection_db)
    }

    /// True while the I/Q correction is being applied.
    pub fn iq_balance_active(&self) -> bool {
        self.inner.iq_imbalance().is_some_and(|e| e.correcting)
    }
}

/// Waterfall rows for the screen, apart from the decoder. FFT size, window
/// and line rate change only the picture.
#[wasm_bindgen]
pub struct SpectrumEngine {
    inner: DisplayFft,
    iq: bool,
}

#[wasm_bindgen]
impl SpectrumEngine {
    /// `fft_size` 0 picks one for the rate. `window` is rectangular, hann,
    /// blackman or nuttall.
    #[wasm_bindgen(constructor)]
    pub fn new(
        sample_rate: u32,
        iq: bool,
        fft_size: usize,
        window: &str,
        rows_per_sec: f32,
    ) -> SpectrumEngine {
        let cfg = DisplayConfig {
            sample_rate: sample_rate.max(1),
            complex: iq,
            fft_size,
            window: DisplayWindow::parse(window).unwrap_or(DisplayWindow::Nuttall),
            rows_per_sec,
        };
        SpectrumEngine {
            inner: DisplayFft::new(cfg),
            iq,
        }
    }

    /// Mono audio in; rows of `bins()` bytes out, oldest first.
    pub fn push(&mut self, samples: &[f32]) -> Vec<u8> {
        if self.iq {
            return Vec::new();
        }
        self.inner.push_real(samples)
    }

    /// Interleaved `[i0, q0, i1, q1, ...]`; `swap` reads them as Q, I.
    pub fn push_iq(&mut self, frames: &[f32], swap: bool) -> Vec<u8> {
        if !self.iq {
            return Vec::new();
        }
        let n = frames.len() / 2;
        let mut i = Vec::with_capacity(n);
        let mut q = Vec::with_capacity(n);
        for pair in frames.as_chunks::<2>().0 {
            let (a, b) = if swap {
                (pair[1], pair[0])
            } else {
                (pair[0], pair[1])
            };
            i.push(a);
            q.push(b);
        }
        self.inner.push_iq(&i, &q)
    }

    /// Forget buffered audio after the radio moved.
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    /// I/Q gain and phase correction for the drawn rows, off by default.
    pub fn set_iq_balance(&mut self, on: bool) {
        self.inner.set_iq_balance(on);
    }

    pub fn set_noise_blanker(&mut self, level: &str) -> Result<(), JsValue> {
        let level = BlankerLevel::parse(level)
            .ok_or_else(|| JsValue::from_str("noise blanker is off, low, medium, or high"))?;
        self.inner.set_noise_blanker(level);
        Ok(())
    }

    /// Darken the skirts of key clicks in the drawn rows only.
    pub fn set_hide_clicks(&mut self, on: bool) {
        self.inner.set_hide_clicks(on);
    }

    /// Noise reduction for the drawn rows only: `off`, `low`, `medium`, or
    /// `high`.
    pub fn set_noise_reduction(&mut self, level: &str) -> Result<(), JsValue> {
        let level = DisplayNr::parse(level)
            .ok_or_else(|| JsValue::from_str("noise reduction is off, low, medium, or high"))?;
        self.inner.set_noise_reduction(level);
        Ok(())
    }

    /// Measure peak SNR between these row frequencies on every row. Pass
    /// low >= high to stop.
    pub fn set_snr_band(&mut self, low_hz: f32, high_hz: f32) {
        self.inner.set_snr_band(Some((low_hz, high_hz)));
    }

    /// Peak SNR in dB of each row the last push returned.
    pub fn snr_rows(&self) -> Vec<f32> {
        self.inner.snr_rows().to_vec()
    }

    pub fn bins(&self) -> usize {
        self.inner.bins()
    }

    /// dB that grouping FFT bins lifts the noise's median; 0 without grouping.
    pub fn noise_bias_db(&self) -> f32 {
        self.inner.noise_bias_db()
    }

    pub fn bin_hz(&self) -> f32 {
        self.inner.bin_hz()
    }

    pub fn freq_min_hz(&self) -> f32 {
        self.inner.freq_min_hz()
    }

    pub fn fft_size(&self) -> usize {
        self.inner.fft_size()
    }

    /// dBFS of byte 0 in the rows the last push returned.
    pub fn db_min(&self) -> f32 {
        self.inner.db_min()
    }

    /// dBFS of byte 255 in the rows the last push returned.
    pub fn db_max(&self) -> f32 {
        self.inner.db_max()
    }
}

/// Exact RF of a carrier, in hertz. `iq` uses center + offset and ignores the pitch.
#[wasm_bindgen]
pub fn tune_rf_hz(
    dial_hz: f64,
    offset_hz: f64,
    pitch_hz: f64,
    sideband: &str,
    dial_reference: &str,
    iq: bool,
) -> Result<f64, JsValue> {
    let tune = Tune::from_labels(pitch_hz, sideband, dial_reference, iq).map_err(tune_err)?;
    Ok(tune.rf_hz(dial_hz, offset_hz))
}

/// Spot frequency in kHz, rounded to 0.1.
#[wasm_bindgen]
pub fn tune_spot_khz(
    dial_hz: f64,
    offset_hz: f64,
    pitch_hz: f64,
    sideband: &str,
    dial_reference: &str,
    iq: bool,
) -> Result<f64, JsValue> {
    let tune = Tune::from_labels(pitch_hz, sideband, dial_reference, iq).map_err(tune_err)?;
    Ok(tune.spot_khz(dial_hz, offset_hz))
}

/// Running double-copy and Master.scp check for one receiver.
#[wasm_bindgen]
pub struct SpotQuality {
    ledger: CopyLedger,
    master: MasterList,
    cfg: ConfirmConfig,
}

#[wasm_bindgen]
impl SpotQuality {
    #[wasm_bindgen(constructor)]
    pub fn new(
        master_text: &str,
        copies: u32,
        master_copies: u32,
        window_secs: f64,
        tolerance_khz: f64,
    ) -> SpotQuality {
        let mut cfg = ConfirmConfig::default();
        if copies > 0 {
            cfg.copies = copies;
        }
        if master_copies > 0 {
            cfg.master_copies = master_copies;
        }
        if window_secs > 0.0 {
            cfg.window_secs = window_secs as u64;
        }
        if tolerance_khz > 0.0 {
            cfg.tolerance_khz = tolerance_khz;
        }
        SpotQuality {
            ledger: CopyLedger::default(),
            master: MasterList::parse(master_text),
            cfg,
        }
    }

    /// Tag `spots_json` and return every call still inside the window.
    pub fn assess(&mut self, spots_json: &str, at_secs: f64) -> Result<String, JsValue> {
        let spots: Vec<Spot> =
            serde_json::from_str(spots_json).map_err(|err| JsValue::from_str(&err.to_string()))?;
        let update = self
            .ledger
            .observe(&spots, at_secs.max(0.0) as u64, &self.master, &self.cfg);
        to_json(&update.spots)
    }
}
