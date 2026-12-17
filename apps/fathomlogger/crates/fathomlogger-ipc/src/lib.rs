//! Local suite bus and the WSJT-X UDP codec.
//!
//! FathomCW, FathomDigital, FathomModem, and FathomLogger publish rig state and
//! logged QSOs here. A third-party program that speaks the WSJT-X datagram
//! protocol is decoded by [`wsjtx`] and turned into the same events by the shell.

#![forbid(unsafe_code)]

mod bus;
pub mod wsjtx;

pub use bus::{from_json, to_json, IpcError, LocalBus, RigHub, RigSnapshot, SuiteEvent, SuitePeer};
