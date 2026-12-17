//! Radio control and modem endpoints.
//!
//! [`Cat`] is the rig surface. The scaffold ships [`MemoryRig`] so the rest
//! of the workspace can run without hardware. A later transport speaks
//! rigctld, or links Hamlib dynamically. Hamlib is LGPL and is never vendored.
//!
//! [`ModemEndpoint`] is the loopback HTTP origin of FathomModem.
//! [`TncEndpoint`] is a TCP bridge to an external TNC. Closed waveforms
//! (VARA, PACTOR, CLOVER, G-TOR) are only reachable that way.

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
