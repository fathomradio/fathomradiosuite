// SPDX-License-Identifier: GPL-2.0-or-later

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! One-to-many broadcast file transfer.
//!
//! The sender emits fountain-coded packets. A receiver rebuilds the file
//! from any subset and does not request a missing block. The fountain
//! code is an in-house code over GF(256). A payload may be compressed
//! with zstd, and a packet may carry an ed25519 signature so the receiver
//! can check authenticity. A signature is not encryption. This crate
//! currently defines the packet header only.

mod header;

pub use header::{HeaderError, HeaderFlags, PacketHeader, HEADER_LEN, MAGIC, VERSION};
