//! Live passband monitor for a sound card, stdin PCM, or an SDR.
//!
//! Spectrum columns are produced on every hop. About once a second the recent
//! audio is re-analyzed with the same batch decoder the file path uses, so a
//! live channel and a WAV of that audio agree.

use std::collections::VecDeque;

use crate::analyze::{analyze_audio, analyze_iq, AnalyzeOptions, ChannelResult};
use crate::detect::{aggregate_frame, choose_fft_size, display_layout, mag_db, scale_db};
use crate::fft::{fft, hann};
use crate::spot::Spot;
use crate::tune::Tune;

#[derive(Clone, Debug)]
pub struct MonitorConfig {
    pub sample_rate: u32,
    pub dial_khz: f64,
    pub sensitivity: f32,
    pub spotter: String,
    /// Complex baseband (rtl_tcp and other IQ sources) rather than real audio.
    pub complex: bool,
    /// `HHMM` stamped on spots. `None` uses the system clock where that exists.
    pub time_utc: Option<String>,
    pub tune: Tune,
}

impl MonitorConfig {
    #[must_use]
    pub fn audio(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            dial_khz: 7_000.0,
            sensitivity: 1.0,
            spotter: "N0CALL".into(),
            complex: false,
            time_utc: None,
            tune: Tune::cw_audio(),
        }
    }
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct SpectrumColumn {
    pub t_sec: f32,
    pub db: Vec<u8>,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct MonitorUpdate {
    pub columns: Vec<SpectrumColumn>,
    pub channels: Vec<ChannelResult>,
    pub spots: Vec<Spot>,
    pub bins: usize,
    pub bin_hz: f32,
    pub freq_min_hz: f32,
    pub sample_rate: u32,
    pub dial_khz: f64,
}

pub struct Monitor {
    cfg: MonitorConfig,
    pending_i: Vec<f32>,
    pending_q: Vec<f32>,
    preroll_i: VecDeque<f32>,
    preroll_q: VecDeque<f32>,
    fft_size: usize,
    hop: usize,
    hann: Vec<f32>,
    bins: usize,
    bin_hz: f32,
    freq_min: f32,
    noise_db: Option<f32>,
    total: u64,
    since_scan: usize,
    channels: Vec<ChannelResult>,
    /// callsign, quantized frequency, sample index of the last spot
    seen: Vec<(String, i32, u64)>,
    re: Vec<f32>,
    im: Vec<f32>,
    /// Periodic full rescans (callsign decoding). Off for a spectrum-only monitor.
    rescan_enabled: bool,
    /// Decode band in detector Hz. (0, 0) means the whole passband.
    band: (f32, f32),
}

impl Monitor {
    #[must_use]
    pub fn new(cfg: MonitorConfig) -> Self {
        let fft_size = choose_fft_size(cfg.sample_rate);
        let hop = (fft_size / 4).max(64);
        let (bins, bin_hz, freq_min) = display_layout(cfg.sample_rate, cfg.complex);
        let hann_win: Vec<f32> = (0..fft_size).map(|i| hann(fft_size, i)).collect();
        Self {
            pending_i: Vec::new(),
            pending_q: Vec::new(),
            preroll_i: VecDeque::new(),
            preroll_q: VecDeque::new(),
            fft_size,
            hop,
            hann: hann_win,
            bins,
            bin_hz,
            freq_min,
            noise_db: None,
            total: 0,
            since_scan: 0,
            channels: Vec::new(),
            seen: Vec::new(),
            re: vec![0.0; fft_size],
            im: vec![0.0; fft_size],
            rescan_enabled: true,
            band: (0.0, 0.0),
            cfg,
        }
    }

    /// Turn the periodic rescan (callsign decoding) on or off. A spectrum-only
    /// monitor turns it off so waterfall columns never wait on a rescan.
    pub fn set_rescan(&mut self, on: bool) {
        self.rescan_enabled = on;
    }

    /// Only decode carriers between `low_hz` and `high_hz` (detector Hz).
    /// `high_hz` of 0 means no upper limit.
    pub fn set_band(&mut self, low_hz: f32, high_hz: f32) {
        let low = low_hz.max(0.0);
        let high = if high_hz > 0.0 { high_hz.max(low) } else { 0.0 };
        self.band = (low, high);
    }

    #[must_use]
    pub fn push_real(&mut self, samples: &[f32]) -> MonitorUpdate {
        self.push(samples, None)
    }

    #[must_use]
    pub fn push_iq(&mut self, i: &[f32], q: &[f32]) -> MonitorUpdate {
        let n = i.len().min(q.len());
        self.push(&i[..n], Some(&q[..n]))
    }

    pub fn set_time_utc(&mut self, hhmm: impl Into<String>) {
        self.cfg.time_utc = Some(hhmm.into());
    }

    pub fn set_dial_khz(&mut self, dial_khz: f64) {
        self.cfg.dial_khz = dial_khz;
    }

    pub fn set_tune(&mut self, tune: Tune) {
        self.cfg.tune = tune;
    }

    pub fn set_sensitivity(&mut self, sensitivity: f32) {
        self.cfg.sensitivity = sensitivity.clamp(0.4, 3.0);
    }

    pub fn channels(&self) -> &[ChannelResult] {
        &self.channels
    }

    fn push(&mut self, i: &[f32], q: Option<&[f32]>) -> MonitorUpdate {
        let mut columns = Vec::new();
        let mut new_spots = Vec::new();
        let cap = self.cfg.sample_rate as usize * 12;
        for n in 0..i.len() {
            self.pending_i.push(i[n]);
            self.preroll_i.push_back(i[n]);
            if let Some(q) = q {
                self.pending_q.push(q[n]);
                self.preroll_q.push_back(q[n]);
            }
            while self.preroll_i.len() > cap {
                self.preroll_i.pop_front();
                if !self.preroll_q.is_empty() {
                    self.preroll_q.pop_front();
                }
            }
            self.total += 1;
            self.since_scan += 1;
            if self.pending_i.len() >= self.hop && self.preroll_i.len() >= self.fft_size {
                if let Some(col) = self.consume_hop() {
                    columns.push(col);
                }
            }
        }
        // Rescan at most once per push. A rescan re-analyzes the whole preroll
        // (up to 12 s), so running it once per second of *input* would snowball
        // whenever the caller hands over a backlog: a 5 s batch would trigger
        // five full rescans of identical audio.
        let scan_every = self.cfg.sample_rate as usize;
        if self.rescan_enabled && self.since_scan >= scan_every && self.preroll_i.len() >= self.cfg.sample_rate as usize * 2 {
            self.since_scan = 0;
            new_spots.extend(self.rescan());
        }
        MonitorUpdate {
            columns,
            channels: self.channels.clone(),
            spots: new_spots,
            bins: self.bins,
            bin_hz: self.bin_hz,
            freq_min_hz: self.freq_min,
            sample_rate: self.cfg.sample_rate,
            dial_khz: self.cfg.dial_khz,
        }
    }

    fn consume_hop(&mut self) -> Option<SpectrumColumn> {
        let hop = self.hop;
        let fft_size = self.fft_size;
        if self.preroll_i.len() < fft_size {
            return None;
        }
        // The hop just completed ends at the newest sample. The FFT looks at
        // the last `fft_size` preroll samples, which overlap previous hops.
        let start = self.preroll_i.len() - fft_size;
        for k in 0..fft_size {
            self.re[k] = self.preroll_i[start + k] * self.hann[k];
            self.im[k] = if self.cfg.complex {
                self.preroll_q[start + k] * self.hann[k]
            } else {
                0.0
            };
        }
        fft(&mut self.re, &mut self.im);
        let frame: Vec<f32> = if self.cfg.complex {
            self.re
                .iter()
                .zip(self.im.iter())
                .map(|(a, b)| (a * a + b * b).sqrt())
                .collect()
        } else {
            (0..=fft_size / 2)
                .map(|k| (self.re[k] * self.re[k] + self.im[k] * self.im[k]).sqrt())
                .collect()
        };
        self.pending_i.drain(0..hop.min(self.pending_i.len()));
        if self.cfg.complex {
            self.pending_q.drain(0..hop.min(self.pending_q.len()));
        }
        let stft_view = crate::detect::Stft {
            sample_rate: self.cfg.sample_rate,
            fft_size,
            hop,
            bin_hz: self.cfg.sample_rate as f32 / fft_size as f32,
            frames: vec![frame.clone()],
            complex: self.cfg.complex,
        };
        let mags = aggregate_frame(&frame, &stft_view, self.bins, self.bin_hz, self.freq_min);
        let mut dbs: Vec<f32> = mags.iter().copied().map(mag_db).collect();
        dbs.sort_by(|a, b| a.total_cmp(b));
        let median = dbs[dbs.len() / 2];
        self.noise_db = Some(match self.noise_db {
            Some(prev) => prev * 0.9 + median * 0.1,
            None => median,
        });
        let noise = self.noise_db.unwrap_or(median);
        let db_min = noise - 6.0;
        let db_max = noise + 40.0;
        let db: Vec<u8> = mags
            .into_iter()
            .map(|m| scale_db(mag_db(m), db_min, db_max))
            .collect();
        let t_sec = self.total as f32 / self.cfg.sample_rate as f32;
        Some(SpectrumColumn { t_sec, db })
    }

    fn rescan(&mut self) -> Vec<Spot> {
        let opts = AnalyzeOptions {
            dial_khz: self.cfg.dial_khz,
            sensitivity: self.cfg.sensitivity,
            max_channels: 16,
            spotter: self.cfg.spotter.clone(),
            time_utc: self.cfg.time_utc.clone(),
            tune: self.cfg.tune,
            band_low_hz: self.band.0,
            band_high_hz: self.band.1,
            ..AnalyzeOptions::default()
        };
        let i: Vec<f32> = self.preroll_i.iter().copied().collect();
        let analysis = if self.cfg.complex {
            let q: Vec<f32> = self.preroll_q.iter().copied().collect();
            analyze_iq(&i, &q, self.cfg.sample_rate, &opts)
        } else {
            analyze_audio(&i, self.cfg.sample_rate, &opts)
        };
        self.channels = analysis.channels;
        let mut fresh = Vec::new();
        for spot in analysis.spots {
            let key_f = (spot.frequency_hz / 50.0).round() as i32;
            let recent = self.seen.iter().any(|(call, f, at)| {
                call == &spot.callsign
                    && (*f - key_f).abs() <= 1
                    && self.total.saturating_sub(*at) < self.cfg.sample_rate as u64 * 120
            });
            if recent {
                continue;
            }
            self.seen.push((spot.callsign.clone(), key_f, self.total));
            fresh.push(spot);
        }
        fresh
    }
}
