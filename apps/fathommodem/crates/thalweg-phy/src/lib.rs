// SPDX-License-Identifier: GPL-2.0-or-later

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Adaptive OFDM physical layer.
//!
//! Three occupied bandwidths are planned, about 500 Hz, 2300 Hz, and
//! 2800 Hz, plus a robust low-SNR profile. The layer will send pilots,
//! estimate a fading channel, limit PAPR, and track carrier offset and
//! drift. Framing and modulation are not implemented yet. The widest
//! profile stays at the 2.8 kHz occupied-bandwidth limit.

/// Nominal occupied bandwidths, narrow to wide, in hertz.
pub const OCCUPIED_BANDWIDTHS_HZ: [u32; 3] = [500, 2300, 2800];

/// Occupied-bandwidth ceiling, in hertz.
pub const MAX_OCCUPIED_BANDWIDTH_HZ: u32 = 2800;

#[cfg(test)]
mod tests {
    use super::{MAX_OCCUPIED_BANDWIDTH_HZ, OCCUPIED_BANDWIDTHS_HZ};

    #[test]
    fn occupied_bandwidths_stay_within_the_cap() {
        assert_eq!(OCCUPIED_BANDWIDTHS_HZ.len(), 3);
        let mut previous = 0;
        for hz in OCCUPIED_BANDWIDTHS_HZ {
            assert!(hz > previous);
            assert!(hz <= MAX_OCCUPIED_BANDWIDTH_HZ);
            previous = hz;
        }
        assert_eq!(
            OCCUPIED_BANDWIDTHS_HZ[OCCUPIED_BANDWIDTHS_HZ.len() - 1],
            MAX_OCCUPIED_BANDWIDTH_HZ
        );
    }
}
