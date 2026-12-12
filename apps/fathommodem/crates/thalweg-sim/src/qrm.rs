// SPDX-License-Identifier: GPL-2.0-or-later

//! Man-made interference (QRM) added to the received audio.
//!
//! An interferer is a carrier at a fixed audio frequency. A steady
//! carrier models a heterodyne. A keyed carrier is switched on and off at
//! random, one element at a time, with 5 ms raised edges, and models a
//! nearby on-off keyed signal. Each interferer's level is its average
//! power while on, in dB relative to the wanted signal's power.

use std::f64::consts::{PI, TAU};

use crate::error::SimError;
use crate::rng::{derive_seed, Rng};

/// Length of the on and off ramps of a keyed carrier, in seconds.
pub const KEYING_RAMP_S: f64 = 0.005;

/// How an interferer is switched.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Keying {
    /// Always on.
    Steady,
    /// On or off at random for each element of `element_s` seconds.
    Random {
        /// Element length in seconds.
        element_s: f64,
    },
}

/// One interfering carrier.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interferer {
    /// Audio frequency in hertz.
    pub freq_hz: f64,
    /// Power while on, in dB relative to the signal power.
    pub level_db: f64,
    /// Steady or keyed.
    pub keying: Keying,
}

#[derive(Clone, Debug)]
struct Source {
    amplitude: f64,
    phase: f64,
    step: f64,
    keyer: Option<Keyer>,
}

#[derive(Clone, Debug)]
struct Keyer {
    rng: Rng,
    element: usize,
    left: usize,
    on: bool,
    /// Ramp position in [0, 1]; the envelope is a raised cosine of it.
    ramp: f64,
    ramp_step: f64,
}

impl Keyer {
    fn next_envelope(&mut self) -> f64 {
        if self.left == 0 {
            self.on = self.rng.next_bool();
            self.left = self.element;
        }
        self.left -= 1;
        if self.on {
            self.ramp = (self.ramp + self.ramp_step).min(1.0);
        } else {
            self.ramp = (self.ramp - self.ramp_step).max(0.0);
        }
        0.5 - 0.5 * (PI * self.ramp).cos()
    }
}

/// A set of interferers.
#[derive(Clone, Debug, Default)]
pub struct Qrm {
    sources: Vec<Source>,
}

impl Qrm {
    /// Build the interferers. Levels are relative to `signal_power`, the
    /// mean square of the wanted signal. `seed` picks start phases and
    /// keying patterns and must be non-zero.
    pub fn new(
        interferers: &[Interferer],
        signal_power: f64,
        sample_rate: u32,
        seed: u64,
    ) -> Result<Self, SimError> {
        if seed == 0 {
            return Err(SimError::BadSeed);
        }
        if !signal_power.is_finite() || signal_power <= 0.0 {
            return Err(SimError::BadSignalPower);
        }
        let fs = f64::from(sample_rate);
        let mut sources = Vec::with_capacity(interferers.len());
        for (index, interferer) in interferers.iter().enumerate() {
            if !interferer.freq_hz.is_finite()
                || interferer.freq_hz <= 0.0
                || interferer.freq_hz >= fs / 2.0
            {
                return Err(SimError::BadInterfererFrequency);
            }
            if !interferer.level_db.is_finite() {
                return Err(SimError::BadInterfererLevel);
            }
            let mut rng = Rng::new(derive_seed(seed, index as u64 + 1)).ok_or(SimError::BadSeed)?;
            let power = signal_power * 10.0_f64.powf(interferer.level_db / 10.0);
            let keyer = match interferer.keying {
                Keying::Steady => None,
                Keying::Random { element_s } => {
                    if !element_s.is_finite() || element_s <= 0.0 {
                        return Err(SimError::BadKeying);
                    }
                    Some(Keyer {
                        rng: Rng::new(derive_seed(seed, 0x1_0000 + index as u64))
                            .ok_or(SimError::BadSeed)?,
                        element: ((element_s * fs).round() as usize).max(1),
                        left: 0,
                        on: false,
                        ramp: 0.0,
                        ramp_step: 1.0 / (KEYING_RAMP_S * fs).max(1.0),
                    })
                }
            };
            let phase = rng.next_unit_open();
            sources.push(Source {
                amplitude: (2.0 * power).sqrt(),
                phase,
                step: interferer.freq_hz / fs,
                keyer,
            });
        }
        Ok(Self { sources })
    }

    /// Add the interference to `samples` in place.
    pub fn apply(&mut self, samples: &mut [f64]) {
        for source in &mut self.sources {
            for sample in samples.iter_mut() {
                let envelope = match &mut source.keyer {
                    Some(keyer) => keyer.next_envelope(),
                    None => 1.0,
                };
                *sample += envelope * source.amplitude * (TAU * source.phase).cos();
                source.phase += source.step;
                source.phase -= source.phase.floor();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Interferer, Keying, Qrm};
    use crate::error::SimError;

    fn power(samples: &[f64]) -> f64 {
        samples.iter().map(|x| x * x).sum::<f64>() / samples.len() as f64
    }

    #[test]
    fn steady_carrier_has_the_requested_level() {
        let carrier = Interferer {
            freq_hz: 1234.0,
            level_db: -6.0,
            keying: Keying::Steady,
        };
        let mut qrm = Qrm::new(&[carrier], 0.5, 8000, 4).expect("qrm");
        let mut samples = vec![0.0; 80_000];
        qrm.apply(&mut samples);
        let level = 10.0 * (power(&samples) / 0.5).log10();
        assert!((level + 6.0).abs() < 0.05, "level {level}");
    }

    #[test]
    fn keyed_carrier_is_on_about_half_the_time() {
        let keyed = Interferer {
            freq_hz: 800.0,
            level_db: 0.0,
            keying: Keying::Random { element_s: 0.06 },
        };
        let mut qrm = Qrm::new(&[keyed], 1.0, 8000, 4).expect("qrm");
        let mut samples = vec![0.0; 8000 * 120];
        qrm.apply(&mut samples);
        let ratio = power(&samples);
        assert!((0.4..0.6).contains(&ratio), "on fraction {ratio}");
    }

    #[test]
    fn rejects_bad_interferers() {
        let mut bad = Interferer {
            freq_hz: 5000.0,
            level_db: 0.0,
            keying: Keying::Steady,
        };
        assert_eq!(
            Qrm::new(&[bad], 1.0, 8000, 1).err(),
            Some(SimError::BadInterfererFrequency)
        );
        bad.freq_hz = 1000.0;
        bad.level_db = f64::NAN;
        assert_eq!(
            Qrm::new(&[bad], 1.0, 8000, 1).err(),
            Some(SimError::BadInterfererLevel)
        );
        bad.level_db = 0.0;
        bad.keying = Keying::Random { element_s: 0.0 };
        assert_eq!(
            Qrm::new(&[bad], 1.0, 8000, 1).err(),
            Some(SimError::BadKeying)
        );
    }
}
