// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! Receive audio over a private network.
//!
//! What arrives is offered as a receive stream of `fathom-stream` on this
//! computer, so every app that reads one can use it. A receive stream can be
//! sent the same way. Nothing here keys or tunes a radio. [`transmit`] sends a
//! sound input to a radio on the network while the station has it keyed.
//!
//! Written from the published standards: RTP from RFC 3550, its audio profile
//! from RFC 3551, 24-bit audio from RFC 3190, session descriptions from RFC
//! 8866, announcements from RFC 2974, and the multicast ranges of RFC 2365. The
//! two compressed kinds are from ITU-T G.711, and VBAN from the description of
//! its maker. The plain TCP audio is samples and nothing else, so it has no
//! standard to follow.
//!
//! Linear audio of 8, 16 and 24 bits is read and written. None of this is
//! encrypted or authenticated, which is why only this computer and private
//! networks are accepted as the other end.

pub mod assemble;
pub mod card;
pub mod law;
pub mod net;
pub mod rtp;
pub mod run;
pub mod sap;
pub mod sdp;
mod slower;
pub mod transmit;
pub mod vban;

use std::hash::{BuildHasher, Hasher};

/// How one sample is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coding {
    /// 8 bits, with silence at 128.
    L8,
    /// 16 bits, signed.
    L16,
    /// 24 bits, signed.
    L24,
    /// 8 bits after the µ-law of G.711.
    Pcmu,
    /// 8 bits after the A-law of G.711.
    Pcma,
}

/// Samples a second of G.711.
pub const LAW_RATE: u32 = 8_000;

impl Coding {
    pub const ALL: [Self; 5] = [Self::L8, Self::L16, Self::L24, Self::Pcmu, Self::Pcma];

    /// Whether it is one of the two kinds of G.711.
    #[must_use]
    pub fn is_law(self) -> bool {
        matches!(self, Self::Pcmu | Self::Pcma)
    }

    /// Its name in a session description.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::L8 => "L8",
            Self::L16 => "L16",
            Self::L24 => "L24",
            Self::Pcmu => "PCMU",
            Self::Pcma => "PCMA",
        }
    }

    /// The octets of one sample.
    #[must_use]
    pub fn octets(self) -> usize {
        match self {
            Self::L8 | Self::Pcmu | Self::Pcma => 1,
            Self::L16 => 2,
            Self::L24 => 3,
        }
    }
}

impl std::str::FromStr for Coding {
    type Err = String;
    /// As written in a description, where capitals do not matter.
    fn from_str(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|coding| name.eq_ignore_ascii_case(coding.name()))
            .ok_or_else(|| format!("{name} is not L8, L16, L24, PCMU or PCMA"))
    }
}

/// The layout of the samples of a sender.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    pub coding: Coding,
    /// Samples a second in each channel.
    pub rate: u32,
    pub channels: u16,
}

impl Format {
    /// Rates and channels a sound device could have.
    pub fn new(coding: Coding, rate: u32, channels: u16) -> Result<Self, String> {
        if !(1_000..=384_000).contains(&rate) {
            return Err(format!("{rate} is not a sample rate from 1000 to 384000"));
        }
        if !(1..=8).contains(&channels) {
            return Err(format!("{channels} channels; 1 to 8 can be read"));
        }
        Ok(Self {
            coding,
            rate,
            channels,
        })
    }

    /// Octets of one sample of every channel.
    #[must_use]
    pub fn frame(self) -> usize {
        self.coding.octets() * usize::from(self.channels)
    }

    /// The payload type to expect when none is named. RFC 3551 table 4 gives
    /// G.711 at its own rate a fixed one. The others have the first number
    /// without a fixed meaning.
    #[must_use]
    pub fn payload_type(self) -> u8 {
        match (self.coding, self.rate, self.channels) {
            (Coding::Pcmu, LAW_RATE, 1) => 0,
            (Coding::Pcma, LAW_RATE, 1) => 8,
            _ => run::PAYLOAD_TYPE,
        }
    }
}

/// One channel of the samples, the highest octet first when `big` says so.
/// `channel` counts from 0. Octets that do not fill a frame are left out.
#[must_use]
pub fn channel_of(bytes: &[u8], format: Format, channel: u16, big: bool) -> Vec<f32> {
    let long = format.coding.octets();
    let at = long * usize::from(channel.min(format.channels - 1));
    bytes
        .chunks_exact(format.frame())
        .map(|frame| {
            match format.coding {
                Coding::Pcmu => return law::from_u(frame[at]),
                Coding::Pcma => return law::from_a(frame[at]),
                _ => {}
            }
            // Into the top of 32 bits, so that every width has the same scale.
            let mut four = [0; 4];
            for (i, octet) in frame[at..at + long].iter().enumerate() {
                four[if big { i } else { long - 1 - i }] = *octet;
            }
            if format.coding == Coding::L8 {
                four[0] ^= 0x80;
            }
            i32::from_be_bytes(four) as f32 / 2_147_483_648.0
        })
        .collect()
}

/// `values` as samples of one channel. Too loud ones are held at full scale.
#[must_use]
pub fn to_octets(values: &[f32], coding: Coding, big: bool) -> Vec<u8> {
    match coding {
        Coding::Pcmu => return values.iter().map(|v| law::to_u(*v)).collect(),
        Coding::Pcma => return values.iter().map(|v| law::to_a(*v)).collect(),
        _ => {}
    }
    let long = coding.octets();
    let full = (1_i64 << (8 * long - 1)) as f32;
    let mut out = Vec::with_capacity(values.len() * long);
    for value in values {
        // Rust's conversion makes 0 of NaN.
        let value = ((value * full).round() as i64).clamp(-(full as i64), full as i64 - 1) as i32;
        let mut four = (value << (32 - 8 * long)).to_be_bytes();
        if coding == Coding::L8 {
            four[0] ^= 0x80;
        }
        if big {
            out.extend(&four[..long]);
        } else {
            out.extend(four[..long].iter().rev());
        }
    }
    out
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

    const LINEAR: [Coding; 3] = [Coding::L8, Coding::L16, Coding::L24];

    #[test]
    fn samples_go_both_ways_in_either_order_and_hold_at_full_scale() {
        for coding in LINEAR {
            let mono = Format::new(coding, 8_000, 1).unwrap();
            let step = 1.0 / (1 << (8 * coding.octets() - 1)) as f32;
            for big in [true, false] {
                let bytes = to_octets(&[0.0, 0.5, -1.0, 2.0, -3.0, f32::NAN], coding, big);
                assert_eq!(bytes.len(), 6 * coding.octets());
                let back = channel_of(&bytes, mono, 0, big);
                assert_eq!(back, [0.0, 0.5, -1.0, 1.0 - step, -1.0, 0.0], "{coding:?}");
            }
        }
    }

    #[test]
    fn samples_have_the_octets_of_the_standards() {
        let of = |values: &[f32], coding| to_octets(values, coding, true);
        // RFC 3551: an offset of 128, the most negative is zero.
        assert_eq!(of(&[-1.0, 0.0, 0.5, 1.0], Coding::L8), [0, 128, 192, 255]);
        // Two's complement, the highest octet first.
        assert_eq!(of(&[0.5, -0.5], Coding::L16), [0x40, 0, 0xC0, 0]);
        // RFC 3190: packed one behind the other.
        let small = 1.0 / 8_388_608.0;
        assert_eq!(
            of(&[0.5, small, -small], Coding::L24),
            [0x40, 0, 0, 0, 0, 1, 0xFF, 0xFF, 0xFF]
        );
        assert_eq!(to_octets(&[small], Coding::L24, false), [1, 0, 0]);
    }

    #[test]
    fn the_two_laws_take_one_octet_and_have_their_own_payload_types() {
        for (coding, kind, octets) in [
            (Coding::Pcmu, 0, [0xFF, 0x80, 0x00]),
            (Coding::Pcma, 8, [0xD5, 0xAA, 0x2A]),
        ] {
            let stereo = Format::new(coding, 8_000, 2).unwrap();
            let mono = Format::new(coding, 8_000, 1).unwrap();
            assert_eq!((mono.payload_type(), stereo.payload_type()), (kind, 96));
            assert_eq!(to_octets(&[0.0, 1.0, -1.0], coding, true), octets);
            let left = channel_of(&octets, stereo, 0, true);
            assert_eq!(left.len(), 1);
            assert!(left[0].abs() < 0.001);
            assert!(channel_of(&octets, stereo, 1, true)[0] > 0.95);
        }
    }

    #[test]
    fn one_channel_is_taken_and_a_part_of_a_frame_is_left_out() {
        for coding in LINEAR {
            let stereo = Format::new(coding, 48_000, 2).unwrap();
            let bytes = to_octets(&[0.25, -0.25, 0.5, -0.5, 0.75], coding, true);
            assert_eq!(channel_of(&bytes, stereo, 0, true), [0.25, 0.5]);
            assert_eq!(channel_of(&bytes, stereo, 1, true), [-0.25, -0.5]);
        }
    }

    #[test]
    fn odd_formats_are_refused() {
        assert!(Format::new(Coding::L16, 0, 1).is_err());
        assert!(Format::new(Coding::L16, 48_000, 0).is_err());
        assert!(Format::new(Coding::L16, 48_000, 9).is_err());
        assert_eq!("l24".parse(), Ok(Coding::L24));
        assert_eq!("pcmu".parse(), Ok(Coding::Pcmu));
        assert!("G722".parse::<Coding>().is_err());
    }
}
