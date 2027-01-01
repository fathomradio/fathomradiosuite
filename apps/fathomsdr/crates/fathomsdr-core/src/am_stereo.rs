//! Broadcast AM: the stereo sound in the phase of the carrier (C-QUAM).
//!
//! Written from the rules of the United States, 47 CFR 73.128. The envelope is
//! `1 + M`, with `M` the sum of left and right, as in any AM signal. The phase
//! is `atan((S + pilot) / (1 + M))`, with `S` left less right. The pilot is
//! 0.05 high and turns at 25 Hz.
//!
//! An [`AmStereoDecoder`] locks to the carrier, more slowly than the pilot
//! turns, and takes `S` from the phase. As in FM, the noise beside the pilot
//! says how much of `S` is worth hearing, and `M` is never touched.

use std::f64::consts::TAU;

use crate::broadcast::{BroadcastReceiver, DeEmphasis, Stereo};
use crate::level::AutoLevel;
use crate::rds::StationData;
use crate::receiver::Oscillator;
use crate::{Block, Demod, Iq, ReceiverConfig, ReceiverError, VirtualReceiver};

const PILOT_HZ: f64 = 25.0;
/// Height of the pilot, where the carrier is 1.
const PILOT: f64 = 0.05;
/// Less than this share of the pilot is none.
const PILOT_LEAST: f64 = 0.5;
/// The carrier is looked at this often.
const LOOK_S: f64 = 0.004;
/// Noise bandwidth of the carrier loop. The pilot has to stay in the phase.
const LOOP_HZ: f64 = 3.0;
/// Looks until the frequency is close enough for the loop, and until it holds.
const COARSE: u32 = 50;
const SETTLE: u32 = 200;
/// The pilot is measured over this many of its turns.
const PILOT_TURNS: f64 = 5.0;
/// Most a carrier is off the dial and still followed.
const OFF_HZ: f64 = 100.0;
/// Pilot over noise, in decibels, for the first and for all of the stereo.
/// With white noise at the antenna, the hiss of all of `S` lies about as far
/// under full scale.
const BLEND_FROM_DB: f64 = 18.0;
const BLEND_FULL_DB: f64 = 32.0;
/// The phase never goes past 1.25 radians, whose cosine is 0.315. In deep
/// fades of the carrier noise does.
const LEAST_COS: f32 = 0.25;

/// Takes left and right out of an AM signal whose carrier is near 0 Hz.
#[derive(Debug, Clone)]
pub struct AmStereoDecoder {
    rate: f64,
    mono: bool,
    carrier: Oscillator,
    /// Frequency of the carrier, in cycles per sample.
    step: f64,
    /// Samples of a look, and what they sum up to.
    look: usize,
    at: usize,
    sum: [f64; 2],
    last: [f64; 2],
    /// The turn from one look to the next, while the frequency is searched.
    turning: [f64; 2],
    looks: u32,
    level: f32,
    level_step: f32,
    pilot: Oscillator,
    pilot_len: usize,
    pilot_at: usize,
    pilot_sum: [f64; 2],
    /// The pilot in the last measurements, along and across.
    pilots: Vec<[f64; 2]>,
    pilot_now: [f32; 2],
    pilot_seen: bool,
    snr_db: f64,
    target: f32,
    blend: f32,
    blend_step: f32,
}

impl AmStereoDecoder {
    /// A decoder for `rate` samples a second.
    ///
    /// # Errors
    ///
    /// The rate is too low for sound.
    pub fn new(rate: f64) -> Result<Self, ReceiverError> {
        if !rate.is_finite() || rate < 2_000.0 {
            return Err(ReceiverError::TooNarrow);
        }
        let one_pole = |seconds: f64| (1.0 - (-1.0 / (seconds * rate)).exp()) as f32;
        Ok(Self {
            rate,
            mono: false,
            carrier: Oscillator::new(0.0),
            step: 0.0,
            look: (rate * LOOK_S).round() as usize,
            at: 0,
            sum: [0.0; 2],
            last: [0.0; 2],
            turning: [0.0; 2],
            looks: 0,
            level: 0.0,
            // As the carrier level of plain AM.
            level_step: one_pole(0.03),
            pilot: Oscillator::new(-PILOT_HZ / rate),
            pilot_len: (rate * PILOT_TURNS / PILOT_HZ).round() as usize,
            pilot_at: 0,
            pilot_sum: [0.0; 2],
            pilots: Vec::new(),
            pilot_now: [0.0; 2],
            pilot_seen: false,
            snr_db: 0.0,
            target: 0.0,
            blend: 0.0,
            blend_step: one_pole(0.15),
        })
    }

    /// Hear mono, whatever is sent.
    pub fn set_mono(&mut self, mono: bool) {
        self.mono = mono;
        self.judge();
    }

    pub fn stereo(&self) -> Stereo {
        Stereo {
            pilot: self.pilot_seen,
            blend: self.blend,
            pilot_snr_db: self.snr_db,
        }
    }

    /// How far the carrier is from 0 Hz.
    pub fn offset_hz(&self) -> f64 {
        self.step * self.rate
    }

    /// Forget the signal, as after a gap or a retune.
    pub fn reset(&mut self) {
        let mono = self.mono;
        *self = Self::new(self.rate).expect("the rate was good before");
        self.mono = mono;
    }

    /// Append the left and right samples of `signal` to `audio`. In mono both
    /// are what an AM receiver gives.
    pub fn process(&mut self, signal: &[Iq], audio: &mut Vec<[f32; 2]>) {
        for &[a, b] in signal {
            let envelope = a.hypot(b);
            self.level += self.level_step * (envelope - self.level);
            let sum = envelope - self.level;

            // Turned back by the carrier, so that its phase is 0.
            let [c, d] = self.carrier.next();
            let (along, across) = (a * c - b * d, a * d + b * c);
            self.sum[0] += f64::from(along);
            self.sum[1] += f64::from(across);
            self.at += 1;
            if self.at == self.look {
                self.steer();
            }

            // The envelope times the tangent of the phase.
            let difference = if along > 0.0 {
                across * envelope / along.max(LEAST_COS * envelope).max(1e-12)
            } else {
                0.0
            };
            let [cos, minus_sin] = self.pilot.next();
            let part = f64::from(difference / self.level.max(1e-12));
            self.pilot_sum[0] += part * f64::from(cos);
            self.pilot_sum[1] += part * f64::from(minus_sin);
            self.pilot_at += 1;
            if self.pilot_at == self.pilot_len {
                self.measure();
            }

            self.blend += self.blend_step * (self.target - self.blend);
            let [p, q] = self.pilot_now;
            let pilot = self.level * (p * cos + q * minus_sin);
            let s = self.blend * (difference - pilot);
            audio.push([sum + s, sum - s]);
        }
    }

    /// One look at the carrier: find its frequency, then follow its phase.
    fn steer(&mut self) {
        let now = std::mem::take(&mut self.sum);
        self.at = 0;
        self.looks = self.looks.saturating_add(1);
        let samples = self.look as f64;
        if self.looks <= COARSE {
            // now · conj(last): its angle is the turn in between.
            self.turning[0] += now[0] * self.last[0] + now[1] * self.last[1];
            self.turning[1] += now[1] * self.last[0] - now[0] * self.last[1];
            self.last = now;
            if self.looks == COARSE {
                self.step = self.turning[1].atan2(self.turning[0]) / TAU / samples;
                self.carrier.set_step(-self.step);
            }
            return;
        }
        let error = now[1].atan2(now[0]) / TAU;
        // The second-order loop, damped at 0.7. Straight to the phase first.
        let turn = 1.9 * LOOP_HZ * LOOK_S;
        let first = self.looks == COARSE + 1;
        self.carrier
            .advance(-error * if first { 1.0 } else { 1.4 * turn });
        if !first {
            self.step += error * turn * turn / samples;
        }
        let most = OFF_HZ / self.rate;
        self.step = self.step.clamp(-most, most);
        self.carrier.set_step(-self.step);
    }

    /// One look at the pilot: its height and phase, and how steady they are.
    fn measure(&mut self) {
        let now = std::mem::take(&mut self.pilot_sum).map(|v| 2.0 * v / self.pilot_len as f64);
        self.pilot_at = 0;
        if self.looks < SETTLE {
            return;
        }
        if self.pilots.len() == 8 {
            self.pilots.remove(0);
        }
        self.pilots.push(now);
        let count = self.pilots.len() as f64;
        let mean = [0, 1].map(|n| self.pilots.iter().map(|p| p[n]).sum::<f64>() / count);
        // The sending clock may turn the pilot slowly. What is not a steady
        // turn is noise.
        let bent = |p: &[[f64; 2]]| -> f64 {
            let off = [0, 1].map(|n| p[0][n] - 2.0 * p[1][n] + p[2][n]);
            (off[0].powi(2) + off[1].powi(2)) / 6.0
        };
        let bends = (count - 2.0).max(1.0);
        let noise = self.pilots.windows(3).map(bent).sum::<f64>() / bends;
        let height = mean[0].hypot(mean[1]);
        self.snr_db = if self.pilots.len() < 5 {
            0.0
        } else {
            10.0 * (height * height / noise.max(1e-12)).max(1e-3).log10()
        };
        let least = if self.pilot_seen { 8.0 } else { 11.0 };
        self.pilot_seen =
            self.snr_db > least && (PILOT_LEAST * PILOT..PILOT / PILOT_LEAST).contains(&height);
        self.pilot_now = if self.pilot_seen {
            let near = &self.pilots[self.pilots.len() - 3..];
            [0, 1].map(|n| (near.iter().map(|p| p[n]).sum::<f64>() / 3.0) as f32)
        } else {
            [0.0; 2]
        };
        self.judge();
    }

    fn judge(&mut self) {
        self.target = if self.pilot_seen && !self.mono {
            let share = (self.snr_db - BLEND_FROM_DB) / (BLEND_FULL_DB - BLEND_FROM_DB);
            share.clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
    }
}

/// One AM broadcast station out of a capture, in stereo.
#[derive(Debug, Clone)]
pub struct AmStereoReceiver {
    rx: VirtualReceiver,
    decoder: AmStereoDecoder,
    level: Option<AutoLevel>,
    passband: Vec<Iq>,
}

impl AmStereoReceiver {
    /// Listen at `dial_hz` in a capture around `center_hz`. The highest sound
    /// is half of `width_hz`. There are at least `audio_rate_hz` samples a
    /// second.
    ///
    /// # Errors
    ///
    /// The station does not fit in the capture.
    pub fn new(
        dial_hz: f64,
        width_hz: f64,
        center_hz: f64,
        input_rate: f64,
        audio_rate_hz: f64,
    ) -> Result<Self, ReceiverError> {
        let config = ReceiverConfig {
            dial_hz,
            bandwidth_hz: width_hz,
            demod: Demod::Am,
            audio_rate_hz,
        };
        let rx = VirtualReceiver::new(config, center_hz, input_rate)?;
        Ok(Self {
            decoder: AmStereoDecoder::new(rx.audio_rate())?,
            rx,
            level: None,
            passband: Vec::new(),
        })
    }

    /// Left and right pairs per second.
    pub fn audio_rate(&self) -> f64 {
        self.rx.audio_rate()
    }

    /// As [`VirtualReceiver::set_auto_level`].
    pub fn set_auto_level(&mut self, on: bool) {
        self.level = on.then(|| AutoLevel::new(self.audio_rate()));
    }

    /// Hear mono, whatever is sent.
    pub fn set_mono(&mut self, mono: bool) {
        self.decoder.set_mono(mono);
    }

    pub fn stereo(&self) -> Stereo {
        self.decoder.stereo()
    }

    /// Turn a block into left and right samples. The dial stays where it is
    /// when the capture moves.
    ///
    /// # Errors
    ///
    /// As for [`VirtualReceiver::process_block`].
    pub fn process_block(
        &mut self,
        block: &Block,
        audio: &mut Vec<[f32; 2]>,
    ) -> Result<(), ReceiverError> {
        self.passband.clear();
        let center = self.rx.center_hz();
        self.rx.process_block_iq(block, &mut self.passband)?;
        if block.discontinuity || self.rx.center_hz() != center {
            self.decoder.reset();
            if let Some(level) = &mut self.level {
                level.reset();
            }
        }
        let from = audio.len();
        self.decoder.process(&self.passband, audio);
        if let Some(level) = &mut self.level {
            for (pair, signal) in audio[from..].iter_mut().zip(&self.passband) {
                let gain = level.gain(*signal);
                *pair = pair.map(|side| gain * side);
            }
        }
        Ok(())
    }
}

/// How a broadcast station sends its sound.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Broadcast {
    Fm(DeEmphasis),
    /// The highest sound is half of `width_hz`.
    Am {
        width_hz: f64,
    },
}

/// A broadcast station of either kind.
#[derive(Debug, Clone)]
pub enum StationReceiver {
    Fm(Box<BroadcastReceiver>),
    Am(Box<AmStereoReceiver>),
}

impl StationReceiver {
    /// Listen at `dial_hz` in a capture around `center_hz`.
    ///
    /// # Errors
    ///
    /// The station does not fit in the capture.
    pub fn new(
        dial_hz: f64,
        kind: Broadcast,
        center_hz: f64,
        input_rate: f64,
    ) -> Result<Self, ReceiverError> {
        Ok(match kind {
            Broadcast::Fm(de_emphasis) => {
                let rx = BroadcastReceiver::new(dial_hz, center_hz, input_rate, de_emphasis)?;
                Self::Fm(Box::new(rx))
            }
            Broadcast::Am { width_hz } => {
                let rx = AmStereoReceiver::new(
                    dial_hz,
                    width_hz,
                    center_hz,
                    input_rate,
                    16_000f64.min(input_rate),
                )?;
                Self::Am(Box::new(rx))
            }
        })
    }

    /// Left and right pairs per second.
    pub fn audio_rate(&self) -> f64 {
        match self {
            Self::Fm(rx) => rx.audio_rate(),
            Self::Am(rx) => rx.audio_rate(),
        }
    }

    /// Bring weak and strong AM stations to about the same loudness. Off by
    /// default. FM stations are so already.
    pub fn set_auto_level(&mut self, on: bool) {
        if let Self::Am(rx) = self {
            rx.set_auto_level(on);
        }
    }

    /// Hear mono, whatever is sent.
    pub fn set_mono(&mut self, mono: bool) {
        match self {
            Self::Fm(rx) => rx.set_mono(mono),
            Self::Am(rx) => rx.set_mono(mono),
        }
    }

    pub fn stereo(&self) -> Stereo {
        match self {
            Self::Fm(rx) => rx.stereo(),
            Self::Am(rx) => rx.stereo(),
        }
    }

    /// What an FM station says about itself, so far.
    pub fn station(&self) -> Option<&StationData> {
        match self {
            Self::Fm(rx) => rx.station(),
            Self::Am(_) => None,
        }
    }

    /// Radio data is being read now.
    pub fn has_data(&self) -> bool {
        matches!(self, Self::Fm(rx) if rx.has_data())
    }

    /// Turn a block into left and right samples.
    ///
    /// # Errors
    ///
    /// As for [`VirtualReceiver::process_block`].
    pub fn process_block(
        &mut self,
        block: &Block,
        audio: &mut Vec<[f32; 2]>,
    ) -> Result<(), ReceiverError> {
        match self {
            Self::Fm(rx) => rx.process_block(block, audio),
            Self::Am(rx) => rx.process_block(block, audio),
        }
    }
}
