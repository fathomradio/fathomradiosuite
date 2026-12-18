// SPDX-License-Identifier: MIT

//! The station's radio. Passive receive reads the dial and the mode.
//! [`Radio::set_keyed`] returns before any PTT command when the station is passive.

use std::io;
use std::sync::{Arc, Mutex, PoisonError};

use fathom_ipc::RigSnapshot;
use fathom_ipc::SuitePeer;
use fathom_rig::ptt::Ptt;
use fathom_rig::rigctld::{Client as RigctldClient, Managed, PttSource};
use fathom_rig::{open as open_rig, Backend, DynamicHamlib, Kenwood, Link, XmlRpcCat};

use crate::Config;

/// CAT session owned by the station.
pub struct Radio {
    kind: Kind,
    passive: bool,
    snap: RigSnapshot,
    reason: String,
}

enum Kind {
    Shadow,
    Rigctld {
        client: RigctldClient,
        managed: Option<Managed>,
    },
    Kenwood(Kenwood),
    XmlRpc(XmlRpcCat),
    Hamlib(DynamicHamlib),
}

impl Radio {
    /// Open the radio in `config`. A missing radio is a shadow dial.
    ///
    /// Managed `rigctld` is not started unless `config.manage_rigctld` is set.
    /// A non-loopback CAT address is an error.
    ///
    /// # Errors
    ///
    /// The configured CAT address is not loopback.
    pub fn open(config: &Config) -> io::Result<Self> {
        if matches!(config.rig.backend, Backend::ManagedRigctld(_)) && !config.manage_rigctld {
            return Ok(Self::shadow("managed rigctld is off", config.passive_rx));
        }
        let mut options = config.rig.clone();
        options.passive_rx = config.passive_rx;
        match open_rig(&options)? {
            Link::Standalone { reason } => Ok(Self::shadow(&reason, config.passive_rx)),
            Link::Rigctld { client, managed } => Ok(Self::live(
                Kind::Rigctld { client, managed },
                "rigctld",
                config.passive_rx,
            )),
            Link::Kenwood(radio) => Ok(Self::live(
                Kind::Kenwood(radio),
                "kenwood",
                config.passive_rx,
            )),
            Link::XmlRpc(radio) => Ok(Self::live(
                Kind::XmlRpc(radio),
                "xml-rpc",
                config.passive_rx,
            )),
            Link::Hamlib(radio) => Ok(Self::live(Kind::Hamlib(radio), "hamlib", config.passive_rx)),
        }
    }

    fn shadow(reason: &str, passive: bool) -> Self {
        Self {
            kind: Kind::Shadow,
            passive,
            snap: RigSnapshot {
                radio: "none".into(),
                ..RigSnapshot::default()
            },
            reason: reason.to_string(),
        }
    }

    fn live(kind: Kind, name: &str, passive: bool) -> Self {
        Self {
            kind,
            passive,
            snap: RigSnapshot {
                owner: SuitePeer::Station,
                radio: name.into(),
                ..RigSnapshot::default()
            },
            reason: name.into(),
        }
    }

    /// Why the radio is or is not open. Safe to show the operator.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }

    /// Last dial the station published.
    #[must_use]
    pub fn snapshot(&self) -> RigSnapshot {
        self.snap.clone()
    }

    /// Read the dial and the mode. Does not send PTT or the rigctl `t` command.
    pub fn poll(&mut self) -> Option<RigSnapshot> {
        match &mut self.kind {
            Kind::Shadow => Some(self.snap.clone()),
            Kind::Rigctld { client, managed } => {
                // Hold `managed` so a rigctld this process started is stopped on drop.
                let _ = managed.as_ref().map(Managed::started_here);
                let freq = client.frequency().ok()?;
                self.snap.freq_hz = hz_from_f64(freq).unwrap_or(self.snap.freq_hz);
                if let Ok((mode, passband)) = client.mode() {
                    self.snap.mode = mode;
                    self.snap.passband_hz =
                        i32::try_from(passband).unwrap_or(self.snap.passband_hz);
                }
                Some(self.snap.clone())
            }
            Kind::Kenwood(radio) => {
                let freq = radio.frequency_hz().ok()?;
                self.snap.freq_hz = freq;
                if let Ok(mode) = radio.mode() {
                    self.snap.mode = mode;
                }
                Some(self.snap.clone())
            }
            Kind::XmlRpc(radio) => {
                let freq = radio.frequency_hz().ok()?;
                self.snap.freq_hz = hz_from_f64(freq).unwrap_or(self.snap.freq_hz);
                if let Ok(mode) = radio.mode() {
                    self.snap.mode = mode;
                }
                Some(self.snap.clone())
            }
            Kind::Hamlib(radio) => {
                let freq = radio.frequency_hz().ok()?;
                self.snap.freq_hz = hz_from_f64(freq).unwrap_or(self.snap.freq_hz);
                if let Ok(mode) = radio.mode_name() {
                    self.snap.mode = mode;
                }
                Some(self.snap.clone())
            }
        }
    }

    /// Tune the dial. Passive receive may tune. It still does not key.
    ///
    /// # Errors
    ///
    /// The frequency or the mode is not usable, or the radio refused.
    pub fn set_dial(
        &mut self,
        freq_hz: u64,
        mode: Option<&str>,
        passband_hz: Option<i32>,
    ) -> Result<RigSnapshot, String> {
        check_freq(freq_hz)?;
        if let Some(mode) = mode {
            check_mode(mode)?;
        }
        match &mut self.kind {
            Kind::Shadow => {
                self.snap.freq_hz = freq_hz;
                if let Some(mode) = mode {
                    self.snap.mode = mode.to_string();
                }
                if let Some(passband) = passband_hz {
                    self.snap.passband_hz = passband;
                }
                Ok(self.snap.clone())
            }
            Kind::Rigctld { client, .. } => {
                client
                    .set_frequency(freq_hz)
                    .map_err(|err| err.to_string())?;
                self.snap.freq_hz = freq_hz;
                if let Some(mode) = mode {
                    let passband = passband_hz.unwrap_or(0).max(0);
                    client
                        .command(&format!("M {mode} {passband}"), 1)
                        .map_err(|err| err.to_string())?;
                    self.snap.mode = mode.to_string();
                    self.snap.passband_hz = passband;
                }
                Ok(self.snap.clone())
            }
            Kind::Kenwood(radio) => {
                radio
                    .set_frequency_hz(freq_hz)
                    .map_err(|err| err.to_string())?;
                self.snap.freq_hz = freq_hz;
                if let Some(mode) = mode {
                    radio.set_mode(mode).map_err(|err| err.to_string())?;
                    self.snap.mode = mode.to_string();
                }
                Ok(self.snap.clone())
            }
            Kind::XmlRpc(radio) => {
                radio.set_frequency_hz(freq_hz as f64)?;
                self.snap.freq_hz = freq_hz;
                if let Some(mode) = mode {
                    radio.set_mode(mode)?;
                    self.snap.mode = mode.to_string();
                }
                Ok(self.snap.clone())
            }
            Kind::Hamlib(radio) => {
                if mode.is_some() {
                    return Err("mode change is not available on this radio".into());
                }
                radio.set_frequency_hz(freq_hz as f64)?;
                self.snap.freq_hz = freq_hz;
                Ok(self.snap.clone())
            }
        }
    }

    /// Set split. Shadow and rigctld accept it. Other transports report that they do not.
    ///
    /// # Errors
    ///
    /// The radio cannot do split, or it refused the command.
    pub fn set_split(
        &mut self,
        enabled: bool,
        tx_freq_hz: Option<u64>,
    ) -> Result<RigSnapshot, String> {
        if let Some(hz) = tx_freq_hz {
            check_freq(hz)?;
        }
        match &mut self.kind {
            Kind::Shadow => {
                apply_split(&mut self.snap, enabled, tx_freq_hz);
                Ok(self.snap.clone())
            }
            Kind::Rigctld { client, .. } => {
                client
                    .command(&format!("S {}", u8::from(enabled)), 1)
                    .map_err(|err| err.to_string())?;
                if let Some(hz) = tx_freq_hz {
                    client
                        .command(&format!("I {hz}"), 1)
                        .map_err(|err| err.to_string())?;
                }
                apply_split(&mut self.snap, enabled, tx_freq_hz);
                Ok(self.snap.clone())
            }
            Kind::Kenwood(_) | Kind::XmlRpc(_) | Kind::Hamlib(_) => {
                Err("split is not available on this radio".into())
            }
        }
    }

    /// Key or unkey.
    ///
    /// When the station is a passive receiver this returns before any command
    /// is written. It does not send PTT and it does not send the rigctl `t` command.
    ///
    /// # Errors
    ///
    /// The station is passive, or the radio refused.
    pub fn set_keyed(&mut self, on: bool) -> io::Result<()> {
        if self.passive {
            return Err(io::Error::other(
                "passive receive does not send PTT or the rigctl t command",
            ));
        }
        match &mut self.kind {
            Kind::Shadow => Ok(()),
            Kind::Rigctld { client, .. } => client.set_ptt(on, PttSource::Default),
            Kind::Kenwood(radio) => radio.set_ptt(on),
            Kind::XmlRpc(radio) => radio.set_ptt(on).map_err(io::Error::other),
            Kind::Hamlib(radio) => radio.set_ptt(on).map_err(io::Error::other),
        }
    }
}

/// [`Ptt`] adapter over the station radio. Used only when transmit is armed.
pub struct RadioPtt {
    /// Shared with the server loop.
    pub radio: Arc<Mutex<Radio>>,
}

impl Ptt for RadioPtt {
    fn set(&mut self, on: bool) -> io::Result<()> {
        let mut radio = self.radio.lock().unwrap_or_else(PoisonError::into_inner);
        radio.set_keyed(on)
    }

    fn describe(&self) -> String {
        "station radio".into()
    }
}

fn apply_split(snap: &mut RigSnapshot, enabled: bool, tx_freq_hz: Option<u64>) {
    snap.split = enabled;
    if let Some(hz) = tx_freq_hz {
        snap.tx_freq_hz = hz;
    }
    if !enabled {
        snap.tx_freq_hz = 0;
    }
}

fn check_freq(hz: u64) -> Result<(), String> {
    if hz == 0 || hz > 100_000_000_000 {
        Err(format!("frequency {hz} hz is out of range"))
    } else {
        Ok(())
    }
}

fn check_mode(mode: &str) -> Result<(), String> {
    if !mode.is_empty() && mode.chars().all(|ch| ch.is_ascii_alphanumeric()) {
        Ok(())
    } else {
        Err(format!("mode '{mode}' is not a token"))
    }
}

fn hz_from_f64(freq: f64) -> Option<u64> {
    if freq.is_finite() && freq > 0.0 {
        Some(freq.round() as u64)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathom_rig::rigctld::fake::FakeRigctld;
    use fathom_rig::RigOptions;
    use std::net::SocketAddr;

    fn config(addr: SocketAddr) -> Config {
        Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            rig: RigOptions {
                passive_rx: true,
                backend: Backend::Rigctld { addr },
            },
            passive_rx: true,
            ..Config::default()
        }
    }

    #[test]
    fn passive_receive_tunes_and_does_not_key() {
        let fake = FakeRigctld::start();
        let mut radio = Radio::open(&config(fake.addr())).unwrap();
        let err = radio.set_keyed(true).unwrap_err();
        assert!(err.to_string().contains("passive"), "{err}");
        radio.set_dial(7_074_000, None, None).unwrap();
        let _ = radio.poll();
        let commands = fake.state().commands.clone();
        assert!(commands.iter().any(|command| command == "F 7074000"));
        assert!(commands
            .iter()
            .all(|command| command != "t" && !command.starts_with('T')));
        assert!(!fake.state().ptt);
    }

    #[test]
    fn managed_rigctld_stays_off_until_the_flag_is_set() {
        let config = Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            manage_rigctld: false,
            rig: RigOptions {
                passive_rx: true,
                backend: Backend::ManagedRigctld(fathom_rig::RigctldConfig {
                    program: "/bin/sh".into(),
                    ..fathom_rig::RigctldConfig::default()
                }),
            },
            ..Config::default()
        };
        let radio = Radio::open(&config).unwrap();
        assert!(radio.reason().contains("off"), "{}", radio.reason());
    }
}
