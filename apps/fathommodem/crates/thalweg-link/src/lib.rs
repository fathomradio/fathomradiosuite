// SPDX-License-Identifier: GPL-2.0-or-later

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Sessions, acknowledgements, and rate control.
//!
//! A connected transfer uses ARQ with incremental redundancy, a rate
//! adaptation loop, and a session handshake. Station identification is
//! sent in plain text on every session. The state machine is not
//! implemented yet.

#[cfg(test)]
mod tests {
    #[test]
    fn package_name_is_stable() {
        assert_eq!(env!("CARGO_PKG_NAME"), "thalweg-link");
    }
}
