// SPDX-License-Identifier: GPL-2.0-or-later

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Forward error correction and interleaving.
//!
//! - [`ldpc`]: quasi-cyclic LDPC codes at rates 1/2, 2/3, 3/4 and 5/6,
//!   in three block lengths, with a linear-time encoder and a layered
//!   min-sum decoder. Each code can add up to three increments of extra
//!   parity for a codeword that failed to decode.
//! - [`interleave`]: spreads coded bits over several codewords and
//!   scrambles their order within each one, so a fade or a burst of
//!   interference does not wipe out a run of bits of one codeword.
//!
//! The crate is `no_std` and needs only `alloc`. Encoders, decoders and
//! interleavers allocate when they are built; encoding, decoding and
//! interleaving do not. Decoding uses 16-bit integer arithmetic, so a
//! given input decodes to the same output, in the same number of
//! iterations, on every target. Running codewords in parallel is left to
//! the caller: each [`ldpc::Decoder`] works on one codeword at a time and
//! holds no shared state.
//!
//! Soft values are log-likelihood ratios, positive for a 0 bit. Bits are
//! packed into bytes most significant bit first.

extern crate alloc;

pub mod error;
pub mod interleave;
pub mod ldpc;

pub use error::FecError;
pub use interleave::Interleaver;
pub use ldpc::{BlockSize, DecodeResult, Decoder, LdpcCode, Rate, MAX_INCREMENTS};

#[cfg(test)]
mod tests {
    #[test]
    fn package_name_is_stable() {
        assert_eq!(env!("CARGO_PKG_NAME"), "fathommodem-fec");
    }
}
