//! Winlink messages: the B2F format, a session with a gateway, and the
//! messages kept on this computer.
//!
//! - [`message`] and [`lzhuf`] make and read what goes over the air.
//! - [`session`] is one exchange, over any [`wire::Pipe`].
//! - [`ways`] opens a connection: over the internet, by packet radio, or
//!   through `FathomModem`.
//! - [`book`] keeps the messages, and [`desk`] serves a window.
//!
//! Nothing connects or keys a radio by itself. The internet stays off until
//! the operator turns it on. The password is used for one session and is not
//! saved.

#![forbid(unsafe_code)]

pub mod book;
pub mod desk;
mod login;
pub mod lzhuf;
pub mod message;
pub mod session;
pub mod ways;
pub mod wire;
mod words;
