// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! Interfaces between the modem and other programs.
//!
//! The TCP host interface is a command port plus a data port, in the
//! style used by existing HF mail clients. It binds to 127.0.0.1 unless
//! the operator explicitly chooses another address. KISS and a native API
//! belong here as well. Radio control uses Hamlib through rigctld.
//! Nothing in this crate opens a socket or keys a radio yet.

#[cfg(test)]
mod tests {
    #[test]
    fn package_name_is_stable() {
        assert_eq!(env!("CARGO_PKG_NAME"), "thalweg-hostif");
    }
}
