//! Types shared by every FathomDigital crate.
//!
//! Modes implement [`ModeDecoder`] and [`ModeEncoder`]. Audio crosses threads
//! through [`AudioRingBuffer`]. A waterfall column is a [`WaterfallFrame`].

#![forbid(unsafe_code)]

mod audio;
mod error;
mod folder;
pub mod forms;
pub mod macros;
mod mode;
pub mod store;
mod waterfall;

pub use audio::{AudioRingBuffer, SampleRate};
pub use error::ModeError;
pub use folder::{be_instance, data_dir, instance};
pub use mode::{
    DecodeEvent, ModeDecoder, ModeEncoder, ModeFamily, ModeInfo, ModeRegistry, ModeStatus,
    ModeSummary,
};
pub use waterfall::{quantize_db, PassbandOverlay, WaterfallFrame};

/// Crate version, same as the workspace version.
#[must_use]
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
