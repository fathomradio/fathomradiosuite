// SPDX-License-Identifier: MIT

#![forbid(unsafe_code)]

//! Receive audio over a private network.
//!
//! What arrives is offered as a receive stream of `fathom-stream` on this
//! computer, so every app that reads one can use it. A receive stream can be
//! sent the same way. Nothing here keys, tunes or plays to a radio.
//!
//! Written from the published standards: RTP from RFC 3550, its audio profile
//! from RFC 3551, session descriptions from RFC 8866, announcements from RFC
//! 2974, and the multicast ranges of RFC 2365. The plain TCP audio is samples
//! and nothing else, so it has no standard to follow.
//!
//! Only 16-bit linear audio (`L16`) is read and written. None of this is
//! encrypted or authenticated, which is why only this computer and private
//! networks are accepted as the other end.

pub mod assemble;
pub mod net;
pub mod rtp;
pub mod run;
pub mod sap;
pub mod sdp;

use std::hash::{BuildHasher, Hasher};

/// The layout of the samples of a sender.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    /// Samples a second in each channel.
    pub rate: u32,
    pub channels: u16,
}

impl Format {
    /// Rates and channels a sound device could have.
    pub fn new(rate: u32, channels: u16) -> Result<Self, String> {
        if !(1_000..=384_000).contains(&rate) {
            return Err(format!("{rate} is not a sample rate from 1000 to 384000"));
        }
        if !(1..=8).contains(&channels) {
            return Err(format!("{channels} channels; 1 to 8 can be read"));
        }
        Ok(Self { rate, channels })
    }

    /// Octets of one sample of every channel.
    #[must_use]
    pub fn frame(self) -> usize {
        2 * usize::from(self.channels)
    }
}

/// One channel of 16-bit samples, the highest octet first when `big` says so.
/// `channel` counts from 0. Octets that do not fill a frame are left out.
#[must_use]
pub fn channel_of(bytes: &[u8], format: Format, channel: u16, big: bool) -> Vec<f32> {
    let at = 2 * usize::from(channel.min(format.channels - 1));
    bytes
        .chunks_exact(format.frame())
        .map(|frame| {
            let two = [frame[at], frame[at + 1]];
            let value = if big {
                i16::from_be_bytes(two)
            } else {
                i16::from_le_bytes(two)
            };
            f32::from(value) / 32_768.0
        })
        .collect()
}

/// `values` as 16-bit samples. Too loud ones are held at full scale.
#[must_use]
pub fn to_16_bit(values: &[f32], big: bool) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| {
            // Rust's conversion holds at the ends and makes 0 of NaN.
            let value = (value * 32_768.0).round() as i16;
            if big {
                value.to_be_bytes()
            } else {
                value.to_le_bytes()
            }
        })
        .collect()
}

/// A number nobody can guess, from the seeds the standard library takes from
/// the system.
#[must_use]
pub fn random() -> u64 {
    std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_go_both_ways_in_either_order_and_hold_at_full_scale() {
        let mono = Format::new(8_000, 1).unwrap();
        for big in [true, false] {
            let bytes = to_16_bit(&[0.0, 0.5, -1.0, 2.0, f32::NAN], big);
            let back = channel_of(&bytes, mono, 0, big);
            assert_eq!(back, [0.0, 0.5, -1.0, 32_767.0 / 32_768.0, 0.0]);
        }
        assert_eq!(to_16_bit(&[0.5], true), [0x40, 0x00]);
    }

    #[test]
    fn one_channel_is_taken_and_a_part_of_a_frame_is_left_out() {
        let stereo = Format::new(48_000, 2).unwrap();
        let bytes = to_16_bit(&[0.25, -0.25, 0.5, -0.5, 0.75], true);
        assert_eq!(channel_of(&bytes, stereo, 0, true), [0.25, 0.5]);
        assert_eq!(channel_of(&bytes, stereo, 1, true), [-0.25, -0.5]);
    }

    #[test]
    fn odd_formats_are_refused() {
        assert!(Format::new(0, 1).is_err());
        assert!(Format::new(48_000, 0).is_err());
        assert!(Format::new(48_000, 9).is_err());
    }
}
