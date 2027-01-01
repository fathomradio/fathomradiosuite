// SPDX-License-Identifier: GPL-2.0-or-later

//! Pseudo-random bit sequences for pilots, the reference symbol and
//! data whitening.
//!
//! All of them come from one 9-bit linear feedback shift register with
//! the feedback polynomial `x^9 + x^5 + 1`, which repeats every 511
//! bits. Whitening XORs the payload with a fixed, published sequence so
//! that long runs of equal bits do not produce peaky symbols. It hides
//! nothing: anyone can undo it.

/// Length of the sequence before it repeats.
pub const PERIOD: usize = 511;

/// The shift register.
#[derive(Clone, Copy, Debug)]
pub struct Pn9 {
    state: u16,
}

impl Pn9 {
    /// Start from `seed`, taken modulo 512. A zero seed is replaced by
    /// all ones, since the all-zero state never leaves itself.
    #[must_use]
    pub const fn new(seed: u16) -> Self {
        let state = seed % 512;
        Self {
            state: if state == 0 { 511 } else { state },
        }
    }

    /// Next bit.
    pub fn next_bit(&mut self) -> bool {
        let bit = ((self.state >> 8) ^ (self.state >> 4)) & 1;
        self.state = ((self.state << 1) | bit) % 512;
        bit == 1
    }
}

/// One full period of the sequence from the all-ones state.
#[must_use]
pub fn sequence() -> [bool; PERIOD] {
    let mut pn = Pn9::new(511);
    let mut out = [false; PERIOD];
    for bit in &mut out {
        *bit = pn.next_bit();
    }
    out
}

/// Start of the header whitening within [`sequence`].
pub const HEADER_OFFSET: usize = 0;
/// Start of the payload whitening within [`sequence`].
pub const PAYLOAD_OFFSET: usize = 200;
/// Start of the pilot values within [`sequence`].
pub const PILOT_OFFSET: usize = 300;
/// Start of the 2300 Hz profile's reference symbol within
/// [`sequence`]. Each profile names its own in
/// [`Profile::reference_offset`](crate::Profile::reference_offset).
pub const REFERENCE_OFFSET: usize = 37;

#[cfg(test)]
mod tests {
    use super::{sequence, PERIOD};

    /// The start given in `docs/waveform.md`.
    #[test]
    fn sequence_starts_as_documented() {
        let doc = include_str!("../../../docs/waveform.md");
        let start: String = sequence()[..40]
            .chunks(8)
            .map(|c| c.iter().map(|&b| if b { '1' } else { '0' }).collect())
            .collect::<Vec<String>>()
            .join(" ");
        assert!(doc.contains(&format!("\n{start}\n")), "{start}");
    }

    #[test]
    fn sequence_has_full_period_and_balance() {
        let seq = sequence();
        let ones = seq.iter().filter(|&&b| b).count();
        assert_eq!(ones, 256);
        // No shorter period.
        for shift in 1..PERIOD {
            if PERIOD.is_multiple_of(shift) {
                assert!((0..PERIOD).any(|i| seq[i] != seq[(i + shift) % PERIOD]));
            }
        }
    }
}
