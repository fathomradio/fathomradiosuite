// SPDX-License-Identifier: GPL-2.0-or-later

//! Adaptive notch filters for strong carriers in the receive band.
//!
//! A steady carrier in the band, such as a heterodyne, or a keyed one,
//! such as a nearby on-off keyed signal, rarely falls on an OFDM
//! carrier's frequency. Off the carrier grid, the FFT spreads it over
//! the whole band. A carrier as strong as the whole OFDM signal, which
//! is about 19 dB stronger than one of its carriers, breaks 16-QAM and
//! 64-QAM, and a stronger one breaks every mode, header and preamble
//! included. The notch bank removes such carriers from the baseband
//! before any demodulator sees it.
//!
//! **Finding carriers.** Every [`HOP`] samples a Hann-windowed FFT of the
//! last [`MONITOR_LEN`] input samples, about 3.9 Hz per bin, is added to
//! a running average of the power spectrum. A carrier shows as a peak
//! one or two bins wide. Where the power in the three bins around a
//! local maximum is well above the average of the bins some way off on
//! either side in every one of the last [`PERSIST`] spectra, the
//! receiver puts a notch on it. The OFDM signal, noise and the
//! selective fades of the channel all change slowly from bin to bin and
//! do not trigger it. The synchronisation preamble is a comb of lines,
//! but it is too short to show in that many spectra in a row. The input
//! to the bank is monitored, not its output, so a carrier stays visible
//! while it is notched; a notch is taken off once its carrier has been
//! gone from the recent spectra for a few hops. A receiver that has just
//! started needs about 0.8 s of audio before its first notch.
//!
//! **Notching.** Each notch mixes its carrier down to 0 Hz with its own
//! oscillator, estimates the carrier's complex amplitude with a one-pole
//! lowpass filter, and subtracts the estimate, turned back up, from the
//! baseband: a first-order notch. On a steady carrier the notch is
//! narrow, [`STEADY_CORNER_HZ`] from its centre to its 3 dB points, so
//! it takes as little of the OFDM signal as it can. A keyed carrier
//! spreads into sidebands as it switches, so where a carrier's power
//! comes and goes from one spectrum to the next, its notch is
//! [`KEYED_CORNER_HZ`] wide instead. The estimate turns slowly when the
//! oscillator is off the carrier's frequency; a frequency-locked loop
//! measures that turn and moves the oscillator onto the carrier, so the
//! null sits on it and follows its drift.
//!
//! **Effect on the OFDM carriers.** Every OFDM carrier passes through
//! the notches too. The bank logs the notches, and the demodulators
//! divide each FFT output by the notches' response at that carrier (see
//! [`response`]). Carriers close to a notch are left out instead (see
//! [`STEADY_ERASE_GAIN`] and [`KEYED_ERASE_GAIN`]): their soft values
//! are zero, and a pilot on one is not used for the channel estimate.
//!
//! The bank is deterministic: it works sample by sample and analyses the
//! spectrum at fixed sample positions, so the same baseband gives the
//! same output however it is split into blocks.

use alloc::vec;
use alloc::vec::Vec;
use core::f64::consts::TAU;

use fathommodem_dsp::{Complex32, Fft, Window};

use crate::profile::Profile;

/// Length of the spectrum analysis, in baseband samples.
pub(crate) const MONITOR_LEN: usize = 1024;
/// Samples between analyses.
pub(crate) const HOP: usize = 512;
/// Most carriers notched at once.
pub(crate) const MAX_NOTCHES: usize = 4;
/// Distance from the centre of a notch on a steady carrier to its 3 dB
/// points, in hertz.
pub(crate) const STEADY_CORNER_HZ: f64 = 1.0;
/// The same for a keyed carrier.
pub(crate) const KEYED_CORNER_HZ: f64 = 80.0;
/// Power gain of a notch on a steady carrier on an OFDM carrier below
/// which the OFDM carrier is left out of demodulation. The notch's
/// response lasts far longer than the cyclic prefix, so carriers close
/// to it are disturbed by more than its steady-state response.
pub(crate) const STEADY_ERASE_GAIN: f32 = 0.97;
/// The same for a keyed carrier, whose notch's response fits in the
/// cyclic prefix.
pub(crate) const KEYED_ERASE_GAIN: f32 = 0.5;
/// Least power around a carrier over the recent spectra, relative to
/// the greatest, below which it counts as keyed.
const KEYED_RATIO: f32 = 0.3;
/// Analyses averaged into the power spectrum, once that many have run.
const AVERAGE: f32 = 8.0;
/// Consecutive spectra in which a carrier must show before it is
/// notched. Their windows span 768 ms, longer than any preamble.
pub(crate) const PERSIST: usize = 5;
/// Power in the three bins of a peak, in the least of the last
/// [`PERSIST`] spectra, relative to the averaged floor per bin, above
/// which a carrier is notched.
const DETECT: f32 = 20.0;
/// The same, in the greatest of the last [`PERSIST`] spectra, below
/// which a notched carrier counts as gone.
const KEEP: f32 = 6.0;
/// Analyses in a row without its carrier after which a notch is taken
/// off.
const RELEASE: u32 = 2;
/// Nearest and farthest bins from a peak that make up its floor.
const FLOOR_BINS: (usize, usize) = (4, 12);
/// Samples between updates of the frequency-locked loop.
const LOOP_BLOCK: u32 = 128;
/// Gain of the frequency-locked loop at high carrier-to-noise ratio.
const LOOP_GAIN: f64 = 0.25;
/// Largest move of a notch in one loop update, in hertz.
const LOOP_LIMIT_HZ: f64 = 1.0;
/// Change of a notch frequency, in hertz, that is logged for the
/// demodulators.
const LOG_STEP_HZ: f32 = 0.1;

/// The notches in effect from a baseband sample on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NotchChange {
    /// Baseband index from which the notches apply.
    pub index: u64,
    /// The notches.
    pub notches: Vec<Shape>,
}

/// Where a notch is and how wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shape {
    /// Centre in baseband, in hertz.
    pub freq_hz: f32,
    /// Whether the carrier is keyed, which makes the notch wide.
    pub keyed: bool,
}

impl Shape {
    /// Lowpass coefficient of the notch at baseband `rate`.
    pub fn alpha(&self, rate: f64) -> f32 {
        let corner = if self.keyed {
            KEYED_CORNER_HZ
        } else {
            STEADY_CORNER_HZ
        };
        (TAU * corner / rate) as f32
    }

    fn erase_gain(&self) -> f32 {
        if self.keyed {
            KEYED_ERASE_GAIN
        } else {
            STEADY_ERASE_GAIN
        }
    }
}

#[derive(Clone, Debug)]
struct Notch {
    keyed: bool,
    /// Lowpass coefficient.
    alpha: f32,
    /// Oscillator phase step, in radians per sample.
    step: f64,
    /// Oscillator phasor.
    osc: (f64, f64),
    rot: (f64, f64),
    /// Carrier amplitude estimate.
    amp: Complex32,
    /// Estimate at the last loop update.
    last: Complex32,
    count: u32,
    /// Floor of the spectrum around the carrier, per FFT bin.
    floor: f32,
    misses: u32,
}

impl Notch {
    fn new(freq_hz: f64, rate: f64, floor: f32, keyed: bool) -> Self {
        let step = TAU * freq_hz / rate;
        let mut notch = Self {
            keyed,
            alpha: 0.0,
            step,
            osc: (1.0, 0.0),
            rot: (libm::cos(step), libm::sin(step)),
            amp: Complex32::ZERO,
            last: Complex32::ZERO,
            count: 0,
            floor,
            misses: 0,
        };
        notch.set_keyed(keyed, rate);
        notch
    }

    fn set_keyed(&mut self, keyed: bool, rate: f64) {
        self.keyed = keyed;
        self.alpha = self.shape(rate).alpha(rate);
    }

    fn freq_hz(&self, rate: f64) -> f64 {
        self.step * rate / TAU
    }

    fn shape(&self, rate: f64) -> Shape {
        Shape {
            freq_hz: self.freq_hz(rate) as f32,
            keyed: self.keyed,
        }
    }
}

/// Finds strong carriers in the baseband and notches them out.
#[derive(Clone, Debug)]
pub(crate) struct NotchBank {
    enabled: bool,
    rate: f64,
    fft: Fft,
    window: Vec<f32>,
    /// Last `MONITOR_LEN` input samples, oldest at `head`.
    history: Vec<Complex32>,
    head: usize,
    buf: Vec<Complex32>,
    /// The last [`PERSIST`] power spectra, one after another.
    recent: Vec<f32>,
    /// Least power of each bin over `recent`.
    low: Vec<f32>,
    /// Greatest power of each bin over `recent`.
    high: Vec<f32>,
    /// Running average of the power spectrum, in FFT order.
    average: Vec<f32>,
    analyses: u32,
    /// Largest monitored frequency either side of 0 Hz, in bins.
    span: usize,
    /// Baseband index of the next input sample.
    pos: u64,
    notches: Vec<Notch>,
    /// Notches last logged.
    logged: Vec<Shape>,
    changes: Vec<NotchChange>,
}

impl NotchBank {
    pub fn new(profile: &Profile) -> Self {
        let rate = f64::from(profile.baseband_rate());
        let mut window = vec![0.0; MONITOR_LEN];
        Window::Hann.periodic(&mut window);
        let bin_hz = rate / MONITOR_LEN as f64;
        let edge = f64::from(profile.occupied_bandwidth_hz() / 2.0 + profile.max_offset_hz());
        Self {
            enabled: true,
            rate,
            fft: Fft::new(MONITOR_LEN).expect("power of two"),
            window,
            history: vec![Complex32::ZERO; MONITOR_LEN],
            head: 0,
            buf: vec![Complex32::ZERO; MONITOR_LEN],
            recent: vec![0.0; PERSIST * MONITOR_LEN],
            low: vec![0.0; MONITOR_LEN],
            high: vec![0.0; MONITOR_LEN],
            average: vec![0.0; MONITOR_LEN],
            analyses: 0,
            span: libm::floor(edge / bin_hz) as usize,
            pos: 0,
            notches: Vec::new(),
            logged: Vec::new(),
            changes: Vec::new(),
        }
    }

    /// Turn the notches on or off. Off, the baseband passes unchanged and
    /// nothing is logged.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled && !self.notches.is_empty() {
            self.notches.clear();
            self.log(true);
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Notch `block` in place.
    pub fn process(&mut self, block: &mut [Complex32]) {
        if !self.enabled {
            self.pos += block.len() as u64;
            return;
        }
        for x in block.iter_mut() {
            self.history[self.head] = *x;
            self.head = (self.head + 1) % MONITOR_LEN;
            let mut y = *x;
            for n in &mut self.notches {
                let osc = Complex32::new(n.osc.0 as f32, n.osc.1 as f32);
                let u = y * osc.conj();
                n.amp += (u - n.amp).scale(n.alpha);
                y -= n.amp * osc;
                n.osc = (
                    n.osc.0 * n.rot.0 - n.osc.1 * n.rot.1,
                    n.osc.0 * n.rot.1 + n.osc.1 * n.rot.0,
                );
                n.count += 1;
                if n.count == LOOP_BLOCK {
                    n.count = 0;
                    let g = 1.5 - 0.5 * (n.osc.0 * n.osc.0 + n.osc.1 * n.osc.1);
                    n.osc = (n.osc.0 * g, n.osc.1 * g);
                    track(n, self.rate);
                }
            }
            *x = y;
            self.pos += 1;
            if self.pos >= MONITOR_LEN as u64 && self.pos.is_multiple_of(HOP as u64) {
                self.analyse();
            }
        }
    }

    /// Take the notch changes logged since the last call.
    pub fn drain_changes(&mut self, out: &mut Vec<NotchChange>) {
        out.append(&mut self.changes);
    }

    fn bin_hz(&self) -> f64 {
        self.rate / MONITOR_LEN as f64
    }

    /// Average power of the bins [`FLOOR_BINS`] away from bin `c`, on
    /// the louder side.
    fn floor(&self, c: i64) -> f32 {
        let side = |sign: i64| {
            let mut sum = 0.0;
            for d in FLOOR_BINS.0..=FLOOR_BINS.1 {
                sum += self.avg(c + sign * d as i64);
            }
            sum / (FLOOR_BINS.1 - FLOOR_BINS.0 + 1) as f32
        };
        side(-1).max(side(1))
    }

    /// Averaged power at signed bin `k`.
    fn avg(&self, k: i64) -> f32 {
        self.average[k.rem_euclid(MONITOR_LEN as i64) as usize]
    }

    /// Power in the three bins around signed bin `c` in the greatest of
    /// the recent spectra.
    fn peak(&self, c: i64) -> f32 {
        let at = |k: i64| self.high[k.rem_euclid(MONITOR_LEN as i64) as usize];
        at(c - 1) + at(c) + at(c + 1)
    }

    /// Whether the carrier at signed bin `c` comes and goes.
    fn is_keyed(&self, c: i64) -> bool {
        let least = self.least(c - 1) + self.least(c) + self.least(c + 1);
        least < KEYED_RATIO * self.peak(c)
    }

    /// Least power at signed bin `k` over the recent spectra.
    fn least(&self, k: i64) -> f32 {
        self.low[k.rem_euclid(MONITOR_LEN as i64) as usize]
    }

    fn analyse(&mut self) {
        for (k, (b, w)) in self.buf.iter_mut().zip(&self.window).enumerate() {
            *b = self.history[(self.head + k) % MONITOR_LEN].scale(*w);
        }
        self.fft.forward(&mut self.buf);
        let slot = self.analyses as usize % PERSIST;
        let power = &mut self.recent[slot * MONITOR_LEN..(slot + 1) * MONITOR_LEN];
        for (p, b) in power.iter_mut().zip(&self.buf) {
            *p = b.norm_sqr();
        }
        self.analyses += 1;
        let weight = 1.0 / (self.analyses as f32).min(AVERAGE);
        for (a, p) in self.average.iter_mut().zip(power.iter()) {
            *a += weight * (*p - *a);
        }
        self.low.copy_from_slice(&self.recent[..MONITOR_LEN]);
        self.high.copy_from_slice(&self.recent[..MONITOR_LEN]);
        for spectrum in self.recent.as_chunks::<MONITOR_LEN>().0.iter().skip(1) {
            for ((l, h), p) in self.low.iter_mut().zip(&mut self.high).zip(spectrum) {
                *l = l.min(*p);
                *h = h.max(*p);
            }
        }

        let bin_hz = self.bin_hz();
        let span = self.span as i64;
        // Keep the notches whose carriers are still there.
        let rate = self.rate;
        let mut kept = Vec::with_capacity(self.notches.len());
        for mut n in core::mem::take(&mut self.notches) {
            let c = libm::round(n.freq_hz(rate) / bin_hz) as i64;
            let floor = self.floor(c);
            if c.abs() <= span && self.peak(c) > KEEP * floor {
                n.misses = 0;
                n.floor = floor;
                let keyed = self.is_keyed(c);
                n.set_keyed(keyed, rate);
            } else {
                n.misses += 1;
            }
            if n.misses < RELEASE {
                kept.push(n);
            }
        }
        self.notches = kept;

        // New carriers, strongest first.
        if (self.analyses as usize) < PERSIST {
            self.log(false);
            return;
        }
        let mut found: Vec<(f32, i64, f32)> = Vec::new();
        for c in -span..=span {
            let here = self.least(c);
            if here < self.least(c - 1) || here <= self.least(c + 1) {
                continue;
            }
            let floor = self.floor(c);
            let ratio = (self.least(c - 1) + here + self.least(c + 1)) / floor.max(1e-30);
            if floor > 0.0 && ratio > DETECT {
                found.push((ratio, c, floor));
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, c, floor) in found {
            if self.notches.len() >= MAX_NOTCHES {
                break;
            }
            let freq = self.interpolate(c) * bin_hz;
            let taken = self
                .notches
                .iter()
                .any(|n| libm::fabs(n.freq_hz(rate) - freq) < 3.0 * bin_hz);
            if !taken {
                let keyed = self.is_keyed(c);
                self.notches.push(Notch::new(freq, rate, floor, keyed));
            }
        }
        self.log(false);
    }

    /// Peak position near bin `c`, from a parabola through the logarithm
    /// of the power, in bins.
    fn interpolate(&self, c: i64) -> f64 {
        let l = |k: i64| libm::log(f64::from(self.avg(k)).max(1e-30));
        let (a, b, d) = (l(c - 1), l(c), l(c + 1));
        let denominator = a - 2.0 * b + d;
        if denominator >= 0.0 {
            return c as f64;
        }
        c as f64 + (0.5 * (a - d) / denominator).clamp(-0.5, 0.5)
    }

    /// Log the notch frequencies if they changed. `force` logs even
    /// when nothing moved.
    fn log(&mut self, force: bool) {
        let rate = self.rate;
        let shapes: Vec<Shape> = self.notches.iter().map(|n| n.shape(rate)).collect();
        let moved = shapes.len() != self.logged.len()
            || shapes.iter().zip(&self.logged).any(|(a, b)| {
                a.keyed != b.keyed || libm::fabsf(a.freq_hz - b.freq_hz) > LOG_STEP_HZ
            });
        if moved || force {
            self.changes.push(NotchChange {
                index: self.pos,
                notches: shapes.clone(),
            });
            self.logged = shapes;
        }
    }
}

/// One update of the frequency-locked loop of notch `n`. The amplitude
/// estimate turns at the frequency error; the turn is weighted by the
/// carrier-to-noise ratio inside the notch, so a weak or absent carrier
/// does not pull the notch off.
fn track(n: &mut Notch, rate: f64) {
    let alpha = n.alpha;
    let turn = n.amp * n.last.conj();
    n.last = n.amp;
    if turn.norm_sqr() == 0.0 {
        return;
    }
    // Noise power the lowpass filter lets through: the floor per FFT
    // bin, of a power spectrum normalised so that its bins sum to the
    // signal power times the FFT length, times the filter's noise
    // bandwidth in bins.
    let noise = n.floor * alpha / (2.0 - alpha) / MONITOR_LEN as f32;
    let cnr = f64::from(n.amp.norm_sqr() / noise.max(1e-30));
    let gain = LOOP_GAIN * cnr / (1.0 + cnr);
    let limit = TAU * LOOP_LIMIT_HZ / rate;
    let error = f64::from(turn.arg()) / f64::from(LOOP_BLOCK);
    n.step += (gain * error).clamp(-limit, limit);
    n.rot = (libm::cos(n.step), libm::sin(n.step));
}

/// Complex gain of one notch on a tone at `freq_hz`, in baseband at
/// `rate`.
pub(crate) fn response(shape: &Shape, freq_hz: f64, rate: f64) -> Complex32 {
    let a = f64::from(shape.alpha(rate));
    // The lowpass filter sees the tone at `theta`; the notch subtracts
    // its output: 1 - a / (1 - (1 - a) e^{-j theta}).
    let theta = TAU * (freq_hz - f64::from(shape.freq_hz)) / rate;
    let (s, c) = libm::sincos(theta);
    let (dr, di) = (1.0 - (1.0 - a) * c, (1.0 - a) * s);
    let d2 = dr * dr + di * di;
    let (qr, qi) = (a * dr / d2, -a * di / d2);
    Complex32::new((1.0 - qr) as f32, -qi as f32)
}

/// Combined gain of `notches` on a tone at `freq_hz`, in baseband at
/// `rate`, or `None` if one of them takes the tone down so far that an
/// OFDM carrier there is better left out.
pub(crate) fn effect(notches: &[Shape], freq_hz: f64, rate: f64) -> Option<Complex32> {
    let mut h = Complex32::new(1.0, 0.0);
    for shape in notches {
        let g = response(shape, freq_hz, rate);
        if g.norm_sqr() < shape.erase_gain() {
            return None;
        }
        h *= g;
    }
    Some(h)
}

/// `1 / h`.
pub(crate) fn inverse(h: Complex32) -> Complex32 {
    h.conj().scale(1.0 / h.norm_sqr())
}

#[cfg(test)]
mod tests {
    use super::{inverse, response, NotchBank, Shape, MONITOR_LEN, STEADY_CORNER_HZ};
    use crate::profile::Profile;
    use fathommodem_dsp::Complex32;
    use std::f64::consts::TAU;

    const RATE: f64 = 4000.0;

    struct Noise(u64);

    impl Noise {
        fn gaussian(&mut self) -> f32 {
            let mut sum = 0.0;
            for _ in 0..12 {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 7;
                self.0 ^= self.0 << 17;
                sum += (self.0 >> 11) as f32 / (1u64 << 53) as f32;
            }
            sum - 6.0
        }
    }

    fn tone(freq: f64, amplitude: f32, n: usize) -> Complex32 {
        let (s, c) = (TAU * freq * n as f64 / RATE).sin_cos();
        Complex32::new(c as f32, s as f32).scale(amplitude)
    }

    /// Noise of unit power plus a carrier.
    fn input(len: usize, carrier: Option<(f64, f32)>) -> Vec<Complex32> {
        let mut noise = Noise(12345);
        (0..len)
            .map(|n| {
                let w = Complex32::new(noise.gaussian(), noise.gaussian()).scale(0.5_f32.sqrt());
                match carrier {
                    Some((f, a)) => w + tone(f, a, n),
                    None => w,
                }
            })
            .collect()
    }

    fn power(x: &[Complex32]) -> f32 {
        x.iter().map(|z| z.norm_sqr()).sum::<f32>() / x.len() as f32
    }

    #[test]
    fn removes_a_strong_carrier_between_ofdm_carriers() {
        let mut bank = NotchBank::new(&Profile::WIDE_2300);
        // 30 dB above the noise, 0.37 of a 3.9 Hz bin off the grid.
        let mut x = input(40_000, Some((217.3, 31.6)));
        bank.process(&mut x);
        let tail = &x[30_000..];
        assert!(power(tail) < 1.1, "{}", power(tail));
        let mut changes = Vec::new();
        bank.drain_changes(&mut changes);
        let last = &changes.last().expect("a notch").notches;
        assert_eq!(last.len(), 1);
        assert!((last[0].freq_hz - 217.3).abs() < 0.2, "{last:?}");
        assert!(!last[0].keyed);
    }

    #[test]
    fn leaves_noise_alone() {
        let mut bank = NotchBank::new(&Profile::WIDE_2300);
        let mut x = input(40_000, None);
        let clean = x.clone();
        bank.process(&mut x);
        assert_eq!(x, clean);
        let mut changes = Vec::new();
        bank.drain_changes(&mut changes);
        assert!(changes.is_empty());
    }

    #[test]
    fn a_keyed_carrier_gets_a_wide_notch() {
        let mut bank = NotchBank::new(&Profile::WIDE_2300);
        let mut x = input(40_000, None);
        let mut keys = Noise(777);
        let mut on = true;
        for (n, v) in x.iter_mut().enumerate() {
            // 60 ms elements, on or off at random.
            if n % 240 == 0 {
                on = keys.gaussian() > 0.0;
            }
            if on {
                *v += tone(-650.0, 31.6, n);
            }
        }
        bank.process(&mut x);
        let mut changes = Vec::new();
        bank.drain_changes(&mut changes);
        let last = &changes.last().expect("a notch").notches;
        assert_eq!(last.len(), 1);
        assert!(last[0].keyed);
        assert!((last[0].freq_hz + 650.0).abs() < 1.0, "{last:?}");
    }

    #[test]
    fn releases_a_notch_when_the_carrier_goes() {
        let mut bank = NotchBank::new(&Profile::WIDE_2300);
        let mut x = input(20_000, Some((-400.0, 10.0)));
        x.extend(input(20_000, None));
        bank.process(&mut x);
        let mut changes = Vec::new();
        bank.drain_changes(&mut changes);
        assert_eq!(changes.first().map(|c| c.notches.len()), Some(1));
        assert_eq!(changes.last().map(|c| c.notches.len()), Some(0));
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let x = input(10_000, Some((523.0, 20.0)));
        let mut whole = x.clone();
        NotchBank::new(&Profile::WIDE_2300).process(&mut whole);
        let mut bank = NotchBank::new(&Profile::WIDE_2300);
        let mut parts = x;
        for chunk in parts.chunks_mut(37) {
            bank.process(chunk);
        }
        assert_eq!(whole, parts);
        let _ = MONITOR_LEN;
    }

    #[test]
    fn response_matches_the_filter() {
        // Steady-state gain of one notch at 100 Hz on tones nearby.
        let shape = Shape {
            freq_hz: 100.0,
            keyed: false,
        };
        for offset in [0.0, 1.0, STEADY_CORNER_HZ, 15.6, 31.25, 100.0] {
            let freq = 100.0 + offset;
            let alpha = shape.alpha(RATE);
            let mut amp = Complex32::ZERO;
            let mut out = Complex32::ZERO;
            let len = 20_000;
            for n in 0..len {
                let osc = tone(100.0, 1.0, n);
                let x = tone(freq, 1.0, n);
                amp += (x * osc.conj() - amp).scale(alpha);
                out = (x - amp * osc) * tone(freq, 1.0, n).conj();
            }
            let h = response(&shape, freq, RATE);
            assert!((out - h).abs() < 1e-3, "{offset}: {out:?} {h:?}");
            if offset == STEADY_CORNER_HZ {
                assert!((h.norm_sqr() - 0.5).abs() < 0.02, "{h:?}");
            }
            if offset > 0.0 {
                let one = h * inverse(h);
                assert!((one - Complex32::new(1.0, 0.0)).abs() < 1e-5);
            }
        }
    }
}
