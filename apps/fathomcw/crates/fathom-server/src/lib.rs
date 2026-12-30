//! The native listener: it serves the same web UI, copies audio, and prints
//! cluster spots on a telnet port.

pub mod audio;
pub mod config;
pub mod generate;
pub mod iq_stream;
pub mod learn;
pub mod live;
pub mod memory;
pub mod paired;
pub mod practice;
pub mod radio_iq;
pub mod recent;
pub mod rtl;
pub mod send;
#[cfg(feature = "soapy")]
pub mod soapy;
pub mod spectrum_out;
/// The telnet spot port lives in its own crate so the desktop app can run it too.
pub use fathom_telnet as telnet;
/// Confirmed spots on the suite station bus, shared with the desktop app.
pub use fathomcw_station as station;
