// SPDX-License-Identifier: GPL-2.0-or-later

//! The receiver: audio in, frames of soft bits out.
//!
//! The receiver takes audio in blocks of any size and finds frames on
//! its own. One front end feeds a demodulator for each profile that
//! shares the carriers; each looks for its own profile's frames. Each
//! demodulator's steps are:
//!
//! 1. **Front end.** Mix the audio to complex baseband, filter and
//!    decimate, then notch out strong carriers in the band (see the
//!    notch module). The demodulators undo the notches' effect on the
//!    OFDM carriers near them, or leave out the carriers a notch takes
//!    down.
//! 2. **Detection.** The synchronisation preamble repeats every
//!    [`Profile::sync_period`] samples. The receiver correlates the
//!    baseband with itself one period later, over all but two periods
//!    of the preamble, and normalises by the power of both windows. The result is near zero
//!    on noise and near one on the preamble, whatever the level and the
//!    frequency offset. Where it crosses a threshold, the receiver looks
//!    a little further for the top of the plateau. The phase of the
//!    correlation gives the frequency offset modulo one period's
//!    reciprocal (62.5 Hz).
//! 3. **Timing and offset.** The receiver cross-correlates the known
//!    reference symbol against the baseband around where it should be,
//!    once for each whole multiple of 62.5 Hz that could be added to the
//!    offset. The strongest peak gives the whole offset; the earliest
//!    path within the cyclic prefix of that peak gives the symbol timing,
//!    so echoes arrive inside the prefix.
//! 4. **Header.** The common phase drift of the pilots across the
//!    header symbols corrects what is left of the frequency offset. The
//!    header symbols are then demodulated with a channel estimate from
//!    their pilots and the reference symbol, and the convolutional code
//!    on the header is decoded before the CRC is checked. A bad CRC
//!    sends the receiver back to detection. Once a header is read, the
//!    other profiles' demodulators skip the rest of the frame.
//! 5. **Payload.** Each symbol is transformed as soon as it has
//!    arrived. The common phase drift of the pilots from symbol to
//!    symbol steers a frequency-tracking loop, which follows drift
//!    during long frames. The phase slope of the pilots across the band
//!    gives each symbol's delay; a straight line through the delays
//!    follows the sample clock offset between the two sound cards, and
//!    each window moves with it (see the clock module). Once the whole
//!    frame has been read, the channel is estimated from all the pilots
//!    of the frame (see the channel estimation module), the noise
//!    variance from the pilot residuals, and each carrier is demapped
//!    to log-likelihood ratios weighted by its channel gain.
//!
//! The receiver is single-threaded and deterministic: the same audio
//! gives the same frames however it is split into blocks.

use alloc::vec;
use alloc::vec::Vec;
use core::f64::consts::TAU;

use fathommodem_dsp::{Complex32, Fft};

use crate::chest;
use crate::clock::{self, ClockEstimate, DriftFit};
use crate::conv;
use crate::frontend::Downconverter;
use crate::header::{FrameHeader, HEADER_BITS};
use crate::notch::{self, NotchBank, NotchChange, Shape};
use crate::profile::{Profile, ProfileId};
use crate::symbols::Known;
use crate::tx::{header_bit, header_slots, payload_symbols, HEADER_CODED_BITS};

/// Least normalised reference correlation accepted.
const REFERENCE_THRESHOLD: f32 = 0.08;
/// Samples by which the FFT window starts ahead of the earliest path.
const BACKOFF: usize = 3;
/// Exact recomputation interval of the running correlation sums.
const RECOMPUTE: u64 = 1024;
/// Gain of the frequency-tracking loop.
const TRACK_GAIN: f64 = 0.1;
/// Largest correction the tracking loop makes in one symbol, in hertz.
const TRACK_LIMIT_HZ: f64 = 2.0;
/// Largest sample clock offset between two sound cards the receiver
/// follows, in parts per million.
pub const MAX_CLOCK_PPM: f64 = 500.0;
/// Distance of a symbol's measured delay from the fitted line, in
/// samples, at which the measurement counts half.
const CLOCK_SPREAD: f64 = 4.0;
/// Interference on a pilot carrier, or pilot residual, relative to the
/// median over all carriers, above which the pilot is left out of the
/// channel estimate and of frequency tracking.
const INTERFERENCE_LIMIT: f32 = 10.0;
/// Extra noise variance allowed for errors in the channel estimate,
/// relative to the noise variance.
const ESTIMATE_MARGIN: f32 = 1.5;

/// A received frame.
#[derive(Clone, Debug, PartialEq)]
pub struct RxFrame {
    /// The frame header.
    pub header: FrameHeader,
    /// One log-likelihood ratio per payload bit, positive for a 0 bit,
    /// with the whitening removed.
    pub llrs: Vec<f32>,
    /// Audio sample, counted from the first sample pushed, where the
    /// frame starts, from the timing of the reference symbol.
    pub position: u64,
    /// Carrier frequency offset found at the start of the frame, in
    /// hertz.
    pub offset_hz: f32,
    /// Offset at the end of the frame, after tracking, in hertz.
    pub end_offset_hz: f32,
    /// How far the receiving sound card's sample clock ran fast against
    /// the sender's during the frame, in parts per million, from the
    /// drift of the symbol timing.
    pub clock_ppm: f32,
    /// Mean signal-to-noise ratio per payload carrier, in dB.
    pub snr_db: f32,
}

/// Where a preamble may start.
#[derive(Clone, Copy, Debug)]
struct Candidate {
    /// Baseband index where the detector first fired.
    trigger: u64,
    /// Estimated start of the preamble.
    start: u64,
    /// Offset modulo one preamble period's reciprocal, in hertz.
    fraction_hz: f64,
}

/// A frame whose header has been read.
#[derive(Clone, Copy, Debug)]
struct Located {
    header: FrameHeader,
    /// Baseband index where the FFT window of the reference symbol
    /// starts.
    window: u64,
    offset_hz: f64,
}

#[derive(Clone, Copy, Debug)]
enum Pending {
    Search,
    Acquire(Candidate),
    Frame(Located),
}

/// A frame being read, symbol by symbol.
#[derive(Clone, Debug)]
struct Reading {
    /// One row of carriers per symbol read.
    grid: Vec<Complex32>,
    /// Least-squares channel at the pilots, one row per symbol read.
    ls: Vec<Complex32>,
    /// Next symbol to read.
    next: usize,
    /// Frequency offset, in hertz.
    offset: f64,
    /// Carrier phase at the start of the next window.
    phase: f64,
    /// Delay of each symbol so far, against symbol index.
    fit: DriftFit,
    /// Drift of the timing, in baseband samples per symbol.
    step: f64,
    /// Whether any symbol's delay has been measured.
    measured: bool,
    /// Predicted delay of the next symbol against its nominal window, in
    /// samples.
    delay: f64,
    /// Whole samples of the delay the window has moved.
    moved: i64,
    /// Baseband index where the next window starts.
    start: u64,
}

/// Running correlation of the baseband with itself one period later.
#[derive(Clone, Debug, Default)]
struct Detector {
    /// Next index to evaluate.
    pos: u64,
    /// Index the sums below belong to.
    sums_at: Option<u64>,
    since_recompute: u64,
    corr: (f64, f64),
    power_a: f64,
    power_b: f64,
    /// Index where the current plateau search started.
    trigger: Option<u64>,
    /// Metric and correlation since the trigger.
    hunt: Vec<(f32, Complex32)>,
}

/// Finds and demodulates frames of the profiles that share one set of
/// carriers.
///
/// One front end turns the audio into baseband; one demodulator per
/// profile looks for that profile's frames in it. The profiles' frames
/// differ in their reference symbols, so each demodulator rejects the
/// others' frames.
#[derive(Clone, Debug)]
pub struct Receiver {
    profile: Profile,
    front: Downconverter,
    notches: NotchBank,
    changes: Vec<NotchChange>,
    demodulators: Vec<Demodulator>,
    block: Vec<Complex32>,
    /// Clock offset learned by the demodulator that read the last frame.
    clock_ppm: Option<f32>,
}

impl Receiver {
    /// A receiver for `profile` and every other profile that shares its
    /// carriers (see [`Profile::shares_carriers`]).
    ///
    /// # Panics
    ///
    /// Panics if the profile's FFT length is not a power of two.
    #[must_use]
    pub fn new(profile: Profile) -> Self {
        let profiles: Vec<Profile> = ProfileId::ALL
            .iter()
            .map(|id| id.profile())
            .filter(|p| p.shares_carriers(&profile))
            .collect();
        Self::with_profiles(profile, &profiles)
    }

    /// A receiver for `profile` alone.
    ///
    /// # Panics
    ///
    /// Panics if the profile's FFT length is not a power of two.
    #[must_use]
    pub fn single(profile: Profile) -> Self {
        Self::with_profiles(profile, &[profile])
    }

    fn with_profiles(profile: Profile, profiles: &[Profile]) -> Self {
        let front = Downconverter::new(&profile);
        let delay = front.delay();
        let notches = NotchBank::new(&profile);
        Self {
            profile,
            front,
            notches,
            changes: Vec::new(),
            demodulators: profiles
                .iter()
                .map(|p| Demodulator::new(*p, delay))
                .collect(),
            block: Vec::new(),
            clock_ppm: None,
        }
    }

    /// The profile the receiver was made for.
    #[must_use]
    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// Whether frames of `profile` are received.
    #[must_use]
    pub fn receives(&self, profile: ProfileId) -> bool {
        self.demodulators.iter().any(|d| d.profile.id == profile)
    }

    /// Turn the notch filters for strong carriers in the band on or off.
    /// They are on by default.
    pub fn set_notch(&mut self, enabled: bool) {
        self.notches.set_enabled(enabled);
    }

    /// Whether the notch filters are on.
    #[must_use]
    pub fn notch_enabled(&self) -> bool {
        self.notches.is_enabled()
    }

    /// Whether the receiver is only looking for a preamble, rather than
    /// checking one it found or reading a frame. Band noise and other
    /// signals keep it checking much of the time.
    #[must_use]
    pub fn is_searching(&self) -> bool {
        self.demodulators.iter().all(Demodulator::is_searching)
    }

    /// Whether a frame is being read, its header being good.
    #[must_use]
    pub fn is_reading(&self) -> bool {
        self.demodulators
            .iter()
            .any(|d| matches!(d.pending, Pending::Frame(_)))
    }

    /// The first audio sample, counted from the first one pushed, where
    /// something may be a preamble and is still being checked. Everything
    /// before it holds no frame that has not been read.
    #[must_use]
    pub fn checking_from(&self) -> Option<u64> {
        self.demodulators
            .iter()
            .filter_map(|d| match d.pending {
                Pending::Acquire(c) => Some(
                    (c.trigger * d.profile.decimation as u64).saturating_sub(d.front_delay as u64),
                ),
                _ => None,
            })
            .min()
    }

    /// Take the next block of audio and append any frames completed by
    /// it to `frames`, in the order they started.
    pub fn push(&mut self, audio: &[f32], frames: &mut Vec<RxFrame>) {
        self.block.clear();
        self.front.push(audio, &mut self.block);
        self.notches.process(&mut self.block);
        self.notches.drain_changes(&mut self.changes);
        let first = frames.len();
        for d in &mut self.demodulators {
            d.notches.extend_from_slice(&self.changes);
            d.push(&self.block, frames);
        }
        self.changes.clear();
        // Frames of different profiles never overlap. Once one
        // demodulator has read a header, the others skip the rest of that
        // frame instead of searching its payload.
        if let Some((reader, end)) = self
            .demodulators
            .iter()
            .enumerate()
            .find_map(|(i, d)| d.frame_end().map(|end| (i, end)))
        {
            for (i, d) in self.demodulators.iter_mut().enumerate() {
                if i != reader {
                    d.skip_to(end);
                }
            }
        }
        frames[first..].sort_by_key(|f| f.position);
        if let Some(last) = frames[first..].last() {
            let profile = last.header.profile;
            if let Some(d) = self.demodulators.iter().find(|d| d.profile.id == profile) {
                self.clock_ppm = d.clock.ppm().map(|ppm| ppm as f32);
            }
        }
    }

    /// How far this sound card's sample clock runs fast against the
    /// sender's, in parts per million, as learned from the frames read so
    /// far, or `None` before the first frame. Each profile learns its own
    /// value; this is the one of the profile of the last frame read.
    #[must_use]
    pub fn clock_ppm(&self) -> Option<f32> {
        self.clock_ppm
    }
}

/// Finds and demodulates frames of one profile in baseband.
#[derive(Clone, Debug)]
struct Demodulator {
    profile: Profile,
    known: Known,
    /// Delay of the front end, in audio samples.
    front_delay: usize,
    fft: Fft,
    /// Baseband samples from index `base` on.
    bb: Vec<Complex32>,
    base: u64,
    pending: Pending,
    detector: Detector,
    /// Reference symbol body at the baseband rate.
    reference: Vec<Complex32>,
    reference_energy: f32,
    pilot_positions: Vec<usize>,
    /// Noise and interference per carrier, measured on the unused
    /// carriers of the preamble of the frame being read.
    interference: Vec<f32>,
    /// Pilots clear of strong interference.
    usable: Vec<bool>,
    /// Notch frequencies in the baseband over time, oldest first; the
    /// first entry covers `base`.
    notches: Vec<NotchChange>,
    /// Sample clock offset learned from earlier frames.
    clock: ClockEstimate,
    /// The symbols of the frame being read, so far.
    reading: Option<Reading>,
    scratch: Vec<Complex32>,
}

impl Demodulator {
    fn new(profile: Profile, front_delay: usize) -> Self {
        let known = Known::new(&profile);
        let n = profile.fft_len;
        let fft = Fft::new(n).expect("profile FFT length");
        let mut reference = vec![Complex32::ZERO; n];
        for (i, &value) in known.reference.iter().enumerate() {
            reference[profile.carrier_bin(i, n)] = value;
        }
        fft.inverse(&mut reference);
        let reference_energy = reference.iter().map(|z| z.norm_sqr()).sum();
        let pilot_positions = (0..profile.carriers)
            .filter(|&i| profile.is_pilot(i))
            .collect();
        Self {
            profile,
            known,
            front_delay,
            fft,
            bb: Vec::new(),
            base: 0,
            pending: Pending::Search,
            detector: Detector::default(),
            reference,
            reference_energy,
            pilot_positions,
            interference: vec![0.0; profile.carriers],
            usable: vec![true; profile.pilots()],
            notches: vec![NotchChange {
                index: 0,
                notches: Vec::new(),
            }],
            clock: ClockEstimate::default(),
            reading: None,
            scratch: vec![Complex32::ZERO; n],
        }
    }

    fn is_searching(&self) -> bool {
        matches!(self.pending, Pending::Search)
    }

    /// Baseband index after the frame being read, if one is, allowing
    /// for the clock offset learned from earlier frames. The estimate
    /// does not change while the frame is read, so the result does not
    /// depend on how the audio is split into blocks.
    fn frame_end(&self) -> Option<u64> {
        match self.pending {
            Pending::Frame(f) => {
                let symbols = self.frame_symbols(&f.header) as u64;
                let len = symbols * self.symbol_len();
                let ppm = self.clock.ppm().unwrap_or(0.0);
                let drift = libm::round(len as f64 * ppm * 1e-6) as i64;
                Some(f.window.saturating_add_signed(len as i64 + drift))
            }
            _ => None,
        }
    }

    /// Stop looking for frames before baseband index `end`, unless a
    /// frame is being read.
    fn skip_to(&mut self, end: u64) {
        let behind = match self.pending {
            Pending::Search => self.detector.pos < end,
            Pending::Acquire(c) => c.trigger < end,
            Pending::Frame(_) => false,
        };
        if behind {
            self.restart(end);
        }
    }

    /// Take the next block of baseband and append any frames completed
    /// by it to `frames`.
    fn push(&mut self, baseband: &[Complex32], frames: &mut Vec<RxFrame>) {
        self.bb.extend_from_slice(baseband);
        loop {
            match self.pending {
                Pending::Search => match self.detect() {
                    Some(candidate) => self.pending = Pending::Acquire(candidate),
                    None => break,
                },
                Pending::Acquire(candidate) => {
                    let Some(need) = self.acquire_needs(&candidate) else {
                        self.restart(candidate.trigger + self.retry_step());
                        continue;
                    };
                    if need > self.end() {
                        break;
                    }
                    match self.acquire(&candidate) {
                        Some(located) => self.pending = Pending::Frame(located),
                        None => self.restart(candidate.trigger + self.retry_step()),
                    }
                }
                Pending::Frame(located) => {
                    // Symbols are read as they arrive, since the drift of
                    // the timing decides where each one starts.
                    let mut reading = match self.reading.take() {
                        Some(reading) => reading,
                        None => self.begin(&located),
                    };
                    if !self.read_symbols(&located, &mut reading) {
                        self.reading = Some(reading);
                        break;
                    }
                    let (frame, end) = self.finish(&located, reading);
                    frames.push(frame);
                    self.restart(end);
                }
            }
        }
        self.trim();
    }

    /// How far detection moves on after a candidate fails. The timing
    /// search of one candidate spans twice this, so stepping by it still
    /// covers every start when something periodic, such as a steady
    /// carrier, keeps the detector firing.
    fn retry_step(&self) -> u64 {
        self.search_span()
    }

    fn symbol_len(&self) -> u64 {
        self.profile.symbol_len() as u64
    }

    fn end(&self) -> u64 {
        self.base + self.bb.len() as u64
    }

    fn frame_symbols(&self, header: &FrameHeader) -> usize {
        1 + self.profile.header_symbols + payload_symbols(header)
    }

    /// Go back to detection at baseband index `pos`.
    fn restart(&mut self, pos: u64) {
        self.pending = Pending::Search;
        self.reading = None;
        self.detector.pos = pos.max(self.base);
        self.detector.sums_at = None;
        self.detector.trigger = None;
        self.detector.hunt.clear();
    }

    /// Drop baseband samples no step can need again.
    fn trim(&mut self) {
        let keep_from = match self.pending {
            Pending::Search => self.detector.trigger.unwrap_or(self.detector.pos),
            Pending::Acquire(c) => c.trigger.min(c.start),
            Pending::Frame(f) => f.window.min(self.detector.pos),
        };
        let margin = (self.profile.sync_len() + 2 * self.profile.symbol_len()) as u64;
        let keep_from = keep_from
            .saturating_sub(margin)
            .clamp(self.base, self.end());
        let drop = (keep_from - self.base) as usize;
        if drop >= 4096 {
            self.bb.drain(..drop);
            self.base = keep_from;
            let active = self.notches.partition_point(|c| c.index <= keep_from);
            if active > 1 {
                self.notches.drain(..active - 1);
            }
        }
    }

    fn at(&self, index: u64) -> Complex32 {
        self.bb[(index - self.base) as usize]
    }

    /// Run the preamble detector over the available samples. Returns a
    /// candidate when a plateau has been found.
    fn detect(&mut self) -> Option<Candidate> {
        let lag = self.profile.sync_period as u64;
        let window = ((self.profile.sync_repeats - 2) * self.profile.sync_period) as u64;
        let hunt_len = 2 * lag;
        loop {
            let d = self.detector.pos.max(self.base);
            if d + window + lag > self.end() {
                return None;
            }
            let incremental = self.detector.sums_at == Some(d.wrapping_sub(1))
                && self.detector.since_recompute < RECOMPUTE;
            if incremental {
                let old = d - 1;
                let (a0, b0) = (self.at(old), self.at(old + lag));
                let (a1, b1) = (self.at(old + window), self.at(old + window + lag));
                let add = a1.conj() * b1;
                let sub = a0.conj() * b0;
                let det = &mut self.detector;
                det.corr.0 += f64::from(add.re) - f64::from(sub.re);
                det.corr.1 += f64::from(add.im) - f64::from(sub.im);
                det.power_a += f64::from(a1.norm_sqr()) - f64::from(a0.norm_sqr());
                det.power_b += f64::from(b1.norm_sqr()) - f64::from(b0.norm_sqr());
                det.since_recompute += 1;
            } else {
                let (mut cr, mut ci, mut pa, mut pb) = (0.0, 0.0, 0.0, 0.0);
                for m in 0..window {
                    let (a, b) = (self.at(d + m), self.at(d + m + lag));
                    let c = a.conj() * b;
                    cr += f64::from(c.re);
                    ci += f64::from(c.im);
                    pa += f64::from(a.norm_sqr());
                    pb += f64::from(b.norm_sqr());
                }
                let det = &mut self.detector;
                det.corr = (cr, ci);
                det.power_a = pa;
                det.power_b = pb;
                det.since_recompute = 0;
            }
            let det = &mut self.detector;
            det.sums_at = Some(d);
            det.pos = d + 1;
            let denominator = det.power_a.max(0.0) * det.power_b.max(0.0);
            let corr = Complex32::new(det.corr.0 as f32, det.corr.1 as f32);
            let metric = if denominator > 1e-24 {
                ((det.corr.0 * det.corr.0 + det.corr.1 * det.corr.1) / denominator) as f32
            } else {
                0.0
            };
            match det.trigger {
                None if metric > self.profile.detect_threshold => {
                    det.trigger = Some(d);
                    det.hunt.clear();
                    det.hunt.push((metric, corr));
                }
                None => {}
                Some(trigger) => {
                    det.hunt.push((metric, corr));
                    if d - trigger >= hunt_len {
                        let candidate = self.plateau(trigger);
                        self.detector.trigger = None;
                        return Some(candidate);
                    }
                }
            }
        }
    }

    /// Locate the plateau in the values gathered since `trigger`.
    fn plateau(&self, trigger: u64) -> Candidate {
        let hunt = &self.detector.hunt;
        let (best, peak) =
            hunt.iter().enumerate().fold(
                (0, 0.0f32),
                |acc, (i, &(m, _))| if m > acc.1 { (i, m) } else { acc },
            );
        let (mut sum, mut count) = (0.0f64, 0.0f64);
        for (i, &(m, _)) in hunt.iter().enumerate() {
            if m >= 0.7 * peak {
                sum += i as f64;
                count += 1.0;
            }
        }
        let centre = trigger + libm::round(sum / count.max(1.0)) as u64;
        let p = &self.profile;
        // The correlation stays on its plateau while both windows lie in
        // the preamble; the plateau is this long.
        let plateau = (p.sync_len() - (p.sync_repeats - 1) * p.sync_period) as u64;
        let corr = hunt[best].1;
        let fraction_hz =
            f64::from(corr.arg()) * f64::from(p.baseband_rate()) / (TAU * p.sync_period as f64);
        Candidate {
            trigger,
            start: centre.saturating_sub(plateau / 2),
            fraction_hz,
        }
    }

    /// Search span either side of the expected reference symbol.
    fn search_span(&self) -> u64 {
        self.profile.sync_period as u64
    }

    /// Nominal start of the reference symbol body for a candidate.
    fn reference_start(&self, c: &Candidate) -> u64 {
        c.start + (self.profile.sync_len() + self.profile.cp_len) as u64
    }

    /// Samples needed to read the header of a candidate, or `None` if
    /// the candidate lies before the buffered samples.
    fn acquire_needs(&self, c: &Candidate) -> Option<u64> {
        let first = self.reference_start(c).checked_sub(self.search_span())?;
        if first < self.base {
            return None;
        }
        let p = &self.profile;
        Some(
            self.reference_start(c)
                + self.search_span()
                + (p.header_symbols * p.symbol_len() + p.fft_len) as u64
                + 1,
        )
    }

    /// Find the timing and the whole offset, then read the header.
    fn acquire(&mut self, c: &Candidate) -> Option<Located> {
        let p = self.profile;
        let n = p.fft_len;
        let span = self.search_span();
        let first = self.reference_start(c) - span;
        let lags = 2 * span as usize + 1;
        let seg_len = lags - 1 + n;
        let rate = f64::from(p.baseband_rate());
        let step_hz = rate / p.sync_period as f64;
        let max_whole = libm::ceil(f64::from(p.max_offset_hz()) / step_hz) as i32;

        let segment: Vec<Complex32> = (0..seg_len as u64).map(|k| self.at(first + k)).collect();
        // Running energy of each window.
        let mut energy = vec![0.0f32; lags];
        let mut e: f32 = segment[..n].iter().map(|z| z.norm_sqr()).sum();
        for (l, out) in energy.iter_mut().enumerate() {
            *out = e;
            if l + n < seg_len {
                e += segment[l + n].norm_sqr() - segment[l].norm_sqr();
            }
        }
        let mut best = (0.0f32, 0usize, 0.0f64);
        let mut best_corr = vec![0.0f32; lags];
        let mut corr = vec![0.0f32; lags];
        let mut rotated = vec![Complex32::ZERO; seg_len];
        for whole in -max_whole..=max_whole {
            let offset = c.fraction_hz + f64::from(whole) * step_hz;
            rotate(&segment, first, offset, rate, &mut rotated);
            for (l, out) in corr.iter_mut().enumerate() {
                let mut acc = Complex32::ZERO;
                for (r, x) in self.reference.iter().zip(&rotated[l..l + n]) {
                    acc += r.conj() * *x;
                }
                *out = acc.norm_sqr();
            }
            for l in 0..lags {
                let rho = corr[l] / (self.reference_energy * energy[l]).max(1e-30);
                if rho > best.0 {
                    best = (rho, l, offset);
                    best_corr.copy_from_slice(&corr);
                }
            }
        }
        let (rho, peak, coarse_hz) = best;
        // Refine the offset from the phase drift between the two halves
        // of the reference symbol. The preamble's estimate can be pulled
        // by a steady carrier in the band; the known symbol is not.
        rotate(&segment, first, coarse_hz, rate, &mut rotated);
        let half = n / 2;
        let mut halves = [Complex32::ZERO; 2];
        for (k, (r, x)) in self
            .reference
            .iter()
            .zip(&rotated[peak..peak + n])
            .enumerate()
        {
            halves[k / half] += r.conj() * *x;
        }
        let drift = halves[1] * halves[0].conj();
        let mut offset_hz = coarse_hz + f64::from(drift.arg()) * rate / (TAU * half as f64);
        if rho < REFERENCE_THRESHOLD {
            return None;
        }
        // Earliest path within the cyclic prefix before the peak.
        let lo = peak.saturating_sub(p.cp_len - p.taper_len / p.decimation);
        let earliest = (lo..=peak)
            .find(|&l| best_corr[l] >= 0.25 * best_corr[peak])
            .unwrap_or(peak);
        let window = (first + earliest as u64).checked_sub(BACKOFF as u64)?;

        self.measure_interference(window, offset_hz);

        // Header.
        let symbols = 1 + p.header_symbols;
        let pilots = self.pilot_positions.len();
        let mut grid = vec![Complex32::ZERO; symbols * p.carriers];
        let mut ls = vec![Complex32::ZERO; symbols * pilots];
        // The offset from one known symbol can be a few hertz out at low
        // SNR, which turns the channel by tens of degrees from one header
        // symbol to the next. The common phase drift of the pilots
        // measures what is left; the header is transformed again with it
        // removed.
        let symbol_s = self.symbol_len() as f64 / rate;
        for pass in 0..2 {
            for s in 0..symbols {
                let start = window + s as u64 * self.symbol_len();
                let phase = TAU * offset_hz * start as f64 / rate;
                let row = &mut grid[s * p.carriers..(s + 1) * p.carriers];
                self.transform(start, phase, offset_hz, row);
                self.pilot_estimates(s, row, &mut ls[s * pilots..(s + 1) * pilots]);
            }
            if pass == 1 {
                break;
            }
            let mut acc = Complex32::ZERO;
            for s in 1..symbols {
                let (before, now) = (
                    &ls[(s - 1) * pilots..s * pilots],
                    &ls[s * pilots..][..pilots],
                );
                for ((a, b), &ok) in now.iter().zip(before).zip(&self.usable) {
                    if ok {
                        acc += *a * b.conj();
                    }
                }
            }
            if acc.norm_sqr() == 0.0 {
                break;
            }
            offset_hz += f64::from(acc.arg()) / (TAU * symbol_s);
        }
        let mut smoothed = Vec::new();
        chest::smooth(&ls, pilots, &self.usable, &mut smoothed);
        chest::flag_outliers(&ls, &smoothed, pilots, INTERFERENCE_LIMIT, &mut self.usable);
        let noise = chest::smooth(&ls, pilots, &self.usable, &mut smoothed).max(1e-20);
        let mut channel = vec![Complex32::ZERO; p.carriers];
        let mut sums = [0.0f32; HEADER_CODED_BITS];
        let mut slot = 0;
        for s in 1..symbols {
            chest::interpolate(
                &smoothed[s * pilots..(s + 1) * pilots],
                &self.pilot_positions,
                &self.usable,
                &mut channel,
            );
            for i in (0..p.carriers).filter(|&i| !p.is_pilot(i)) {
                let y = grid[s * p.carriers + i];
                let mut soft = (y * channel[i].conj()).re;
                if self.known.header_whitening(slot) {
                    soft = -soft;
                }
                sums[header_bit(&p, slot)] += soft / noise.max(self.interference[i]);
                slot += 1;
            }
        }
        debug_assert_eq!(slot, header_slots(&p));
        let decoded = conv::decode(&sums, HEADER_BITS).ok()?;
        let mut bits = [false; HEADER_BITS];
        bits.copy_from_slice(&decoded);
        let header = FrameHeader::from_bits(&bits)?;
        if header.profile != p.id {
            return None;
        }
        Some(Located {
            header,
            window,
            offset_hz,
        })
    }

    /// Measure noise and interference per carrier on the preamble before
    /// the reference symbol window at `window`. The preamble only uses
    /// carriers with an even offset from the centre, so the others hold
    /// nothing but noise and interference; carriers in use take the mean
    /// of their neighbours.
    fn measure_interference(&mut self, window: u64, offset_hz: f64) {
        self.measure_noise(window, offset_hz);
        self.erase_notched(window, offset_hz);
    }

    /// Measure noise and interference per carrier on the preamble; see
    /// [`Self::measure_interference`].
    fn measure_noise(&mut self, window: u64, offset_hz: f64) {
        let p = self.profile;
        let n = p.fft_len as u64;
        let period = p.sync_period as u64;
        self.interference.fill(0.0);
        self.usable.fill(true);
        let Some(sync_start) =
            (window + BACKOFF as u64).checked_sub((p.cp_len + p.sync_len()) as u64)
        else {
            return;
        };
        let rate = f64::from(p.baseband_rate());
        let mut row = vec![Complex32::ZERO; p.carriers];
        let mut count = 0.0f32;
        let mut start = sync_start + period;
        while start + n <= sync_start + p.sync_len() as u64 {
            if start < self.base {
                return;
            }
            let phase = TAU * offset_hz * start as f64 / rate;
            self.transform(start, phase, offset_hz, &mut row);
            for (i, value) in row.iter().enumerate() {
                if p.carrier_offset(i) % 2 != 0 {
                    self.interference[i] += value.norm_sqr();
                }
            }
            count += 1.0;
            start += n;
        }
        if count == 0.0 {
            return;
        }
        for v in &mut self.interference {
            *v /= count;
        }
        for i in 0..p.carriers {
            if p.carrier_offset(i) % 2 == 0 {
                let below = i.checked_sub(1).map(|j| self.interference[j]);
                let above = self.interference.get(i + 1).copied();
                self.interference[i] = match (below, above) {
                    (Some(a), Some(b)) => 0.5 * (a + b),
                    (Some(a), None) | (None, Some(a)) => a,
                    (None, None) => 0.0,
                };
            }
        }
        // A pilot is left out of the channel estimate when its carrier
        // holds far more than the typical noise.
        let mut sorted = self.interference.clone();
        sorted.sort_by(f32::total_cmp);
        let typical = sorted[sorted.len() / 2];
        for (ok, &i) in self.usable.iter_mut().zip(&self.pilot_positions) {
            *ok = self.interference[i] <= INTERFERENCE_LIMIT * typical;
        }
    }

    /// Notches in effect at baseband index `index`.
    fn notches_at(&self, index: u64) -> &[Shape] {
        let active = self.notches.partition_point(|c| c.index <= index);
        self.notches
            .get(active.saturating_sub(1))
            .map_or(&[], |c| &c.notches)
    }

    /// Baseband frequency of carrier `i` for a frame at `offset_hz`.
    fn carrier_hz(&self, i: usize, offset_hz: f64) -> f64 {
        f64::from(self.profile.carrier_offset(i)) * f64::from(self.profile.carrier_spacing_hz())
            + offset_hz
    }

    /// Leave out of the frame at `window` the carriers that the notches in
    /// effect there take down too far: they count as all interference,
    /// and a pilot on one is not used.
    fn erase_notched(&mut self, window: u64, offset_hz: f64) {
        let rate = f64::from(self.profile.baseband_rate());
        for i in 0..self.profile.carriers {
            let freq = self.carrier_hz(i, offset_hz);
            if notch::effect(self.notches_at(window), freq, rate).is_none() {
                self.interference[i] = f32::INFINITY;
            }
        }
        for (ok, &i) in self.usable.iter_mut().zip(&self.pilot_positions) {
            if self.interference[i] == f32::INFINITY {
                *ok = false;
            }
        }
    }

    /// FFT of the window at `start`, derotated by `offset_hz` with
    /// starting phase `phase`, into one value per carrier. Carriers that
    /// pass the notches in effect at `start` are divided by the notches'
    /// response; the others are left as they are, and are left out of
    /// the frame (see [`Self::erase_notched`]).
    fn transform(&mut self, start: u64, phase: f64, offset_hz: f64, out: &mut [Complex32]) {
        let n = self.profile.fft_len;
        let rate = f64::from(self.profile.baseband_rate());
        let begin = (start - self.base) as usize;
        let mut buf = core::mem::take(&mut self.scratch);
        let step = -TAU * offset_hz / rate;
        let (s0, c0) = libm::sincos(-phase);
        let mut rot = (c0, s0);
        let (ss, cs) = libm::sincos(step);
        for (k, (o, x)) in buf.iter_mut().zip(&self.bb[begin..begin + n]).enumerate() {
            *o = *x * Complex32::new(rot.0 as f32, rot.1 as f32);
            rot = (rot.0 * cs - rot.1 * ss, rot.0 * ss + rot.1 * cs);
            if k % 32 == 31 {
                let g = 1.5 - 0.5 * (rot.0 * rot.0 + rot.1 * rot.1);
                rot = (rot.0 * g, rot.1 * g);
            }
        }
        self.fft.forward(&mut buf);
        let scale = 1.0 / libm::sqrtf(n as f32);
        for (i, o) in out.iter_mut().enumerate() {
            *o = buf[self.profile.carrier_bin(i, n)].scale(scale);
        }
        self.scratch = buf;
        if self.notches_at(start).is_empty() {
            return;
        }
        for (i, o) in out.iter_mut().enumerate() {
            let freq = self.carrier_hz(i, offset_hz);
            if let Some(h) = notch::effect(self.notches_at(start), freq, rate) {
                *o *= notch::inverse(h);
            }
        }
    }

    /// Least-squares channel at the pilots of symbol `s`.
    fn pilot_estimates(&self, s: usize, row: &[Complex32], out: &mut [Complex32]) {
        for (q, (o, &i)) in out.iter_mut().zip(&self.pilot_positions).enumerate() {
            let known = self.known.pilot(s, q, i);
            *o = row[i] * known.conj().scale(1.0 / known.norm_sqr());
        }
    }

    /// Start reading the frame `f`.
    fn begin(&self, f: &Located) -> Reading {
        let p = self.profile;
        let symbols = self.frame_symbols(&f.header);
        let fit = self.clock.fit(p.symbol_len());
        let step = fit.slope().clamp(-self.max_step(), self.max_step());
        Reading {
            grid: Vec::with_capacity(symbols * p.carriers),
            ls: Vec::with_capacity(symbols * self.pilot_positions.len()),
            next: 0,
            offset: f.offset_hz,
            phase: TAU * f.offset_hz * f.window as f64 / f64::from(p.baseband_rate()),
            fit,
            step,
            measured: false,
            delay: 0.0,
            moved: 0,
            start: f.window,
        }
    }

    /// Largest timing drift followed, in baseband samples per symbol.
    fn max_step(&self) -> f64 {
        MAX_CLOCK_PPM * 1e-6 * self.symbol_len() as f64
    }

    /// Read the symbols of frame `f` whose windows have arrived. Returns
    /// whether every symbol has been read.
    ///
    /// Besides the frequency offset, the loop follows the drift of the
    /// symbol timing that a sample clock offset between the two sound
    /// cards causes (see the clock module). It moves each FFT window by
    /// the whole samples of the predicted drift and turns each carrier
    /// back by the fraction left, so the window stays inside the cyclic
    /// prefix however long the frame is.
    fn read_symbols(&mut self, f: &Located, r: &mut Reading) -> bool {
        let p = self.profile;
        let rate = f64::from(p.baseband_rate());
        let symbols = self.frame_symbols(&f.header);
        let pilots = self.pilot_positions.len();
        let sym = self.symbol_len();
        let symbol_s = sym as f64 / rate;
        let n = p.fft_len as f64;
        let max_step = self.max_step();
        let mut row = vec![Complex32::ZERO; p.carriers];
        let mut current = vec![Complex32::ZERO; pilots];
        while r.next < symbols {
            if r.start + p.fft_len as u64 > self.end() {
                return false;
            }
            let s = r.next;
            self.transform(r.start, r.phase, r.offset, &mut row);
            let fraction = r.delay - r.moved as f64;
            if fraction != 0.0 {
                for (i, value) in row.iter_mut().enumerate() {
                    let turn = TAU * f64::from(p.carrier_offset(i)) * fraction / n;
                    let (sin, cos) = libm::sincos(turn);
                    *value *= Complex32::new(cos as f32, sin as f32);
                }
            }
            self.pilot_estimates(s, &row, &mut current);
            let window_offset = r.offset;
            if s > 0 {
                let previous = &r.ls[(s - 1) * pilots..];
                let mut acc = Complex32::ZERO;
                for ((a, b), &ok) in current.iter().zip(previous).zip(&self.usable) {
                    if ok {
                        acc += *a * b.conj();
                    }
                }
                if acc.norm_sqr() > 0.0 {
                    let error = f64::from(acc.arg()) / (TAU * symbol_s);
                    // Average the first few measurements, then settle to
                    // the tracking gain.
                    let gain = (1.0 / (s as f64 + 1.0)).max(TRACK_GAIN);
                    r.offset += (gain * error).clamp(-TRACK_LIMIT_HZ, TRACK_LIMIT_HZ);
                }
            }
            // The fit's delay for this symbol, less the part the window
            // already allows for, is where the measurement should land.
            let expected = r.fit.predict(s as f64).map_or(0.0, |d| d - r.delay);
            if let Some((residual, weight)) = clock::mean_delay(
                &current,
                &self.pilot_positions,
                &self.usable,
                p.pilot_spacing,
                p.fft_len,
                expected,
            ) {
                // Measurements far off the line, such as in a deep fade,
                // count for less.
                let off = (residual - expected) / CLOCK_SPREAD;
                let weight = weight / (1.0 + off * off);
                r.fit.add(s as f64, r.delay + residual, weight);
                r.measured = true;
                r.step = r.fit.slope().clamp(-max_step, max_step);
            }
            r.grid.extend_from_slice(&row);
            r.ls.extend_from_slice(&current);
            r.next += 1;
            if r.next < symbols {
                r.delay = r.step * r.next as f64;
                let whole = libm::round(r.delay) as i64;
                let advance = sym as i64 + whole - r.moved;
                r.moved = whole;
                r.start = r.start.saturating_add_signed(advance);
                r.phase += TAU * window_offset * advance as f64 / rate;
            }
        }
        true
    }

    /// Demodulate frame `f` once every symbol has been read. Returns the
    /// frame and the baseband index after its last symbol.
    fn finish(&mut self, f: &Located, r: Reading) -> (RxFrame, u64) {
        let p = self.profile;
        let symbols = self.frame_symbols(&f.header);
        let pilots = self.pilot_positions.len();
        let sym = self.symbol_len();
        let Reading {
            grid,
            ls,
            offset,
            step,
            measured,
            start,
            ..
        } = r;
        let end = start + p.fft_len as u64;
        let frame_ppm = step / sym as f64 * 1e6;
        if measured {
            self.clock.learn(frame_ppm);
        }
        let mut smoothed = Vec::new();
        chest::smooth(&ls, pilots, &self.usable, &mut smoothed);
        chest::flag_outliers(&ls, &smoothed, pilots, INTERFERENCE_LIMIT, &mut self.usable);
        let noise = chest::smooth(&ls, pilots, &self.usable, &mut smoothed).max(1e-20);
        let effective = noise * (1.0 + ESTIMATE_MARGIN * chest::smoothing_gain());

        let header = f.header;
        let modulation = header.modulation;
        let bps = modulation.bits_per_symbol();
        let payload = header.payload_bits();
        let mut llrs = Vec::with_capacity(payload + p.data_carriers() * bps);
        let first = 1 + p.header_symbols;
        let mut channels = vec![Complex32::ZERO; symbols * p.carriers];
        for s in first..symbols {
            chest::interpolate(
                &smoothed[s * pilots..(s + 1) * pilots],
                &self.pilot_positions,
                &self.usable,
                &mut channels[s * p.carriers..(s + 1) * p.carriers],
            );
        }
        // Noise per carrier, from the distance of each received point to
        // the nearest constellation point. Interference on a few carriers
        // shows up here, so those carriers get smaller soft values. Hard
        // decisions make this an underestimate at low SNR, so it only
        // ever raises the estimate from the pilots.
        let mut point = [0.0f32; 6];
        let mut carrier_noise = vec![0.0f32; p.carriers];
        let data_symbols = (symbols - first).max(1) as f32;
        for s in first..symbols {
            for i in (0..p.carriers).filter(|&i| !p.is_pilot(i)) {
                let h = channels[s * p.carriers + i];
                let y = grid[s * p.carriers + i];
                let g = h.norm_sqr();
                if g > 0.0 {
                    let out = &mut point[..bps];
                    modulation.demap(y * h.conj().scale(1.0 / g), 1.0, out);
                    let nearest = modulation.nearest(out);
                    carrier_noise[i] += (y - h * nearest).norm_sqr() / data_symbols;
                }
            }
        }
        let mut gain_sum = 0.0f64;
        let mut gain_count = 0usize;
        for s in first..symbols {
            for i in (0..p.carriers).filter(|&i| !p.is_pilot(i)) {
                let h = channels[s * p.carriers + i];
                let g = h.norm_sqr();
                gain_sum += f64::from(g);
                gain_count += 1;
                let y = grid[s * p.carriers + i];
                let out = &mut point[..bps];
                if g > 0.0 {
                    let z = y * h.conj().scale(1.0 / g);
                    let variance = effective.max(carrier_noise[i]).max(self.interference[i]);
                    modulation.demap(z, g / variance, out);
                } else {
                    out.fill(0.0);
                }
                llrs.extend_from_slice(out);
            }
        }
        llrs.truncate(payload);
        for (k, llr) in llrs.iter_mut().enumerate() {
            if self.known.payload_whitening(k) {
                *llr = -*llr;
            }
        }
        let snr = gain_sum / gain_count.max(1) as f64 / f64::from(noise);
        let frame = RxFrame {
            header,
            llrs,
            position: ((f.window + BACKOFF as u64) * p.decimation as u64).saturating_sub(
                ((p.sync_len() + p.cp_len) * p.decimation + self.front_delay) as u64,
            ),
            offset_hz: f.offset_hz as f32,
            end_offset_hz: offset as f32,
            clock_ppm: frame_ppm as f32,
            snr_db: (10.0 * libm::log10(snr.max(1e-12))) as f32,
        };
        (frame, end)
    }
}

/// Multiply `input`, whose first sample has baseband index `first`, by
/// a carrier at `-offset_hz`.
fn rotate(input: &[Complex32], first: u64, offset_hz: f64, rate: f64, out: &mut [Complex32]) {
    let cycles = offset_hz * first as f64 / rate;
    let start = -TAU * (cycles - libm::floor(cycles));
    let step = -TAU * offset_hz / rate;
    for (k, (o, x)) in out.iter_mut().zip(input).enumerate() {
        let (s, c) = libm::sincos(start + step * k as f64);
        *o = *x * Complex32::new(c as f32, s as f32);
    }
}
