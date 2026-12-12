// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! Channel simulator and measurement harness.
//!
//! Planned channels are AWGN, the Watterson model at good, moderate, and
//! poor severity, frequency drift, and QRM. The harness will report
//! bit-error rate and throughput. Tests in this crate must never key a
//! transmitter. AWGN is implemented. The other models are not.

pub mod awgn;

pub use awgn::{AwgnChannel, ChannelError};
