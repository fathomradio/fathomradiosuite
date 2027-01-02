// SPDX-License-Identifier: GPL-2.0-or-later

//! The station's radio. Passive receive reads the dial and the mode.
//! [`Radio::set_keyed`] returns before any PTT command when the station is passive.

use std::cell::RefCell;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use fathom_ipc::RigSnapshot;
use fathom_ipc::{RadioExtras, RadioMeters, SecondDial, SuitePeer, UplinkStep};
use fathom_rig::ptt::Ptt;
use fathom_rig::rigctld::{Client as RigctldClient, Managed, PttSource};
use fathom_rig::{
    open as open_rig, qsy_radio, Backend, DynamicHamlib, Kenwood, Link, QsyRadio, XmlRpcCat,
};

use crate::datamode::DataMode;
use crate::extras::Extras;
use crate::interlock::Wire;
use crate::rotator::RotatorLink;
use crate::rules::Meter;
use crate::second::Second;
use crate::uplink::Uplink;
use crate::Config;

/// How often the CW pitch is read.
const PITCH_EVERY: Duration = Duration::from_secs(5);

/// CAT session owned by the station.
pub struct Radio {
    kind: Kind,
    passive: bool,
    snap: RigSnapshot,
    reason: String,
    uplink: Uplink,
    second: Second,
    extras: Extras,
    data_mode: DataMode,
    /// How to open a radio that was asked for and did not answer yet.
    waiting: Option<Box<Config>>,
    /// When the CW pitch is read again. None when the radio does not say.
    pitch_at: Option<Instant>,
}

enum Kind {
    Shadow,
    Rigctld {
        client: RigctldClient,
        managed: Option<Managed>,
    },
    Native(Box<fathom_rig::native::Session>),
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
        check_vfo(&config.uplink_vfo)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
        if let Some(why) = no_second(config) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, why));
        }
        let mut radio = Self::open_kind(config)?;
        radio.uplink = Uplink::new(&config.uplink_vfo);
        radio.second = Second::new(&config.second_vfo);
        radio.extras = Extras::new(config.antennas.clone());
        radio.data_mode = config.data_mode.clone();
        radio.waiting = (matches!(radio.kind, Kind::Shadow) && may_come(config))
            .then(|| Box::new(config.clone()));
        Ok(radio)
    }

    /// The radio that was asked for and is not there yet, for
    /// [`look_for`](Self::look_for).
    pub(crate) fn wanted(&self) -> Option<Config> {
        self.waiting.as_deref().cloned()
    }

    /// Try to open the radio in `config` again. This can take seconds, so the
    /// caller holds no lock.
    ///
    /// # Errors
    ///
    /// Why it is still not there.
    pub(crate) fn look_for(config: &Config) -> Result<Self, String> {
        let found = Self::open_kind(config).map_err(|err| err.to_string())?;
        if matches!(found.kind, Kind::Shadow) {
            Err(found.reason)
        } else {
            Ok(found)
        }
    }

    /// Use the radio that [`look_for`](Self::look_for) found. An armed
    /// station unkeys it first, as it does with a radio that is there when it
    /// starts.
    ///
    /// # Errors
    ///
    /// The radio did not take the unkey, and is not used.
    pub(crate) fn adopt(&mut self, mut found: Self) -> Result<(), String> {
        if !found.passive {
            found.set_keyed(false).map_err(|err| err.to_string())?;
        }
        self.kind = found.kind;
        self.snap = found.snap;
        self.reason = found.reason;
        self.waiting = None;
        self.pitch_at = found.pitch_at;
        Ok(())
    }

    /// Say why the radio is still not there.
    pub(crate) fn still_gone(&mut self, reason: String) {
        self.reason = reason;
    }

    /// An error while the radio that was asked for is not there.
    fn check_there(&self) -> Result<(), String> {
        match &self.waiting {
            Some(_) => Err(format!("the radio is not there: {}", self.reason)),
            None => Ok(()),
        }
    }

    fn open_kind(config: &Config) -> io::Result<Self> {
        if let Some(opts) = &config.native {
            if !config.passive_rx || !config.rig.passive_rx {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "FathomRig profiles are receive-only",
                ));
            }
            if config.manage_rigctld || !matches!(config.rig.backend, Backend::None) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "choose only one radio backend",
                ));
            }
            opts.validate()?;
            if config.scope {
                opts.check_scope()?;
            }
            let name = format!("fathomrig/{}", opts.model.profile().id);
            return Ok(match opts.connect() {
                Ok(radio) => Self::live(Kind::Native(Box::new(radio)), &name, true),
                Err(err) => Self::shadow(&format!("{name}: {err}"), true),
            });
        }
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
            uplink: Uplink::default(),
            second: Second::default(),
            extras: Extras::default(),
            data_mode: DataMode::default(),
            waiting: None,
            pitch_at: Some(Instant::now()),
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
            uplink: Uplink::default(),
            second: Second::default(),
            extras: Extras::default(),
            data_mode: DataMode::default(),
            waiting: None,
            pitch_at: Some(Instant::now()),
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
        self.check_there().ok()?;
        // What is selected now may be the other dial.
        self.come_home().ok()?;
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
                let wanted = self.snap.cw_pitch_hz.is_none() || self.snap.mode.starts_with("CW");
                if wanted && self.pitch_at.is_some_and(|at| Instant::now() >= at) {
                    self.pitch_at = Some(Instant::now() + PITCH_EVERY);
                    match client.cw_pitch() {
                        Ok(hz) => self.snap.cw_pitch_hz = Some(hz),
                        // It answered that it has none.
                        Err(err) if err.kind() == io::ErrorKind::Other => self.pitch_at = None,
                        Err(_) => {}
                    }
                }
                Some(self.snap.clone())
            }
            Kind::Native(radio) => {
                radio.reconnect().ok()?;
                let freq = radio.frequency_hz().ok()?;
                let mode = radio.mode().ok()?;
                self.snap.freq_hz = freq;
                self.snap.mode = mode.into();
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
        let meant = mode.map(|mode| self.data_mode.of(freq_hz, mode).to_string());
        let mode = meant.as_deref();
        if let Some(mode) = mode {
            check_mode(mode)?;
        }
        self.check_there()?;
        self.come_home()?;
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
            Kind::Native(radio) => {
                if passband_hz.unwrap_or_default() != 0 {
                    return Err("native passband control unavailable".into());
                }
                let (hz, mode) = radio.tune(freq_hz, mode).map_err(|err| err.to_string())?;
                self.snap.freq_hz = hz;
                self.snap.mode = mode.into();
                Ok(self.snap.clone())
            }
            Kind::Kenwood(radio) => {
                let set = radio.tune(freq_hz, mode).map_err(|err| err.to_string())?;
                self.snap.freq_hz = freq_hz;
                if let Some(mode) = set {
                    self.snap.mode = mode.into();
                }
                Ok(self.snap.clone())
            }
            Kind::XmlRpc(radio) => {
                radio.tune(freq_hz as f64, mode)?;
                self.snap.freq_hz = freq_hz;
                if let Some(mode) = mode {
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

    /// Move to a station for a bus QSY. Passive receive may do this; it
    /// never keys.
    ///
    /// The dial is set, and the mode when one is asked for, then the mode
    /// is read again with [`qsy_radio`]. When the radio's band memory or a
    /// late mode report moves the dial, or replaces the requested mode,
    /// the dial and the requested mode are set again. `settle` is the pause before each read; a shadow dial
    /// does not wait.
    ///
    /// # Errors
    ///
    /// The frequency or the mode is not usable, or the radio refused.
    pub fn qsy(
        &mut self,
        freq_hz: u64,
        mode: Option<&str>,
        settle: Duration,
    ) -> Result<RigSnapshot, String> {
        self.tune(freq_hz, mode, &|_| freq_hz, settle)
    }

    /// [`qsy`](Self::qsy) with a dial that depends on the mode the radio ends
    /// up in. `freq_hz` names the band.
    ///
    /// # Errors
    ///
    /// The frequency or the mode is not usable, or the radio refused.
    pub(crate) fn tune(
        &mut self,
        freq_hz: u64,
        mode: Option<&str>,
        dial_for: &dyn Fn(Option<&str>) -> u64,
        settle: Duration,
    ) -> Result<RigSnapshot, String> {
        check_freq(freq_hz)?;
        let meant = mode.map(|mode| self.data_mode.of(freq_hz, mode).to_string());
        let mode = meant.as_deref();
        if let Some(mode) = mode {
            check_mode(mode)?;
        }
        self.check_there()?;
        let settle = if matches!(self.kind, Kind::Shadow) {
            Duration::ZERO
        } else {
            settle
        };
        let last = self.snap.freq_hz;
        let done = {
            let cat = QsyCat {
                radio: RefCell::new(&mut *self),
                mode,
                last,
            };
            // A mode that is asked for is the one it ends up in.
            qsy_radio(&cat, |read| Ok(dial_for(mode.or(read)) as f64), settle)?
        };
        match mode {
            // The band memory won over the requested mode: set both again.
            Some(wanted) if done.mode.as_deref().is_some_and(|read| read != wanted) => {
                self.set_dial(dial_for(mode), mode, None)
            }
            // The requested mode went with the last dial.
            Some(_) => Ok(self.snap.clone()),
            None => {
                if let Some(read) = done.mode {
                    self.snap.mode = read;
                }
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
        self.check_there()?;
        self.come_home()?;
        match &mut self.kind {
            Kind::Shadow => {
                apply_split(&mut self.snap, enabled, tx_freq_hz);
                Ok(self.snap.clone())
            }
            Kind::Rigctld { client, .. } => {
                // rigctld waits for a VFO after the number, and says nothing
                // until it gets one.
                let vfo = client
                    .command("v", 1)
                    .map_or_else(|_| "currVFO".to_string(), |lines| lines[0].clone());
                let vfo = if enabled { self.uplink.vfo() } else { &vfo };
                client
                    .command(&format!("S {} {vfo}", u8::from(enabled)), 1)
                    .map_err(|err| err.to_string())?;
                if let Some(hz) = tx_freq_hz {
                    client
                        .command(&format!("I {hz}"), 1)
                        .map_err(|err| err.to_string())?;
                }
                apply_split(&mut self.snap, enabled, tx_freq_hz);
                Ok(self.snap.clone())
            }
            Kind::Native(_) | Kind::Kenwood(_) | Kind::XmlRpc(_) | Kind::Hamlib(_) => {
                Err("split is not available on this radio".into())
            }
        }
    }

    /// Why this station cannot set an uplink, if it cannot. It has to ask
    /// the radio whether it transmits, which passive receive never does.
    #[must_use]
    pub fn no_uplink(&self) -> Option<&'static str> {
        if self.passive {
            Some("the station only receives, so it does not set an uplink")
        } else if matches!(self.kind, Kind::Rigctld { .. }) {
            None
        } else {
            Some("setting an uplink needs a radio connected through rigctld")
        }
    }

    /// One uplink step of a tracking lease. `Ok(false)` means that the radio
    /// transmits and nothing was changed.
    ///
    /// # Errors
    ///
    /// The step is not usable, or the radio refused.
    pub(crate) fn step_uplink(&mut self, step: &UplinkStep) -> Result<bool, String> {
        check_freq(step.to_hz)?;
        if let Some(mode) = &step.mode {
            check_mode(mode)?;
        }
        if let Some(why) = self.no_uplink() {
            return Err(why.into());
        }
        self.come_home()?;
        let Kind::Rigctld { client, .. } = &mut self.kind else {
            return Err("no radio".into());
        };
        self.uplink.step(client, &mut self.snap, step)
    }

    /// Whether the radio transmits, whoever keyed it. None when it does not
    /// say, and always for a passive station, which never asks.
    pub(crate) fn transmits(&mut self) -> Option<bool> {
        match &mut self.kind {
            Kind::Rigctld { client, .. } if !self.passive => client.ptt().ok(),
            _ => None,
        }
    }

    /// Select the first VFO again, when a look at the other one left it.
    fn come_home(&mut self) -> Result<(), String> {
        match &mut self.kind {
            Kind::Rigctld { client, .. } if self.second.is_astray() => {
                self.second.bring_home(client)
            }
            _ => Ok(()),
        }
    }

    /// The other dial as it was last read. None when no VFO was named.
    #[must_use]
    pub fn second(&self) -> Option<SecondDial> {
        self.second.report()
    }

    /// Read the other dial when it is time. Whether it was.
    pub(crate) fn look_second(&mut self) -> bool {
        let due = self.second.is_due() && !self.uplink.is_set();
        if due {
            match &mut self.kind {
                // Kept for the report.
                Kind::Rigctld { client, .. } => drop(self.second.look(client)),
                Kind::Native(radio) => self
                    .second
                    .noted(radio.second_dial(None).map_err(|err| err.to_string())),
                _ => self
                    .second
                    .noted(Err("no radio with a second dial is open".into())),
            }
        }
        due
    }

    /// Set the other dial.
    ///
    /// # Errors
    ///
    /// None was named, the radio transmits, or it refused.
    pub(crate) fn set_second(
        &mut self,
        hz: u64,
        mode: Option<&str>,
    ) -> Result<RigSnapshot, String> {
        check_freq(hz)?;
        self.check_second()?;
        match &mut self.kind {
            Kind::Rigctld { client, .. } => self.second.set(client, hz, mode)?,
            Kind::Native(radio) if mode.is_none() => {
                let hz = radio.second_dial(Some(hz)).map_err(|err| err.to_string())?;
                self.second.noted(Ok(hz));
            }
            _ => return Err("this radio's other dial takes no mode".into()),
        }
        Ok(self.snap.clone())
    }

    /// Exchange the two dials.
    ///
    /// # Errors
    ///
    /// None was named, the radio transmits, or it cannot.
    pub(crate) fn swap_dials(&mut self) -> Result<RigSnapshot, String> {
        self.check_second()?;
        let Kind::Rigctld { client, .. } = &mut self.kind else {
            return Err("this radio has no command that swaps its dials".into());
        };
        self.second.swap(client)?;
        self.poll()
            .ok_or_else(|| "the radio did not answer after the swap".into())
    }

    fn check_second(&self) -> Result<(), String> {
        if !self.second.is_on() {
            return Err("the station was not told about a second dial (--second-vfo)".into());
        }
        if self.uplink.is_set() {
            return Err("the radio's transmit side is lent to an app".into());
        }
        Ok(())
    }

    /// Read the meter, the clarifier and the antenna when it is time. None
    /// when it is not, or the radio is not connected through `rigctld`.
    pub(crate) fn look_extras(&mut self, every_ms: u64) -> Option<RadioExtras> {
        let Kind::Rigctld { client, .. } = &mut self.kind else {
            return None;
        };
        let read = self.extras.look(client, every_ms);
        read.then(|| self.extras.now())
    }

    /// What reads the band scope, for a native radio.
    pub(crate) fn scope(&mut self) -> Option<&mut dyn crate::scope::Source> {
        match &mut self.kind {
            Kind::Native(radio) => Some(radio.as_mut()),
            _ => None,
        }
    }

    /// Read these meters. A radio without `rigctld` has none.
    pub(crate) fn look_meters(&mut self, asked: &[Meter]) -> RadioMeters {
        match &mut self.kind {
            Kind::Rigctld { client, .. } => self.extras.meters(client, asked),
            _ => RadioMeters::default(),
        }
    }

    /// Whether the radio may have this meter.
    pub(crate) fn has_meter(&self, meter: Meter) -> bool {
        matches!(self.kind, Kind::Rigctld { .. }) && self.extras.has_meter(meter)
    }

    /// The radio does not answer: ask anew what it has.
    pub(crate) fn forget_extras(&mut self) {
        self.extras.forget();
    }

    /// Set the clarifier.
    ///
    /// # Errors
    ///
    /// It is too wide, or the radio refused.
    pub(crate) fn set_rit(&mut self, hz: i32) -> Result<RadioExtras, String> {
        self.come_home()?;
        let Kind::Rigctld { client, .. } = &mut self.kind else {
            return Err("the clarifier needs a radio connected through rigctld".into());
        };
        self.extras.set_rit(client, hz)?;
        Ok(self.extras.now())
    }

    /// Choose an antenna. Never while the radio says that it transmits.
    ///
    /// # Errors
    ///
    /// There is none of that name, the radio transmits, or it refused.
    pub(crate) fn set_antenna(&mut self, name: &str) -> Result<RadioExtras, String> {
        let asks = !self.passive;
        let Kind::Rigctld { client, .. } = &mut self.kind else {
            return Err("choosing an antenna needs a radio connected through rigctld".into());
        };
        if asks && client.ptt().map_err(|err| err.to_string())? {
            return Err("the radio transmits".into());
        }
        self.extras.set_antenna(client, name)?;
        Ok(self.extras.now())
    }

    /// Put the radio's antenna tuner in the line or take it out. This never
    /// asks for a tuning cycle. A radio may still start one by itself, so a
    /// station that only receives leaves it out.
    ///
    /// # Errors
    ///
    /// The radio transmits, has no such switch, or refused.
    pub(crate) fn set_tuner(&mut self, on: bool) -> Result<RadioExtras, String> {
        let passive = self.passive;
        let Kind::Rigctld { client, .. } = &mut self.kind else {
            return Err("the tuner needs a radio connected through rigctld".into());
        };
        if on && passive {
            return Err("this station only receives, so the tuner is left alone".into());
        }
        if !passive && client.ptt().map_err(|err| err.to_string())? {
            return Err("the radio transmits".into());
        }
        self.extras.set_tuner(client, on)?;
        Ok(self.extras.now())
    }

    /// Read the transmit power, or set it. It is not set while the radio
    /// transmits, nor on a station that only receives.
    ///
    /// # Errors
    ///
    /// The radio transmits, does not tell its power, or refused.
    pub(crate) fn power(&mut self, percent: Option<u8>) -> Result<u8, String> {
        let passive = self.passive;
        self.come_home()?;
        let Kind::Rigctld { client, .. } = &mut self.kind else {
            return Err("the power needs a radio connected through rigctld".into());
        };
        let Some(percent) = percent else {
            return Extras::power(client);
        };
        if passive {
            return Err("this station only receives, so it leaves the power alone".into());
        }
        if self.uplink.is_set() {
            return Err("the radio's transmit side is lent to an app".into());
        }
        if client.ptt().map_err(|err| err.to_string())? {
            return Err("the radio transmits".into());
        }
        Extras::set_power(client, percent)
    }

    /// Whether an uplink still has to be put back.
    pub(crate) fn uplink_is_set(&self) -> bool {
        self.uplink.is_set()
    }

    /// Give up on putting the uplink back.
    pub(crate) fn forget_uplink(&mut self) {
        self.uplink.forget();
    }

    /// Put back what the radio had before the lease. `Ok(false)` means that
    /// it transmits, and nothing was changed.
    ///
    /// # Errors
    ///
    /// The radio refused or does not answer.
    pub(crate) fn restore_uplink(&mut self) -> Result<bool, String> {
        let Kind::Rigctld { client, .. } = &mut self.kind else {
            return Ok(true);
        };
        self.uplink.restore(client, &mut self.snap)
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
        self.key_with(on, PttSource::Default)
    }

    /// Key with audio from `source`, or unkey. Only rigctld tells the radio
    /// where the audio comes from.
    ///
    /// # Errors
    ///
    /// The station is passive, or the radio refused.
    pub fn key_with(&mut self, on: bool, source: PttSource) -> io::Result<()> {
        if self.passive {
            return Err(io::Error::other(
                "passive receive does not send PTT or the rigctl t command",
            ));
        }
        if on {
            self.check_there().map_err(io::Error::other)?;
            // It would transmit where the other dial is.
            self.come_home().map_err(io::Error::other)?;
        }
        match &mut self.kind {
            Kind::Shadow => Ok(()),
            Kind::Rigctld { client, .. } => client.set_ptt(on, source),
            Kind::Native(_) => Err(io::ErrorKind::PermissionDenied.into()),
            Kind::Kenwood(radio) => radio.set_ptt(on),
            Kind::XmlRpc(radio) => radio.set_ptt(on).map_err(io::Error::other),
            Kind::Hamlib(radio) => radio.set_ptt(on).map_err(io::Error::other),
        }
    }
}

/// Whether a radio that is missing now can still turn up with `config`.
fn may_come(config: &Config) -> bool {
    config.native.is_some()
        || match config.rig.backend {
            Backend::None => false,
            Backend::ManagedRigctld(_) => config.manage_rigctld,
            _ => true,
        }
}

/// The addresses and devices of the radio and the rotator in `config`. No two
/// stations may use one of them at a time.
pub(crate) fn uses(config: &Config) -> Vec<String> {
    use fathom_rig::native::Port;
    let tcp = |addr: &std::net::SocketAddr| Some(format!("the radio control at {addr}"));
    let device = |path: &str| {
        // One device can have several names.
        let real = std::fs::canonicalize(path)
            .map_or_else(|_| path.to_string(), |p| p.display().to_string());
        (!path.is_empty()).then(|| format!("the port {real}"))
    };
    let mut uses: Vec<Option<String>> = match &config.rig.backend {
        Backend::None => Vec::new(),
        Backend::Rigctld { addr } | Backend::Kenwood { addr } | Backend::XmlRpc { addr } => {
            vec![tcp(addr)]
        }
        Backend::ManagedRigctld(rigctld) => vec![
            tcp(&std::net::SocketAddr::from((
                std::net::Ipv4Addr::LOCALHOST,
                rigctld.port,
            ))),
            device(&rigctld.device),
            device(&rigctld.ptt_device),
        ],
        Backend::KenwoodSerial { path, .. } => vec![device(path)],
        Backend::Hamlib(hamlib) => vec![device(&hamlib.port)],
    };
    match config.native.as_ref().map(|n| &n.port) {
        Some(Port::Serial { path, .. }) => uses.push(device(&path.to_string_lossy())),
        Some(Port::Bridge(addr)) => uses.push(tcp(addr)),
        Some(Port::Network(login)) => uses.push(Some(format!("the radio at {}", login.addr))),
        None => {}
    }
    match config.rotator.as_ref().map(|r| &r.link) {
        Some(RotatorLink::Port(fathom_rig::rotator::Options {
            port: Port::Serial { path, .. },
            ..
        })) => uses.push(device(&path.to_string_lossy())),
        Some(
            RotatorLink::Rotctld(addr)
            | RotatorLink::PstRotator(addr)
            | RotatorLink::Port(fathom_rig::rotator::Options {
                port: Port::Bridge(addr),
                ..
            }),
        ) => uses.push(Some(format!("the rotator at {addr}"))),
        // No rotator is reached that way.
        Some(RotatorLink::Port(_)) | None => {}
    }
    if let Some(addr) = &config.ampctld {
        uses.push(Some(format!("the amplifier at {addr}")));
    }
    if !config.passive_rx {
        for wire in &config.interlocks {
            if let Wire::Serial(path) = &wire.wire {
                uses.push(device(&path.to_string_lossy()));
            }
        }
    }
    uses.into_iter().flatten().collect()
}

/// A wire of the interlocks that is also used for something else.
pub(crate) fn wire_twice(config: &Config) -> Option<String> {
    let real =
        |path: &std::path::Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let gps = match &config.clock {
        crate::ClockConfig::Gps { device, .. } => Some(real(device.as_ref())),
        _ => None,
    };
    let uses = uses(config);
    config.interlocks.iter().find_map(|wire| {
        let Wire::Serial(path) = &wire.wire else {
            return None;
        };
        let path = real(path);
        let port = format!("the port {}", path.display());
        let times = uses.iter().filter(|u| **u == port).count();
        (times > 1 || gps.as_ref() == Some(&path)).then(|| {
            format!(
                "{port} has other work, so {} needs one of its own",
                wire.name
            )
        })
    })
}

/// [`Ptt`] adapter over the station radio. Used only when transmit is armed.
pub struct RadioPtt {
    /// Shared with the server loop.
    pub radio: Arc<Mutex<Radio>>,
    /// The holder of the lease sends audio to the radio's data input.
    pub data: Arc<AtomicBool>,
}

impl Ptt for RadioPtt {
    fn set(&mut self, on: bool) -> io::Result<()> {
        let mut radio = self.radio.lock().unwrap_or_else(PoisonError::into_inner);
        let source = if self.data.load(Ordering::SeqCst) {
            PttSource::Data
        } else {
            PttSource::Default
        };
        radio.key_with(on, source)
    }

    fn describe(&self) -> String {
        "station radio".into()
    }
}

/// The station's radio as [`qsy_radio`] sees it. Each dial is set with the
/// requested mode, so a band memory mode is overridden again.
struct QsyCat<'a, 'm> {
    radio: RefCell<&'a mut Radio>,
    mode: Option<&'m str>,
    last: u64,
}

impl QsyRadio for QsyCat<'_, '_> {
    fn mode_now(&self) -> Option<String> {
        self.radio
            .borrow_mut()
            .poll()
            .map(|snap| snap.mode)
            .filter(|mode| !mode.is_empty())
    }

    fn dial_now(&self) -> Option<f64> {
        self.radio
            .borrow_mut()
            .poll()
            .map(|snap| snap.freq_hz as f64)
    }

    fn last_dial(&self) -> Option<f64> {
        (self.last > 0).then_some(self.last as f64)
    }

    fn set_dial(&self, hz: f64) -> Result<(), String> {
        let hz = hz_from_f64(hz).ok_or_else(|| format!("frequency {hz} hz is out of range"))?;
        self.radio
            .borrow_mut()
            .set_dial(hz, self.mode, None)
            .map(|_| ())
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

/// How the station keys the radio, in words. Empty when it does not.
pub(crate) fn keyed_by(config: &Config) -> String {
    if config.passive_rx {
        return String::new();
    }
    match &config.rig.backend {
        Backend::None => "",
        Backend::ManagedRigctld(rigctld) => match rigctld.ptt_type.to_uppercase().as_str() {
            "RTS" => "the RTS line",
            "DTR" => "the DTR line",
            "CM108" => "a CM108 sound device",
            "GPIO" | "GPION" => "a GPIO pin",
            "PARALLEL" => "the parallel port",
            _ => "a command to the radio",
        },
        Backend::Rigctld { .. } => "rigctld, as it was started",
        _ => "a command to the radio",
    }
    .into()
}

/// Why the second dial in `config` cannot be used.
pub(crate) fn no_second(config: &Config) -> Option<String> {
    if config.second_vfo.is_empty() {
        return None;
    }
    if let Err(err) = check_vfo(&config.second_vfo) {
        return Some(err);
    }
    let rigctld = matches!(
        config.rig.backend,
        Backend::Rigctld { .. } | Backend::ManagedRigctld(_)
    );
    if config.native.is_some() {
        (config.second_vfo != "VFOB").then(|| "a FathomRig profile reads VFOB only".into())
    } else if !rigctld {
        Some("a second dial needs a radio connected through rigctld or a FathomRig profile".into())
    } else if config.passive_rx {
        Some(
            "a second dial needs --arm-tx: rigctld selects the other VFO to read it, so the station has to ask first whether the radio transmits, which passive receive never does"
                .into(),
        )
    } else {
        None
    }
}

/// The VFOs that rigctld knows by name.
pub(crate) fn check_vfo(vfo: &str) -> Result<(), String> {
    if ["VFOA", "VFOB", "Main", "Sub"].contains(&vfo) {
        Ok(())
    } else {
        Err(format!("VFO '{vfo}' is not VFOA, VFOB, Main or Sub"))
    }
}

pub(crate) fn check_mode(mode: &str) -> Result<(), String> {
    if !mode.is_empty() && mode.chars().all(|ch| ch.is_ascii_alphanumeric()) {
        Ok(())
    } else {
        Err(format!("mode '{mode}' is not a token"))
    }
}

pub(crate) fn hz_from_f64(freq: f64) -> Option<u64> {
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
    fn native_station_refuses_transmit_and_conflicting_owners_before_open() {
        use fathom_rig::native::{Model, Options, Port};
        let mut cfg = Config {
            native: Some(Options {
                model: Model::Ic7300,
                port: Port::Bridge("127.0.0.1:4532".parse().unwrap()),
                civ_address: None,
            }),
            passive_rx: false,
            ..Config::default()
        };
        assert!(matches!(Radio::open(&cfg),Err(e) if e.kind()==io::ErrorKind::PermissionDenied));
        cfg.passive_rx = true;
        cfg.manage_rigctld = true;
        assert!(matches!(Radio::open(&cfg),Err(e) if e.kind()==io::ErrorKind::InvalidInput));
        cfg.manage_rigctld = false;
        cfg.rig.backend = Backend::Rigctld {
            addr: "127.0.0.1:4532".parse().unwrap(),
        };
        assert!(Radio::open(&cfg).is_err());
    }

    #[test]
    fn data_is_sent_to_the_radio_as_its_own_mode() {
        let fake = FakeRigctld::start();
        let mut config = config(fake.addr());
        config.data_mode = "PKTUSB,80=PKTLSB".parse().unwrap();
        let mut radio = Radio::open(&config).unwrap();
        let snap = radio.set_dial(3_580_000, Some("DATA"), None).unwrap();
        assert_eq!(snap.mode, "PKTLSB");
        radio.qsy(14_070_000, Some("DATA"), Duration::ZERO).unwrap();
        let commands = fake.state().commands.clone();
        let modes: Vec<_> = commands.iter().filter(|c| c.starts_with('M')).collect();
        assert_eq!(modes[0], "M PKTLSB 0");
        assert!(modes[1..].iter().all(|m| *m == "M PKTUSB 0") && modes.len() > 1);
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
    fn a_qsy_sets_the_requested_mode_again_after_a_late_band_memory() {
        let fake = FakeRigctld::start();
        fake.state().frequency = 7_025_000;
        fake.state().mode = "CW".into();
        fake.state().band_memory = Some("LSB".into());
        let mut radio = Radio::open(&config(fake.addr())).unwrap();
        let _ = radio.poll();
        let snap = radio.qsy(14_053_615, Some("CW"), Duration::ZERO).unwrap();
        assert_eq!(snap.freq_hz, 14_053_615);
        assert_eq!(snap.mode, "CW");
        let state = fake.state();
        assert_eq!(state.mode, "CW", "{:?}", state.commands);
        assert_eq!(state.frequency, 14_053_615);
        let sets: Vec<_> = state
            .commands
            .iter()
            .filter(|command| command.starts_with('F') || command.starts_with('M'))
            .collect();
        assert_eq!(
            sets,
            ["F 14053615", "M CW 0", "F 14053615", "M CW 0"],
            "set once, then again after the band memory showed"
        );
        assert!(state
            .commands
            .iter()
            .all(|command| command != "t" && !command.starts_with('T')));
    }

    #[test]
    fn a_qsy_without_a_mode_keeps_the_band_memory_mode() {
        let fake = FakeRigctld::start();
        fake.state().frequency = 7_025_000;
        fake.state().band_memory = Some("CW".into());
        let mut radio = Radio::open(&config(fake.addr())).unwrap();
        let _ = radio.poll();
        let snap = radio.qsy(14_053_615, None, Duration::ZERO).unwrap();
        assert_eq!(snap.mode, "CW");
        let state = fake.state();
        let sets = state
            .commands
            .iter()
            .filter(|command| command.starts_with('F'))
            .count();
        assert_eq!(sets, 1, "{:?}", state.commands);
        assert!(!state
            .commands
            .iter()
            .any(|command| command.starts_with('M')));
    }

    #[test]
    fn a_shadow_qsy_moves_the_dial_without_waiting() {
        let mut radio = Radio::open(&Config::default()).unwrap();
        let started = std::time::Instant::now();
        let snap = radio
            .qsy(14_053_615, Some("CW"), Duration::from_secs(1))
            .unwrap();
        assert!(started.elapsed() < Duration::from_millis(500));
        assert_eq!((snap.freq_hz, snap.mode.as_str()), (14_053_615, "CW"));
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
