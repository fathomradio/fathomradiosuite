// SPDX-License-Identifier: GPL-2.0-or-later

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Forward error correction and interleaving.
//!
//! The modem will use an LDPC code and interleave coded bits across time
//! and frequency so a fade does not erase a whole codeword. The link
//! layer's incremental redundancy is built from the same code. No encoder
//! or decoder is implemented yet.

#[cfg(test)]
mod tests {
    #[test]
    fn package_name_is_stable() {
        assert_eq!(env!("CARGO_PKG_NAME"), "thalweg-fec");
    }
}
