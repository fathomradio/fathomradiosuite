// SPDX-License-Identifier: GPL-2.0-or-later

//! Whether somebody speaks into the microphone.

/// How a voice opens and closes the transmitter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// Speech is louder than this, in dB below the end of the scale.
    pub threshold_db: f32,
    /// How long after the last loud sound it still counts as speech.
    pub hang_ms: u32,
}

/// A click is shorter than this many pieces of 10 ms.
const LOUD_PIECES: u32 = 3;

/// Follows the microphone in pieces of 10 ms.
pub struct Gate {
    threshold: f32,
    hang: u32,
    piece: usize,
    peak: f32,
    seen: usize,
    loud: u32,
    quiet: u32,
    open: bool,
}

impl Gate {
    /// A closed gate for sound at `rate`.
    #[must_use]
    pub fn new(limits: Limits, rate: u32) -> Self {
        Self {
            threshold: 10_f32.powf(limits.threshold_db.clamp(-60.0, -3.0) / 20.0),
            hang: limits.hang_ms.clamp(100, 3_000) / 10,
            piece: (rate as usize / 100).max(1),
            peak: 0.0,
            seen: 0,
            loud: 0,
            quiet: 0,
            open: false,
        }
    }

    /// Take in `samples`. Says whether there is speech at their end.
    pub fn hear(&mut self, samples: &[f32]) -> bool {
        for s in samples {
            self.peak = self.peak.max(s.abs());
            self.seen += 1;
            if self.seen < self.piece {
                continue;
            }
            if self.peak >= self.threshold {
                self.loud += 1;
                self.quiet = 0;
            } else {
                self.loud = 0;
                self.quiet = self.quiet.saturating_add(1);
            }
            self.open = if self.open {
                self.quiet < self.hang
            } else {
                self.loud >= LOUD_PIECES
            };
            (self.peak, self.seen) = (0.0, 0);
        }
        self.open
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_opens_it_and_a_click_or_the_room_does_not() {
        let limits = Limits {
            threshold_db: -30.0,
            hang_ms: 200,
        };
        let mut gate = Gate::new(limits, 8_000);
        assert!(!gate.hear(&[0.01; 8_000]), "the room");
        assert!(!gate.hear(&[0.9; 160]), "a click");
        assert!(!gate.hear(&[0.01; 80]));
        assert!(gate.hear(&[0.1; 240]));
        assert!(gate.hear(&[0.0; 1_520]), "between two words");
        assert!(gate.hear(&[0.1; 80]));
        assert!(!gate.hear(&[0.0; 1_600]), "after the last");
    }
}
