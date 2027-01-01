//! Broadcast FM: the stereo sound inside the multiplex signal.
//!
//! Written from Recommendation ITU-R BS.450-4, the pilot-tone system. The
//! multiplex is `M + S·sin 2θ + pilot·sin θ`, where θ turns at 19 kHz, `M`
//! is half the sum of left and right and `S` half their difference, both
//! pre-emphasized with 50 or 75 µs.
//!
//! A [`MultiplexDecoder`] locks to the pilot, brings `S` down with twice its
//! phase and adds as much of it as the signal is good for. The noise of an
//! FM signal grows with frequency, so stereo needs a much stronger signal
//! than mono. The blend from one to the other is gradual and slow, and it
//! never touches `M`.

use crate::rds::{RadioDataReceiver, StationData};
use crate::receiver::{stage_factors, whole_rate, Oscillator, Stage};
use crate::{Block, Demod, Iq, ReceiverConfig, ReceiverError, VirtualReceiver};
use fathom_receivers::Steady;

/// Frequency deviation that gives full-scale audio.
pub const DEVIATION_HZ: f64 = 75_000.0;
/// Width of the passband around the carrier.
pub const WIDTH_HZ: f64 = 200_000.0;
const PILOT_HZ: f64 = 19_000.0;
/// Highest sound frequency sent.
const SOUND_HZ: f64 = 15_000.0;
/// Lowest multiplex rate that holds both sidebands of `S`.
const LOWEST_RATE: f64 = 120_000.0;
/// The pilot is measured this often.
const MEASURE_S: f64 = 0.001;
/// Noise bandwidth of the pilot loop.
const LOOP_HZ: f64 = 12.0;
/// The standard's pilot is 0.08 to 0.10. Less than this is not one.
const PILOT_LEAST: f64 = 0.03;
/// Measurements until the loop has found the pilot.
const SETTLE: u32 = 60;
/// Pilot over noise, in decibels, for the first and for all of the stereo.
/// With white noise at the antenna the hiss then stays about 35 dB under
/// full scale from full stereo down to mono.
const BLEND_FROM_DB: f64 = 14.0;
const BLEND_FULL_DB: f64 = 30.0;

/// Time constant of the treble boost to take away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DeEmphasis {
    /// 50 µs, used in most of the world.
    #[default]
    Us50,
    /// 75 µs, used in the Americas and South Korea.
    Us75,
}

impl DeEmphasis {
    fn seconds(self) -> f64 {
        match self {
            Self::Us50 => 50e-6,
            Self::Us75 => 75e-6,
        }
    }
}

/// What the stereo decoder makes of the signal.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Stereo {
    /// The station sends the pilot of a stereo program.
    pub pilot: bool,
    /// How much of the stereo is heard: 0 for mono, 1 for all of it.
    pub blend: f32,
    /// Pilot over the noise beside it, in decibels.
    pub pilot_snr_db: f64,
}

/// Takes left and right out of a multiplex signal, where 1.0 is
/// [`DEVIATION_HZ`].
#[derive(Debug, Clone)]
pub struct MultiplexDecoder {
    rate: f64,
    mono: bool,
    pilot: Oscillator,
    /// Correction of the pilot's frequency, in cycles per sample.
    drift: f64,
    window: Vec<f32>,
    at: usize,
    sum: [f64; 2],
    /// Smoothed level of the pilot, and power of the noise beside it.
    level: f64,
    noise: f64,
    measured: u32,
    pilot_seen: bool,
    snr_db: f64,
    target: f32,
    blend: f32,
    blend_step: f32,
    treble: f32,
    held: [f32; 2],
    center: f32,
    center_step: f32,
    stages: Vec<Stage>,
    /// Brings the audio to a whole rate when the multiplex's does not divide
    /// evenly.
    whole: Option<Steady>,
    audio_rate: f64,
}

impl MultiplexDecoder {
    /// A decoder for a multiplex of `rate` samples per second.
    ///
    /// # Errors
    ///
    /// The rate cannot hold a stereo multiplex.
    pub fn new(rate: f64, de_emphasis: DeEmphasis) -> Result<Self, ReceiverError> {
        if !rate.is_finite() || rate < LOWEST_RATE {
            return Err(ReceiverError::TooNarrow);
        }
        // At least 48 000 a second where the rate allows it.
        let total = (rate / 48_000.0).floor().max(1.0) as usize;
        let factors = stage_factors(total);
        let mut stages = Vec::with_capacity(factors.len());
        let mut now = rate;
        for (i, &factor) in factors.iter().enumerate() {
            let out = now / factor as f64;
            // The pilot is gone at the end. Before it, only what would fold
            // back into the sound has to go.
            let stop = if i + 1 == factors.len() {
                PILOT_HZ.min(out - SOUND_HZ)
            } else {
                out - SOUND_HZ
            };
            stages.push(Stage::new(now, factor, SOUND_HZ, stop)?);
            now = out;
        }
        let len = (rate * MEASURE_S).round() as usize;
        let window = (0..len)
            .map(|i| {
                let turn = std::f64::consts::TAU * (i as f64 + 0.5) / len as f64;
                ((1.0 - turn.cos()) / len as f64) as f32
            })
            .collect();
        let (whole, audio_rate) = whole_rate(now);
        let one_pole = |seconds: f64| (1.0 - (-1.0 / (seconds * rate)).exp()) as f32;
        Ok(Self {
            rate,
            mono: false,
            pilot: Oscillator::new(-PILOT_HZ / rate),
            drift: 0.0,
            window,
            at: 0,
            sum: [0.0; 2],
            level: 0.0,
            noise: 0.0,
            measured: 0,
            pilot_seen: false,
            snr_db: 0.0,
            target: 0.0,
            blend: 0.0,
            blend_step: one_pole(0.15),
            treble: one_pole(de_emphasis.seconds()),
            held: [0.0; 2],
            center: 0.0,
            center_step: one_pole(0.05),
            stages,
            whole,
            audio_rate,
        })
    }

    /// Left and right pairs per second. This is a whole number.
    pub fn audio_rate(&self) -> f64 {
        self.audio_rate
    }

    /// Hear mono, whatever is sent.
    pub fn set_mono(&mut self, mono: bool) {
        self.mono = mono;
    }

    pub fn stereo(&self) -> Stereo {
        Stereo {
            pilot: self.pilot_seen,
            blend: self.blend,
            pilot_snr_db: self.snr_db,
        }
    }

    /// Forget the signal, as after a gap or a retune.
    pub fn reset(&mut self) {
        self.pilot = Oscillator::new(-PILOT_HZ / self.rate);
        self.drift = 0.0;
        (self.at, self.sum, self.measured) = (0, [0.0; 2], 0);
        (self.level, self.noise, self.snr_db) = (0.0, 0.0, 0.0);
        self.pilot_seen = false;
        (self.target, self.blend) = (0.0, 0.0);
        self.held = [0.0; 2];
        self.center = 0.0;
        for stage in &mut self.stages {
            stage.reset();
        }
        if let Some(whole) = &mut self.whole {
            whole.restart();
        }
    }

    /// Append the left and right samples of `multiplex` to `audio`.
    pub fn process(&mut self, multiplex: &[f32], audio: &mut Vec<[f32; 2]>) {
        for &x in multiplex {
            // e^(−jθ) of the oscillator, with θ the phase of the pilot.
            let [cos, minus_sin] = self.pilot.next();
            // A station a little off frequency only moves the center.
            self.center += self.center_step * (x - self.center);
            let x = x - self.center;
            let w = self.window[self.at];
            self.sum[0] -= f64::from(x * w * minus_sin);
            self.sum[1] += f64::from(x * w * cos);
            self.at += 1;
            if self.at == self.window.len() {
                self.measure();
            }
            // 2·sin 2θ = 4·sin θ·cos θ, twice because half stays at 76 kHz.
            let s = x * -4.0 * minus_sin * cos;
            self.blend += self.blend_step * (self.target - self.blend);
            for (held, new) in self.held.iter_mut().zip([x, s * self.blend]) {
                *held += self.treble * (new - *held);
            }
            let mut ms: Option<Iq> = Some(self.held);
            for stage in &mut self.stages {
                ms = ms.and_then(|s| stage.push(s));
            }
            if let Some(whole) = &mut self.whole {
                ms = ms.and_then(|s| whole.next(s));
            }
            if let Some([m, s]) = ms {
                audio.push([m + s, m - s]);
            }
        }
    }

    /// One look at the pilot: steer to it, and judge it against the noise.
    fn measure(&mut self) {
        // In phase half the pilot's height, and across it noise only.
        let [along, across] = std::mem::take(&mut self.sum).map(|v| 2.0 * v);
        self.at = 0;
        let size = along.hypot(across).max(1e-9);
        // The second-order loop, damped at 0.7.
        let error = (across / size).atan2(along / size) / std::f64::consts::TAU;
        let samples = self.window.len() as f64;
        let turn = 1.9 * LOOP_HZ * MEASURE_S;
        // Straight to it at first: the loop is slow from half a turn away.
        let first = self.measured < 5;
        self.pilot
            .advance(-error * if first { 1.0 } else { 1.4 * turn });
        self.drift += error * turn * turn / samples;
        // The pilot is held to 2 Hz. The rest is this computer's clock.
        let most = 10.0 / self.rate;
        self.drift = self.drift.clamp(-most, most);
        self.pilot.set_step(-PILOT_HZ / self.rate - self.drift);

        self.measured = (self.measured + 1).min(SETTLE + 200);
        // What the loop makes while it finds the pilot is no noise. After
        // that an average at first, then the last 200 ms or so.
        let share = 1.0 / f64::from(self.measured.saturating_sub(SETTLE).max(1));
        self.level += share * (along - self.level);
        self.noise += share * (across * across - self.noise);
        let ratio = self.level.max(0.0).powi(2) / (2.0 * self.noise).max(1e-12);
        self.snr_db = 10.0 * ratio.max(1e-3).log10();
        let least = if self.pilot_seen { 8.0 } else { 11.0 };
        self.pilot_seen =
            self.measured >= SETTLE + 50 && self.level > PILOT_LEAST && self.snr_db > least;
        self.target = if self.pilot_seen && !self.mono {
            let share = (self.snr_db - BLEND_FROM_DB) / (BLEND_FULL_DB - BLEND_FROM_DB);
            share.clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
    }
}

/// One FM broadcast station out of a capture, in stereo.
#[derive(Debug, Clone)]
pub struct BroadcastReceiver {
    rx: VirtualReceiver,
    decoder: MultiplexDecoder,
    /// None when the multiplex is too narrow for the radio data.
    data: Option<RadioDataReceiver>,
    multiplex: Vec<f32>,
}

impl BroadcastReceiver {
    /// Listen at `dial_hz` in a capture around `center_hz`.
    ///
    /// # Errors
    ///
    /// The station does not fit in the capture.
    pub fn new(
        dial_hz: f64,
        center_hz: f64,
        input_rate: f64,
        de_emphasis: DeEmphasis,
    ) -> Result<Self, ReceiverError> {
        let config = ReceiverConfig {
            dial_hz,
            bandwidth_hz: WIDTH_HZ,
            demod: Demod::Fm {
                deviation_hz: DEVIATION_HZ,
            },
            audio_rate_hz: 2.0 * WIDTH_HZ,
        };
        let rx = VirtualReceiver::new(config, center_hz, input_rate)?;
        let decoder = MultiplexDecoder::new(rx.audio_rate(), de_emphasis)?;
        Ok(Self {
            data: RadioDataReceiver::new(rx.audio_rate()).ok(),
            rx,
            decoder,
            multiplex: Vec::new(),
        })
    }

    /// Left and right pairs per second.
    pub fn audio_rate(&self) -> f64 {
        self.decoder.audio_rate()
    }

    /// Hear mono, whatever is sent.
    pub fn set_mono(&mut self, mono: bool) {
        self.decoder.set_mono(mono);
    }

    pub fn stereo(&self) -> Stereo {
        self.decoder.stereo()
    }

    /// What the station says about itself, so far.
    pub fn station(&self) -> Option<&StationData> {
        self.data.as_ref().map(RadioDataReceiver::station)
    }

    /// Radio data is being read now.
    pub fn has_data(&self) -> bool {
        self.data
            .as_ref()
            .is_some_and(RadioDataReceiver::is_synchronized)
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
        self.multiplex.clear();
        let center = self.rx.center_hz();
        self.rx.process_block(block, &mut self.multiplex)?;
        if block.discontinuity || self.rx.center_hz() != center {
            self.decoder.reset();
            if let Some(data) = &mut self.data {
                data.reset();
            }
        }
        if let Some(data) = &mut self.data {
            data.process(&self.multiplex);
        }
        self.decoder.process(&self.multiplex, audio);
        Ok(())
    }
}
