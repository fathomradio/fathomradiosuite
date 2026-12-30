// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! Receive-only streams of I/Q or audio between programs on one computer.
//!
//! A source runs a [`StreamServer`] on loopback and publishes [`Block`]s.
//! A consumer opens a [`StreamClient`], says which versions, payload and
//! sample rate it can use, and reads [`Event`]s. The exact bytes are in
//! `docs/receive-streams.md`.
//!
//! A client can only choose what it receives. After its request it sends
//! nothing, and the protocol has no message that tunes, keys or controls
//! anything. A server drops a client that keeps talking.
//!
//! A source can have a name, and [`named_streams`] lists those that run.
//!
//! The source never waits. Each client has its own bounded queue; one that
//! falls behind loses its own oldest blocks and is told how many with
//! [`Event::Gap`].

mod client;
mod frame;
mod named;
mod negotiate;
mod server;

pub use client::{StreamClient, StreamError};
pub use frame::{Block, Event, FrameError, MAX_BLOCK_VALUES, MAX_FRAME_BYTES};
pub use named::{
    find_stream, is_stream_name, name_stream, named_streams, streams_dir, Listing, Named,
    MOST_NAMED,
};
pub use negotiate::{
    negotiate, Agreement, Continuity, NegotiationError, Payload, Step, StreamOffer, StreamRequest,
    MAX_QUEUE_BLOCKS, STREAM_VERSIONS,
};
pub use server::{ClientStatus, StreamServer, MAX_CLIENTS};

use std::io;
use std::net::{Ipv4Addr, SocketAddr};

/// The port a source uses unless told another.
pub const DEFAULT_PORT: u16 = 7312;

/// The default loopback address, `127.0.0.1:7312`.
#[must_use]
pub fn default_addr() -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, DEFAULT_PORT))
}

fn require_loopback(addr: SocketAddr) -> io::Result<()> {
    if addr.ip().is_loopback() {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("{addr} is not loopback; receive streams stay on this computer"),
    ))
}
