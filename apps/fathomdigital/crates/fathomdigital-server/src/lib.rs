//! Session between the UI and the DSP.
//!
//! [`BindAddr`] stays on loopback unless the operator opts into a LAN bind.
//! [`Session`] selects modes, feeds audio to installed decoders, and encodes
//! text for an installed in-tree encoder. It does not key a radio.
//! [`transmit`] is the only code that does, after the operator starts a
//! transmission. It uses a [`fathomdigital_rig::RigLink`] armed with a switch
//! from [`fathomdigital_rig::transmit_switch`], which keys through the
//! `fathom-stationd` lease when the station is running.
//!
//! Nothing in this crate opens a socket yet. `fathomdigital-server status`
//! prints the bind address and the catalog size, then exits.

#![forbid(unsafe_code)]

pub mod base64;
mod bind;
pub mod compose;
pub mod draft;
pub mod hamdrm;
pub mod mail;
mod messages;
mod microphone;
mod named;
mod opus;
pub mod periods;
pub mod pictures;
pub mod radio;
pub mod receive;
pub mod recording;
pub mod requests;
pub mod scope;
mod session;
pub mod share;
pub mod speaker;
pub mod stations;
pub mod transmit;
pub mod turn;

pub use bind::{BindAddr, BindError};
pub use fathom_client::{
    identity_of, ChosenRadio, RadioChoices, StationAt, StationIdentity, SuitePeer,
};
pub use fathom_ipc::{look_up, radio_power, LookupAnswer, PowerAnswer};
pub use messages::{ClientMessage, ServerMessage};
pub use session::Session;

use std::env;
use std::io::{self, Write};

/// Process entry for the `fathomdigital-server` binary.
pub fn cli<I>(args: I) -> i32
where
    I: IntoIterator<Item = String>,
{
    let args: Vec<String> = args.into_iter().collect();
    match args.first().map(String::as_str) {
        None | Some("status") => {
            let bind = BindAddr::loopback(BindAddr::DEFAULT_PORT);
            let modes = fathomdigital_modes::catalog().len();
            let _ = writeln!(
                io::stdout(),
                "fathomdigital-server {version} bind {bind} modes {modes}",
                version = fathomdigital_core::version(),
            );
            0
        }
        Some("serve") => {
            let _ = writeln!(
                io::stderr(),
                "audio runtime is not linked; refusing to bind"
            );
            2
        }
        Some(other) => {
            let _ = writeln!(io::stderr(), "unknown command {other}");
            2
        }
    }
}

/// The radio that FathomDigital uses, kept in `file`. Without a choice it is
/// the usual station.
#[must_use]
pub fn chosen_radio(file: Option<std::path::PathBuf>) -> ChosenRadio {
    ChosenRadio::open(file, fathom_client::SuitePeer::FathomDigital)
}

/// Binary entry. Reads process arguments and exits with [`cli`]'s status.
pub fn main_from_env() -> i32 {
    cli(env::args().skip(1))
}
