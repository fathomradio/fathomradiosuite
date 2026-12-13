// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! Radio control and push-to-talk.
//!
//! Thalweg talks to radios through Hamlib's `rigctld`, over its NET
//! rigctl text protocol on TCP. [`rigctld::Client`] is that connection;
//! [`rigctld::Managed`] starts a `rigctld` for the operator's radio
//! model and port and stops it again. Hamlib stays a separate program,
//! so nothing here links it.
//!
//! # Push-to-talk
//!
//! [`ptt::Ptt`] is one way of keying the transmitter: through rigctld,
//! or not at all, for radios keyed by VOX. Every key goes through a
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
//! Tests use [`ptt::FakePtt`] and a fake rigctld on a loopback port, and
//! never key a radio.

use std::time::Duration;

pub mod ptt;
pub mod rigctld;

/// Time allowed to connect to rigctld.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
/// Time allowed for rigctld to answer one command. A radio behind it
/// can take several of Hamlib's retries to answer.
pub const IO_TIMEOUT: Duration = Duration::from_secs(4);

/// Let go of every transmitter and stop every rigctld this process
/// started. Safe to call from any thread, more than once, and while
/// other threads are keying.
pub fn shutdown() {
    ptt::release_all();
    rigctld::stop_all();
}

/// Call [`shutdown`] from the panic hook, then run the hook that was
/// there before.
pub fn release_on_panic() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        ptt::release_all();
        previous(info);
    }));
}
