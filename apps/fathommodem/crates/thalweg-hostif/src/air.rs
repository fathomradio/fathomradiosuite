// SPDX-License-Identifier: GPL-2.0-or-later

//! What the stations of a server send over: the simulated channel or a
//! radio.

use crate::engine::Engine;

/// Calls the server's modem thread.
pub type Waker = Box<dyn Fn() + Send + Sync>;

/// Stations and the medium between them, run by the server's modem
/// thread against a clock in milliseconds.
pub trait Air: Send {
    /// Stations.
    fn len(&self) -> usize;

    /// Whether there are no stations.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Station `i`.
    fn engine(&self, i: usize) -> &Engine;

    /// Station `i`, to make requests.
    fn engine_mut(&mut self, i: usize) -> &mut Engine;

    /// The next time anything is due, if anything is. Something that
    /// happens on its own, such as an over heard on a radio, calls the
    /// waker instead.
    fn next_due(&self) -> Option<u64>;

    /// Run everything due up to `until`.
    fn advance(&mut self, until: u64);

    /// Take the function that wakes the modem thread, for things that
    /// happen on their own.
    fn set_waker(&mut self, _waker: Waker) {}

    /// Lines to log since the last call, each marked important (always
    /// shown) or not (shown when the server logs).
    fn take_log(&mut self) -> Vec<(bool, String)> {
        Vec::new()
    }
}

impl Air for crate::simnet::SimNet {
    fn len(&self) -> usize {
        Self::len(self)
    }

    fn engine(&self, i: usize) -> &Engine {
        Self::engine(self, i)
    }

    fn engine_mut(&mut self, i: usize) -> &mut Engine {
        Self::engine_mut(self, i)
    }

    fn next_due(&self) -> Option<u64> {
        Self::next_due(self)
    }

    fn advance(&mut self, until: u64) {
        Self::advance(self, until);
    }
}
