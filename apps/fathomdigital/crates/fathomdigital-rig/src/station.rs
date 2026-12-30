//! The radio through the shared Fathom station crates.
//!
//! [`RigLink`] is a [`Cat`] over a [`fathom_rig::Link`]. It starts passive:
//! it reads and sets the dial and the emission, and it does not send PTT or
//! the rigctl `t` query. Keying needs a [`PttSwitch`] from
//! [`transmit_switch`], handed over with [`RigLink::arm`]. The switch holds
//! a watchdog that unkeys after its longest key, and it unkeys on drop and
//! on [`fathom_rig::shutdown`].
//!
//! When `fathom-stationd` is running it owns the radio, and
//! [`transmit_switch`] keys through its transmit lease. A station that
//! refuses the lease (passive receive, or another app holds it) is an error,
//! and the local radio is not keyed instead. Only when no station answers
//! does [`transmit_switch`] key a loopback `rigctld` directly.

use std::io;
use std::net::SocketAddr;
use std::time::Duration;

use fathom_client::{Identity, LeasePtt, StationAt, StationLink, SuitePeer};
use fathom_rig::ptt::RigctldPtt;
use fathom_rig::rigctld::PttSource;
use fathom_rig::{Link, PttSwitch};

use crate::{Cat, DialHz, Emission, RigError};

/// FathomDigital's name on the station bus.
#[must_use]
pub fn identity() -> Identity {
    Identity::new(
        SuitePeer::FathomDigital,
        fathomdigital_core::instance().title("fathomdigital"),
        env!("CARGO_PKG_VERSION"),
    )
}

/// Open the station at `addr` for rig state, spots, and logged contacts.
///
/// A station that is not running is [`StationLink::Standalone`]; decoding
/// and the operator UI keep running without it.
///
/// # Errors
///
/// `addr` is not loopback.
pub fn station(addr: SocketAddr) -> io::Result<StationLink> {
    fathom_client::connect(addr, &identity())
}

/// A transmitter switch for one transmission path.
///
/// `station` is where `fathom-stationd` listens (normally
/// [`fathom_client::default_addr`]), or the radio that the operator chose.
/// `rigctld` is the loopback `rigctld` to key when no station is running and
/// no radio was chosen; `None` means this app has no transmitter
/// of its own. `max_key` is the longest single key before the watchdog
/// unkeys.
///
/// # Errors
///
/// The station refused the lease or grants less than `max_key`, which would
/// end the transmission early. No station is running and there is no `rigctld`, an address is not loopback, or the switch could not start.
pub fn transmit_switch(
    station: impl Into<StationAt>,
    rigctld: Option<SocketAddr>,
    max_key: Duration,
) -> Result<PttSwitch, RigError> {
    let station = station.into();
    let chosen = station.name().is_some();
    // The station counts in milliseconds, and would grant a little less than
    // what lies between two.
    let max_key = Duration::from_millis(max_key.as_nanos().div_ceil(1_000_000) as u64);
    let ptt: Box<dyn fathom_rig::Ptt> = match LeasePtt::request(station, &identity(), max_key) {
        Ok(lease) if lease.hold() < max_key => {
            return Err(RigError::Denied(format!(
                "the station allows {} s and this transmission needs {} s",
                lease.hold().as_secs(),
                max_key.as_secs_f64().ceil()
            )));
        }
        Ok(lease) => Box::new(lease),
        // Another transmitter is never keyed in place of the chosen one.
        Err(err) if chosen && err.kind() == io::ErrorKind::NotConnected => {
            return Err(RigError::Denied(err.to_string()));
        }
        Err(err) if err.kind() == io::ErrorKind::NotConnected => match rigctld {
            Some(addr) => {
                fathom_rig::require_loopback(addr)
                    .map_err(|_| RigError::NotLoopback(addr.to_string()))?;
                Box::new(RigctldPtt::connect(addr, PttSource::Data).map_err(io_error)?)
            }
            None => return Err(RigError::NoTransmitter),
        },
        Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
            return Err(RigError::Denied(err.to_string()));
        }
        Err(err) => return Err(io_error(err)),
    };
    PttSwitch::new(ptt, max_key).map_err(io_error)
}

/// A [`Cat`] over a shared [`fathom_rig::Link`].
pub struct RigLink {
    link: Link,
    switch: Option<PttSwitch>,
}

impl RigLink {
    /// Wrap `link`. The result is passive until [`arm`](Self::arm).
    #[must_use]
    pub fn new(link: Link) -> Self {
        Self { link, switch: None }
    }

    /// Open the radio in `options` with [`fathom_rig::open`].
    ///
    /// # Errors
    ///
    /// A configured address is not loopback. A radio that cannot be
    /// reached is a standalone link, not an error.
    pub fn open(options: &fathom_rig::RigOptions) -> Result<Self, RigError> {
        fathom_rig::open(options).map(Self::new).map_err(io_error)
    }

    /// Why rig control is off, when it is.
    #[must_use]
    pub fn standalone_reason(&self) -> Option<&str> {
        match &self.link {
            Link::Standalone { reason } => Some(reason),
            _ => None,
        }
    }

    /// Allow [`Cat::set_ptt`] to key through `switch`.
    pub fn arm(&mut self, switch: PttSwitch) {
        self.switch = Some(switch);
    }

    /// Unkey and go back to passive receive.
    ///
    /// # Errors
    ///
    /// The radio could not be told to unkey.
    pub fn disarm(&mut self) -> Result<(), RigError> {
        match self.switch.take() {
            Some(switch) => switch.release().map_err(io_error),
            None => Ok(()),
        }
    }

    /// Watchdog trips on the armed switch.
    #[must_use]
    pub fn watchdog_trips(&self) -> u64 {
        self.switch.as_ref().map_or(0, PttSwitch::watchdog_trips)
    }

    /// Keys on the armed switch that the station ended first.
    #[must_use]
    pub fn ended_by_others(&self) -> u64 {
        self.switch.as_ref().map_or(0, PttSwitch::ended_by_others)
    }
}

impl Cat for RigLink {
    fn dial(&mut self) -> Result<DialHz, RigError> {
        let hz = match &mut self.link {
            Link::Standalone { reason } => return Err(RigError::Standalone(reason.clone())),
            Link::Rigctld { client, .. } => client.frequency().map_err(io_error)?,
            Link::Kenwood(radio) => radio.frequency_hz().map_err(io_error)? as f64,
            Link::XmlRpc(radio) => radio.frequency_hz().map_err(RigError::Cat)?,
            Link::Hamlib(radio) => radio.frequency_hz().map_err(RigError::Cat)?,
        };
        if !hz.is_finite() || hz < 0.5 {
            return Err(RigError::Dial);
        }
        DialHz::new(hz.round() as u64)
    }

    fn set_dial(&mut self, hz: DialHz) -> Result<(), RigError> {
        match &mut self.link {
            Link::Standalone { reason } => Err(RigError::Standalone(reason.clone())),
            Link::Rigctld { client, .. } => client.set_frequency(hz.hz()).map_err(io_error),
            Link::Kenwood(radio) => radio.set_frequency_hz(hz.hz()).map_err(io_error),
            Link::XmlRpc(radio) => radio
                .set_frequency_hz(hz.hz() as f64)
                .map_err(RigError::Cat),
            Link::Hamlib(radio) => radio
                .set_frequency_hz(hz.hz() as f64)
                .map_err(RigError::Cat),
        }
    }

    fn emission(&mut self) -> Result<Emission, RigError> {
        let token = match &mut self.link {
            Link::Standalone { reason } => return Err(RigError::Standalone(reason.clone())),
            Link::Rigctld { client, .. } => client.mode().map_err(io_error)?.0,
            Link::Kenwood(radio) => {
                let code = radio.mode().map_err(io_error)?;
                return kenwood_emission(&code).ok_or(RigError::Mode(code));
            }
            Link::XmlRpc(radio) => radio.mode().map_err(RigError::Cat)?,
            Link::Hamlib(radio) => radio.mode_name().map_err(RigError::Cat)?,
        };
        emission_from_name(&token).ok_or(RigError::Mode(token))
    }

    fn set_emission(&mut self, emission: Emission) -> Result<(), RigError> {
        match &mut self.link {
            Link::Standalone { reason } => Err(RigError::Standalone(reason.clone())),
            Link::Rigctld { client, .. } => client
                .command(&format!("M {} 0", rigctl_name(emission)), 1)
                .map(|_| ())
                .map_err(io_error),
            Link::Kenwood(radio) => radio.set_mode(kenwood_code(emission)).map_err(io_error),
            Link::XmlRpc(radio) => radio.set_mode(rigctl_name(emission)).map_err(RigError::Cat),
            Link::Hamlib(_) => Err(RigError::Cat(
                "mode changes through the Hamlib library are not supported; use rigctld".into(),
            )),
        }
    }

    /// Whether this app has the transmitter keyed. No PTT query is sent.
    fn ptt(&mut self) -> Result<bool, RigError> {
        Ok(self.switch.as_ref().is_some_and(PttSwitch::is_keyed))
    }

    fn set_ptt(&mut self, keyed: bool) -> Result<(), RigError> {
        match (&self.switch, keyed) {
            (None, true) => Err(RigError::Passive),
            (None, false) => Ok(()),
            (Some(switch), true) => {
                // The watchdog, release_all, and an explicit unkey end this key.
                std::mem::forget(switch.key().map_err(io_error)?);
                Ok(())
            }
            (Some(switch), false) => switch.release().map_err(io_error),
        }
    }
}

impl Drop for RigLink {
    fn drop(&mut self) {
        if let Some(switch) = &self.switch {
            let _ = switch.release();
        }
    }
}

fn io_error(err: io::Error) -> RigError {
    RigError::Cat(err.to_string())
}

/// Hamlib mode name for `emission`, as rigctl and XML-RPC CAT spell it.
fn rigctl_name(emission: Emission) -> &'static str {
    match emission {
        Emission::Usb => "USB",
        Emission::Lsb => "LSB",
        Emission::Cw => "CW",
        Emission::CwR => "CWR",
        Emission::DigiU => "PKTUSB",
        Emission::DigiL => "PKTLSB",
        Emission::Fm => "FM",
        Emission::Am => "AM",
    }
}

fn emission_from_name(name: &str) -> Option<Emission> {
    let name = name.trim().to_ascii_uppercase();
    Some(match name.as_str() {
        "USB" => Emission::Usb,
        "LSB" => Emission::Lsb,
        "CW" => Emission::Cw,
        "CWR" | "CW-R" => Emission::CwR,
        "PKTUSB" | "USB-D" | "DIGU" | "DATA-U" | "D-USB" => Emission::DigiU,
        "PKTLSB" | "LSB-D" | "DIGL" | "DATA-L" | "D-LSB" => Emission::DigiL,
        "FM" | "PKTFM" | "FM-D" => Emission::Fm,
        "AM" | "PKTAM" => Emission::Am,
        _ => return None,
    })
}

/// Kenwood `MD` code. Kenwood CAT has no separate data mode, so a data
/// emission uses the sideband it rides on.
fn kenwood_code(emission: Emission) -> &'static str {
    match emission {
        Emission::Lsb | Emission::DigiL => "1",
        Emission::Usb | Emission::DigiU => "2",
        Emission::Cw => "3",
        Emission::Fm => "4",
        Emission::Am => "5",
        Emission::CwR => "7",
    }
}

fn kenwood_emission(code: &str) -> Option<Emission> {
    Some(match code.trim() {
        "1" => Emission::Lsb,
        "2" => Emission::Usb,
        "3" => Emission::Cw,
        "4" => Emission::Fm,
        "5" => Emission::Am,
        "7" => Emission::CwR,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::thread;
    use std::time::Instant;

    use fathom_rig::kenwood::fake::FakeKenwood;
    use fathom_rig::ptt::FakePtt;
    use fathom_rig::rigctld::fake::FakeRigctld;
    use fathom_rig::{Backend, RigOptions};

    use super::*;

    fn free_port() -> SocketAddr {
        TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
    }

    fn wait_until(mut pred: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if pred() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("condition was not met");
    }

    #[test]
    fn no_radio_is_standalone_and_never_keys() {
        let mut rig = RigLink::open(&RigOptions::default()).unwrap();
        assert!(rig.standalone_reason().is_some());
        assert!(matches!(rig.dial(), Err(RigError::Standalone(_))));
        assert_eq!(rig.set_ptt(true), Err(RigError::Passive));
        assert_eq!(rig.set_ptt(false), Ok(()));
        assert!(!rig.ptt().unwrap());
    }

    #[test]
    fn rigctld_dial_and_mode_without_ptt() {
        let fake = FakeRigctld::start();
        let options = RigOptions {
            passive_rx: true,
            backend: Backend::Rigctld { addr: fake.addr() },
        };
        let mut rig = RigLink::open(&options).unwrap();
        rig.set_dial(DialHz::new(14_074_000).unwrap()).unwrap();
        assert_eq!(rig.dial().unwrap().hz(), 14_074_000);
        assert_eq!(rig.emission().unwrap(), Emission::Usb);
        // The stand-in accepts the mode change and reads it back.
        rig.set_emission(Emission::DigiU).unwrap();
        assert_eq!(rig.emission().unwrap(), Emission::DigiU);
        assert_eq!(rig.set_ptt(true), Err(RigError::Passive));
        assert!(!rig.ptt().unwrap());
        let state = fake.state();
        assert!(state.commands.iter().any(|line| line == "M PKTUSB 0"));
        assert!(
            state
                .commands
                .iter()
                .all(|line| !line.starts_with('t') && !line.starts_with('T')),
            "{:?}",
            state.commands
        );
    }

    #[test]
    fn kenwood_data_rides_on_the_sideband() {
        let fake = FakeKenwood::start();
        let options = RigOptions {
            passive_rx: true,
            backend: Backend::Kenwood { addr: fake.addr() },
        };
        let mut rig = RigLink::open(&options).unwrap();
        rig.set_emission(Emission::DigiU).unwrap();
        assert_eq!(rig.emission().unwrap(), Emission::Usb);
        rig.set_dial(DialHz::new(7_074_000).unwrap()).unwrap();
        assert_eq!(rig.dial().unwrap().hz(), 7_074_000);
    }

    #[test]
    fn an_armed_link_keys_through_the_switch_and_the_watchdog_ends_it() {
        let fake = FakePtt::new();
        let switch = PttSwitch::new(Box::new(fake.clone()), Duration::from_millis(150)).unwrap();
        let mut rig = RigLink::new(Link::Standalone {
            reason: "test".into(),
        });
        rig.arm(switch);
        rig.set_ptt(true).unwrap();
        assert!(rig.ptt().unwrap());
        assert!(fake.is_keyed());
        wait_until(|| !fake.is_keyed());
        assert!(!rig.ptt().unwrap());
        assert!(rig.watchdog_trips() >= 1);

        rig.set_ptt(true).unwrap();
        rig.set_ptt(false).unwrap();
        assert!(!fake.is_keyed());
        rig.set_ptt(true).unwrap();
        drop(rig);
        assert!(!fake.is_keyed());
    }

    #[test]
    fn no_station_and_no_rigctld_has_no_transmitter() {
        let station = free_port();
        assert!(matches!(
            transmit_switch(station, None, Duration::from_secs(5)),
            Err(RigError::NoTransmitter)
        ));
        let public: SocketAddr = "192.0.2.1:4532".parse().unwrap();
        assert!(matches!(
            transmit_switch(station, Some(public), Duration::from_secs(5)),
            Err(RigError::NotLoopback(_))
        ));
    }

    #[test]
    fn without_a_station_the_local_rigctld_is_keyed() {
        let station = free_port();
        let fake = FakeRigctld::start();
        let switch = transmit_switch(station, Some(fake.addr()), Duration::from_secs(5)).unwrap();
        {
            let _guard = switch.key().unwrap();
            assert!(fake.state().ptt);
        }
        assert!(!fake.state().ptt);
    }

    #[test]
    fn a_chosen_radio_that_is_off_is_not_replaced() {
        let file = std::env::temp_dir().join(format!("fathomdigital-radio-{}", std::process::id()));
        let at = free_port();
        std::fs::write(&file, format!(r#"{{"name":"Home HF","station":"{at}"}}"#)).unwrap();
        let radio = fathom_client::ChosenRadio::open(Some(file.clone()), SuitePeer::FathomDigital);
        let radio = std::sync::Arc::new(radio.usual(at));
        std::fs::remove_file(&file).unwrap();
        let fake = FakeRigctld::start();
        let result = transmit_switch(radio, Some(fake.addr()), Duration::from_secs(5));
        let Err(RigError::Denied(why)) = result else {
            panic!("not refused");
        };
        assert!(why.contains("Home HF"), "{why}");
        assert!(fake.state().commands.is_empty());
    }

    #[test]
    fn a_passive_station_refuses_and_the_local_rig_is_not_keyed() {
        let running = fathom_stationd::start(fathom_stationd::Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            ..fathom_stationd::Config::default()
        })
        .unwrap();
        let fake = FakeRigctld::start();
        let result = transmit_switch(running.addr(), Some(fake.addr()), Duration::from_secs(5));
        assert!(matches!(result, Err(RigError::Denied(_))));
        assert!(fake
            .state()
            .commands
            .iter()
            .all(|line| !line.starts_with('T')));
    }

    #[test]
    fn a_transmitting_station_grants_the_lease() {
        let fake = FakePtt::new();
        let running = fathom_stationd::start_with(
            fathom_stationd::Config {
                listen: "127.0.0.1:0".parse().unwrap(),
                passive_rx: false,
                ..fathom_stationd::Config::default()
            },
            Some(Box::new(fake.clone()) as Box<dyn fathom_rig::Ptt>),
        )
        .unwrap();
        // Between two milliseconds, as the length of most messages is.
        let switch =
            transmit_switch(running.addr(), None, Duration::from_nanos(5_000_100_000)).unwrap();
        let mut rig = RigLink::new(Link::Standalone {
            reason: "the station owns the radio".into(),
        });
        rig.arm(switch);
        rig.set_ptt(true).unwrap();
        wait_until(|| fake.is_keyed() && running.is_keyed());
        rig.set_ptt(false).unwrap();
        wait_until(|| !fake.is_keyed() && !running.is_keyed());
        match station(running.addr()).unwrap() {
            StationLink::Live(_) => {}
            StationLink::Standalone { reason } => panic!("station did not answer: {reason}"),
        }
    }
}
