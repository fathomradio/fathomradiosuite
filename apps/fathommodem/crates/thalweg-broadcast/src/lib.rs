// SPDX-License-Identifier: GPL-2.0-or-later

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! One-to-many broadcast file transfer.
//!
//! The sender emits fountain-coded packets. A receiver rebuilds the file
//! from any large enough subset and never asks for a missing packet, so
//! any number of stations can receive one transmission, each with its
//! own losses, and a station that tunes in late still gets the file.
//!
//! - [`data`]: the transfer data. A file, its name, and the sending
//!   station's callsign, optionally compressed with zstd and optionally
//!   signed with ed25519. A signature proves who sent the file; it is
//!   not encryption, and nothing is ever encrypted.
//! - [`fountain`]: a systematic random linear fountain code over
//!   GF(256), arithmetic in [`gf256`].
//! - [`PacketHeader`]: 28 bytes that identify the
//!   transfer and the encoding symbol, protected by a CRC-16.
//! - [`transfer`]: turning transfer data into packets, and packets from
//!   any number of transfers back into files.
//! - [`units`]: packets carried in fixed-size units, such as the
//!   information bytes of FEC codewords, where a damaged unit loses only
//!   its own packet.
//!
//! The crate is `no_std` and needs only `alloc`. Everything in it is
//! single-threaded and deterministic: the same packets give the same
//! result in any run. Decoding several blocks or transfers side by side
//! is left to the caller; each [`fountain::BlockDecoder`] is
//! independent.

extern crate alloc;

pub mod data;
pub mod fountain;
pub mod gf256;
mod header;
pub mod transfer;
pub mod units;

pub use data::{build, parse, BuildOptions, DataError, ReceivedFile, SignatureStatus, SigningKey};
pub use header::{HeaderError, HeaderFlags, PacketHeader, HEADER_LEN, MAGIC, VERSION};
pub use transfer::{Completed, Packet, PacketError, Receiver, Sender};
