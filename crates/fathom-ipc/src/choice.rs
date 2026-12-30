// SPDX-License-Identifier: GPL-2.0-or-later

//! Which of several radios an app talks to (station API 1.25).
//!
//! The operator chooses a radio by its name. The app keeps the name and the
//! address of its station. Another radio's station may answer at that address
//! later, so [`ChosenRadio::station`] asks for the name first: an app that was
//! told to use one radio never reaches another one in its place.

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::wsjtx::require_loopback;
use crate::{
    open, ConnectOptions, RadioReport, StationIdentity, StationLink, StationReport, SuiteEvent,
    SuitePeer, DEFAULT_PORT,
};

/// How long a station may take to say which radios there are.
const PATIENCE: Duration = Duration::from_millis(1500);

/// A radio that the operator chose.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RadioChoice {
    /// What the operator calls it.
    pub name: String,
    /// Its station. Loopback.
    pub station: SocketAddr,
}

/// What an app shows to choose from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RadioChoices {
    /// The chosen one. None is the usual station.
    pub chosen: Option<String>,
    /// Every radio of this computer. Empty when there is only one.
    pub radios: Vec<RadioReport>,
    /// Why the chosen one is not reached.
    pub problem: Option<String>,
}

/// The operator's choice, kept in a file of the app.
#[derive(Debug)]
pub struct ChosenRadio {
    file: Option<PathBuf>,
    peer: SuitePeer,
    usual: SocketAddr,
    choice: Mutex<Option<RadioChoice>>,
}

fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Whether the station that gave this list is the one of `name`.
fn is_this(radios: &[RadioReport], name: &str) -> bool {
    radios.iter().any(|r| r.this && same(&r.name, name))
}

/// Ask the station at `addr` for its report. None when nothing answers, or it
/// is too old to have one.
///
/// # Errors
///
/// The address is not loopback.
pub fn report_of(addr: SocketAddr, peer: SuitePeer) -> io::Result<Option<StationReport>> {
    Ok(ask(addr, peer)?.map(|(report, _)| report))
}

/// Ask the station at `addr` for the callsign, grid and height that the
/// operator wrote there (station API 1.28). None when nothing answers or
/// nothing was written. An app offers them and keeps what it has until the
/// operator takes them.
///
/// # Errors
///
/// The address is not loopback.
pub fn identity_of(addr: SocketAddr, peer: SuitePeer) -> io::Result<Option<StationIdentity>> {
    Ok(ask(addr, peer)?.and_then(|(_, identity)| identity))
}

type Answer = (StationReport, Option<StationIdentity>);

fn ask(addr: SocketAddr, peer: SuitePeer) -> io::Result<Option<Answer>> {
    let options = ConnectOptions {
        addr,
        peer,
        client: "radios".into(),
        ..ConnectOptions::default()
    };
    let StationLink::Live(mut session) = open(&options)? else {
        return Ok(None);
    };
    let ask = SuiteEvent::DiagnosticsRequest {
        client: "radios".into(),
    };
    let until = Instant::now() + PATIENCE;
    // It comes with the welcome, so it is here before the report is.
    let mut identity = None;
    let mut report = None;
    if session.send(&ask).is_ok() {
        while report.is_none() && Instant::now() < until {
            match session.recv_timeout(Duration::from_millis(100)) {
                Ok(Some(SuiteEvent::Diagnostics { report: got })) => report = Some(*got),
                Ok(Some(SuiteEvent::StationIdentity { identity: got })) => {
                    identity = got.checked().ok().filter(|i| !i.is_empty());
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }
    Ok(report.map(|report| (report, identity)))
}

impl ChosenRadio {
    /// The choice kept in `file`, for the app `peer`. A file that is not there
    /// or cannot be read is no choice.
    #[must_use]
    pub fn open(file: Option<PathBuf>, peer: SuitePeer) -> Self {
        let kept = file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|text| serde_json::from_str::<RadioChoice>(&text).ok())
            .filter(|c| c.station.ip().is_loopback());
        Self {
            file,
            peer,
            usual: SocketAddr::from((Ipv4Addr::LOCALHOST, DEFAULT_PORT)),
            choice: Mutex::new(kept),
        }
    }

    /// Use another station than the default while no radio is chosen.
    #[must_use]
    pub fn usual(mut self, addr: SocketAddr) -> Self {
        self.usual = addr;
        self
    }

    /// The chosen radio. None is the usual station.
    #[must_use]
    pub fn choice(&self) -> Option<RadioChoice> {
        self.choice
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The name of the chosen radio. None is the usual station.
    #[must_use]
    pub fn name(&self) -> Option<String> {
        self.choice().map(|c| c.name)
    }

    /// Where the chosen radio's station was last, without asking it.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.choice().map_or(self.usual, |c| c.station)
    }

    /// Where to connect. Ask each time before a connection is made.
    ///
    /// # Errors
    ///
    /// The chosen radio's station does not run, or another radio's answers.
    /// The text is for the operator.
    pub fn station(&self) -> Result<SocketAddr, String> {
        let Some(choice) = self.choice() else {
            return Ok(self.usual);
        };
        let gone = || format!("the station of {} is not running", choice.name);
        let is_it = |addr: SocketAddr| {
            report_of(addr, self.peer)
                .ok()
                .flatten()
                .map(|report| report.radios)
        };
        let radios = match is_it(choice.station) {
            Some(radios) => radios,
            None if choice.station == self.usual => return Err(gone()),
            None => is_it(self.usual).ok_or_else(gone)?,
        };
        if is_this(&radios, &choice.name) {
            return Ok(choice.station);
        }
        // Another one answers. It knows where the chosen one is now.
        let now = radios
            .into_iter()
            .find(|r| same(&r.name, &choice.name))
            .and_then(|r| r.station)
            .filter(|at| *at != choice.station && at.ip().is_loopback())
            .ok_or_else(gone)?;
        let is_there = is_it(now).is_some_and(|radios| is_this(&radios, &choice.name));
        if !is_there {
            return Err(gone());
        }
        let moved = RadioChoice {
            station: now,
            ..choice
        };
        // It was found, also when that cannot be kept.
        let _ = self.keep(Some(moved));
        Ok(now)
    }

    /// The radios there are, and the chosen one.
    #[must_use]
    pub fn look(&self) -> RadioChoices {
        let choice = self.choice();
        let ask = |addr| report_of(addr, self.peer).ok().flatten();
        let mut radios = ask(self.addr()).map(|r| r.radios).unwrap_or_default();
        if radios.is_empty() && self.addr() != self.usual {
            radios = ask(self.usual).map(|r| r.radios).unwrap_or_default();
        }
        RadioChoices {
            problem: choice.as_ref().and_then(|_| self.station().err()),
            chosen: choice.map(|c| c.name),
            radios,
        }
    }

    /// Use the radio `name` from now on, or the usual station for None.
    ///
    /// # Errors
    ///
    /// No running station has this name, or the choice cannot be kept. The
    /// choice from before stays then.
    pub fn choose(&self, name: Option<&str>) -> Result<(), String> {
        let Some(name) = name else {
            return self.keep(None);
        };
        let found = self
            .look()
            .radios
            .into_iter()
            .find(|r| same(&r.name, name))
            .ok_or_else(|| format!("no radio is named {name}"))?;
        let station = found
            .station
            .filter(|at| at.ip().is_loopback())
            .ok_or_else(|| format!("the station of {} is not running", found.name))?;
        self.keep(Some(RadioChoice {
            name: found.name,
            station,
        }))
    }

    fn keep(&self, choice: Option<RadioChoice>) -> Result<(), String> {
        if let Some(choice) = &choice {
            require_loopback(choice.station).map_err(|e| e.to_string())?;
        }
        let mut now = self.choice.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(file) = &self.file {
            let done = match &choice {
                Some(choice) => serde_json::to_string(choice)
                    .map_err(io::Error::from)
                    .and_then(|text| {
                        if let Some(dir) = file.parent() {
                            std::fs::create_dir_all(dir)?;
                        }
                        let partial = file.with_extension("partial");
                        std::fs::write(&partial, text)?;
                        std::fs::rename(&partial, file)
                    }),
                None => match std::fs::remove_file(file) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                    _ => Ok(()),
                },
            };
            done.map_err(|e| format!("{}: {e}", file.display()))?;
        }
        *now = choice;
        Ok(())
    }
}

/// Which station a part of an app talks to: always the one at an address, or
/// the one of the radio that the operator chose, as it is at that moment.
#[derive(Clone, Debug)]
pub enum StationAt {
    /// Always this one.
    Fixed(SocketAddr),
    /// The one of the chosen radio.
    Chosen(Arc<ChosenRadio>),
}

impl From<SocketAddr> for StationAt {
    fn from(addr: SocketAddr) -> Self {
        Self::Fixed(addr)
    }
}

impl From<Arc<ChosenRadio>> for StationAt {
    fn from(radio: Arc<ChosenRadio>) -> Self {
        Self::Chosen(radio)
    }
}

impl StationAt {
    /// Where to connect now. Ask again for each connection.
    ///
    /// # Errors
    ///
    /// See [`ChosenRadio::station`].
    pub fn now(&self) -> Result<SocketAddr, String> {
        match self {
            Self::Fixed(addr) => Ok(*addr),
            Self::Chosen(radio) => radio.station(),
        }
    }

    /// The chosen radio. A session that was opened for another one ends.
    #[must_use]
    pub fn name(&self) -> Option<String> {
        match self {
            Self::Fixed(_) => None,
            Self::Chosen(radio) => radio.name(),
        }
    }

    /// Why the station that sent `report` is not the one of the chosen radio.
    #[must_use]
    pub fn problem(&self, report: &StationReport) -> Option<String> {
        let name = self.name()?;
        (!is_this(&report.radios, &name)).then(|| format!("this is not the station of {name}"))
    }
}
