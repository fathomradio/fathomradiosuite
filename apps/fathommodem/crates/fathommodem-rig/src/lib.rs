// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! Radio control and push-to-talk.
//!
//! The transports and the push-to-talk rules are the suite's shared
//! `fathom-rig`, re-exported here. FathomModem talks to radios through
//! Hamlib's `rigctld`, over its NET rigctl text protocol on TCP.
//! [`rigctld::Client`] is that connection; [`rigctld::Managed`] starts a
//! `rigctld` for the operator's radio model and port and stops it again.
//! Hamlib stays a separate program, so nothing here links it.
//!
//! A new [`rigctld::Client`] is a passive receiver: it reads the dial and
//! the mode, and it refuses `T` and the `t` query until
//! [`rigctld::Client::arm_transmit`]. [`ptt::RigctldPtt`] arms its own
//! client.
//!
//! # Push-to-talk
//!
//! [`ptt::Ptt`] is one way of keying the transmitter: through rigctld,
//! through the `fathom-stationd` transmit lease ([`station`]), or not at
//! all, for radios keyed by VOX. Every key goes through a
//! [`ptt::PttSwitch`], which makes sure the transmitter is let go:
//!
//! - when the [`ptt::KeyGuard`] that keyed it is dropped, also while a
//!   panic unwinds;
//! - after a longest time on the air, by a watchdog thread, whatever the
//!   rest of the program is doing;
//! - on [`shutdown`], which the program calls from its panic hook and
//!   its Ctrl-C and termination handlers;
//! - when the switch is made, in case an earlier run left it keyed.
//!
//! Tests use [`ptt::FakePtt`], a fake rigctld on a loopback port, and an
//! in-process station, and never key a radio.

pub use fathom_rig::{ptt, release_on_panic, rigctld, shutdown, CONNECT_TIMEOUT, IO_TIMEOUT};

pub mod station;
