//! Bring weak and strong signals to about the same loudness.

use crate::samples::Iq;

/// What the strongest part of a signal comes out at. Full scale is 1.
const WANTED: f32 = 0.5;
/// A louder signal is turned down within a few times this.
const ATTACK_S: f64 = 0.002;
/// A weaker one is turned up over a few times this, so that the pauses between
/// words stay quiet.
const RELEASE_S: f64 = 1.0;

/// Automatic gain. It follows the strength of the filtered signal, not of the
/// sound. So the carrier of an AM station holds it steady, and a quiet passage
/// stays quiet.
#[derive(Debug, Clone)]
pub(crate) struct AutoLevel {
    strength: f32,
    attack: f32,
    release: f32,
}

impl AutoLevel {
    pub(crate) fn new(rate: f64) -> Self {
        let one_pole = |seconds: f64| (1.0 - (-1.0 / (seconds * rate)).exp()) as f32;
        Self {
            strength: 0.0,
            attack: one_pole(ATTACK_S),
            release: one_pole(RELEASE_S),
        }
    }

    pub(crate) fn reset(&mut self) {
        self.strength = 0.0;
    }

    /// The factor for the sound that is made of `signal`.
    pub(crate) fn gain(&mut self, signal: Iq) -> f32 {
        let now = signal[0].hypot(signal[1]);
        let step = if self.strength == 0.0 {
            1.0
        } else if now > self.strength {
            self.attack
        } else {
            self.release
        };
        self.strength += step * (now - self.strength);
        WANTED / self.strength.max(1e-9)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strong_and_weak_come_out_alike_and_a_pause_stays_quiet() {
        let rate = 8_000.0;
        for height in [0.9f32, 0.01, 1e-5] {
            let mut level = AutoLevel::new(rate);
            let mut gain = 0.0;
            for _ in 0..800 {
                gain = level.gain([height, 0.0]);
            }
            assert!((gain * height - WANTED).abs() < 0.01, "{height}");
            // A pause of 0.2 s lifts what is under it by less than 2 dB.
            for _ in 0..1_600 {
                gain = level.gain([0.0, 0.0]);
            }
            assert!(gain * height < 1.25 * WANTED, "{height}");
        }
        assert!((AutoLevel::new(rate).gain([0.0; 2]) * 0.0).is_finite());
    }
}
