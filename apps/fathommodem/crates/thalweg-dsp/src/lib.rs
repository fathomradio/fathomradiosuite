// SPDX-License-Identifier: GPL-2.0-or-later

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Baseband numeric helpers for the modem.
//!
//! Filtering, resampling, and transforms used by the physical layer live
//! here. The crate is `no_std`-friendly so the modem core can run where
//! the standard library is not available. The algorithms are not
//! implemented yet.

#[cfg(test)]
mod tests {
    #[test]
    fn package_name_is_stable() {
        assert_eq!(env!("CARGO_PKG_NAME"), "thalweg-dsp");
    }
}
