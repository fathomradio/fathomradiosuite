// SPDX-License-Identifier: GPL-2.0-or-later

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Adaptive OFDM physical layer.
//!
//! Four profiles are implemented. The 2300 Hz profile has 73 carriers
//! 31.25 Hz apart around 1500 Hz, 32 ms symbols with a 5 ms cyclic
//! prefix, BPSK to 64-QAM, 1459 to 8757 bit/s before coding. The robust
//! profile uses the same carriers with a preamble twice as long, eight
//! header symbols that send the coded header four times on different
//! carriers, and three increments of extra parity after every codeword
//! (see [`Profile::ROBUST_2300`]). The 500 Hz profile has 31 carriers
//! 15.625 Hz apart and 64 ms symbols (see [`Profile::NARROW_500`]), and
//! the 2800 Hz profile 87 carriers 31.25 Hz apart around 1625 Hz (see
//! [`Profile::WIDE_2800`]).
//!
//! A frame on the air is:
//!
//! 1. a synchronisation preamble of identical periods (16 ms, or 32 ms
//!    in the 500 Hz profile), for
//!    detection, coarse timing and the fractional frequency offset;
//! 2. a reference symbol of known QPSK on every carrier, for timing,
//!    the whole frequency offset and the first channel estimate;
//! 3. header symbols carrying the [`FrameHeader`] in BPSK, protected by
//!    a rate 1/2 convolutional code;
//! 4. the payload symbols, with a pilot on every fourth carrier (every
//!    sixth in the 500 Hz profile) and the band edges;
//! 5. a short silence.
//!
//! The profile sets the number of preamble periods and header symbols.
//!
//! [`Transmitter`] builds frames and [`Receiver`] finds and demodulates
//! them from a stream of audio, giving log-likelihood ratios for the
//! FEC decoder. Both are `no_std`, single-threaded and deterministic.
//! Both handle every profile that shares the carriers of the one they
//! were made for, so one receiver hears frames of the 2300 Hz and the
//! robust profiles alike. Profiles with other carriers need a
//! [`Receiver`] each on the same audio, one per entry of
//! [`ProfileId::carrier_sets`]; the threaded runtime runs them side by
//! side for automatic mode detection.

extern crate alloc;

mod chest;
mod clock;
mod conv;
pub mod error;
mod frontend;
pub mod header;
pub mod modulation;
mod notch;
pub mod pn;
pub mod profile;
pub mod rx;
mod symbols;
pub mod tx;

pub use error::PhyError;
pub use header::{FrameHeader, FrameType, SESSION_VERSION, VERSION};
pub use modulation::Modulation;
pub use profile::{Profile, ProfileId, AUDIO_RATE};
pub use rx::{Receiver, RxFrame};
pub use tx::{PaprControl, PaprStats, Transmitter};

/// Nominal occupied bandwidths, narrow to wide, in hertz.
pub const OCCUPIED_BANDWIDTHS_HZ: [u32; 3] = [500, 2300, 2800];

/// Occupied-bandwidth ceiling, in hertz.
pub const MAX_OCCUPIED_BANDWIDTH_HZ: u32 = 2800;

#[cfg(test)]
mod tests;
