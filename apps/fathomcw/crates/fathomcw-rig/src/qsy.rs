//! Moving a CAT radio so a station lands on the sidetone.
//!
//! The logic lives in `fathom_rig::qsy`, shared with the station daemon:
//! after a band change it keeps reading the mode for up to about two
//! seconds, and sets the dial again when the radio's band memory or a late
//! mode report moved it. This wrapper adds the log line FathomCW keeps.

use std::time::Duration;

pub use fathom_rig::qsy::{QsyDone, QsyRadio, BAND_MEMORY_SETTLE};

/// Set the dial `dial_for(mode)` returns for the radio's mode, as
/// [`fathom_rig::qsy_radio`] does, and log when it was set again.
pub fn qsy_radio(
    radio: &impl QsyRadio,
    dial_for: impl Fn(Option<&str>) -> Result<f64, String>,
    settle: Duration,
) -> Result<QsyDone, String> {
    let done = fathom_rig::qsy_radio(radio, dial_for, settle)?;
    if done.set_again {
        log::info!(
            "QSY: radio changed to {} after the move; dial set again to {:.0} Hz",
            done.mode.as_deref().unwrap_or("?"),
            done.dial_hz
        );
    }
    Ok(done)
}
