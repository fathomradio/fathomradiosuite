//! Radio control and modem endpoints.
//!
//! [`Cat`] is the rig surface. [`MemoryRig`] lets the rest of the workspace
//! run without hardware. [`RigLink`] is the real radio, through the shared
//! `fathom-rig` transports (rigctld, Kenwood CAT, XML-RPC CAT, and a
//! dynamically loaded Hamlib). Hamlib is LGPL and is never vendored.
//! [`RigLink`] starts passive. Keying needs a switch from
//! [`transmit_switch`], which uses the `fathom-stationd` transmit lease
//! when the station is running.
//!
//! [`ModemEndpoint`] is the loopback raw-TCP layout of FathomModem:
//! command `127.0.0.1:8300`, data `:8301`, KISS `:8302`, and the native
//! JSON API `:8303`. [`TncEndpoint`] is a TCP bridge to an external TNC.
//! Closed waveforms (VARA, PACTOR, CLOVER, G-TOR) are only reachable that way.
//! The default KISS address is FathomModem's KISS port, `127.0.0.1:8302`.

#![forbid(unsafe_code)]

mod cat;
mod modem;
mod station;
mod tnc;

pub use fathom_rig::{install_tx_release, Link, PttSwitch};

pub use cat::{Cat, DialHz, Emission, MemoryRig};
pub use fathom_client::default_addr;
pub use modem::ModemEndpoint;
pub use station::{identity, station, transmit_switch, RigLink};
pub use tnc::{default_kiss, TncEndpoint, TncKind};

use thiserror::Error;

/// A rig or endpoint setting was rejected.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum RigError {
    #[error("dial frequency must be above zero")]
    Dial,
    #[error("refusing non-loopback address {0}")]
    NotLoopback(String),
    #[error("could not parse address {0}")]
    Address(String),
    #[error("rig control is off: {0}")]
    Standalone(String),
    #[error("the radio reported a mode this app does not use: {0}")]
    Mode(String),
    #[error("radio control failed: {0}")]
    Cat(String),
    #[error("passive receive: transmit is not armed")]
    Passive,
    #[error("no transmitter: the station is not running and no rigctld is configured")]
    NoTransmitter,
    #[error("{0}")]
    Denied(String),
}
