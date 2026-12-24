//! Waterfall and spectrum rows for the screen.
//!
//! This FFT only feeds the display. The detector keeps its own short FFT, so
//! the FFT size, window and line rate picked here never change what is
//! decoded. A long FFT gives narrow, sharp traces; a low-sidelobe window keeps
//! a loud carrier's skirts from covering weak stations beside it.
//!
//! Each row is a byte per bin. Byte `v` is `db_min + v * DB_STEP` dB, where a
//! full-scale tone reads 0 dBFS. `db_min` follows the band's noise, so the
//! bytes cover from 20 dB below the noise to 107 dB above it.

use crate::blanker::{BlankerLevel, NoiseBlanker};
use crate::dc::DcBlocker;
use crate::iqbal::{IqBalancer, IqImbalance};
use fathom_dsp::{Complex32, Fft};

/// dB per byte step in a display row.
pub const DB_STEP: f32 = 0.5;
/// How far below the noise a row's byte 0 sits.
const DB_BELOW_NOISE: f32 = 20.0;
pub const MIN_FFT: usize = 512;
pub const MAX_FFT: usize = 1 << 19;
/// Most bins sent per row. Longer FFTs keep the loudest bin of each group.
pub const MAX_BINS: usize = 16_384;
/// Waterfall lines per second, lowest and highest. The settings slider uses the same range.
pub const MIN_ROWS_PER_SEC: f32 = 2.0;
pub const MAX_ROWS_PER_SEC: f32 = 60.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayWindow {
    Rectangular,
    Hann,
    Blackman,
    Nuttall,
}

impl DisplayWindow {
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "rectangular" | "rect" | "none" => Some(Self::Rectangular),
            "hann" | "hanning" => Some(Self::Hann),
            "blackman" => Some(Self::Blackman),
            "nuttall" => Some(Self::Nuttall),
            _ => None,
        }
    }

    /// Periodic window of length `n`, sample `i`.
    #[must_use]
    pub fn sample(self, n: usize, i: usize) -> f32 {
        if n <= 1 {
            return 1.0;
        }
        let x = 2.0 * std::f64::consts::PI * i as f64 / n as f64;
        let w = match self {
            Self::Rectangular => 1.0,
            Self::Hann => 0.5 - 0.5 * x.cos(),
            Self::Blackman => 0.42 - 0.5 * x.cos() + 0.08 * (2.0 * x).cos(),
            Self::Nuttall => {
                0.355_768 - 0.487_396 * x.cos() + 0.144_232 * (2.0 * x).cos()
                    - 0.012_604 * (3.0 * x).cos()
            }
        };
        w as f32
    }
}

/// FFT size for this rate: a quarter of the rate, rounded up to a power of
/// two, so bins are 2 to 4 Hz wide (2.9 Hz at 48 or 96 kHz, 3.9 Hz at 8 kHz).
#[must_use]
pub fn auto_fft_size(sample_rate: u32) -> usize {
    clamp_fft_size((sample_rate as usize / 4).max(1).next_power_of_two())
}

/// Nearest allowed size: a power of two from [`MIN_FFT`] to [`MAX_FFT`].
#[must_use]
pub fn clamp_fft_size(size: usize) -> usize {
    size.clamp(MIN_FFT, MAX_FFT)
        .next_power_of_two()
        .min(MAX_FFT)
}

#[derive(Clone, Debug)]
pub struct DisplayConfig {
    pub sample_rate: u32,
    /// Complex baseband (I/Q) rather than real audio.
    pub complex: bool,
    /// 0 picks [`auto_fft_size`].
    pub fft_size: usize,
    pub window: DisplayWindow,
    /// Waterfall lines per second, from [`MIN_ROWS_PER_SEC`] to [`MAX_ROWS_PER_SEC`].
    pub rows_per_sec: f32,
}

impl DisplayConfig {
    #[must_use]
    pub fn audio(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            complex: false,
            fft_size: 0,
            window: DisplayWindow::Nuttall,
            rows_per_sec: 25.0,
        }
    }
}

/// How hard the display noise reduction works. It changes only what is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisplayNr {
    #[default]
    Off,
    Low,
    Medium,
    High,
}

impl DisplayNr {
    /// `off`, `low`, `medium` (or `med`), `high`, or 0 to 3.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "off" | "0" | "" => Some(Self::Off),
            "low" | "1" => Some(Self::Low),
            "medium" | "med" | "2" => Some(Self::Medium),
            "high" | "3" => Some(Self::High),
            _ => None,
        }
    }

    /// Lowest power gain; how much of each bin's smoothed power carries from
    /// one row to the next (more carry means calmer noise and slower fades);
    /// and how many times the noise a bin must reach before it counts as
    /// signal.
    fn params(self) -> Option<(f32, f32, f32)> {
        match self {
            Self::Off => None,
            Self::Low => Some((db_to_power(-10.0), 0.5, 1.5)),
            Self::Medium => Some((db_to_power(-16.0), 0.65, 2.2)),
            Self::High => Some((db_to_power(-22.0), 0.75, 3.0)),
        }
    }
}

fn db_to_power(db: f32) -> f32 {
    10f32.powf(db / 10.0)
}

/// Spectral noise reduction for display rows.
///
/// The noise in each bin comes from the bins around it: the band is cut into
/// blocks, a low percentile of each block (scaled to a mean) is the noise there,
/// and bins in between are interpolated. Taking the noise across frequency
/// rather than over time keeps a steady carrier from being mistaken for
/// noise. Each bin then gets a gain from its signal-to-noise ratio, measured
/// on power smoothed over a few rows.
struct NoiseReducer {
    level: DisplayNr,
    /// Power per bin, smoothed over rows.
    smooth: Vec<f32>,
    /// Noise per block, in dB, smoothed over rows.
    block_db: Vec<f32>,
    block: usize,
    noise: Vec<f32>,
    scratch: Vec<f32>,
    primed: bool,
}

impl NoiseReducer {
    /// Blocks of about 100 Hz follow a receiver filter's skirts closely
    /// enough that the noise just inside them is not taken for signal.
    fn new(bins: usize, bin_hz: f32, level: DisplayNr) -> Self {
        let per_100hz = (100.0 / bin_hz.max(1e-3)).round() as usize;
        let block = per_100hz.clamp(16, 256).min(bins.max(1));
        let blocks = bins.div_ceil(block).max(1);
        Self {
            level,
            smooth: vec![0.0; bins],
            block_db: vec![0.0; blocks],
            block,
            noise: vec![0.0; bins],
            scratch: Vec::with_capacity(block),
            primed: false,
        }
    }

    fn reset(&mut self) {
        self.smooth.fill(0.0);
        self.primed = false;
    }

    fn run(&mut self, power: &mut [f32]) {
        let Some((floor, carry, margin)) = self.level.params() else {
            return;
        };
        let bins = power.len().min(self.smooth.len());
        if bins == 0 {
            return;
        }
        // The 30th percentile of an exponential is 0.357 times its mean. A
        // low percentile still reads the noise when signals fill much of a
        // block.
        let to_mean = 1.0 / 0.357;
        for (b, slot) in self.block_db.iter_mut().enumerate() {
            let lo = b * self.block;
            let hi = (lo + self.block).min(bins);
            if lo >= hi {
                continue;
            }
            self.scratch.clear();
            self.scratch.extend_from_slice(&power[lo..hi]);
            let at = self.scratch.len() * 3 / 10;
            let (_, m, _) = self.scratch.select_nth_unstable_by(at, f32::total_cmp);
            let db = 10.0 * (*m * to_mean).max(1e-30).log10();
            *slot = if self.primed && (db - *slot).abs() < 10.0 {
                *slot * 0.9 + db * 0.1
            } else {
                db
            };
        }
        self.primed = true;
        // Interpolate between block centres.
        let half = self.block as f32 / 2.0;
        let last = self.block_db.len() - 1;
        for (k, n) in self.noise[..bins].iter_mut().enumerate() {
            let x = ((k as f32 + 0.5 - half) / self.block as f32).max(0.0);
            let i = (x as usize).min(last);
            let j = (i + 1).min(last);
            let f = (x - i as f32).clamp(0.0, 1.0);
            let db = self.block_db[i] * (1.0 - f) + self.block_db[j] * f;
            *n = db_to_power(db);
        }
        let rows = power[..bins]
            .iter_mut()
            .zip(&mut self.smooth[..bins])
            .zip(&self.noise[..bins]);
        for ((slot, smoothed), &noise) in rows {
            let n = noise.max(1e-30);
            let p = *slot;
            // Smoothing over a few rows steadies the noise so that it rarely
            // looks like signal, while a key-down still shows within a row
            // or two.
            let smooth = carry * *smoothed + (1.0 - carry) * p;
            *smoothed = smooth;
            // The margin keeps noise peaks, which reach one and a half to
            // three times the mean after smoothing, at the floor.
            let snr = (smooth / n - margin).max(0.0);
            let wiener = snr / (1.0 + snr);
            let gain = wiener * wiener;
            // Signal passes through. Noise is pulled down to the floor and
            // half evened out, so it stays dark and calm but keeps some grain.
            *slot = gain * p + (1.0 - gain) * floor * 0.5 * (n + p);
        }
    }
}

/// How far the level around a bin must stand above the rest of the band before
/// it counts as splatter, as a power ratio (3 dB).
const SPLATTER_FROM: f32 = 2.0;
/// A bin this far above the level around it is a signal and is left alone
/// (12 dB). One under 6 dB is splatter, with a smooth change between.
const OWN_SIGNAL: f32 = 16.0;

/// Darkens the wide skirts that key clicks and hard keying put beside a loud
/// station, for the picture only.
///
/// A long transform always holds some key edges, so the skirts stand still
/// and cannot be told from noise by time. They can by width: they lift every
/// bin over hundreds of hertz, and a station lifts a few. The level of each
/// block of about 100 Hz is compared with the band's own floor, and bins near
/// that level come down by the difference. What stands clear of it stays, so
/// a weak station in the skirts is easier to see and is never hidden.
struct SkirtFilter {
    on: bool,
    block: usize,
    level: Vec<f32>,
    scratch: Vec<f32>,
}

impl SkirtFilter {
    fn new(bins: usize, bin_hz: f32) -> Self {
        let per_100hz = (100.0 / bin_hz.max(1e-3)).round() as usize;
        let block = per_100hz.clamp(16, 1024).min(bins.max(1));
        Self {
            on: false,
            block,
            level: vec![0.0; bins.div_ceil(block).max(1)],
            scratch: Vec::with_capacity(bins),
        }
    }

    fn run(&mut self, power: &mut [f32]) {
        if !self.on || power.is_empty() {
            return;
        }
        for (part, level) in power.chunks(self.block).zip(&mut self.level) {
            self.scratch.clear();
            self.scratch.extend_from_slice(part);
            let middle = self.scratch.len() / 2;
            *level = *self
                .scratch
                .select_nth_unstable_by(middle, f32::total_cmp)
                .1;
        }
        // The band's floor. Splatter and a receiver filter's edges may each
        // fill a good part of a narrow passband.
        self.scratch.clear();
        self.scratch.extend_from_slice(&self.level);
        let at = self.scratch.len() * 2 / 5;
        let floor = self
            .scratch
            .select_nth_unstable_by(at, f32::total_cmp)
            .1
            .max(1e-30);
        let half = self.block as f32 / 2.0;
        let last = self.level.len() - 1;
        for (k, p) in power.iter_mut().enumerate() {
            let x = ((k as f32 + 0.5 - half) / self.block as f32).max(0.0);
            let i = (x as usize).min(last);
            let (low, high) = (self.level[i], self.level[(i + 1).min(last)]);
            let near = low + (high - low) * (x - i as f32).clamp(0.0, 1.0);
            if near <= floor * SPLATTER_FROM {
                continue;
            }
            // 0 up to 6 dB above the level around it, 1 from 12 dB.
            let clear = ((*p / near) / OWN_SIGNAL).max(1e-6).log10() / OWN_SIGNAL.log10() * 2.0;
            let keep = (clear + 1.0).clamp(0.0, 1.0);
            *p *= (floor * SPLATTER_FROM / near).powf(1.0 - keep);
        }
    }
}

pub struct DisplayFft {
    cfg: DisplayConfig,
    fft_size: usize,
    window: Vec<f32>,
    /// Subtracted from 10*log10(power) so a full-scale tone reads 0 dB.
    norm_db: f32,
    /// The shared FFT. Its twiddles are worked out in f64, so long
    /// transforms stay accurate.
    plan: Fft,
    /// The last `fft_size` samples, as a ring.
    hist_i: Vec<f32>,
    hist_q: Vec<f32>,
    write: usize,
    /// Samples in the ring so far, up to `fft_size`. No row until it is full,
    /// or the first rows would read low.
    filled: usize,
    hop: f64,
    since_row: f64,
    data: Vec<Complex32>,
    /// Power of each output bin for the row being built.
    power: Vec<f32>,
    /// Power of every FFT bin of that row, before grouping. Kept only when
    /// bins are grouped, so noise and SNR are measured on the FFT's own bins
    /// and do not move with the FFT size.
    raw: Vec<f32>,
    /// How far grouping (the loudest bin of each group) lifts the noise's
    /// median, in dB. The painter takes it off its noise estimate.
    group_bias_db: Option<f32>,
    out_bins: usize,
    group: usize,
    noise_db: Option<f32>,
    /// `db_min` used for the rows returned by the last push.
    row_db_min: f32,
    rows: u64,
    scratch: Vec<f32>,
    /// e^(-i*pi*k/m) for splitting the packed real transform.
    split: Vec<(f32, f32)>,
    blanker: NoiseBlanker,
    /// Centre-line removal for I/Q input.
    dc: DcBlocker,
    /// I/Q gain and phase correction, off until turned on.
    iq_balance: IqBalancer,
    skirts: SkirtFilter,
    nr: NoiseReducer,
    /// Band, in row Hz, whose peak SNR is measured on each row.
    snr_band: Option<(f32, f32)>,
    /// Peak SNR of each row the last push made, in dB.
    snr: Vec<f32>,
}

impl DisplayFft {
    #[must_use]
    pub fn new(cfg: DisplayConfig) -> Self {
        let rate = cfg.sample_rate.max(1);
        let fft_size = if cfg.fft_size == 0 {
            auto_fft_size(rate)
        } else {
            clamp_fft_size(cfg.fft_size)
        };
        let window: Vec<f32> = (0..fft_size)
            .map(|i| cfg.window.sample(fft_size, i))
            .collect();
        let sum: f64 = window.iter().map(|&w| f64::from(w)).sum();
        // A real tone of amplitude 1 peaks at sum/2; a complex one at sum.
        let peak = if cfg.complex { sum } else { sum / 2.0 };
        let norm_db = (20.0 * peak.max(1e-12).log10()) as f32;
        // Real input packs two samples per complex point, so it runs a
        // half-length transform.
        let plan = Fft::new(if cfg.complex { fft_size } else { fft_size / 2 })
            .expect("display FFT sizes are powers of two");
        let fft_bins = if cfg.complex { fft_size } else { fft_size / 2 };
        let group = fft_bins.div_ceil(MAX_BINS).max(1);
        let out_bins = fft_bins.div_ceil(group);
        let rows_per_sec = if cfg.rows_per_sec.is_finite() {
            cfg.rows_per_sec.clamp(MIN_ROWS_PER_SEC, MAX_ROWS_PER_SEC)
        } else {
            25.0
        };
        let hop = f64::from(rate) / f64::from(rows_per_sec);
        Self {
            fft_size,
            window,
            norm_db,
            hist_i: vec![0.0; fft_size],
            hist_q: if cfg.complex {
                vec![0.0; fft_size]
            } else {
                Vec::new()
            },
            write: 0,
            filled: 0,
            hop,
            since_row: 0.0,
            data: vec![Complex32::default(); plan.len()],
            plan,
            power: vec![0.0; out_bins],
            raw: if group > 1 {
                vec![0.0; fft_bins]
            } else {
                Vec::new()
            },
            group_bias_db: None,
            out_bins,
            group,
            noise_db: None,
            row_db_min: -150.0,
            rows: 0,
            scratch: Vec::with_capacity(out_bins),
            split: if cfg.complex {
                Vec::new()
            } else {
                let m = fft_size / 2;
                (0..m)
                    .map(|k| {
                        let a = -std::f64::consts::PI * k as f64 / m as f64;
                        (a.cos() as f32, a.sin() as f32)
                    })
                    .collect()
            },
            blanker: NoiseBlanker::new(rate, BlankerLevel::Off),
            dc: DcBlocker::new(rate),
            iq_balance: {
                let mut b = IqBalancer::new(rate);
                b.set_enabled(false);
                b
            },
            skirts: SkirtFilter::new(out_bins, rate as f32 * group as f32 / fft_size as f32),
            nr: NoiseReducer::new(
                out_bins,
                rate as f32 * group as f32 / fft_size as f32,
                DisplayNr::Off,
            ),
            snr_band: None,
            snr: Vec::new(),
            cfg: DisplayConfig {
                rows_per_sec,
                ..cfg
            },
        }
    }

    #[must_use]
    pub fn fft_size(&self) -> usize {
        self.fft_size
    }

    #[must_use]
    pub fn bins(&self) -> usize {
        self.out_bins
    }

    #[must_use]
    pub fn bin_hz(&self) -> f32 {
        self.cfg.sample_rate as f32 * self.group as f32 / self.fft_size as f32
    }

    /// Lower edge of bin 0. Bin `b` spans `freq_min + b*bin_hz` to the next,
    /// so its middle is the middle of the FFT bins it holds.
    #[must_use]
    pub fn freq_min_hz(&self) -> f32 {
        let fft_bin = self.cfg.sample_rate as f32 / self.fft_size as f32;
        let base = if self.cfg.complex {
            -(self.cfg.sample_rate as f32) / 2.0
        } else {
            0.0
        };
        base - fft_bin / 2.0
    }

    #[must_use]
    pub fn sample_rate(&self) -> u32 {
        self.cfg.sample_rate
    }

    /// dB of byte 0 in the rows the last push returned.
    #[must_use]
    pub fn db_min(&self) -> f32 {
        self.row_db_min
    }

    /// dB of byte 255 in the rows the last push returned.
    #[must_use]
    pub fn db_max(&self) -> f32 {
        self.row_db_min + 255.0 * DB_STEP
    }

    /// The band's noise, in dBFS per bin, once a row has been made.
    #[must_use]
    pub fn noise_db(&self) -> Option<f32> {
        self.noise_db
    }

    pub fn set_noise_blanker(&mut self, level: BlankerLevel) {
        self.blanker.set_level(level);
    }

    /// Darken the skirts of key clicks beside a loud station in the drawn
    /// rows. The decoder does not see it.
    pub fn set_hide_clicks(&mut self, on: bool) {
        self.skirts.on = on;
    }

    pub fn set_noise_reduction(&mut self, level: DisplayNr) {
        if self.nr.level != level {
            self.nr.level = level;
            self.nr.reset();
        }
    }

    #[must_use]
    pub fn noise_reduction(&self) -> DisplayNr {
        self.nr.level
    }

    /// Measure the peak SNR between `low_hz` and `high_hz` (row frequencies,
    /// as [`Self::freq_min_hz`] counts them) on every row. `None` stops it.
    pub fn set_snr_band(&mut self, band: Option<(f32, f32)>) {
        self.snr_band = band.filter(|(lo, hi)| lo.is_finite() && hi.is_finite() && hi > lo);
    }

    /// Peak SNR of each row the last push returned, in dB: the loudest bin
    /// in the band over the mean noise per bin around it. It is measured
    /// before noise reduction, so that setting does not change it. Empty
    /// when no band is set.
    #[must_use]
    pub fn snr_rows(&self) -> &[f32] {
        &self.snr
    }

    /// Turn I/Q gain and phase correction on or off; off by default.
    pub fn set_iq_balance(&mut self, on: bool) {
        self.iq_balance.set_enabled(on);
    }

    /// The I/Q mismatch measured so far.
    #[must_use]
    pub fn iq_imbalance(&self) -> Option<IqImbalance> {
        self.iq_balance.estimate()
    }

    /// Forget the audio so far, after the radio moved.
    pub fn clear(&mut self) {
        self.iq_balance.reset();
        self.hist_i.fill(0.0);
        self.hist_q.fill(0.0);
        self.since_row = 0.0;
        self.filled = 0;
        self.nr.reset();
    }

    /// Real audio in; rows out, `bins()` bytes each, oldest first.
    pub fn push_real(&mut self, samples: &[f32]) -> Vec<u8> {
        if self.blanker.level() == BlankerLevel::Off {
            return self.push(samples, None);
        }
        let mut owned = samples.to_vec();
        self.blanker.process_real(&mut owned);
        self.push(&owned, None)
    }

    pub fn push_iq(&mut self, i: &[f32], q: &[f32]) -> Vec<u8> {
        let n = i.len().min(q.len());
        let mut i = i[..n].to_vec();
        let mut q = q[..n].to_vec();
        // Before the blanker, so the centre line does not lift its average.
        self.dc.process(&mut i, &mut q);
        self.iq_balance.process(&i, &mut q);
        self.blanker.process_iq(&mut i, &mut q);
        self.push(&i, Some(&q))
    }

    fn push(&mut self, i: &[f32], q: Option<&[f32]>) -> Vec<u8> {
        let mut powers: Vec<f32> = Vec::new();
        self.snr.clear();
        let n = self.fft_size;
        let mut offset = 0;
        while offset < i.len() {
            // Copy up to the next row boundary.
            let need = (self.hop - self.since_row).ceil().max(1.0) as usize;
            let take = need.min(i.len() - offset);
            for k in 0..take {
                self.hist_i[self.write] = i[offset + k];
                if let Some(q) = q {
                    if self.cfg.complex {
                        self.hist_q[self.write] = q[offset + k];
                    }
                }
                self.write = (self.write + 1) % n;
            }
            offset += take;
            self.filled = (self.filled + take).min(n);
            self.since_row += take as f64;
            if self.since_row >= self.hop && self.filled < n {
                self.since_row -= self.hop;
            } else if self.since_row >= self.hop {
                self.since_row -= self.hop;
                self.make_row();
                powers.extend_from_slice(&self.power);
            }
        }
        self.encode(&powers)
    }

    fn make_row(&mut self) {
        let n = self.fft_size;
        if self.cfg.complex {
            for k in 0..n {
                let at = (self.write + k) % n;
                self.data[k] = Complex32::new(
                    self.hist_i[at] * self.window[k],
                    self.hist_q[at] * self.window[k],
                );
            }
            self.plan.forward(&mut self.data);
            // Natural order is 0..fs/2 then -fs/2..0; the row runs low to high.
            self.power.fill(0.0);
            let half = n / 2;
            for b in 0..n {
                let k = (b + half) % n;
                let p = self.data[k].norm_sqr();
                if let Some(raw) = self.raw.get_mut(b) {
                    *raw = p;
                }
                let slot = &mut self.power[b / self.group];
                if p > *slot {
                    *slot = p;
                }
            }
        } else {
            let m = n / 2;
            for k in 0..m {
                let a = (self.write + 2 * k) % n;
                let b = (self.write + 2 * k + 1) % n;
                self.data[k] = Complex32::new(
                    self.hist_i[a] * self.window[2 * k],
                    self.hist_i[b] * self.window[2 * k + 1],
                );
            }
            self.plan.forward(&mut self.data);
            self.power.fill(0.0);
            for k in 0..m {
                // Split the packed transform into the real signal's spectrum.
                let j = (m - k) % m;
                let (zr, zi) = (self.data[k].re, self.data[k].im);
                let (cr, ci) = (self.data[j].re, -self.data[j].im);
                let er = 0.5 * (zr + cr);
                let ei = 0.5 * (zi + ci);
                // (z - conj) / 2j
                let or = 0.5 * (zi - ci);
                let oi = -0.5 * (zr - cr);
                let (c, s) = self.split[k];
                let xr = er + c * or - s * oi;
                let xi = ei + c * oi + s * or;
                let p = xr * xr + xi * xi;
                if let Some(raw) = self.raw.get_mut(k) {
                    *raw = p;
                }
                let slot = &mut self.power[k / self.group];
                if p > *slot {
                    *slot = p;
                }
            }
        }
        if let Some(band) = self.snr_band {
            let snr = self.band_snr(band);
            self.snr.push(snr);
        }
        if self.group > 1 && self.rows.is_multiple_of(4) {
            self.measure_group_bias();
        }
        self.skirts.run(&mut self.power);
        self.nr.run(&mut self.power);
        self.rows += 1;
    }

    /// Median of `values`, using `scratch` for the selection.
    fn median(scratch: &mut Vec<f32>, values: &[f32]) -> f32 {
        scratch.clear();
        scratch.extend_from_slice(values);
        if scratch.is_empty() {
            return 0.0;
        }
        let mid = scratch.len() / 2;
        *scratch.select_nth_unstable_by(mid, f32::total_cmp).1
    }

    /// Compare the median of the grouped row with that of the FFT's own bins.
    fn measure_group_bias(&mut self) {
        let raw = Self::median(&mut self.scratch, &self.raw);
        let grouped = Self::median(&mut self.scratch, &self.power);
        if !(raw > 0.0 && grouped > 0.0) {
            return;
        }
        let sample = 10.0 * (grouped / raw).log10();
        self.group_bias_db = Some(match self.group_bias_db {
            Some(prev) => prev * 0.9 + sample * 0.1,
            None => sample,
        });
    }

    /// How many dB the grouping lifts the noise's median; 0 with no grouping.
    #[must_use]
    pub fn noise_bias_db(&self) -> f32 {
        self.group_bias_db.unwrap_or(0.0)
    }

    /// Peak SNR in `band` for the row being built, on the FFT's own bins
    /// (before any grouping), so it reads the same at every FFT size. The
    /// noise is the median of the bins within 1.5 kHz either side (or the
    /// band's own width, if wider), scaled to a mean.
    fn band_snr(&mut self, (lo, hi): (f32, f32)) -> f32 {
        let (power, bins, bin_hz) = if self.raw.is_empty() {
            (&self.power, self.out_bins, self.bin_hz())
        } else {
            (&self.raw, self.raw.len(), self.bin_hz() / self.group as f32)
        };
        let base = self.freq_min_hz();
        let at = |hz: f32| (((hz - base) / bin_hz).floor().max(0.0) as usize).min(bins);
        let (b0, b1) = (at(lo), at(hi).max(at(lo) + 1).min(bins));
        if b0 >= bins {
            return f32::NAN;
        }
        let peak = power[b0..b1].iter().copied().fold(0.0f32, f32::max);
        let reach = (hi - lo).max(1500.0);
        let (n0, n1) = (
            at(lo - reach),
            at(hi + reach).max(at(lo - reach) + 1).min(bins),
        );
        self.scratch.clear();
        self.scratch.extend_from_slice(&power[n0..n1]);
        let mid = self.scratch.len() / 2;
        let (_, median, _) = self.scratch.select_nth_unstable_by(mid, f32::total_cmp);
        let noise = (*median / std::f32::consts::LN_2).max(1e-30);
        10.0 * (peak.max(1e-30) / noise).log10()
    }

    fn encode(&mut self, powers: &[f32]) -> Vec<u8> {
        let bins = self.out_bins;
        let rows = powers.len() / bins.max(1);
        if rows == 0 {
            return Vec::new();
        }
        let mut db: Vec<f32> = powers
            .iter()
            .map(|&p| 10.0 * p.max(1e-30).log10() - self.norm_db)
            .collect();
        // The noise is a low quantile of the newest row. It moves slowly so
        // the byte scale stays steady from one push to the next.
        let newest = &db[(rows - 1) * bins..rows * bins];
        self.scratch.clear();
        self.scratch.extend_from_slice(newest);
        let at = self.scratch.len() * 3 / 10;
        let (_, q, _) = self.scratch.select_nth_unstable_by(at, f32::total_cmp);
        // Digital silence would put the scale far below anything real.
        let quantile = q.clamp(-170.0, 0.0);
        let noise = match self.noise_db {
            Some(prev) if (quantile - prev).abs() < 6.0 => prev * 0.8 + quantile * 0.2,
            _ => quantile,
        };
        let db_min = self.noise_db.unwrap_or(noise) - DB_BELOW_NOISE;
        self.noise_db = Some(noise);
        self.row_db_min = db_min;
        for v in &mut db {
            *v = ((*v - db_min) / DB_STEP).round().clamp(0.0, 255.0);
        }
        db.into_iter().map(|v| v as u8).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    fn tone(rate: u32, hz: f32, amp: f32, secs: f32) -> Vec<f32> {
        let n = (rate as f32 * secs) as usize;
        (0..n)
            .map(|i| amp * (2.0 * PI * hz * i as f32 / rate as f32).sin())
            .collect()
    }

    fn noise(n: usize, amp: f32) -> Vec<f32> {
        let mut state = 0x1234_5678u32;
        (0..n)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                amp * ((state as f32 / u32::MAX as f32) * 2.0 - 1.0)
            })
            .collect()
    }

    fn peak_bin(row: &[u8]) -> usize {
        row.iter()
            .enumerate()
            .max_by_key(|(_, &v)| v)
            .map(|(i, _)| i)
            .unwrap()
    }

    #[test]
    fn a_tone_lands_on_its_frequency_at_0_dbfs() {
        for window in [
            DisplayWindow::Rectangular,
            DisplayWindow::Hann,
            DisplayWindow::Blackman,
            DisplayWindow::Nuttall,
        ] {
            let mut d = DisplayFft::new(DisplayConfig {
                fft_size: 4096,
                window,
                ..DisplayConfig::audio(8000)
            });
            let mut audio = tone(8000, 703.125, 1.0, 2.0);
            for (a, n) in audio.iter_mut().zip(noise(16000, 1e-3)) {
                *a += n;
            }
            let rows = d.push_real(&audio);
            let bins = d.bins();
            assert_eq!(bins, 2048);
            let last = &rows[rows.len() - bins..];
            let peak = peak_bin(last);
            let hz = d.freq_min_hz() + (peak as f32 + 0.5) * d.bin_hz();
            assert!((hz - 703.125).abs() < d.bin_hz(), "{window:?} peak at {hz}");
            let level = d.db_min() + f32::from(last[peak]) * DB_STEP;
            assert!(level.abs() < 1.5, "{window:?} tone reads {level} dBFS");
        }
    }

    #[test]
    fn row_rate_follows_the_setting() {
        let mut d = DisplayFft::new(DisplayConfig {
            rows_per_sec: 20.0,
            ..DisplayConfig::audio(48_000)
        });
        // No rows until one FFT's worth of audio is in.
        let first = d.push_real(&noise(16_000, 0.01));
        assert!(first.is_empty());
        let rows = d.push_real(&noise(48_000 * 3, 0.01));
        assert_eq!(rows.len() / d.bins(), 60);
        assert_eq!(d.fft_size(), 16_384);
        assert!(d.bin_hz() < 3.0);
    }

    #[test]
    fn low_sidelobe_windows_keep_a_weak_neighbour_visible() {
        // A loud carrier 60 Hz from one 70 dB weaker. Without a taper the
        // loud one's leakage buries the weak one.
        let rate = 8000;
        let mut audio = tone(rate, 1000.3, 1.0, 2.0);
        for (a, b) in audio.iter_mut().zip(tone(rate, 1060.0, 3e-4, 2.0)) {
            *a += b;
        }
        for (a, n) in audio.iter_mut().zip(noise(16_000, 1e-6)) {
            *a += n;
        }
        let level_at = |window| {
            let mut d = DisplayFft::new(DisplayConfig {
                fft_size: 4096,
                window,
                ..DisplayConfig::audio(rate)
            });
            let rows = d.push_real(&audio);
            let bins = d.bins();
            let last = &rows[rows.len() - bins..];
            let bin = ((1060.0 - d.freq_min_hz()) / d.bin_hz()) as usize;
            let between = ((1030.0 - d.freq_min_hz()) / d.bin_hz()) as usize;
            (f32::from(last[bin]) - f32::from(last[between])) * DB_STEP
        };
        assert!(level_at(DisplayWindow::Nuttall) > 20.0);
        assert!(level_at(DisplayWindow::Rectangular) < 6.0);
    }

    #[test]
    fn iq_rows_run_from_minus_to_plus() {
        let rate = 48_000;
        let n = rate as usize;
        let i: Vec<f32> = (0..n)
            .map(|t| (2.0 * PI * -5000.0 * t as f32 / rate as f32).cos())
            .collect();
        let q: Vec<f32> = (0..n)
            .map(|t| (2.0 * PI * -5000.0 * t as f32 / rate as f32).sin())
            .collect();
        let mut d = DisplayFft::new(DisplayConfig {
            complex: true,
            fft_size: 8192,
            ..DisplayConfig::audio(rate)
        });
        let hiss = noise(2 * n, 1e-3);
        let i: Vec<f32> = i.iter().zip(&hiss[..n]).map(|(a, b)| a + b).collect();
        let q: Vec<f32> = q.iter().zip(&hiss[n..]).map(|(a, b)| a + b).collect();
        let rows = d.push_iq(&i, &q);
        let bins = d.bins();
        assert_eq!(bins, 8192);
        let last = &rows[rows.len() - bins..];
        let hz = d.freq_min_hz() + (peak_bin(last) as f32 + 0.5) * d.bin_hz();
        assert!((hz + 5000.0).abs() < 10.0, "peak at {hz}");
    }

    #[test]
    fn very_long_ffts_are_grouped_to_the_bin_cap() {
        let d = DisplayFft::new(DisplayConfig {
            fft_size: MAX_FFT,
            ..DisplayConfig::audio(192_000)
        });
        assert!(d.bins() <= MAX_BINS);
        assert_eq!(d.fft_size(), MAX_FFT);
        assert_eq!(clamp_fft_size(3000), 4096);
        assert_eq!(clamp_fft_size(1 << 24), MAX_FFT);
    }

    #[test]
    fn the_byte_scale_sits_below_the_noise() {
        let mut d = DisplayFft::new(DisplayConfig::audio(8000));
        let rows = d.push_real(&noise(8000 * 2, 0.01));
        let noise_db = d.noise_db().unwrap();
        let bins = d.bins();
        let last = &rows[rows.len() - bins..];
        let mut sorted = last.to_vec();
        sorted.sort_unstable();
        let median = d.db_min() + f32::from(sorted[bins / 2]) * DB_STEP;
        assert!(
            (median - noise_db).abs() < 6.0,
            "median {median} noise {noise_db}"
        );
        assert!(f32::from(sorted[bins / 2]) > 40.0);
    }

    #[test]
    fn noise_reduction_lowers_the_noise_but_not_a_steady_carrier() {
        // Ten seconds of a carrier 30 dB over the noise per bin. Noise taken
        // over time would swallow it; noise taken across the band does not.
        let rate = 8000;
        let secs = 10.0;
        let mut audio = tone(rate, 1000.3, 0.05, secs);
        for (a, n) in audio
            .iter_mut()
            .zip(noise((rate as f32 * secs) as usize, 0.02))
        {
            *a += n;
        }
        let measure = |level| {
            let mut d = DisplayFft::new(DisplayConfig {
                fft_size: 4096,
                ..DisplayConfig::audio(rate)
            });
            d.set_noise_reduction(level);
            let rows = d.push_real(&audio);
            let bins = d.bins();
            let last = &rows[rows.len() - bins..];
            let at = |v: u8| d.db_min() + f32::from(v) * DB_STEP;
            let carrier = at(last[peak_bin(last)]);
            let mut sorted = last.to_vec();
            sorted.sort_unstable();
            let median = at(sorted[bins / 2]);
            // Spread of the noise: 90th minus 10th percentile.
            let spread = at(sorted[bins * 9 / 10]) - at(sorted[bins / 10]);
            (carrier, median, spread)
        };
        let (c0, n0, s0) = measure(DisplayNr::Off);
        let (c1, n1, s1) = measure(DisplayNr::Medium);
        assert!((c1 - c0).abs() < 1.5, "carrier {c0} -> {c1}");
        assert!(n0 - n1 > 9.0, "noise {n0} -> {n1}");
        assert!(s1 < s0, "noise spread {s0} -> {s1}");
        // A higher level cuts deeper.
        let (_, n3, _) = measure(DisplayNr::High);
        assert!(n3 < n1 - 3.0, "medium {n1} high {n3}");
    }

    #[test]
    fn noise_reduction_keeps_a_weak_keyed_signal() {
        // A tone about 8 dB over the noise per bin, keyed 200 ms on and off.
        // It should stand further above the noise with reduction on.
        let rate = 8000;
        let secs = 6.0;
        let n = (rate as f32 * secs) as usize;
        let carrier = tone(rate, 1500.3, 0.004, secs);
        let hiss = noise(n, 0.02);
        let audio: Vec<f32> = (0..n)
            .map(|i| {
                let on = (i / 1600) % 2 == 0;
                hiss[i] + if on { carrier[i] } else { 0.0 }
            })
            .collect();
        let contrast = |level| {
            let mut d = DisplayFft::new(DisplayConfig {
                fft_size: 4096,
                ..DisplayConfig::audio(rate)
            });
            d.set_noise_reduction(level);
            let rows = d.push_real(&audio);
            let bins = d.bins();
            let bin = ((1500.3 - d.freq_min_hz()) / d.bin_hz()) as usize;
            // Average over the last 3 s, in byte steps (dB / 2).
            let count = rows.len() / bins;
            let mut on = 0.0;
            let mut median = 0.0;
            for r in count - 75..count {
                let row = &rows[r * bins..(r + 1) * bins];
                on += f32::from(row[bin - 1..=bin + 1].iter().copied().max().unwrap());
                let mut sorted = row.to_vec();
                sorted.sort_unstable();
                median += f32::from(sorted[bins / 2]);
            }
            (on - median) / 75.0 * DB_STEP
        };
        let off = contrast(DisplayNr::Off);
        let on = contrast(DisplayNr::Medium);
        assert!(on > off + 4.0, "off {off} medium {on}");
    }

    #[test]
    fn snr_is_measured_in_the_band_and_ignores_noise_reduction() {
        let rate = 8000;
        let mut audio = tone(rate, 700.3, 0.05, 3.0);
        for (a, n) in audio.iter_mut().zip(noise(24_000, 0.02)) {
            *a += n;
        }
        let measure = |band, level| {
            let mut d = DisplayFft::new(DisplayConfig {
                fft_size: 4096,
                ..DisplayConfig::audio(rate)
            });
            d.set_noise_reduction(level);
            d.set_snr_band(band);
            let rows = d.push_real(&audio);
            assert_eq!(
                d.snr_rows().len(),
                if band.is_some() {
                    rows.len() / d.bins()
                } else {
                    0
                }
            );
            d.snr_rows().last().copied()
        };
        let on = measure(Some((600.0, 800.0)), DisplayNr::Off).unwrap();
        let off_tone = measure(Some((1600.0, 1800.0)), DisplayNr::Off).unwrap();
        let with_nr = measure(Some((600.0, 800.0)), DisplayNr::High).unwrap();
        // About 31 dB per bin (tone power over noise power in one bin), and
        // a noise-only band reads a few dB from its peak bin.
        assert!(on > 25.0 && on < 40.0, "tone band {on}");
        assert!(off_tone < 12.0, "empty band {off_tone}");
        assert!((on - with_nr).abs() < 0.01);
        assert_eq!(measure(None, DisplayNr::Off), None);
    }

    #[test]
    fn clicks_beside_a_loud_station_go_dark_and_a_weak_station_stays() {
        use crate::generate::{render_audio, Station};
        let rate = 12_000;
        let mut loud = Station::new("PARIS PARIS PARIS PARIS PARIS", 1_500.0, 25.0, 45.0);
        loud.hard = true;
        let weak = Station::new("PARIS PARIS PARIS PARIS PARIS", 2_100.0, 25.0, 12.0);
        let audio = render_audio(&[loud, weak], rate, 8.0, 0.02, 7);
        let row = |on: bool| {
            let mut d = DisplayFft::new(DisplayConfig::audio(rate));
            d.set_hide_clicks(on);
            let rows = d.push_real(&audio);
            let bins = d.bins();
            // The mean of many rows, in dB.
            let count = rows.len() / bins;
            (0..bins)
                .map(|b| {
                    (0..count)
                        .map(|r| f32::from(rows[r * bins + b]))
                        .sum::<f32>()
                        / count as f32
                        * DB_STEP
                })
                .collect::<Vec<_>>()
        };
        let hz = 12_000.0 / auto_fft_size(rate) as f32;
        let at = |row: &[f32], from: f32, to: f32| {
            let part = &row[(from / hz) as usize..(to / hz) as usize];
            (
                part.iter().sum::<f32>() / part.len() as f32,
                part.iter().copied().fold(f32::MIN, f32::max),
            )
        };
        let (before, after) = (row(false), row(true));
        // The empty band far away sets the scale, since each run has its own.
        let far = |row: &[f32]| at(row, 4_800.0, 5_600.0).0;
        let skirt = |row: &[f32]| at(row, 1_650.0, 1_950.0).0 - far(row);
        assert!(skirt(&before) > 8.0, "{}", skirt(&before));
        assert!(skirt(&after) < skirt(&before) / 2.0, "{}", skirt(&after));
        let stands = |row: &[f32]| at(row, 2_080.0, 2_120.0).1 - at(row, 1_750.0, 1_950.0).0;
        assert!(
            stands(&after) >= stands(&before),
            "{} {}",
            stands(&before),
            stands(&after)
        );
        let top = |row: &[f32]| at(row, 1_480.0, 1_520.0).1 - far(row);
        assert!((top(&after) - top(&before)).abs() < 1.5);
    }

    #[test]
    fn noise_reduction_levels_parse() {
        assert_eq!(DisplayNr::parse("Med"), Some(DisplayNr::Medium));
        assert_eq!(DisplayNr::parse("3"), Some(DisplayNr::High));
        assert_eq!(DisplayNr::parse("loud"), None);
    }

    #[test]
    fn grouped_bins_measure_snr_and_noise_on_the_fft_bins() {
        let rate = 8000;
        let secs = 12.0;
        let mut audio = tone(rate, 700.3, 0.01, secs);
        for (a, n) in audio
            .iter_mut()
            .zip(noise((rate as f32 * secs) as usize, 0.02))
        {
            *a += n;
        }
        let run = |fft_size| {
            let mut d = DisplayFft::new(DisplayConfig {
                fft_size,
                ..DisplayConfig::audio(rate)
            });
            d.set_snr_band(Some((600.0, 800.0)));
            d.push_real(&audio);
            let snr = d
                .snr_rows()
                .iter()
                .copied()
                .filter(|v| v.is_finite())
                .collect::<Vec<_>>();
            let mean = snr.iter().sum::<f32>() / snr.len() as f32;
            (d.bins(), mean, d.noise_bias_db())
        };
        let (bins_one, snr_one, bias_one) = run(32_768);
        let (bins_two, snr_two, bias_two) = run(65_536);
        // 32768 real bins fit; 65536 are grouped in twos.
        assert_eq!(bins_one, 16_384);
        assert_eq!(bins_two, 16_384);
        assert_eq!(bias_one, 0.0);
        // Twice the FFT length halves the noise per bin: about 3 dB more SNR
        // for a steady tone. Measured on the grouped bins' median, the noise
        // would rise with the grouping and eat most of that.
        let gain = snr_two - snr_one;
        assert!((2.6..4.5).contains(&gain), "{snr_one} -> {snr_two}");
        // The loudest of two noise bins sits above the median of one.
        assert!(bias_two > 0.5 && bias_two < 4.0, "bias {bias_two}");
    }
}
