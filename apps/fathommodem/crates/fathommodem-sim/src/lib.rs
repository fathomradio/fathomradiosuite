// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! Channel simulator and measurement harness.
//!
//! The channel models are AWGN, the two-path Watterson fading model at
//! good, moderate, and poor severity, frequency offset with linear drift,
//! a sample clock offset between the sound cards, and QRM from steady or keyed carriers. [`Channel`] chains them for
//! real audio samples. The harness in [`harness`] measures bit-error
//! rate, frame-error rate, and throughput for any [`Modem`]. Nothing in
//! this crate touches a radio.

pub mod awgn;
pub mod channel;
pub mod clock;
mod complex;
mod error;
pub mod harness;
mod hilbert;
pub mod qrm;
mod rng;
pub mod shift;
pub mod watterson;

pub use awgn::{AwgnChannel, ChannelError};
pub use channel::{Channel, ChannelConfig};
pub use clock::SampleClock;
pub use complex::Complex;
pub use error::SimError;
pub use harness::{
    measure, prepare, score, Burst, FskReceiver, FskSoftReceiver, Measurement, Modem, ReferenceFsk,
    StreamReceiver, StreamingModem, Trial,
};
pub use hilbert::AnalyticSignal;
pub use qrm::{Interferer, Keying, Qrm};
pub use shift::FrequencyShift;
pub use watterson::{FadingParams, Profile, WattersonChannel};
