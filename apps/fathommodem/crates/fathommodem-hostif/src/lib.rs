// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! Interfaces between the modem and other programs.
//!
//! - [`engine::Engine`] is one station as a host program sees it:
//!   sessions, broadcast files and datagrams, requested by the host and
//!   reported back as [`engine::HostEvent`]s.
//! - [`simnet::SimNet`] puts several engines on one simulated HF
//!   channel, through the OFDM PHY, in place of a radio.
//! - [`radionet::RadioNet`] puts one engine on a radio: a sound card and
//!   push-to-talk, through [`fathommodem_rt::radio`].
//! - [`server`] serves each engine on TCP: a command port and a data
//!   port in the two-port layout used by existing HF mail clients
//!   ([`command`]), a KISS port ([`kiss`]), and the native API
//!   ([`native`]), one JSON object per line, for programs that exchange
//!   small messages.
//! - [`saved`] keeps unfinished received broadcasts across restarts.
//! - [`broadcast`] puts broadcast transfers into PHY frames and back.
//!
//! Servers bind to 127.0.0.1 unless the operator explicitly chooses
//! another address. Nothing here reaches the internet or reports
//! anything anywhere. A radio is keyed only by a [`radionet::RadioNet`]
//! the program set up on the operator's request; CAT and PTT go
//! through rigctld, in `fathommodem-rig`.

pub mod air;
pub mod base64;
pub mod broadcast;
pub mod command;
pub mod engine;
pub mod json;
pub mod kiss;
pub mod known_keys;
mod modulator;
pub mod native;
pub mod radionet;
pub mod saved;
pub mod server;
pub mod sessions;
pub mod simnet;
pub mod transfer;

pub use air::Air;
pub use engine::{
    Addressee, Engine, EngineConfig, EngineError, FileOptions, HostEvent, LinkState, Tag,
};
pub use known_keys::{KnownKeys, Signer};
pub use radionet::RadioNet;
pub use simnet::SimNet;
pub use transfer::{Transfer, TransferState};
