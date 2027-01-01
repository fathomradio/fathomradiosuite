// SPDX-License-Identifier: GPL-2.0-or-later

#![deny(unsafe_code)]

//! The station process for the Fathom suite.
//!
//! One process owns CAT, PTT, and audio. It listens on `127.0.0.1` (or another
//! loopback address) and refuses any other bind. The one exception is the
//! optional [gateway](fathom_gateway), which is a client of the station and
//! opens one private address for paired devices. Managed `rigctld` stays off
//! unless [`Config::manage_rigctld`] is set. A passive receiver, the default,
//! reads the dial and the mode and does not send PTT or the rigctl `t` command.
//!
//! Clients that cannot connect get [`fathom_ipc::StationLink::Standalone`] from
//! [`fathom_ipc::open`] and keep running. One client holds the transmit lease.
//! The lease is dropped when that client disconnects, when it expires, or when
//! the PTT watchdog unkeys the radio. Panic, a signal and a closed terminal release the
//! transmitter.

mod amplifier;
pub mod apps;
mod arbiter;
pub mod clock;
pub mod connect;
pub mod correct;
mod datagrams;
pub mod datamode;
mod decoders;
pub mod extras;
mod follow;
mod forward;
pub mod interlock;
mod journal;
pub mod memories;
pub mod owner;
mod panel;
pub mod place;
mod pointing;
mod radio;
pub mod radios;
mod rotator;
pub mod rules;
mod scope;
mod second;
mod serve;
pub mod setups;
mod signal;
mod tracking;
mod tx;
mod uplink;
mod worker;
pub mod wwv;

pub use forward::ForwardTo;
pub use radios::RadiosConfig;
pub use rotator::{RotatorConfig, RotatorLink};
pub use serve::{start, start_with, Running};

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use fathom_ipc::DEFAULT_PORT;
use fathom_rig::RigOptions;

/// Where the panel is served unless the operator names another address.
pub const DEFAULT_PANEL_PORT: u16 = 7310;

/// How to run the station. The defaults are passive, with no managed `rigctld`.
#[derive(Clone, Debug)]
pub struct Config {
    /// Loopback address. Port 0 asks the operating system for a free port.
    pub listen: SocketAddr,
    /// CAT transport. [`RigOptions::default`] is no radio.
    pub rig: RigOptions,
    /// Exclusive, receive-only FathomRig connection. Leave the other CAT backend unset.
    pub native: Option<fathom_rig::native::Options>,
    /// Read the band scope of the native radio while somebody looks at the
    /// panel.
    pub scope: bool,
    /// Start `rigctld` only when this is set. The default is off.
    pub manage_rigctld: bool,
    /// A file whose first line is the password that the rigctld in `rig`
    /// asks for. `None` has none.
    pub rigctld_password: Option<std::path::PathBuf>,
    /// Refuse PTT. The default is passive receive.
    pub passive_rx: bool,
    /// Longest a single key may last before the watchdog unkeys.
    pub max_key: Duration,
    /// Longest a client may hold the lease. Zero uses [`Self::max_key`].
    pub max_lease: Duration,
    /// Open the capture and playback devices. Off unless the operator asks.
    pub open_audio: bool,
    /// Named capture device. `None` is the host default.
    pub audio_input: Option<String>,
    /// Named playback device. `None` is the host default.
    pub audio_output: Option<String>,
    /// What the operator calls this station, its antenna and its amplifier.
    /// The panel shows it. Nothing acts on it.
    pub setup: fathom_ipc::SetupReport,
    /// WSJT-X UDP listen address: loopback, or a group that programs on this
    /// computer send to. `None` does not open a socket.
    ///
    /// Datagrams are published on the bus. They do not tune and they do not key.
    pub wsjtx: Option<SocketAddr>,
    /// Who gets copies of what decoders report on that address. Nobody by
    /// default. Requests to a decoder and contacts are never passed on.
    pub forward: Vec<ForwardTo>,
    /// The clock reference reported in diagnostics. None by default.
    pub clock: ClockConfig,
    /// Serve the station panel to a browser at this loopback address. `None`
    /// does not open a socket. The panel shows the station, and is where the
    /// operator answers a tracking request.
    pub panel: Option<SocketAddr>,
    /// The rotator, for an app the operator lets follow a satellite. `None`
    /// has no rotator.
    pub rotator: Option<RotatorConfig>,
    /// Loopback address of an ampctld that already runs, for the station's
    /// power amplifier.
    pub ampctld: Option<std::net::SocketAddr>,
    /// The VFO that an app may set for the uplink, as Hamlib names it. It
    /// must not be the one that receives.
    pub uplink_vfo: String,
    /// The VFO of the radio's other dial, which is read as well. Empty for
    /// none. A radio on rigctld needs an armed station for it, because the
    /// station has to ask first whether the radio transmits.
    pub second_vfo: String,
    /// Let paired devices on a private network see the station, and tune it
    /// when the operator allows one. `None` opens nothing.
    pub gateway: Option<fathom_gateway::Options>,
    /// Take part in the radios of this computer, which do not transmit at the
    /// same time unless the operator allows it. `None` knows no other radio.
    pub radios: Option<RadiosConfig>,
    /// Wires that must say yes before every key. Read only by an armed station.
    pub interlocks: Vec<interlock::InterlockConfig>,
    /// The saved setups that the panel can start stations from.
    pub setups: Option<std::path::PathBuf>,
    /// Lets the panel choose another radio, which starts the station again.
    /// `None` does not offer it.
    pub restart: Option<connect::Restart>,
    /// Where the operator's callsign, grid and height are kept.
    pub identity: Option<std::path::PathBuf>,
    /// Where the operator's frequencies are kept.
    pub memories: Option<std::path::PathBuf>,
    /// Where the operator's rules for this radio are kept.
    pub rules: Option<std::path::PathBuf>,
    /// Where the streams of this computer are listed, for the panel to show.
    pub streams: Option<std::path::PathBuf>,
    /// The list of recordings that the suite's apps made, for the panel.
    pub recordings: Option<std::path::PathBuf>,
    /// The radio's antenna sockets that the panel can choose from.
    pub antennas: Vec<extras::Socket>,
    /// Desktop apps that are somewhere else than usual, for the panel to start.
    pub apps: Vec<apps::Place>,
    /// What `DATA` means on this radio.
    pub data_mode: datamode::DataMode,
}

/// Where the station's clock reference comes from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ClockConfig {
    /// No reference. Diagnostics carry no clock.
    #[default]
    None,
    /// An offset the operator entered: reference minus the computer's
    /// clock, in milliseconds.
    Manual {
        /// Milliseconds. Positive means the computer is behind.
        offset_ms: i64,
    },
    /// NMEA sentences from a GPS receiver on a serial port. Only time and
    /// fix quality are read unless `grid` is set.
    Gps {
        /// Serial device, such as `/dev/ttyACM0`.
        device: String,
        /// Bits per second. 9600 is the usual default.
        baud: u32,
        /// How long after the second its times arrive, in milliseconds.
        delay_ms: Option<u16>,
        /// Tell the apps on this computer the station's grid square.
        grid: bool,
    },
    /// The time code of WWV or WWVH in the sound of a receiver.
    Broadcast {
        /// The capture device, or the default one.
        audio: Option<String>,
    },
}

impl Default for Config {
    fn default() -> Self {
        Self {
            listen: SocketAddr::from((Ipv4Addr::LOCALHOST, DEFAULT_PORT)),
            rig: RigOptions::default(),
            native: None,
            scope: false,
            manage_rigctld: false,
            rigctld_password: None,
            passive_rx: true,
            max_key: Duration::from_secs(120),
            max_lease: Duration::from_secs(120),
            open_audio: false,
            audio_input: None,
            audio_output: None,
            setup: fathom_ipc::SetupReport::default(),
            wsjtx: None,
            forward: Vec::new(),
            clock: ClockConfig::None,
            panel: None,
            rotator: None,
            ampctld: None,
            uplink_vfo: "VFOB".into(),
            second_vfo: String::new(),
            gateway: None,
            radios: None,
            interlocks: Vec::new(),
            setups: None,
            restart: None,
            identity: None,
            memories: None,
            rules: None,
            streams: None,
            recordings: None,
            antennas: Vec::new(),
            apps: Vec::new(),
            data_mode: datamode::DataMode::default(),
        }
    }
}
