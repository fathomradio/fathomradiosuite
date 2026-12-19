// SPDX-License-Identifier: MIT

#![deny(unsafe_code)]

//! Radio control and push-to-talk for the Fathom suite.
//!
//! Transports are rigctld, a Kenwood CAT stream, a dynamically loaded
//! Hamlib, and an XML-RPC CAT server. Hamlib is LGPL and is never vendored:
//! it is loaded with `dlopen` when the operator asks, or the process talks
//! to a separate `rigctld`. Managed `rigctld` is off unless
//! [`Backend::ManagedRigctld`] is selected, and it binds `127.0.0.1` only.
//!
//! A new client is a passive receiver. Passive receive reads the dial and
//! the mode. It does not send PTT and it does not send the rigctl `t`
//! command. Transmit is an explicit [`rigctld::Client::arm_transmit`] (or
//! the same on the other transports) and then a [`ptt::PttSwitch`].
//!
//! [`open`] returns [`Link::Standalone`] when no radio is configured or the
//! radio cannot be reached, so the receiver keeps running. A non-loopback
//! address is an error: CAT stays on loopback.
//!
//! [`install_tx_release`] arms the panic hook and, on Unix, SIGINT and
//! SIGTERM. Those paths call [`shutdown`], which unkeys every transmitter
//! and stops every `rigctld` this process started.

use std::io;
use std::net::SocketAddr;
use std::time::Duration;

pub mod hamlib;
pub mod kenwood;
pub mod models;
/// Experimental native FathomRig sessions for the station owner.
#[cfg(feature = "native")]
pub mod native;
pub mod ptt;
pub mod qsy;
pub mod rigctld;
mod signal;
pub mod xmlrpc;

pub use hamlib::{DynamicHamlib, HamlibOptions};
pub use kenwood::Kenwood;
pub use models::{list_models, parse_model_list, search_models, RigModel};
pub use ptt::{release_all, KeyGuard, Ptt, PttSwitch};
pub use qsy::{qsy_radio, QsyDone, QsyRadio, BAND_MEMORY_SETTLE};
pub use rigctld::{Client as RigctldClient, Managed, RigctldConfig};
pub use signal::install_tx_release;
pub use xmlrpc::XmlRpcCat;

/// Time allowed to connect to a CAT socket.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
/// Time allowed for one CAT exchange.
pub const IO_TIMEOUT: Duration = Duration::from_secs(4);

/// How to reach the radio. The default backend is [`Backend::None`].
#[derive(Clone, Debug)]
pub enum Backend {
    /// No radio. [`open`] returns [`Link::Standalone`].
    None,
    /// An already running rigctld on loopback.
    Rigctld {
        /// Loopback address, usually `127.0.0.1:4532`.
        addr: SocketAddr,
    },
    /// Start rigctld, or use one that already answers on its port.
    /// This is off unless the operator selects it.
    ManagedRigctld(RigctldConfig),
    /// Kenwood CAT over a loopback TCP port.
    Kenwood {
        /// Loopback address of the CAT socket.
        addr: SocketAddr,
    },
    /// XML-RPC CAT over a loopback TCP port.
    XmlRpc {
        /// Loopback address of the XML-RPC server.
        addr: SocketAddr,
    },
    /// Load libhamlib at runtime. If that fails, [`open`] stands alone
    /// and the reason names `rigctld` as the other path.
    Hamlib(HamlibOptions),
}

/// What [`open`] was asked to do.
#[derive(Clone, Debug)]
pub struct RigOptions {
    /// When true (the default), PTT and the rigctl `t` command are refused.
    pub passive_rx: bool,
    /// Which transport to use. [`Backend::None`] by default.
    pub backend: Backend,
}

impl Default for RigOptions {
    fn default() -> Self {
        Self {
            passive_rx: true,
            backend: Backend::None,
        }
    }
}

/// A radio connection, or a receiver with no rig control.
pub enum Link {
    /// Rig control is not in use. The reason is safe to show the operator.
    Standalone {
        /// Why the radio was not opened.
        reason: String,
    },
    /// A rigctld client. `managed` is set when this process started the daemon.
    Rigctld {
        /// The NET rigctl client.
        client: rigctld::Client,
        /// The child, when this process started rigctld.
        managed: Option<Managed>,
    },
    /// Kenwood CAT.
    Kenwood(Kenwood),
    /// XML-RPC CAT.
    XmlRpc(XmlRpcCat),
    /// A dynamically loaded Hamlib.
    Hamlib(DynamicHamlib),
}

/// Refuse any address that is not loopback.
///
/// # Errors
///
/// `addr` is not a loopback address.
pub fn require_loopback(addr: SocketAddr) -> io::Result<()> {
    if addr.ip().is_loopback() {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{addr} is not loopback; CAT stays on 127.0.0.1"),
        ))
    }
}

/// Open the radio described by `options`.
///
/// A missing radio becomes [`Link::Standalone`]. A non-loopback address is
/// returned as an error and nothing is contacted.
///
/// # Errors
///
/// The configured address is not loopback.
pub fn open(options: &RigOptions) -> io::Result<Link> {
    match &options.backend {
        Backend::None => Ok(Link::Standalone {
            reason: "no radio configured".into(),
        }),
        Backend::Rigctld { addr } => {
            require_loopback(*addr)?;
            match rigctld::Client::connect(*addr) {
                Ok(client) => Ok(Link::Rigctld {
                    client: finish_client(client, options.passive_rx),
                    managed: None,
                }),
                Err(err) => Ok(Link::Standalone {
                    reason: err.to_string(),
                }),
            }
        }
        Backend::ManagedRigctld(config) => match Managed::start(config, Duration::from_secs(3)) {
            Ok(managed) => match rigctld::Client::connect(managed.addr()) {
                Ok(client) => Ok(Link::Rigctld {
                    client: finish_client(client, options.passive_rx),
                    managed: Some(managed),
                }),
                Err(err) => Ok(Link::Standalone {
                    reason: err.to_string(),
                }),
            },
            Err(reason) => Ok(Link::Standalone { reason }),
        },
        Backend::Kenwood { addr } => {
            require_loopback(*addr)?;
            match Kenwood::connect(*addr) {
                Ok(mut radio) => {
                    radio.set_passive_rx(options.passive_rx);
                    Ok(Link::Kenwood(radio))
                }
                Err(err) => Ok(Link::Standalone {
                    reason: err.to_string(),
                }),
            }
        }
        Backend::XmlRpc { addr } => {
            require_loopback(*addr)?;
            match XmlRpcCat::connect(*addr) {
                Ok(mut radio) => {
                    radio.set_passive_rx(options.passive_rx);
                    Ok(Link::XmlRpc(radio))
                }
                Err(err) => Ok(Link::Standalone {
                    reason: err.to_string(),
                }),
            }
        }
        Backend::Hamlib(opts) => match DynamicHamlib::open(opts) {
            Ok(mut radio) => {
                radio.set_passive_rx(options.passive_rx);
                Ok(Link::Hamlib(radio))
            }
            Err(reason) => Ok(Link::Standalone { reason }),
        },
    }
}

fn finish_client(mut client: rigctld::Client, passive_rx: bool) -> rigctld::Client {
    client.set_passive_rx(passive_rx);
    client
}

/// Unkey every transmitter and stop every rigctld this process started.
pub fn shutdown() {
    ptt::release_all();
    rigctld::stop_all();
}

/// Call [`shutdown`] from the panic hook, then run the previous hook.
pub fn release_on_panic() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        ptt::release_all();
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_opens_standalone_and_does_not_spawn() {
        match open(&RigOptions::default()).unwrap() {
            Link::Standalone { reason } => assert!(reason.contains("no radio"), "{reason}"),
            Link::Rigctld { .. } | Link::Kenwood(_) | Link::XmlRpc(_) | Link::Hamlib(_) => {
                panic!("a default open must not touch a radio")
            }
        }
    }

    #[test]
    fn a_missing_rigctld_falls_back_and_a_public_address_is_refused() {
        let port = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            drop(listener);
            port
        };
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let options = RigOptions {
            passive_rx: true,
            backend: Backend::Rigctld { addr },
        };
        assert!(matches!(open(&options).unwrap(), Link::Standalone { .. }));

        let public = "192.0.2.1:4532".parse().unwrap();
        let options = RigOptions {
            passive_rx: true,
            backend: Backend::Rigctld { addr: public },
        };
        assert!(open(&options).is_err());
    }

    #[test]
    fn managed_rigctld_is_not_the_default_path() {
        // A free port, so a rigctld already running on 4532 is not adopted.
        let port = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        let options = RigOptions {
            passive_rx: true,
            backend: Backend::ManagedRigctld(RigctldConfig {
                program: "/bin/sh".into(),
                port,
                ..RigctldConfig::default()
            }),
        };
        match open(&options).unwrap() {
            Link::Standalone { reason } => {
                assert!(
                    reason.contains("not rigctld") || reason.contains("rigctld"),
                    "{reason}"
                );
            }
            Link::Rigctld { .. } => panic!("/bin/sh must not be started"),
            Link::Kenwood(_) | Link::XmlRpc(_) | Link::Hamlib(_) => {
                panic!("wrong transport")
            }
        }
    }
}
