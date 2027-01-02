//! Live passband monitor for a sound card, stdin PCM, or an SDR.
//!
//! Spectrum columns are produced on every hop. About once a second the recent
//! audio is re-analyzed with the same batch decoder the file path uses, so a
//! live channel and a WAV of that audio agree.

use std::collections::VecDeque;

use crate::analyze::{analyze_audio, analyze_iq, AnalyzeOptions, ChannelResult, HeldSpeed};
use crate::blanker::{BlankerLevel, NoiseBlanker};
use crate::callsign::call_occurrences;
use crate::dc::DcBlocker;
use crate::detect::{
    aggregate_frame, choose_fft_size, display_layout, mag_db, noise_floor, scale_db,
};
use crate::detect::{fft_plan, hann_window};
use crate::iqbal::{IqBalancer, IqImbalance};
use crate::spot::Spot;
use crate::tune::Tune;
use crate::workers::Workers;
use fathom_dsp::{Complex32, Fft};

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
    /// Impulse blanker on the incoming audio. Off unless the operator turns it on.
    pub noise_blanker: BlankerLevel,
    /// Decoder threads. 0 picks one per core less one. The result is the
    /// same for any number; only the time it takes changes.
    pub workers: usize,
    /// Channels below this SNR (dB) are not listed, and their carriers are
    /// not read again until a re-test every [`SQUELCH_RETEST_SCANS`] rescans.
    /// 0 or below turns the squelch off.
    pub squelch_db: f32,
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
            noise_blanker: BlankerLevel::Off,
            workers: 0,
            squelch_db: 0.0,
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
    /// dBFS of byte 0 and byte 255 in `columns`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub db_min: f32,
    #[cfg_attr(feature = "serde", serde(default))]
    pub db_max: f32,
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
    /// Calls already reported: call, 50 Hz RF bucket, when, most copies in one window.
    seen: Vec<(String, i64, u64, u32)>,
    /// Where audio is missing from the decoder's window, in samples decoded.
    holes: Vec<u64>,
    /// One entry per station heard recently, keyed by RF so it survives a retune.
    tracks: Vec<Track>,
    next_track_id: u32,
    plan: Fft,
    spectrum: Vec<Complex32>,
    /// Rescans so far. Each held track reads one window in [`FREE_EVERY`] at
    /// any speed, so a sender who changes speed is noticed.
    scans: u64,
    /// Periodic full rescans (callsign decoding). Off for a spectrum-only monitor.
    rescan_enabled: bool,
    /// Decode band in detector Hz. (0, 0) means the whole passband.
    band: (f32, f32),
    blanker: NoiseBlanker,
    /// Centre-line removal for I/Q input.
    dc: DcBlocker,
    /// I/Q gain and phase correction. Measures always; corrects only when
    /// turned on.
    iq_balance: IqBalancer,
    /// Spectrum columns on. A decoder whose waterfall comes from elsewhere
    /// turns them off and skips an FFT per hop.
    columns_enabled: bool,
    /// dBFS of the last column's byte range.
    col_db: (f32, f32),
    /// Threads a rescan's carriers are decoded on.
    workers: Workers,
    /// Carriers the squelch hid, by RF, and the rescan that reads them again.
    quiet: Vec<Quiet>,
}

impl Monitor {
    #[must_use]
    pub fn new(cfg: MonitorConfig) -> Self {
        let fft_size = choose_fft_size(cfg.sample_rate);
        let hop = (fft_size / 4).max(64);
        let (bins, bin_hz, freq_min) = display_layout(cfg.sample_rate, cfg.complex);
        let hann_win = hann_window(fft_size);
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
            holes: Vec::new(),
            tracks: Vec::new(),
            next_track_id: 1,
            scans: 0,
            plan: fft_plan(fft_size),
            spectrum: vec![Complex32::default(); fft_size],
            rescan_enabled: true,
            band: (0.0, 0.0),
            blanker: NoiseBlanker::new(cfg.sample_rate, cfg.noise_blanker),
            dc: DcBlocker::new(cfg.sample_rate),
            iq_balance: {
                let mut b = IqBalancer::new(cfg.sample_rate);
                b.set_enabled(false);
                b
            },
            columns_enabled: true,
            col_db: (-150.0, -104.0),
            workers: Workers::new(cfg.workers),
            quiet: Vec::new(),
            cfg,
        }
    }

    /// Make spectrum columns, or only decode.
    pub fn set_columns(&mut self, on: bool) {
        self.columns_enabled = on;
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
        if self.blanker.level() == BlankerLevel::Off {
            return self.push(samples, None);
        }
        let mut owned = samples.to_vec();
        self.blanker.process_real(&mut owned);
        self.push(&owned, None)
    }

    #[must_use]
    pub fn push_iq(&mut self, i: &[f32], q: &[f32]) -> MonitorUpdate {
        let n = i.len().min(q.len());
        let mut i = i[..n].to_vec();
        let mut q = q[..n].to_vec();
        // Before the blanker, so the centre line does not lift its average.
        self.dc.process(&mut i, &mut q);
        self.iq_balance.process(&i, &mut q);
        self.blanker.process_iq(&mut i, &mut q);
        self.push(&i, Some(&q))
    }

    /// Impulse blanker level for the audio that follows.
    pub fn set_noise_blanker(&mut self, level: BlankerLevel) {
        self.cfg.noise_blanker = level;
        self.blanker.set_level(level);
    }

    /// Turn I/Q gain and phase correction on or off. It is off by default;
    /// measurement runs either way, for [`Monitor::iq_imbalance`].
    pub fn set_iq_balance(&mut self, on: bool) {
        self.iq_balance.set_enabled(on);
    }

    /// The I/Q mismatch measured so far, for diagnostics. `None` before
    /// any I/Q input.
    #[must_use]
    pub fn iq_imbalance(&self) -> Option<IqImbalance> {
        self.iq_balance.estimate()
    }

    #[must_use]
    pub fn noise_blanker(&self) -> BlankerLevel {
        self.cfg.noise_blanker
    }

    pub fn set_time_utc(&mut self, hhmm: impl Into<String>) {
        self.cfg.time_utc = Some(hhmm.into());
    }

    /// A new dial frequency.
    ///
    /// Audio already buffered was heard on the old dial. Decoding it against the
    /// new one would put every station in two places and splice their copy
    /// together. So the buffered audio is moved by the same amount the stations
    /// moved, and the decoder carries on as if it had always been on this dial.
    /// A move too large to follow (or a spectrum-only monitor, which keeps no
    /// copy) just drops the old audio.
    pub fn set_dial_khz(&mut self, dial_khz: f64) {
        let old = self.cfg.dial_khz;
        if (dial_khz - old).abs() <= 1e-4 {
            return;
        }
        self.cfg.dial_khz = dial_khz;
        // The mismatch can change with frequency: measure afresh.
        self.iq_balance.reset();
        let tune = self.cfg.tune;
        // RF is linear in the audio offset: rf = base(dial) + slope * offset.
        let slope = tune.rf_hz(0.0, 1.0) - tune.rf_hz(0.0, 0.0);
        let base_moved = tune.rf_hz(dial_khz * 1000.0, 0.0) - tune.rf_hz(old * 1000.0, 0.0);
        let shift_hz = -base_moved / slope;
        let nyquist = f64::from(self.cfg.sample_rate) / 2.0;
        if !self.rescan_enabled || !shift_hz.is_finite() || shift_hz.abs() >= nyquist {
            self.drop_audio();
            return;
        }
        let rate = f64::from(self.cfg.sample_rate);
        if self.cfg.complex {
            shift_complex(&mut self.preroll_i, &mut self.preroll_q, shift_hz, rate);
        } else {
            shift_real(&mut self.preroll_i, shift_hz, rate);
        }
        self.channels.clear();
    }

    /// Correct the dial without moving the radio: the operator typed the
    /// frequency the radio was already on. The audio is unchanged, so nothing
    /// buffered moves; only the frequencies it is labelled with change.
    pub fn relabel_dial_khz(&mut self, dial_khz: f64) {
        self.cfg.dial_khz = dial_khz;
    }

    /// A new sideband or pitch moves every carrier in a way the buffered audio
    /// cannot follow, so that audio is dropped.
    pub fn set_tune(&mut self, tune: Tune) {
        if tune != self.cfg.tune {
            self.drop_audio();
        }
        self.cfg.tune = tune;
    }

    /// Forget the newest `seconds` of audio. Around a retune the caller
    /// cannot tell which dial that audio was heard on, so it is not decoded
    /// against either.
    pub fn forget_recent(&mut self, seconds: f32) {
        let n = (seconds.max(0.0) * self.cfg.sample_rate as f32) as usize;
        let n = n.min(self.preroll_i.len());
        if n == 0 {
            return;
        }
        let keep = self.preroll_i.len() - n;
        self.preroll_i.truncate(keep);
        self.preroll_q.truncate(keep.min(self.preroll_q.len()));
        self.pending_i
            .truncate(self.pending_i.len().saturating_sub(n));
        self.pending_q
            .truncate(self.pending_q.len().saturating_sub(n));
        // Times count decoded audio, so the forgotten span never happened.
        self.total = self.total.saturating_sub(n as u64);
        self.since_scan = self.since_scan.saturating_sub(n);
        self.note_gap();
    }

    /// Audio was skipped between the last push and the next one (the caller
    /// fell behind and dropped it). Nobody's copy runs on across the hole.
    pub fn note_gap(&mut self) {
        if !self.preroll_i.is_empty() {
            self.holes.push(self.total);
        }
        for track in &mut self.tracks {
            track.word_break = true;
        }
    }

    fn drop_audio(&mut self) {
        self.pending_i.clear();
        self.pending_q.clear();
        self.preroll_i.clear();
        self.preroll_q.clear();
        self.holes.clear();
        self.channels.clear();
        self.since_scan = 0;
        // New audio does not continue the last word of anyone's copy.
        for track in &mut self.tracks {
            track.word_break = true;
        }
    }

    /// Hide channels below `db` SNR from the next rescan on, and skip
    /// reading their carriers between re-tests. 0 or below turns it off.
    pub fn set_squelch_db(&mut self, db: f32) {
        if db != self.cfg.squelch_db {
            self.cfg.squelch_db = db;
            self.quiet.clear();
        }
    }

    pub fn set_sensitivity(&mut self, sensitivity: f32) {
        self.cfg.sensitivity = sensitivity.clamp(0.4, 3.0);
    }

    /// Decode on `count` threads from the next rescan on (0 picks the default).
    pub fn set_workers(&mut self, count: usize) {
        if count != self.cfg.workers {
            self.cfg.workers = count;
            self.workers = Workers::new(count);
        }
    }

    /// Threads the decoder runs on.
    #[must_use]
    pub fn workers(&self) -> usize {
        self.workers.count()
    }

    /// The RF the receiver hears on the current dial and tune, low and high
    /// in kHz: the audio from 0 Hz to Nyquist, or either side of the centre
    /// for I/Q.
    #[must_use]
    pub fn heard_span_khz(&self) -> (f64, f64) {
        let nyquist = f64::from(self.cfg.sample_rate) / 2.0;
        let low_offset = if self.cfg.complex { -nyquist } else { 0.0 };
        let dial_hz = self.cfg.dial_khz * 1000.0;
        let a = self.cfg.tune.rf_hz(dial_hz, low_offset) / 1000.0;
        let b = self.cfg.tune.rf_hz(dial_hz, nyquist) / 1000.0;
        (a.min(b), a.max(b))
    }

    #[must_use]
    pub fn sample_rate(&self) -> u32 {
        self.cfg.sample_rate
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
        if self.rescan_enabled
            && self.since_scan >= scan_every
            && self.preroll_i.len() >= self.cfg.sample_rate as usize * 2
        {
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
            db_min: self.col_db.0,
            db_max: self.col_db.1,
        }
    }

    fn consume_hop(&mut self) -> Option<SpectrumColumn> {
        let hop = self.hop;
        let fft_size = self.fft_size;
        if self.preroll_i.len() < fft_size {
            return None;
        }
        if !self.columns_enabled {
            self.pending_i.drain(0..hop.min(self.pending_i.len()));
            if self.cfg.complex {
                self.pending_q.drain(0..hop.min(self.pending_q.len()));
            }
            return None;
        }
        // The hop just completed ends at the newest sample. The FFT looks at
        // the last `fft_size` preroll samples, which overlap previous hops.
        let start = self.preroll_i.len() - fft_size;
        for (k, slot) in self.spectrum.iter_mut().enumerate() {
            let im = if self.cfg.complex {
                self.preroll_q[start + k] * self.hann[k]
            } else {
                0.0
            };
            *slot = Complex32::new(self.preroll_i[start + k] * self.hann[k], im);
        }
        self.plan.forward(&mut self.spectrum);
        let bins = if self.cfg.complex {
            &self.spectrum[..]
        } else {
            &self.spectrum[..=fft_size / 2]
        };
        let frame: Vec<f32> = bins.iter().map(|bin| bin.norm_sqr().sqrt()).collect();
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
        // The receiver's filter leaves most of a 48 kHz sound card empty. Scale
        // the picture to the noise inside the passband, or the passband itself
        // turns solid white and no trace can be seen.
        let median = mag_db(noise_floor(mags.clone()));
        self.noise_db = Some(match self.noise_db {
            Some(prev) => prev * 0.9 + median * 0.1,
            None => median,
        });
        let noise = self.noise_db.unwrap_or(median);
        let db_min = noise - 6.0;
        let db_max = noise + 40.0;
        // Hann peak gain: a full-scale tone reads 0 dBFS.
        let gain = fft_size as f32 / if self.cfg.complex { 2.0 } else { 4.0 };
        let full_scale = mag_db(gain);
        self.col_db = (db_min - full_scale, db_max - full_scale);
        let db: Vec<u8> = mags
            .into_iter()
            .map(|m| scale_db(mag_db(m), db_min, db_max))
            .collect();
        let t_sec = self.total as f32 / self.cfg.sample_rate as f32;
        Some(SpectrumColumn { t_sec, db })
    }

    /// Give each channel a lasting id and a growing copy.
    ///
    /// Every rescan decodes the last 12 s from scratch, and the analyzer numbers
    /// channels in the order it found them. Matching by RF keeps one station on
    /// one id from rescan to rescan and across a retune. Characters older than
    /// [`COMMIT_GUARD_SEC`] are final, so they are appended once to the station's
    /// copy. Newer characters are shown but may still change.
    fn follow(&mut self, channels: Vec<ChannelResult>) -> Vec<ChannelResult> {
        let rate = f64::from(self.cfg.sample_rate.max(1));
        let window_end = self.total as f64 / rate;
        let base = window_end - self.preroll_i.len() as f64 / rate;
        let commit_before = window_end - COMMIT_GUARD_SEC;
        let dial_hz = self.cfg.dial_khz * 1000.0;
        let rf_of = |ch: &ChannelResult| self.cfg.tune.rf_hz(dial_hz, f64::from(ch.frequency_hz));
        // The closest pairs first: of two stations 15 Hz apart, neither takes
        // the other's place because it comes first.
        let mut pairs: Vec<(f64, usize, usize)> = channels
            .iter()
            .enumerate()
            .flat_map(|(n, ch)| {
                let rf = rf_of(ch);
                let tracks = self.tracks.iter().enumerate();
                tracks.map(move |(k, t)| ((t.rf_hz - rf).abs(), n, k))
            })
            .filter(|p| p.0 <= MATCH_HZ)
            .collect();
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut own: Vec<Option<usize>> = vec![None; channels.len()];
        let mut used = vec![false; self.tracks.len()];
        for (_, n, k) in pairs {
            if own[n].is_none() && !used[k] {
                own[n] = Some(k);
                used[k] = true;
            }
        }
        let mut out = Vec::with_capacity(channels.len());
        for (mut ch, near) in channels.into_iter().zip(own) {
            let rf = self.cfg.tune.rf_hz(dial_hz, f64::from(ch.frequency_hz));
            let k = if let Some(k) = near {
                k
            } else {
                self.tracks.push(Track {
                    id: self.next_track_id,
                    rf_hz: rf,
                    committed: String::new(),
                    committed_until: f64::NEG_INFINITY,
                    last_seen: self.total,
                    signed: None,
                    word_break: false,
                    speed: SpeedHold::default(),
                    reads: VecDeque::new(),
                });
                self.next_track_id = self.next_track_id.wrapping_add(1).max(1);
                self.tracks.len() - 1
            };
            let track = &mut self.tracks[k];
            // A station that went quiet for a while starts a new word.
            if self.total.saturating_sub(track.last_seen) > (rate * BREAK_AFTER_SEC) as u64 {
                track.word_break = true;
            }
            track.rf_hz = rf;
            track.last_seen = self.total;
            if !ch.callsigns.is_empty() {
                track.signed = Some(self.total);
            }
            let free = !track.held_in(self.scans.saturating_sub(1));
            track.speed.observe(ch.wpm, free);
            if let Some(held) = track.speed.held {
                ch.wpm = held;
            }
            let mut live = String::new();
            // A word space carries the time of the character after it, so two
            // characters in one pass can share a time. Only compare against
            // what earlier rescans committed.
            let before = track.committed_until;
            let read: Vec<(char, f64)> = ch
                .chars
                .iter()
                .map(|c| (c.ch, base + f64::from(c.time_sec)))
                .collect();
            // An unconfirmed character is still shown, and holds back the
            // ones after it so the copy stays in order. One that no rescan
            // repeats is dropped once it is well past the guard.
            let mut held = false;
            for c in &ch.chars {
                let at = base + f64::from(c.time_sec);
                if at <= before + SAME_CHAR_SEC {
                    continue;
                }
                if at <= commit_before && !held {
                    let seen = track.reads.iter().any(|r| {
                        r.iter()
                            .any(|(pc, pt)| *pc == c.ch && (pt - at).abs() <= CONFIRM_SEC)
                    });
                    if !seen {
                        if at > commit_before - UNCONFIRMED_DROP_SEC {
                            held = true;
                            push_char(&mut live, c.ch);
                        }
                        continue;
                    }
                    if track.word_break {
                        push_char(&mut track.committed, ' ');
                        track.word_break = false;
                    }
                    push_char(&mut track.committed, c.ch);
                    track.committed_until = at;
                } else {
                    push_char(&mut live, c.ch);
                }
            }
            track.reads.push_back(read);
            while track.reads.len() > CONFIRM_READS {
                track.reads.pop_front();
            }
            cap_front(&mut track.committed, COPY_CAP);
            let mut text = track.committed.clone();
            if track.word_break && !live.is_empty() {
                push_char(&mut text, ' ');
            }
            for c in live.chars() {
                push_char(&mut text, c);
            }
            ch.id = track.id;
            ch.text = text.trim().to_string();
            out.push(ch);
        }
        let ttl = (TRACK_TTL_SEC * rate) as u64;
        let qso_ttl = (QSO_TTL_SEC * rate) as u64;
        let now = self.total;
        self.tracks.retain(|t| {
            let quiet = now.saturating_sub(t.last_seen);
            quiet <= ttl || (quiet <= qso_ttl && t.committed.len() >= QSO_MIN_CHARS)
        });
        out
    }

    /// Where a station close to another signed its call lately.
    fn kept(&self) -> Vec<f32> {
        let long = (KEPT_SEC * f64::from(self.cfg.sample_rate)) as u64;
        let dial_hz = self.cfg.dial_khz * 1000.0;
        let at_dial = self.cfg.tune.rf_hz(dial_hz, 0.0);
        let up = self.cfg.tune.rf_hz(dial_hz, 1.0) - at_dial;
        self.tracks
            .iter()
            .filter(|t| {
                t.signed
                    .is_some_and(|at| self.total.saturating_sub(at) < long)
            })
            .filter(|t| {
                let apart = |o: &Track| (o.rf_hz - t.rf_hz).abs();
                self.tracks
                    .iter()
                    .any(|o| o.id != t.id && apart(o) < CLOSE_HZ)
            })
            .map(|t| ((t.rf_hz - at_dial) / up) as f32)
            .collect()
    }

    /// Detector frequencies of the carriers the squelch is holding back
    /// this rescan.
    fn skipped(&self) -> Vec<f32> {
        let dial_hz = self.cfg.dial_khz * 1000.0;
        let tune = self.cfg.tune;
        let zero = tune.rf_hz(dial_hz, 0.0);
        let slope = tune.rf_hz(dial_hz, 1.0) - zero;
        self.quiet
            .iter()
            .filter(|quiet| quiet.retest_scan > self.scans)
            .map(|quiet| ((quiet.rf_hz - zero) / slope) as f32)
            .collect()
    }

    /// Drop channels (and their spots) below the squelch, and hold their
    /// carriers back from the next few rescans. A carrier that reads over
    /// the squelch again is let through at once.
    fn squelch(
        &mut self,
        mut channels: Vec<ChannelResult>,
        mut spots: Vec<Spot>,
    ) -> (Vec<ChannelResult>, Vec<Spot>) {
        let floor = self.cfg.squelch_db;
        if floor <= 0.0 {
            self.quiet.clear();
            return (channels, spots);
        }
        let scans = self.scans;
        self.quiet.retain(|quiet| quiet.retest_scan >= scans);
        let dial_hz = self.cfg.dial_khz * 1000.0;
        let tune = self.cfg.tune;
        let place = |ch: &ChannelResult| tune.rf_hz(dial_hz, f64::from(ch.frequency_hz));
        let heard: Vec<f64> = channels
            .iter()
            .filter(|ch| ch.snr_db >= floor)
            .map(place)
            .collect();
        for ch in &channels {
            let rf = place(ch);
            self.quiet
                .retain(|quiet| (quiet.rf_hz - rf).abs() > MATCH_HZ);
            // A louder one right beside it is not held back with it.
            let beside_heard = heard.iter().any(|h| (h - rf).abs() <= MATCH_HZ);
            if ch.snr_db < floor && !beside_heard {
                self.quiet.push(Quiet {
                    rf_hz: rf,
                    retest_scan: scans + SQUELCH_RETEST_SCANS,
                });
            }
        }
        channels.retain(|ch| ch.snr_db >= floor);
        spots.retain(|spot| spot.snr_db >= floor);
        (channels, spots)
    }

    /// Speeds this rescan reads near, by detector frequency.
    fn held_speeds(&self) -> Vec<HeldSpeed> {
        let dial_hz = self.cfg.dial_khz * 1000.0;
        let tune = self.cfg.tune;
        let zero = tune.rf_hz(dial_hz, 0.0);
        let slope = tune.rf_hz(dial_hz, 1.0) - zero;
        self.tracks
            .iter()
            .filter(|track| track.held_in(self.scans))
            .filter_map(|track| {
                Some(HeldSpeed {
                    freq_hz: ((track.rf_hz - zero) / slope) as f32,
                    wpm: track.speed.held?,
                })
            })
            .collect()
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
            held_speeds: self.held_speeds(),
            skip_hz: self.skipped(),
            kept_hz: self.kept(),
            ..AnalyzeOptions::default()
        };
        let i: Vec<f32> = self.preroll_i.iter().copied().collect();
        let rate = self.cfg.sample_rate;
        let analysis = if self.cfg.complex {
            let q: Vec<f32> = self.preroll_q.iter().copied().collect();
            self.workers.run(|| analyze_iq(&i, &q, rate, &opts))
        } else {
            self.workers.run(|| analyze_audio(&i, rate, &opts))
        };
        self.scans += 1;
        let (channels, spots) = self.squelch(analysis.channels, analysis.spots);
        let start = self.total.saturating_sub(i.len() as u64);
        self.holes.retain(|at| *at > start);
        let seconds = |at: &u64| (at - start) as f32 / rate as f32;
        let holes: Vec<f32> = self.holes.iter().map(seconds).collect();
        // Copies of each spot's call that no hole runs through.
        let whole: Vec<Option<u32>> = spots
            .iter()
            .map(|spot| whole_copies(&channels, spot, &holes))
            .collect();
        self.channels = self.follow(channels);
        let mut fresh = Vec::new();
        for (spot, whole) in spots.into_iter().zip(whole) {
            // What is left of a call around missing audio spells another one.
            if whole == Some(0) {
                continue;
            }
            // The window ends mid-transmission. A call that is still the last word
            // may be missing its tail (`DE K6AXS` while the second S is keyed), so
            // wait for the rescan that shows a word gap after it.
            if !call_is_finished(&spot.text, &spot.callsign) {
                continue;
            }
            let key_f = (spot.rf_hz / 50.0).round() as i64;
            // Report a call again only when this window holds more copies of it
            // than any earlier report, so "DE K6AXSS K6AXSS" counts twice without the
            // same transmission being credited once per rescan. Once the rescan
            // window has moved wholly past the last report, a new report is a new
            // transmission, and the copy ledger counts it as another copy.
            let copies = call_occurrences(&spot.text, &spot.callsign).max(1);
            let copies = whole.map_or(copies, |whole| copies.min(whole));
            let window = (f64::from(self.cfg.sample_rate) * REPORT_AGAIN_SEC) as u64;
            let total = self.total;
            self.seen
                .retain(|(_, _, at, _)| total.saturating_sub(*at) < window);
            if let Some(prev) = self
                .seen
                .iter_mut()
                .find(|(call, f, _, _)| call == &spot.callsign && (*f - key_f).abs() <= 1)
            {
                if copies <= prev.3 {
                    continue;
                }
                prev.3 = copies;
            } else {
                self.seen
                    .push((spot.callsign.clone(), key_f, total, copies));
            }
            fresh.push(spot);
        }
        fresh
    }
}

/// Move every component of real audio up by `shift_hz` (down if negative).
/// Anything pushed below 0 Hz or past Nyquist is dropped rather than folded back.
fn shift_real(samples: &mut VecDeque<f32>, shift_hz: f64, rate: f64) {
    let n = samples.len();
    if n == 0 {
        return;
    }
    let size = n.next_power_of_two();
    let mut re: Vec<f64> = samples.iter().map(|&x| f64::from(x)).collect();
    re.resize(size, 0.0);
    let mut im = vec![0.0; size];
    fft64(&mut re, &mut im, false);
    let bins = (shift_hz * size as f64 / rate).round() as i64;
    let half = (size / 2) as i64;
    let mut out_re = vec![0.0; size];
    let mut out_im = vec![0.0; size];
    // Keep positive frequencies only (doubled), shifted by `bins`. The real part
    // of the inverse is the shifted real signal.
    for k in 1..half {
        let to = k + bins;
        if to <= 0 || to >= half {
            continue;
        }
        out_re[to as usize] = 2.0 * re[k as usize];
        out_im[to as usize] = 2.0 * im[k as usize];
    }
    if bins == 0 {
        out_re[0] = re[0];
    }
    fft64(&mut out_re, &mut out_im, true);
    for (slot, value) in samples.iter_mut().zip(out_re) {
        *slot = value as f32;
    }
}

/// Move complex baseband by `shift_hz`. Components pushed past either band
/// edge are dropped rather than wrapped around.
fn shift_complex(i: &mut VecDeque<f32>, q: &mut VecDeque<f32>, shift_hz: f64, rate: f64) {
    let n = i.len().min(q.len());
    if n == 0 {
        return;
    }
    let size = n.next_power_of_two();
    let mut re: Vec<f64> = i.iter().take(n).map(|&x| f64::from(x)).collect();
    let mut im: Vec<f64> = q.iter().take(n).map(|&x| f64::from(x)).collect();
    re.resize(size, 0.0);
    im.resize(size, 0.0);
    fft64(&mut re, &mut im, false);
    let bins = (shift_hz * size as f64 / rate).round() as i64;
    let half = (size / 2) as i64;
    let mut out_re = vec![0.0; size];
    let mut out_im = vec![0.0; size];
    for k in 0..size as i64 {
        // Signed frequency index: 0..half is positive, half..size negative.
        let f = if k < half { k } else { k - size as i64 };
        let to = f + bins;
        if to <= -half || to >= half {
            continue;
        }
        let slot = if to < 0 {
            (to + size as i64) as usize
        } else {
            to as usize
        };
        out_re[slot] = re[k as usize];
        out_im[slot] = im[k as usize];
    }
    fft64(&mut out_re, &mut out_im, true);
    for (slot, value) in i.iter_mut().zip(&out_re) {
        *slot = *value as f32;
    }
    for (slot, value) in q.iter_mut().zip(&out_im) {
        *slot = *value as f32;
    }
}

/// Double-precision radix-2 FFT with an exact twiddle table. The shared 32-bit
/// `fathom_dsp::Fft` is fine for short frames; 12 s of audio needs a million
/// points, and the shift has to keep its phase over all of them.
/// `inverse` includes the 1/N scale.
fn fft64(re: &mut [f64], im: &mut [f64], inverse: bool) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && im.len() == n);
    if n < 2 {
        return;
    }
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let sign = if inverse { 1.0 } else { -1.0 };
    let tw: Vec<(f64, f64)> = (0..n / 2)
        .map(|k| {
            let a = sign * 2.0 * std::f64::consts::PI * k as f64 / n as f64;
            (a.cos(), a.sin())
        })
        .collect();
    let mut len = 2;
    while len <= n {
        let step = n / len;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (w_re, w_im) = tw[k * step];
                let a = start + k;
                let b = a + len / 2;
                let v_re = re[b] * w_re - im[b] * w_im;
                let v_im = re[b] * w_im + im[b] * w_re;
                re[b] = re[a] - v_re;
                im[b] = im[a] - v_im;
                re[a] += v_re;
                im[a] += v_im;
            }
        }
        len <<= 1;
    }
    if inverse {
        let scale = 1.0 / n as f64;
        for v in re.iter_mut().chain(im.iter_mut()) {
            *v *= scale;
        }
    }
}

/// Characters this close to the newest audio may still change on the next rescan.
const COMMIT_GUARD_SEC: f64 = 3.0;
/// Two copies of a character this close in time are the same character.
const SAME_CHAR_SEC: f64 = 0.06;
/// Earlier rescans a character is looked for in before it is committed.
const CONFIRM_READS: usize = 2;
/// An unconfirmed character this far past the commit guard is dropped.
const UNCONFIRMED_DROP_SEC: f64 = 2.0;
/// Two rescans' readings of a character this close in time are the same one.
const CONFIRM_SEC: f64 = 0.15;
/// A carrier within this many hertz of a known station is that station.
const MATCH_HZ: f64 = 30.0;
/// Two stations closer than this may only be told apart by taking one away.
const CLOSE_HZ: f64 = 75.0;
/// And the one beneath is followed this long after it signed its call.
const KEPT_SEC: f64 = 30.0;
/// A carrier the squelch hid is read again after this many rescans (about
/// a second each), so a station that comes up out of the noise is listed.
pub const SQUELCH_RETEST_SCANS: u64 = 4;

struct Quiet {
    rf_hz: f64,
    /// First rescan that reads this carrier again.
    retest_scan: u64,
}

/// A call reported is reported again from this long after, in seconds: past
/// the 12 s rescan window, so the same transmission is not reported twice.
/// A station calling CQ for minutes keeps adding copies to the ledger, and
/// a busted reading of it cannot outvote it.
const REPORT_AGAIN_SEC: f64 = 20.0;
/// A station not heard for this long is forgotten.
const TRACK_TTL_SEC: f64 = 120.0;
/// A station with real copy keeps its id this long while the other side of
/// a QSO sends. A ragchew over often runs two or three minutes, and a
/// station that comes back on its frequency belongs on the same line.
const QSO_TTL_SEC: f64 = 600.0;
/// Committed characters that make a track a station in a QSO.
const QSO_MIN_CHARS: usize = 20;
/// A station silent for this long starts a new word when it comes back.
const BREAK_AFTER_SEC: f64 = 3.0;
/// Characters of copy kept per station.
const COPY_CAP: usize = 4000;

struct Track {
    speed: SpeedHold,
    id: u32,
    rf_hz: f64,
    committed: String,
    /// Absolute time, in seconds of input, of the last committed character.
    committed_until: f64,
    last_seen: u64,
    /// When it last signed a call.
    signed: Option<u64>,
    /// The next committed character starts a new word.
    word_break: bool,
    /// The characters the last few rescans read, at input time. A character
    /// is committed only when an earlier rescan read it too, so one window
    /// that turns noise or a neighbour's keying into letters adds nothing.
    reads: VecDeque<Vec<(char, f64)>>,
}

impl Track {
    /// Whether rescan number `scan` reads this track near its held speed.
    /// While free reads disagree with the hold, every rescan reads freely,
    /// so a real change of speed is confirmed in seconds.
    fn held_in(&self, scan: u64) -> bool {
        self.speed.held.is_some()
            && self.speed.pending.is_empty()
            && !(scan + u64::from(self.id)).is_multiple_of(FREE_EVERY)
    }
}

/// One rescan in this many reads a held track at any speed.
const FREE_EVERY: u64 = 5;
/// Window speeds kept per track.
const SPEED_HISTORY: usize = 9;
/// Window speeds needed before a track's speed is held.
const HOLD_AFTER: usize = 5;
/// A free read this far from the held speed disagrees with it.
const RELEASE_SPREAD: f32 = 0.25;
/// Disagreeing free reads in a row that release the hold...
const RELEASE_READS: usize = 4;
/// ...when they agree with each other this closely (a new sender, or the
/// same one at a new speed), rather than scatter like a fade.
const RELEASE_AGREE: f32 = 0.10;

/// A track's sending speed, held across rescans. One window's fade can pull
/// its own speed estimate off; the median of several windows stays put, and
/// reading each window near it keeps the dit and dah calls steady.
#[derive(Clone, Debug, Default)]
struct SpeedHold {
    recent: VecDeque<f32>,
    held: Option<f32>,
    /// Free reads in a row that disagreed with the held speed.
    pending: Vec<f32>,
}

impl SpeedHold {
    fn observe(&mut self, wpm: f32, free: bool) {
        if !(5.0..=60.0).contains(&wpm) {
            return;
        }
        if let Some(held) = self.held {
            if free {
                if (wpm / held - 1.0).abs() > RELEASE_SPREAD {
                    self.pending.push(wpm);
                    let tail = &self.pending[self.pending.len().saturating_sub(RELEASE_READS)..];
                    let lo = tail.iter().copied().fold(f32::INFINITY, f32::min);
                    let hi = tail.iter().copied().fold(0.0, f32::max);
                    if tail.len() == RELEASE_READS && hi <= lo * (1.0 + RELEASE_AGREE) {
                        // The sender changed speed, or another took the
                        // frequency: hold the agreeing reads' median at once.
                        let mut tail = tail.to_vec();
                        tail.sort_by(f32::total_cmp);
                        *self = Self::default();
                        self.held = Some(tail[tail.len() / 2]);
                        self.recent.extend(tail);
                    } else if self.pending.len() > 2 * RELEASE_READS {
                        self.pending.remove(0);
                    }
                    return;
                }
                self.pending.clear();
            }
        }
        self.push(wpm);
    }

    fn push(&mut self, wpm: f32) {
        self.recent.push_back(wpm);
        while self.recent.len() > SPEED_HISTORY {
            self.recent.pop_front();
        }
        if self.recent.len() >= HOLD_AFTER {
            let mut sorted: Vec<f32> = self.recent.iter().copied().collect();
            sorted.sort_by(f32::total_cmp);
            self.held = Some(sorted[sorted.len() / 2]);
        }
    }
}

/// True when `call` appears in `text` with another word after it.
fn call_is_finished(text: &str, call: &str) -> bool {
    let want = crate::callsign::base_call(call);
    let words: Vec<&str> = text.split_whitespace().collect();
    // A space at the end is a pause that was heard.
    let open = usize::from(!text.ends_with(' '));
    words
        .iter()
        .take(words.len().saturating_sub(open))
        .any(|word| crate::callsign::base_call(word).eq_ignore_ascii_case(want))
}

/// How many times `spot`'s call was heard without missing audio in it or right
/// beside it, where it may have cost a letter. None when nothing is missing.
fn whole_copies(channels: &[ChannelResult], spot: &Spot, holes: &[f32]) -> Option<u32> {
    if holes.is_empty() {
        return None;
    }
    let apart = |c: &&ChannelResult| (c.frequency_hz - spot.frequency_hz).abs();
    let channel = channels
        .iter()
        .min_by(|a, b| apart(a).total_cmp(&apart(b)))?;
    // A character is stamped at its end and lasts up to 22 dits. Two word gaps
    // are left on either side.
    let dit = 1.2 / channel.wpm.max(5.0);
    let want = crate::callsign::base_call(&spot.callsign);
    let words = channel.chars.split(|c| c.ch == ' ');
    let whole = words.filter(|word| {
        let (Some(first), Some(last)) = (word.first(), word.last()) else {
            return false;
        };
        let text: String = word.iter().map(|c| c.ch).collect();
        let span = first.time_sec - 36.0 * dit..=last.time_sec + 16.0 * dit;
        crate::callsign::base_call(&text).eq_ignore_ascii_case(want)
            && !holes.iter().any(|at| span.contains(at))
    });
    Some(whole.count() as u32)
}

fn push_char(text: &mut String, ch: char) {
    if ch == ' ' && (text.is_empty() || text.ends_with(' ')) {
        return;
    }
    text.push(ch);
}

fn cap_front(text: &mut String, cap: usize) {
    let n = text.chars().count();
    if n > cap {
        *text = text.chars().skip(n - cap).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::{render_audio, Station};

    const RATE: u32 = 8000;

    fn band(shift_hz: f32, seconds: f32) -> Vec<f32> {
        let station = |text: &str, freq: f32, wpm: f32, seed: u64| {
            let mut s = Station::new(text, freq + shift_hz, wpm, 10.0);
            s.seed = seed;
            s
        };
        render_audio(
            &[
                station(
                    "CQ CQ DE W1AMXY W1AMXY K CQ CQ DE W1AMXY W1AMXY K",
                    500.0,
                    25.0,
                    1,
                ),
                station(
                    "CQ CQ DE K8AXLR K8AXLR K CQ CQ DE K8AXLR K8AXLR K",
                    800.0,
                    28.0,
                    2,
                ),
                station(
                    "CQ CQ DE N7AXZR N7AXZR K CQ CQ DE N7AXZR N7AXZR K",
                    1100.0,
                    18.0,
                    3,
                ),
            ],
            RATE,
            seconds,
            0.02,
            7,
        )
    }

    fn monitor(dial_khz: f64) -> Monitor {
        let mut cfg = MonitorConfig::audio(RATE);
        cfg.dial_khz = dial_khz;
        cfg.time_utc = Some("0000".into());
        Monitor::new(cfg)
    }

    /// Feed audio in 100 ms blocks, the way a sound card delivers it.
    fn feed(m: &mut Monitor, audio: &[f32]) -> (Vec<ChannelResult>, Vec<Spot>) {
        let mut channels = Vec::new();
        let mut spots = Vec::new();
        for block in audio.chunks(RATE as usize / 10) {
            let update = m.push_real(block);
            channels = update.channels;
            spots.extend(update.spots);
        }
        (channels, spots)
    }

    /// Lost audio and the operator's own transmissions cut into calls, and the
    /// pieces spell others: `K1A`, or a third when half of the B is left.
    #[test]
    fn a_call_cut_by_missing_audio_is_not_spotted() {
        let text = "CQ TEST K1ABC K1ABC TEST CQ TEST K1ABC K1ABC TEST";
        let mut station = Station::new(text, 900.0, 28.0, 15.0);
        station.seed = 4;
        let audio = render_audio(&[station], RATE, 22.0, 0.02, 3);
        for cut in [4.3, 4.6, 4.9, 14.2] {
            for lost in [0.3, 1.0] {
                let mut m = monitor(0.0);
                let at = (cut * RATE as f32) as usize;
                let (_, mut spots) = feed(&mut m, &audio[..at]);
                m.note_gap();
                spots.extend(feed(&mut m, &audio[at + (lost * RATE as f32) as usize..]).1);
                assert!(!spots.is_empty());
                for spot in spots {
                    assert_eq!(spot.callsign, "K1ABC", "{lost} s lost at {cut} s");
                }
            }
        }
    }

    fn rf_of(m: &Monitor, ch: &ChannelResult) -> f64 {
        m.cfg
            .tune
            .rf_hz(m.cfg.dial_khz * 1000.0, f64::from(ch.frequency_hz))
    }

    /// One loud station at 600 Hz and one at 1300 Hz at `snr_db`.
    fn pair(snr_db: f32, seconds: f32) -> Vec<f32> {
        let mut loud = Station::new(
            "CQ TEST K8AXLR K8AXLR TEST CQ TEST K8AXLR K8AXLR TEST",
            600.0,
            24.0,
            14.0,
        );
        loud.seed = 2;
        let mut other = Station::new(
            "CQ DE N7AXZR N7AXZR K CQ DE N7AXZR N7AXZR K CQ DE N7AXZR N7AXZR K",
            1300.0,
            24.0,
            snr_db,
        );
        other.seed = 3;
        render_audio(&[loud, other], RATE, seconds, 0.02, 7)
    }

    fn near(channels: &[ChannelResult], freq: f32) -> Option<&ChannelResult> {
        channels
            .iter()
            .find(|ch| (ch.frequency_hz - freq).abs() < 30.0)
    }

    #[test]
    fn the_squelch_skips_reading_a_hidden_carrier_until_a_retest() {
        let audio = pair(2.0, 12.0);
        let (open, _) = feed(&mut monitor(7_000.0), &audio);
        let loud = near(&open, 600.0).expect("loud station").snr_db;
        let weak = near(&open, 1300.0).expect("weak station").snr_db;
        assert!(weak + 2.0 < loud, "weak {weak} loud {loud}");

        let mut m = monitor(7_000.0);
        m.set_squelch_db((weak + loud) / 2.0);
        let (shown, _) = feed(&mut m, &audio);
        assert!(near(&shown, 600.0).is_some());
        assert!(near(&shown, 1300.0).is_none());
        // Held back for the next few rescans, then read again.
        let skipped: Vec<u64> = (0..=SQUELCH_RETEST_SCANS + 1)
            .map(|_| {
                let held = m.skipped().iter().any(|f| (f - 1300.0).abs() < 30.0);
                feed(&mut m, &audio[..RATE as usize]);
                u64::from(held)
            })
            .collect();
        assert!(
            skipped.iter().sum::<u64>() >= SQUELCH_RETEST_SCANS - 1,
            "{skipped:?}"
        );
        assert!(skipped.contains(&0), "never re-tested: {skipped:?}");
    }

    #[test]
    fn a_squelched_station_that_comes_up_is_listed_after_a_retest() {
        let quiet = pair(-2.0, 20.0);
        let loud = pair(14.0, 20.0);
        let (open, _) = feed(&mut monitor(7_000.0), &quiet);
        let weak = near(&open, 1300.0).expect("weak station").snr_db;
        let (bright, _) = feed(&mut monitor(7_000.0), &loud);
        let strong = near(&bright, 1300.0)
            .expect("station after it comes up")
            .snr_db;
        assert!(strong > weak + 4.0, "weak {weak} strong {strong}");
        let mut m = monitor(7_000.0);
        m.set_squelch_db((weak + strong) / 2.0);
        let split = RATE as usize * 12;
        let (before, _) = feed(&mut m, &quiet[..split]);
        assert!(near(&before, 1300.0).is_none());
        // The station comes up; within a retest and the 12 s window it is back.
        let (after, _) = feed(&mut m, &loud[split..]);
        assert!(near(&after, 1300.0).is_some(), "{after:?}");
    }

    #[test]
    fn a_retune_does_not_put_each_station_in_two_places() {
        let mut m = monitor(7025.0);
        let (before, _) = feed(&mut m, &band(0.0, 12.0));
        assert_eq!(
            before.len(),
            3,
            "three stations before the retune: {before:?}"
        );
        let before_rf: Vec<(u32, f64)> = before.iter().map(|ch| (ch.id, rf_of(&m, ch))).collect();

        // The radio moves down 250 Hz, so every station sounds 250 Hz higher.
        m.set_dial_khz(7024.75);
        let (after, spots) = feed(&mut m, &band(250.0, 12.0));
        assert_eq!(
            after.len(),
            3,
            "still three stations after the retune: {after:?}"
        );
        for ch in &after {
            let rf = rf_of(&m, ch);
            let (id, _) = before_rf
                .iter()
                .find(|(_, old)| (old - rf).abs() < 30.0)
                .unwrap_or_else(|| panic!("no station before the retune at {rf} Hz"));
            assert_eq!(ch.id, *id, "a station keeps its id across a retune");
        }
        // Every spot after the retune is on a real station.
        for spot in &spots {
            assert!(
                before_rf
                    .iter()
                    .any(|(_, rf)| (rf - spot.rf_hz).abs() < 60.0),
                "spot {} at {} Hz is not on any station",
                spot.callsign,
                spot.rf_hz
            );
        }
    }

    #[test]
    fn forgetting_recent_audio_takes_it_off_the_end() {
        let mut m = monitor(7025.0);
        let _ = feed(&mut m, &band(0.0, 6.0));
        let (kept, total) = (m.preroll_i.len(), m.total);
        m.forget_recent(1.5);
        assert_eq!(m.preroll_i.len(), kept - 12_000);
        assert_eq!(m.total, total - 12_000);
        assert!(m.tracks.iter().all(|t| t.word_break));
        m.forget_recent(60.0);
        assert!(m.preroll_i.is_empty());
    }

    #[test]
    fn a_retune_moves_buffered_audio_with_the_stations() {
        let mut m = monitor(7025.0);
        let _ = feed(&mut m, &band(0.0, 6.0));
        let kept = m.preroll_i.len();
        m.set_dial_khz(7025.0);
        assert_eq!(m.preroll_i.len(), kept, "the same dial is not a retune");
        // Down 250 Hz: in CW every station now sounds 250 Hz higher.
        m.set_dial_khz(7024.75);
        assert_eq!(m.preroll_i.len(), kept, "the history is kept, moved");
        let audio: Vec<f32> = m.preroll_i.iter().copied().collect();
        let analysis = analyze_audio(&audio, RATE, &AnalyzeOptions::default());
        let mut freqs: Vec<f32> = analysis.channels.iter().map(|ch| ch.frequency_hz).collect();
        freqs.sort_unstable_by(f32::total_cmp);
        assert_eq!(freqs.len(), 3, "{freqs:?}");
        for (got, want) in freqs.iter().zip([750.0, 1050.0, 1350.0]) {
            assert!(
                (got - want).abs() < 15.0,
                "moved to {got} Hz, wanted {want}"
            );
        }
        // A sideband change cannot be followed, so that history goes.
        let mut flipped = m.cfg.tune;
        flipped.pitch_hz += 100.0;
        m.set_tune(flipped);
        assert!(m.preroll_i.is_empty());
    }

    #[test]
    fn an_iq_retune_moves_baseband_the_same_way() {
        let n = 4096;
        let rate = 8000.0;
        let tone = 500.0_f64;
        let mut i: VecDeque<f32> = (0..n)
            .map(|k| (2.0 * std::f64::consts::PI * tone * k as f64 / rate).cos() as f32)
            .collect();
        let mut q: VecDeque<f32> = (0..n)
            .map(|k| (2.0 * std::f64::consts::PI * tone * k as f64 / rate).sin() as f32)
            .collect();
        shift_complex(&mut i, &mut q, -1000.0, rate);
        // Now at -500 Hz: q lags i by a quarter turn the other way.
        let k = 1000;
        let phase = f64::from(q[k]).atan2(f64::from(i[k]));
        let want = -2.0 * std::f64::consts::PI * 500.0 * k as f64 / rate;
        let diff = (phase - want).sin().abs();
        assert!(diff < 0.05, "phase off by {diff}");
    }

    #[test]
    fn channel_ids_stay_put_between_rescans() {
        let mut m = monitor(7025.0);
        let audio = band(0.0, 16.0);
        let mut seen: Vec<(f32, u32)> = Vec::new();
        for block in audio.chunks(RATE as usize / 10) {
            let update = m.push_real(block);
            if m.total < u64::from(RATE) * 6 {
                continue;
            }
            for ch in &update.channels {
                if let Some((_, id)) = seen
                    .iter()
                    .find(|(f, _)| (f - ch.frequency_hz).abs() < 30.0)
                {
                    assert_eq!(
                        ch.id, *id,
                        "the carrier at {} Hz changed id",
                        ch.frequency_hz
                    );
                } else {
                    seen.push((ch.frequency_hz, ch.id));
                }
            }
        }
        assert_eq!(seen.len(), 3);
    }

    #[test]
    fn copy_keeps_growing_past_the_rescan_window() {
        let mut m = monitor(7025.0);
        let first = band(0.0, 12.0);
        let second = band(0.0, 12.0);
        let mut audio = first;
        audio.extend(second);
        let (channels, _) = feed(&mut m, &audio);
        let w1amxy = channels
            .iter()
            .find(|ch| (ch.frequency_hz - 500.0).abs() < 30.0)
            .expect("W1AMXY is still decoding");
        // Each 12 s file sends W1AMXY twice. One 12 s rescan can only hold two,
        // so four means the copy carried over from the first file.
        let calls = w1amxy.text.matches("W1AMXY").count();
        assert!(
            calls >= 4,
            "copy should hold both messages: {:?}",
            w1amxy.text
        );
    }

    /// Live spots must not be calls cut off by the end of the window, and a
    /// call sent twice must reach two copies so it can be confirmed.
    #[test]
    fn live_spots_wait_for_the_whole_call() {
        let mut m = monitor(7025.0);
        let (_, spots) = feed(&mut m, &band(0.0, 24.0));
        let real = ["W1AMXY", "K8AXLR", "N7AXZR"];
        for spot in &spots {
            assert!(
                real.contains(&spot.callsign.as_str()),
                "only whole calls are spotted, got {} from {:?}",
                spot.callsign,
                spot.text
            );
        }
        for call in real {
            let best = spots
                .iter()
                .filter(|spot| spot.callsign == call)
                .map(|spot| call_occurrences(&spot.text, call))
                .max()
                .unwrap_or(0);
            assert!(best >= 2, "{call} reported with {best} copies: {spots:?}");
        }
    }

    #[test]
    fn a_call_needs_a_word_after_it() {
        assert!(!call_is_finished("CQ DE K6AXS", "K6AXS"));
        assert!(call_is_finished("CQ DE K6AXSS K", "K6AXSS"));
        assert!(call_is_finished("DE K6AXSS/P K", "K6AXSS/P"));
        assert!(!call_is_finished("", "K6AXSS"));
        // A space at the end is a pause that was heard.
        assert!(call_is_finished("CQ DE K6AXSS ", "K6AXSS"));
    }

    #[test]
    fn a_held_speed_ignores_one_window_swings() {
        let mut hold = SpeedHold::default();
        for wpm in [19.0, 27.0, 16.0, 20.0, 21.0] {
            hold.observe(wpm, true);
        }
        assert_eq!(hold.held, Some(20.0));
        // A fade pulls one free read far off; the hold stays.
        hold.observe(33.0, true);
        hold.observe(20.0, true);
        hold.observe(9.0, true);
        assert_eq!(hold.held, Some(20.0));
    }

    #[test]
    fn a_held_speed_follows_a_new_sender() {
        let mut hold = SpeedHold::default();
        for _ in 0..6 {
            hold.observe(20.0, false);
        }
        // Free reads at 30 that agree with each other release it on the
        // fourth, and the new hold starts there at once.
        for _ in 0..3 {
            hold.observe(30.0, true);
            assert_eq!(hold.held, Some(20.0));
        }
        hold.observe(29.0, true);
        assert_eq!(hold.held, Some(30.0));
        assert!(hold.pending.is_empty());
    }

    #[test]
    fn scattered_fade_reads_do_not_release_a_hold() {
        let mut hold = SpeedHold::default();
        for _ in 0..6 {
            hold.observe(20.0, false);
        }
        // Far off, but not agreeing with each other: a fade, not a new speed.
        for wpm in [27.0, 15.0, 26.0, 33.0, 14.5, 27.5, 30.0, 15.5] {
            hold.observe(wpm, true);
            assert_eq!(hold.held, Some(20.0));
        }
        // One agreeing read ends the disagreement.
        hold.observe(20.5, true);
        assert!(hold.pending.is_empty());
        assert_eq!(hold.held, Some(20.0));
    }

    #[test]
    fn a_fading_station_keeps_its_speed_between_windows() {
        let text = "CQ CQ DE K1ABC K1ABC K ".repeat(4);
        let mut s = Station::new(text.trim(), 700.0, 20.0, -2.0);
        s.qsb_hz = 0.5;
        s.qsb_depth = 0.9;
        s.seed = 3;
        let audio = render_audio(&[s], RATE, 40.0, 0.05, 11);
        let mut m = monitor(7_000.0);
        m.set_columns(false);
        let mut shown = Vec::new();
        for block in audio.chunks(RATE as usize / 10) {
            let update = m.push_real(block);
            if let Some(ch) = update
                .channels
                .iter()
                .find(|c| (c.frequency_hz - 700.0).abs() < 30.0)
            {
                shown.push(ch.wpm);
            }
        }
        // Once held (after the first few windows), the shown speed stays near 20.
        let late = &shown[shown.len() / 2..];
        assert!(!late.is_empty());
        for wpm in late {
            assert!((17.0..=23.0).contains(wpm), "shown speeds {shown:?}");
        }
    }
}
