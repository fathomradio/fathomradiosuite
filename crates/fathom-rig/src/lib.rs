// SPDX-License-Identifier: GPL-2.0-or-later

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
//! [`Link::read`] and [`Link::tune`] read and move any open radio the same
//! way. [`CatWatch`] polls one on its own thread for apps that show the dial.
//!
//! [`install_tx_release`] and [`on_stop`] arm the panic hook and what tells
//! the process to end: signals, Ctrl-C and a closed terminal. Those paths call
//! [`shutdown`], which unkeys every transmitter and stops every `rigctld` this
//! process started.

use std::io;
use std::net::SocketAddr;
use std::time::Duration;

pub mod ampctld;
mod ctl;
pub mod hamlib;
/// An Icom radio on the network.
#[cfg(feature = "serial")]
pub mod icomnet;
pub mod kenwood;
mod leftover;
pub mod link;
pub mod manager;
pub mod models;
/// Experimental native FathomRig sessions for the station owner.
#[cfg(feature = "native")]
pub mod native;
#[cfg(feature = "serial")]
pub mod port;
pub mod pstrotator;
pub mod ptt;
pub mod qsy;
pub mod rigctld;
/// Rotators on a serial port, without a rotctld.
#[cfg(feature = "serial")]
pub mod rotator;
pub mod rotctld;
mod signal;
pub mod watch;
pub mod xmlrpc;

pub use hamlib::{DynamicHamlib, HamlibOptions};
pub use kenwood::Kenwood;
pub use link::{format_link, parse_link};
pub use manager::{ManagerState, RigctldManager, RigctldStatus};
pub use models::{list_models, parse_model_list, search_models, RigModel};
pub use ptt::{release_all, KeyGuard, Ptt, PttSwitch};
pub use qsy::{qsy_radio, QsyDone, QsyRadio, BAND_MEMORY_SETTLE};
pub use rigctld::{Client as RigctldClient, Managed, RigctldConfig};
pub use signal::{install_tx_release, on_stop};
pub use watch::{CatSnapshot, CatState, CatWatch};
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
    /// Kenwood CAT on a serial port. Needs the `serial` feature; without
    /// it, [`open`] stands alone and says so.
    KenwoodSerial {
        /// Serial device, such as `/dev/ttyUSB0` or `COM3`.
        path: String,
        /// Bits per second.
        baud: u32,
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

/// One passive read of the radio: the dial and, when it answers, the mode.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    /// Dial frequency in hertz.
    pub frequency_hz: u64,
    /// Mode name, when the radio reported one.
    pub mode: Option<String>,
    /// Passband in hertz, on transports that report it.
    pub passband_hz: Option<i64>,
}

impl Link {
    /// True when a radio is open, false for [`Link::Standalone`].
    #[must_use]
    pub fn is_open(&self) -> bool {
        !matches!(self, Self::Standalone { .. })
    }

    /// A short name for the transport, safe to show the operator.
    #[must_use]
    pub fn transport(&self) -> &'static str {
        match self {
            Self::Standalone { .. } => "standalone",
            Self::Rigctld {
                managed: Some(_), ..
            } => "managed rigctld",
            Self::Rigctld { .. } => "rigctld",
            Self::Kenwood(_) => "kenwood",
            Self::XmlRpc(_) => "xml-rpc",
            Self::Hamlib(_) => "hamlib",
        }
    }

    /// Read the dial, then the mode. A mode that cannot be read is `None`.
    ///
    /// This only reads. It never sends PTT or the rigctl `t` command.
    ///
    /// # Errors
    ///
    /// No radio is open, or the dial could not be read.
    pub fn read(&mut self) -> Result<Reading, String> {
        match self {
            Self::Standalone { reason } => Err(reason.clone()),
            Self::Rigctld { client, .. } => {
                let hz = client.frequency().map_err(|err| err.to_string())?;
                let (mode, passband) = match client.mode() {
                    Ok((mode, passband)) => (Some(mode), Some(passband)),
                    Err(_) => (None, None),
                };
                Ok(Reading {
                    frequency_hz: dial_hz(hz)?,
                    mode,
                    passband_hz: passband,
                })
            }
            Self::Kenwood(radio) => Ok(Reading {
                frequency_hz: radio.frequency_hz().map_err(|err| err.to_string())?,
                mode: radio.mode().ok(),
                passband_hz: None,
            }),
            Self::XmlRpc(radio) => Ok(Reading {
                frequency_hz: dial_hz(radio.frequency_hz()?)?,
                mode: radio.mode().ok(),
                passband_hz: None,
            }),
            Self::Hamlib(radio) => Ok(Reading {
                frequency_hz: dial_hz(radio.frequency_hz()?)?,
                mode: radio.mode_name().ok(),
                passband_hz: None,
            }),
        }
    }

    /// Read only the mode.
    ///
    /// # Errors
    ///
    /// No radio is open, or the mode could not be read.
    pub fn mode(&mut self) -> Result<String, String> {
        match self {
            Self::Standalone { reason } => Err(reason.clone()),
            Self::Rigctld { client, .. } => client
                .mode()
                .map(|(mode, _)| mode)
                .map_err(|err| err.to_string()),
            Self::Kenwood(radio) => radio.mode().map_err(|err| err.to_string()),
            Self::XmlRpc(radio) => radio.mode(),
            Self::Hamlib(radio) => radio.mode_name(),
        }
    }

    /// Read only the dial, in hertz.
    ///
    /// # Errors
    ///
    /// No radio is open, or the dial could not be read.
    pub fn frequency_hz(&mut self) -> Result<u64, String> {
        match self {
            Self::Standalone { reason } => Err(reason.clone()),
            Self::Rigctld { client, .. } => {
                dial_hz(client.frequency().map_err(|err| err.to_string())?)
            }
            Self::Kenwood(radio) => radio.frequency_hz().map_err(|err| err.to_string()),
            Self::XmlRpc(radio) => dial_hz(radio.frequency_hz()?),
            Self::Hamlib(radio) => dial_hz(radio.frequency_hz()?),
        }
    }

    /// Set the dial, then the mode when one is given.
    ///
    /// Passive receive may tune. This never sends PTT or the rigctl `t`
    /// command.
    ///
    /// # Errors
    ///
    /// No radio is open, the transport cannot set a mode, or the radio
    /// refused.
    pub fn tune(&mut self, hz: u64, mode: Option<&str>) -> Result<(), String> {
        if hz == 0 {
            return Err("frequency must be above zero".into());
        }
        if let Some(mode) = mode {
            if mode.is_empty() || !mode.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return Err(format!("mode {mode:?} is not a mode name"));
            }
        }
        match self {
            Self::Standalone { reason } => Err(reason.clone()),
            Self::Rigctld { client, .. } => {
                client.set_frequency(hz).map_err(|err| err.to_string())?;
                if let Some(mode) = mode {
                    let reply = client
                        .command(&format!("M {mode} 0"), 1)
                        .map_err(|err| err.to_string())?;
                    if let Some(line) = reply.first() {
                        if line.starts_with("RPRT") && line.trim() != "RPRT 0" {
                            return Err(format!("radio refused mode {mode}: {line}"));
                        }
                    }
                }
                Ok(())
            }
            Self::Kenwood(radio) => {
                radio.set_frequency_hz(hz).map_err(|err| err.to_string())?;
                match mode {
                    Some(mode) => radio.set_mode(mode).map_err(|err| err.to_string()),
                    None => Ok(()),
                }
            }
            Self::XmlRpc(radio) => {
                #[allow(clippy::cast_precision_loss)]
                radio.set_frequency_hz(hz as f64)?;
                match mode {
                    Some(mode) => radio.set_mode(mode),
                    None => Ok(()),
                }
            }
            Self::Hamlib(radio) => {
                if mode.is_some() {
                    return Err("mode change is not available on this radio".into());
                }
                #[allow(clippy::cast_precision_loss)]
                radio.set_frequency_hz(hz as f64)
            }
        }
    }
}

/// A dial reported as a float, in whole hertz.
fn dial_hz(hz: f64) -> Result<u64, String> {
    if (1.0..1.0e12).contains(&hz) {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        Ok(hz.round() as u64)
    } else {
        Err(format!("radio reported a dial of {hz} Hz"))
    }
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
        Backend::KenwoodSerial { path, baud } => Ok(open_kenwood_serial(path, *baud).map_or_else(
            |reason| Link::Standalone { reason },
            |mut radio| {
                radio.set_passive_rx(options.passive_rx);
                Link::Kenwood(radio)
            },
        )),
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
        Backend::Hamlib(opts) => {
            require_loopback_device(&opts.port)?;
            match DynamicHamlib::open(opts) {
                Ok(mut radio) => {
                    radio.set_passive_rx(options.passive_rx);
                    Ok(Link::Hamlib(radio))
                }
                Err(reason) => Ok(Link::Standalone { reason }),
            }
        }
    }
}

#[cfg(feature = "serial")]
fn open_kenwood_serial(path: &str, baud: u32) -> Result<Kenwood, String> {
    Kenwood::open_serial(path, baud).map_err(|err| err.to_string())
}

#[cfg(not(feature = "serial"))]
fn open_kenwood_serial(path: &str, _baud: u32) -> Result<Kenwood, String> {
    Err(format!(
        "{path}: this build has no serial CAT support (fathom-rig feature `serial`)"
    ))
}

/// Refuse a `host:port` device whose host is not loopback. Serial devices
/// and an empty device pass.
///
/// # Errors
///
/// The device is a network address that is not loopback, or a host name
/// other than `localhost`.
pub fn require_loopback_device(device: &str) -> io::Result<()> {
    if !rigctld::is_network_device(device) {
        return Ok(());
    }
    link::loopback_addr(device.trim())
        .map(|_| ())
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))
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
    fn a_kenwood_link_reads_and_tunes_without_keying() {
        let fake = kenwood::fake::FakeKenwood::start();
        let options = RigOptions {
            passive_rx: true,
            backend: Backend::Kenwood { addr: fake.addr() },
        };
        let mut link = open(&options).unwrap();
        assert!(link.is_open());
        assert_eq!(link.transport(), "kenwood");
        let reading = link.read().unwrap();
        assert_eq!(reading.frequency_hz, 14_025_000);
        assert!(reading.mode.is_some());

        link.tune(7_030_000, None).unwrap();
        assert_eq!(link.frequency_hz().unwrap(), 7_030_000);
        assert!(link.tune(0, None).is_err());
        assert!(link.tune(7_030_000, Some("C W")).is_err());
        assert!(!fake.state().ptt);
    }

    #[test]
    fn a_hamlib_network_port_must_be_loopback() {
        let options = RigOptions {
            passive_rx: true,
            backend: Backend::Hamlib(HamlibOptions {
                model: 2036,
                port: "192.0.2.1:7809".into(),
                baud: 0,
            }),
        };
        assert!(open(&options).is_err());
        assert!(require_loopback_device("localhost:7809").is_ok());
        assert!(require_loopback_device("/dev/ttyUSB0").is_ok());
        assert!(require_loopback_device("").is_ok());
    }

    #[test]
    fn a_missing_serial_port_stands_alone() {
        let options = RigOptions {
            passive_rx: true,
            backend: Backend::KenwoodSerial {
                path: "/dev/fathom-no-such-port".into(),
                baud: 9600,
            },
        };
        match open(&options).unwrap() {
            Link::Standalone { reason } => {
                assert!(reason.contains("fathom-no-such-port"), "{reason}")
            }
            _ => panic!("no port to open"),
        }
    }

    #[test]
    fn a_standalone_link_reads_nothing() {
        let mut link = open(&RigOptions::default()).unwrap();
        assert!(!link.is_open());
        assert!(link.read().is_err());
        assert!(link.tune(7_030_000, None).is_err());
    }

    #[test]
    fn a_dial_must_be_a_real_frequency() {
        assert_eq!(dial_hz(7_030_000.4), Ok(7_030_000));
        assert!(dial_hz(0.0).is_err());
        assert!(dial_hz(f64::NAN).is_err());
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
