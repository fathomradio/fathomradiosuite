// SPDX-License-Identifier: GPL-2.0-or-later

//! Stop the station and release the transmitter when the process is told to
//! end: a signal, Ctrl-C or a closed terminal.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

static STOP: AtomicBool = AtomicBool::new(false);

/// Whether the station was asked to stop.
#[must_use]
pub fn stop_requested() -> bool {
    STOP.load(Ordering::SeqCst)
}

/// Release every transmitter this process keyed and stop the station, as the
/// signals do.
pub(crate) fn stop() {
    fathom_rig::shutdown();
    STOP.store(true, Ordering::SeqCst);
}

/// Arm the panic hook, and stop the station when the process is told to end.
///
/// A second call does nothing.
///
/// # Errors
///
/// The system did not take the handler.
pub fn install() -> io::Result<()> {
    fathom_rig::on_stop(|| STOP.store(true, Ordering::SeqCst))
}
