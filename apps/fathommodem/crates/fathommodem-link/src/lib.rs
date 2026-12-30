// SPDX-License-Identifier: GPL-2.0-or-later

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Connected sessions: handshake, ARQ with soft combining, rate
//! adaptation and station identification.
//!
//! - [`Station`] is one end of a session, a state machine driven by a
//!   millisecond clock. See the station module for the protocol.
//! - [`message`] defines what each codeword carries.
//! - [`mode`] holds the ladder of data modes and the rate adaptation
//!   rule.
//! - [`datagram`] is the unacknowledged one-frame message every station
//!   hears.
//! - [`codec`] turns messages into PHY frames and back, and defines the
//!   [`CodewordDecoder`] interface through which the threaded runtime
//!   can decode on several cores.
//!
//! Callsigns go out as ASCII in every handshake message and in
//! identification messages during long sessions. Nothing is encrypted.
//! The crate is `no_std`, single-threaded and deterministic: the same
//! frames in give the same frames and events out.

extern crate alloc;

pub mod callsign;
pub mod checkpoint;
pub mod codec;
mod crc;
pub mod datagram;
pub mod error;
pub mod exchange;
pub mod message;
pub mod mode;
pub mod ranges;
pub mod record;
pub mod station;

pub use callsign::Callsign;
pub use checkpoint::{Checkpoint, SessionMark};
pub use codec::{CodewordDecoder, LocalDecoder, OverKind, Transmission, TxFrame};
pub use datagram::{Datagram, DATAGRAM_OVERHEAD};
pub use error::LinkError;
pub use message::{Ack, Message};
pub use mode::{Mode, CONTROL, MODES, TOP_MODE};
pub use station::{Event, FailReason, LinkStats, Station, StationConfig};

#[cfg(test)]
mod tests;
