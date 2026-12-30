// SPDX-License-Identifier: GPL-2.0-or-later

//! Known symbols shared by the transmitter and the receiver.

use alloc::vec::Vec;
use core::f32::consts::{FRAC_1_SQRT_2, PI};

use fathommodem_dsp::Complex32;

use crate::pn::{self, PERIOD};
use crate::profile::Profile;

/// Known values of one profile.
#[derive(Clone, Debug)]
pub(crate) struct Known {
    pn: [bool; PERIOD],
    /// Synchronisation preamble, per carrier. Only carriers with an even
    /// offset from the centre are used, so the waveform repeats every
    /// half FFT length. Their phases follow a quadratic law, which keeps
    /// the peak-to-average ratio low.
    pub sync: Vec<Complex32>,
    /// Reference symbol, QPSK on every carrier.
    pub reference: Vec<Complex32>,
    pilots: usize,
}

impl Known {
    pub fn new(profile: &Profile) -> Self {
        let pn = pn::sequence();
        let used = (0..profile.carriers)
            .filter(|&i| profile.carrier_offset(i) % 2 == 0)
            .count();
        let amplitude = libm::sqrtf(profile.carriers as f32 / used as f32);
        let mut j = 0usize;
        let sync = (0..profile.carriers)
            .map(|i| {
                if profile.carrier_offset(i) % 2 != 0 {
                    return Complex32::ZERO;
                }
                let phase = PI * (j * j) as f32 / used as f32;
                j += 1;
                Complex32::from_angle(phase).scale(amplitude)
            })
            .collect();
        let reference = (0..profile.carriers)
            .map(|i| {
                let at = |k: usize| pn[(profile.reference_offset + k) % PERIOD];
                let re = if at(2 * i) {
                    -FRAC_1_SQRT_2
                } else {
                    FRAC_1_SQRT_2
                };
                let im = if at(2 * i + 1) {
                    -FRAC_1_SQRT_2
                } else {
                    FRAC_1_SQRT_2
                };
                Complex32::new(re, im)
            })
            .collect();
        Self {
            pn,
            sync,
            reference,
            pilots: profile.pilots(),
        }
    }

    /// Whitening bit `index` of the header.
    pub fn header_whitening(&self, index: usize) -> bool {
        self.pn[(pn::HEADER_OFFSET + index) % PERIOD]
    }

    /// Whitening bit `index` of the payload.
    pub fn payload_whitening(&self, index: usize) -> bool {
        self.pn[(pn::PAYLOAD_OFFSET + index) % PERIOD]
    }

    /// Value of pilot number `pilot` in symbol `symbol`, counting the
    /// reference symbol as symbol 0. `carrier` is the pilot's carrier.
    pub fn pilot(&self, symbol: usize, pilot: usize, carrier: usize) -> Complex32 {
        if symbol == 0 {
            return self.reference[carrier];
        }
        let bit = self.pn[(pn::PILOT_OFFSET + symbol * self.pilots + pilot) % PERIOD];
        Complex32::new(if bit { -1.0 } else { 1.0 }, 0.0)
    }
}
