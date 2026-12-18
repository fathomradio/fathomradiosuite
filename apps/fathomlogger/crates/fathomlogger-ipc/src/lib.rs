//! Logger endpoint for the shared station bus.
#![forbid(unsafe_code)]
pub use fathom_ipc::{wsjtx, Bus, RigHub, StationLink, SuiteEvent, SuitePeer};

pub fn station() -> std::io::Result<StationLink> {
    fathom_ipc::open(&fathom_ipc::ConnectOptions {
        peer: SuitePeer::FathomLogger,
        client: "fathomlogger".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        ..Default::default()
    })
}
