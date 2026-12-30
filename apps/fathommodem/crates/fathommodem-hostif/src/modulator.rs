// SPDX-License-Identifier: GPL-2.0-or-later

//! Frames of any profile to audio.

use fathommodem_link::TxFrame;
use fathommodem_phy::{PaprControl, Profile, Transmitter};

/// One transmitter for each set of carriers used so far.
#[derive(Default)]
pub(crate) struct Modulator {
    transmitters: Vec<(Profile, Transmitter)>,
}

impl Modulator {
    /// The audio of `frames`, back to back.
    ///
    /// # Panics
    ///
    /// If a frame's bits do not match its header.
    pub(crate) fn over(&mut self, frames: &[TxFrame]) -> Vec<f32> {
        let mut audio = Vec::new();
        for frame in frames {
            let i = lane(
                &mut self.transmitters,
                frame.header.profile.profile(),
                |p| Transmitter::new(p, PaprControl::default()),
            );
            self.transmitters[i]
                .1
                .modulate(&frame.header, &frame.bits, &mut audio)
                .expect("the engine builds valid frames");
        }
        audio
    }
}

/// Index of the entry for the carriers of `profile`, made if missing.
pub(crate) fn lane<T>(
    lanes: &mut Vec<(Profile, T)>,
    profile: Profile,
    make: impl FnOnce(Profile) -> T,
) -> usize {
    lanes
        .iter()
        .position(|(p, _)| p.shares_carriers(&profile))
        .unwrap_or_else(|| {
            lanes.push((profile, make(profile)));
            lanes.len() - 1
        })
}
