//! Radio control and modem endpoints.
//!
//! [`Cat`] is the rig surface. The scaffold ships [`MemoryRig`] so the rest
//! of the workspace can run without hardware. A later transport speaks
//! rigctld, or links Hamlib dynamically. Hamlib is LGPL and is never vendored.
//!
//! [`ModemEndpoint`] is the loopback raw-TCP layout of FathomModem:
//! command `127.0.0.1:8300`, data `:8301`, KISS `:8302`, and the native
//! JSON API `:8303`. [`TncEndpoint`] is a TCP bridge to an external TNC.
//! Closed waveforms (VARA, PACTOR, CLOVER, G-TOR) are only reachable that way.
//! The default KISS address is FathomModem's KISS port, `127.0.0.1:8302`.

#![forbid(unsafe_code)]

mod cat;
mod modem;
mod tnc;

pub use cat::{Cat, DialHz, Emission, MemoryRig};
pub use modem::ModemEndpoint;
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
}
