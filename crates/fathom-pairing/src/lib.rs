// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! Accept devices with a one-time code, and talk to them over TLS at one
//! private address.
//!
//! The operator opens a code that works once within ten minutes. A device
//! compares the certificate's fingerprint, sends the code, and is let in only
//! after the operator accepts it. Each device has its own key and can be
//! removed alone. See `docs/gateway-design.md` for the rules and why.
//!
//! [`http::Listener`] serves a [`http::Site`], [`registry::Registry`] knows the
//! devices, and [`client::Client`] is the other end for an app.

pub mod address;
pub mod client;
pub mod http;
pub mod identity;
pub mod nearby;
pub mod registry;
pub mod secret;
pub mod store;
