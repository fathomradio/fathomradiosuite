//! Virtual receivers: one passband taken out of a wide I/Q capture and
//! turned into audio.
//!
//! Each receiver mixes its passband down with its own oscillator, filters
//! and decimates it in stages, then demodulates AM, FM, USB, LSB or CW.
//! Filters are windowed-sinc lowpasses designed by the shared
//! [`fathom_dsp::lowpass_taps`]. Several receivers can read the same
//! samples without affecting each other.
//!
//! A receiver fed [`Block`]s follows the capture: a block that starts a
//! discontinuity, or a new tuning epoch, clears the filters so that two
//! tunings or a gap are never smeared together.

use std::fmt;

use crate::level::AutoLevel;
use crate::samples::Iq;
use crate::stream::Block;
use fathom_receivers::Steady;

/// How to turn the passband into audio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Demod {
    /// Envelope, with the carrier level removed.
    Am,
    /// Frequency, scaled so `deviation_hz` gives full-scale audio.
    Fm { deviation_hz: f64 },
    /// Upper sideband: audio is the passband above the dial.
    Usb,
    /// Lower sideband: audio is the passband below the dial.
    Lsb,
    /// A carrier at the dial is heard as a tone of `pitch_hz` (up to 5 kHz).
    Cw { pitch_hz: f64 },
}

/// What one receiver listens to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReceiverConfig {
    /// RF frequency, Hz: the carrier for AM, FM and CW, and the suppressed
    /// carrier for SSB.
    pub dial_hz: f64,
    /// Width of the passband, Hz: centred on the dial for AM, FM and CW,
    /// and on one side of it for SSB.
    pub bandwidth_hz: f64,
    pub demod: Demod,
    /// Highest audio rate wanted, Hz. The receiver picks the nearest rate
    /// at or above it that divides the input rate evenly, and never one
    /// below twice the bandwidth.
    pub audio_rate_hz: f64,
}

/// Why a receiver could not be set up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ReceiverError {
    /// The input rate, bandwidth, audio rate or a demodulator setting is
    /// not a positive finite number.
    Settings,
    /// The passband does not fit inside the capture. `offset_hz` is the
    /// dial's signed distance from the capture center.
    OutsideCapture { offset_hz: f64 },
    /// The input rate is too low for the passband.
    TooNarrow,
}

impl fmt::Display for ReceiverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Settings => write!(f, "receiver settings must be positive numbers"),
            Self::OutsideCapture { offset_hz } => write!(
                f,
                "the passband at {offset_hz:+.0} Hz from the capture center does not fit in the capture"
            ),
            Self::TooNarrow => write!(f, "the capture is too narrow for this passband"),
        }
    }
}

impl std::error::Error for ReceiverError {}

/// Largest decimation in one filter stage.
const MAX_STAGE: usize = 16;
/// Hamming-windowed sinc: taps needed per unit of transition width.
const HAMMING_TAPS: f64 = 3.3;
/// Longest filter in one stage.
const MAX_TAPS: usize = 2047;

/// One filter-and-decimate stage on complex samples.
#[derive(Debug, Clone)]
pub(crate) struct Stage {
    taps: Vec<f32>,
    /// The newest `taps.len()` samples, as a ring.
    history: Vec<Iq>,
    next: usize,
    factor: usize,
    phase: usize,
}

impl Stage {
    pub(crate) fn new(
        input_rate: f64,
        factor: usize,
        pass_hz: f64,
        stop_hz: f64,
    ) -> Result<Self, ReceiverError> {
        let width = (stop_hz - pass_hz) / input_rate;
        let cutoff = ((pass_hz + stop_hz) / 2.0 / input_rate).min(0.499);
        let len = ((HAMMING_TAPS / width).ceil() as usize).clamp(3, MAX_TAPS) | 1;
        let taps =
            fathom_dsp::lowpass_taps(cutoff as f32, len).map_err(|_| ReceiverError::TooNarrow)?;
        Ok(Self {
            history: vec![[0.0; 2]; taps.len()],
            taps,
            next: 0,
            factor,
            phase: 0,
        })
    }

    pub(crate) fn reset(&mut self) {
        self.history.fill([0.0; 2]);
        self.next = 0;
        self.phase = 0;
    }

    /// Take one sample; every `factor`th returns a filtered output.
    pub(crate) fn push(&mut self, sample: Iq) -> Option<Iq> {
        self.history[self.next] = sample;
        self.next = (self.next + 1) % self.history.len();
        self.phase += 1;
        if self.phase < self.factor {
            return None;
        }
        self.phase = 0;
        // taps[0] goes with the newest sample, which sits just before
        // `next`; the ring wraps from the start back to the end.
        let (newer, older) = self.history.split_at(self.next);
        let mut acc = [0.0f32; 2];
        for (tap, s) in self
            .taps
            .iter()
            .zip(newer.iter().rev().chain(older.iter().rev()))
        {
            acc[0] += tap * s[0];
            acc[1] += tap * s[1];
        }
        Some(acc)
    }
}

/// A complex oscillator kept as a unit phasor, renormalized now and then
/// so rounding never changes its amplitude.
#[derive(Debug, Clone)]
pub(crate) struct Oscillator {
    phasor: [f64; 2],
    step: [f64; 2],
    count: u32,
}

impl Oscillator {
    pub(crate) fn new(cycles_per_sample: f64) -> Self {
        let angle = std::f64::consts::TAU * cycles_per_sample;
        Self {
            phasor: [1.0, 0.0],
            step: [angle.cos(), angle.sin()],
            count: 0,
        }
    }

    /// Multiply by the oscillator and advance it.
    fn mix(&mut self, s: Iq) -> Iq {
        let [c, d] = self.phasor;
        let (a, b) = (f64::from(s[0]), f64::from(s[1]));
        let out = [(a * c - b * d) as f32, (a * d + b * c) as f32];
        self.turn();
        out
    }

    /// Its value now. Then advance it.
    pub(crate) fn next(&mut self) -> Iq {
        let out = self.phasor.map(|v| v as f32);
        self.turn();
        out
    }

    /// Jump ahead by `cycles`.
    pub(crate) fn advance(&mut self, cycles: f64) {
        let (f, e) = (std::f64::consts::TAU * cycles).sin_cos();
        let [c, d] = self.phasor;
        self.phasor = [c * e - d * f, c * f + d * e];
    }

    /// Turn at another rate from here on.
    pub(crate) fn set_step(&mut self, cycles_per_sample: f64) {
        let (sin, cos) = (std::f64::consts::TAU * cycles_per_sample).sin_cos();
        self.step = [cos, sin];
    }

    fn turn(&mut self) {
        let [c, d] = self.phasor;
        let [e, f] = self.step;
        self.phasor = [c * e - d * f, c * f + d * e];
        self.count += 1;
        if self.count == 1024 {
            self.count = 0;
            let norm = self.phasor[0].hypot(self.phasor[1]);
            self.phasor = [self.phasor[0] / norm, self.phasor[1] / norm];
        }
    }

    fn reset(&mut self) {
        self.phasor = [1.0, 0.0];
        self.count = 0;
    }
}

/// One passband turned into audio.
#[derive(Debug, Clone)]
pub struct VirtualReceiver {
    config: ReceiverConfig,
    input_rate: f64,
    center_hz: f64,
    audio_rate: f64,
    mixer: Oscillator,
    stages: Vec<Stage>,
    /// Brings the audio to a whole rate when the input's does not divide
    /// evenly.
    whole: Option<Steady>,
    /// Shifts the filtered passband back for SSB, or adds the CW pitch.
    beat: Option<Oscillator>,
    level: Option<AutoLevel>,
    previous: Iq,
    carrier: f32,
    carrier_alpha: f32,
    /// Sum of |s|² of filtered passband samples since the last
    /// [`VirtualReceiver::take_power`], and how many.
    power_sum: f64,
    /// Sum of |s| of the same samples.
    level_sum: f64,
    power_count: u64,
}

impl ReceiverConfig {
    /// Centre of the passband relative to the dial.
    fn side_hz(&self) -> f64 {
        match self.demod {
            Demod::Usb => self.bandwidth_hz / 2.0,
            Demod::Lsb => -self.bandwidth_hz / 2.0,
            Demod::Am | Demod::Fm { .. } | Demod::Cw { .. } => 0.0,
        }
    }

    /// The lowest and the highest frequency let through, Hz.
    #[must_use]
    pub fn passband_hz(&self) -> (f64, f64) {
        let middle = self.dial_hz + self.side_hz();
        (
            middle - self.bandwidth_hz / 2.0,
            middle + self.bandwidth_hz / 2.0,
        )
    }
}

impl VirtualReceiver {
    /// A receiver on a capture centerd at `center_hz` with `input_rate`
    /// complex samples per second.
    pub fn new(
        config: ReceiverConfig,
        center_hz: f64,
        input_rate: f64,
    ) -> Result<Self, ReceiverError> {
        let positive = |v: f64| v.is_finite() && v > 0.0;
        let demod_ok = match config.demod {
            Demod::Fm { deviation_hz } => positive(deviation_hz),
            Demod::Cw { pitch_hz } => positive(pitch_hz) && pitch_hz <= 5000.0,
            Demod::Am | Demod::Usb | Demod::Lsb => true,
        };
        if !(positive(input_rate)
            && positive(config.bandwidth_hz)
            && positive(config.audio_rate_hz)
            && config.dial_hz.is_finite()
            && center_hz.is_finite()
            && demod_ok)
        {
            return Err(ReceiverError::Settings);
        }
        let bw = config.bandwidth_hz;
        let wanted = config.audio_rate_hz.max(2.0 * bw);
        if input_rate < wanted {
            return Err(ReceiverError::TooNarrow);
        }
        let total = (input_rate / wanted).floor().max(1.0) as usize;
        let (whole, audio_rate) = whole_rate(input_rate / total as f64);

        let side = config.side_hz();
        let offset = config.dial_hz + side - center_hz;
        if offset.abs() + bw / 2.0 > input_rate / 2.0 {
            return Err(ReceiverError::OutsideCapture {
                offset_hz: config.dial_hz - center_hz,
            });
        }

        let factors = stage_factors(total);
        let mut stages = Vec::with_capacity(factors.len());
        let mut rate = input_rate;
        for (i, &factor) in factors.iter().enumerate() {
            let out = rate / factor as f64;
            let pass = bw / 2.0;
            let stop = if i + 1 == factors.len() {
                // The last stage sets the selectivity: a quarter of the
                // bandwidth from passband to stopband.
                (pass + bw / 4.0).min(out - pass)
            } else {
                // Earlier stages only keep aliases out of the passband.
                out - pass
            };
            stages.push(Stage::new(rate, factor, pass, stop.max(pass * 1.05))?);
            rate = out;
        }
        let beat = match config.demod {
            Demod::Usb | Demod::Lsb => Some(Oscillator::new(side / audio_rate)),
            Demod::Cw { pitch_hz } => Some(Oscillator::new(pitch_hz / audio_rate)),
            Demod::Am | Demod::Fm { .. } => None,
        };
        // The AM carrier level follows within about 30 ms.
        let carrier_alpha = (1.0 - (-1.0 / (0.03 * audio_rate)).exp()) as f32;
        Ok(Self {
            config,
            input_rate,
            center_hz,
            audio_rate,
            mixer: Oscillator::new(-offset / input_rate),
            stages,
            whole,
            beat,
            level: None,
            previous: [0.0; 2],
            carrier: 0.0,
            carrier_alpha,
            power_sum: 0.0,
            level_sum: 0.0,
            power_count: 0,
        })
    }

    /// Bring weak and strong signals to about the same loudness. Off by
    /// default: then the audio is as strong as the signal in the capture. FM is
    /// the same either way.
    pub fn set_auto_level(&mut self, on: bool) {
        let fm = matches!(self.config.demod, Demod::Fm { .. });
        self.level = (on && !fm).then(|| AutoLevel::new(self.audio_rate));
    }

    pub fn config(&self) -> &ReceiverConfig {
        &self.config
    }

    /// Centre of the capture it is set to, Hz.
    pub fn center_hz(&self) -> f64 {
        self.center_hz
    }

    /// Audio samples per second. This is a whole number.
    pub fn audio_rate(&self) -> f64 {
        self.audio_rate
    }

    /// Input samples per audio sample, before the audio is brought to a whole
    /// rate. That changes it by less than 1%.
    pub fn decimation(&self) -> usize {
        self.stages.iter().map(|s| s.factor).product()
    }

    /// Noise bandwidth of the filter chain, Hz: white noise of density N
    /// per Hz comes out of the passband with power N times this.
    ///
    /// The last stage sets it; the earlier, wider stages are flat across
    /// its band.
    pub fn noise_bandwidth_hz(&self) -> f64 {
        let last = self.stages.last().expect("at least one stage");
        let rate_in = self.input_rate / self.decimation() as f64 * last.factor as f64;
        let gain: f64 = last.taps.iter().map(|&t| f64::from(t).powi(2)).sum();
        rate_in * gain
    }

    /// Input samples before the filters have filled after a tune or reset,
    /// so their output no longer depends on the zeros they started with.
    pub fn settle_samples(&self) -> u64 {
        let mut rate_factor = 1u64;
        let mut total = 0u64;
        for stage in &self.stages {
            total += stage.taps.len() as u64 * rate_factor;
            rate_factor *= stage.factor as u64;
        }
        if self.whole.is_some() {
            total += Steady::SPAN as u64 * rate_factor;
        }
        total
    }

    /// Mean power of the filtered passband since the last call, as |s|²
    /// in full-scale units (a full-scale carrier is 1.0). `None` when no
    /// output sample was produced.
    pub fn take_power(&mut self) -> Option<f64> {
        self.take_level().map(|(_, power)| power)
    }

    /// Mean of |s| and of |s|², as [`VirtualReceiver::take_power`].
    pub fn take_level(&mut self) -> Option<(f64, f64)> {
        let count = std::mem::take(&mut self.power_count);
        let power = std::mem::take(&mut self.power_sum);
        let level = std::mem::take(&mut self.level_sum);
        (count > 0).then_some((level / count as f64, power / count as f64))
    }

    /// Clear every filter and the demodulator, as after a gap.
    pub fn reset(&mut self) {
        self.mixer.reset();
        for stage in &mut self.stages {
            stage.reset();
        }
        if let Some(whole) = &mut self.whole {
            whole.restart();
        }
        if let Some(beat) = &mut self.beat {
            beat.reset();
        }
        if let Some(level) = &mut self.level {
            level.reset();
        }
        self.previous = [0.0; 2];
        self.carrier = 0.0;
        self.power_sum = 0.0;
        self.level_sum = 0.0;
        self.power_count = 0;
    }

    /// Mix, filter and decimate one sample; every so often returns one
    /// sample of the passband, centred on 0 Hz.
    fn passband(&mut self, sample: Iq) -> Option<Iq> {
        let mut s = self.mixer.mix(sample);
        for stage in &mut self.stages {
            s = stage.push(s)?;
        }
        if let Some(whole) = &mut self.whole {
            s = whole.next(s)?;
        }
        let power = f64::from(s[0]).powi(2) + f64::from(s[1]).powi(2);
        self.power_sum += power;
        self.level_sum += power.sqrt();
        self.power_count += 1;
        Some(s)
    }

    /// Turn input samples into audio, appended to `audio`.
    pub fn process(&mut self, samples: &[Iq], audio: &mut Vec<f32>) {
        for &sample in samples {
            if let Some(s) = self.passband(sample) {
                audio.push(self.demodulate(s));
            }
        }
    }

    fn demodulate(&mut self, s: Iq) -> f32 {
        let gain = self.level.as_mut().map_or(1.0, |level| level.gain(s));
        gain * match self.config.demod {
            Demod::Am => {
                let envelope = s[0].hypot(s[1]);
                self.carrier += self.carrier_alpha * (envelope - self.carrier);
                envelope - self.carrier
            }
            Demod::Fm { deviation_hz } => {
                let [a, b] = self.previous;
                // s · conj(previous): its angle is the phase step.
                let re = s[0] * a + s[1] * b;
                let im = s[1] * a - s[0] * b;
                self.previous = s;
                let step = im.atan2(re) as f64;
                (step * self.audio_rate / (std::f64::consts::TAU * deviation_hz)) as f32
            }
            Demod::Usb | Demod::Lsb | Demod::Cw { .. } => {
                let beat = self.beat.as_mut().expect("set for these modes");
                beat.mix(s)[0]
            }
        }
    }

    /// Turn a block into audio, following the capture. A block from a new
    /// tuning epoch retunes the oscillator to keep the same dial; one that
    /// starts a discontinuity clears the filters first.
    ///
    /// # Errors
    ///
    /// If the block's sample rate differs from the receiver's, or after a
    /// retune the passband no longer fits in the capture. The receiver is
    /// unchanged then.
    pub fn process_block(
        &mut self,
        block: &Block,
        audio: &mut Vec<f32>,
    ) -> Result<(), ReceiverError> {
        self.follow(block)?;
        self.process(&block.samples, audio);
        Ok(())
    }

    /// Like [`VirtualReceiver::process_block`], but keep the filtered
    /// passband as I/Q instead of demodulating it. It is centred on 0 Hz
    /// and comes at [`VirtualReceiver::audio_rate`]. With `Am`, `Fm` or
    /// `Cw` the dial is at 0 Hz.
    ///
    /// # Errors
    ///
    /// As for [`VirtualReceiver::process_block`].
    pub fn process_block_iq(
        &mut self,
        block: &Block,
        out: &mut Vec<Iq>,
    ) -> Result<(), ReceiverError> {
        self.follow(block)?;
        for &sample in &block.samples {
            out.extend(self.passband(sample));
        }
        Ok(())
    }

    /// Retune or clear the filters as `block` requires.
    fn follow(&mut self, block: &Block) -> Result<(), ReceiverError> {
        if block.sample_rate != self.input_rate {
            return Err(ReceiverError::Settings);
        }
        let center = block.center_hz.unwrap_or(self.center_hz);
        if center != self.center_hz {
            let level = self.level.is_some();
            *self = Self::new(self.config, center, self.input_rate)?;
            self.set_auto_level(level);
        } else if block.discontinuity {
            self.reset();
        }
        Ok(())
    }
}

/// The whole rate to hand out for samples that come at `rate`, and what brings
/// them to it if they need it. Files and streams of audio can only say a whole
/// number of samples per second.
pub(crate) fn whole_rate(rate: f64) -> (Option<Steady>, f64) {
    match Steady::to_whole(rate) {
        Some((steady, to)) => (Some(steady), to),
        None if (rate - rate.round()).abs() <= 1e-6 => (None, rate.round()),
        None => (None, rate),
    }
}

/// Split a decimation into stages of at most [`MAX_STAGE`], largest
/// first, so the early stages run few taps on many samples.
pub(crate) fn stage_factors(total: usize) -> Vec<usize> {
    let mut primes = Vec::new();
    let mut n = total;
    let mut p = 2;
    while p * p <= n {
        while n.is_multiple_of(p) {
            primes.push(p);
            n /= p;
        }
        p += 1;
    }
    if n > 1 {
        primes.push(n);
    }
    primes.sort_unstable_by(|a, b| b.cmp(a));
    let mut stages: Vec<usize> = Vec::new();
    for p in primes {
        match stages.iter_mut().find(|s| **s * p <= MAX_STAGE) {
            Some(s) => *s *= p,
            None => stages.push(p),
        }
    }
    if stages.is_empty() {
        stages.push(1);
    }
    stages.sort_unstable_by(|a, b| b.cmp(a));
    stages
}

#[cfg(test)]
mod tests {
    use super::{stage_factors, Stage};

    #[test]
    fn stage_applies_taps_newest_first() {
        // With no decimation, an impulse walks out through the taps in
        // order, wrapping around the ring more than once.
        let mut stage = Stage::new(48_000.0, 1, 3_000.0, 9_000.0).unwrap();
        let taps = stage.taps.clone();
        for round in 0..3 {
            let mut out = Vec::new();
            for n in 0..taps.len() {
                let x = if n == 0 { 1.0 } else { 0.0 };
                out.push(stage.push([x, -x]).unwrap());
            }
            for (n, (got, tap)) in out.iter().zip(&taps).enumerate() {
                assert!(
                    (got[0] - tap).abs() < 1e-7 && (got[1] + tap).abs() < 1e-7,
                    "round {round} tap {n}: {got:?} vs {tap}"
                );
            }
        }
    }

    #[test]
    fn decimation_splits_into_small_stages() {
        assert_eq!(stage_factors(1), vec![1]);
        assert_eq!(stage_factors(4), vec![4]);
        assert_eq!(stage_factors(200), vec![10, 10, 2]);
        for total in 1..2000 {
            let stages = stage_factors(total);
            assert_eq!(stages.iter().product::<usize>(), total, "{total}");
            assert!(stages.windows(2).all(|w| w[0] >= w[1]));
        }
        assert_eq!(stage_factors(199), vec![199], "a large prime is one stage");
    }
}
