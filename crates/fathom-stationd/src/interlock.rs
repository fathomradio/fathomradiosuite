// SPDX-License-Identifier: GPL-2.0-or-later

//! Wires that must say yes before this station keys its radio.
//!
//! Two kinds, both on the control lines of a serial port, which need no
//! program at the other end:
//!
//! - **A contact.** An amplifier, an antenna switch or a safety relay raises
//!   an input line while it is ready. The station looks before every key and
//!   ten times a second during one.
//! - **Another computer.** A null modem cable joins two stations. Each raises
//!   its RTS line only while its radio does not transmit, and reads the line
//!   of the other one on CTS. To key, a station takes its line down, waits
//!   until the other one must have seen that, and looks once more. When both
//!   ask in the same instant at most one transmits, and maybe none.
//!
//! A line that is down means no. So does a cable that was pulled, a computer
//! that is off and a port that cannot be read. None of this sees a key that
//! did not come from a station, unless the contact does.

use std::io::{self, ErrorKind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use fathom_ipc::InterlockReport;
use fathom_rig::ptt::Ptt;

/// How long a line may need to reach the other computer. A USB adapter tells
/// a change some milliseconds late.
const SETTLE: Duration = Duration::from_millis(60);

/// An input line of a serial port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// Clear to send. The station holds RTS up, for a contact between the two.
    Cts,
    /// Data set ready. The station holds DTR up, for a contact between them.
    Dsr,
    /// Carrier detect. The station holds DTR up here as well.
    Dcd,
}

/// What is at the other end of a wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Something that raises this line while the station may transmit.
    Contact(Input),
    /// The station of another computer, over a null modem cable.
    OtherComputer,
}

/// Where a wire is.
#[derive(Clone, Debug)]
pub enum Wire {
    /// A serial port with nothing else on it.
    Serial(PathBuf),
    /// No port at all, for tests.
    Simulated(Simulated),
}

/// One wire, as the operator set it up.
#[derive(Clone, Debug)]
pub struct InterlockConfig {
    /// What the operator calls it.
    pub name: String,
    /// What is at the other end.
    pub end: End,
    /// The port.
    pub wire: Wire,
}

/// A wire without a port.
#[derive(Clone, Debug, Default)]
pub struct Simulated {
    input: Arc<AtomicBool>,
    output: Arc<AtomicBool>,
    broken: Arc<AtomicBool>,
}

impl Simulated {
    /// A wire whose input is down.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The two ends of a null modem cable.
    #[must_use]
    pub fn cable() -> (Self, Self) {
        let near = Self::new();
        let far = Self {
            input: Arc::clone(&near.output),
            output: Arc::clone(&near.input),
            broken: Arc::default(),
        };
        (near, far)
    }

    /// Raise the input or take it down.
    pub fn set_input(&self, up: bool) {
        self.input.store(up, Ordering::SeqCst);
    }

    /// Whether the station holds its line up.
    #[must_use]
    pub fn output(&self) -> bool {
        self.output.load(Ordering::SeqCst)
    }

    /// Let the port fail, as when its adapter is pulled.
    pub fn break_port(&self, broken: bool) {
        self.broken.store(broken, Ordering::SeqCst);
    }

    fn works(&self) -> io::Result<()> {
        if self.broken.load(Ordering::SeqCst) {
            return Err(io::Error::other("the simulated port is gone"));
        }
        Ok(())
    }
}

enum Port {
    Serial(serial2::SerialPort),
    Simulated(Simulated),
}

struct Open {
    name: String,
    end: End,
    port: Port,
}

impl Open {
    fn start(config: &InterlockConfig) -> io::Result<Self> {
        let port = match &config.wire {
            Wire::Serial(path) => Port::Serial(serial2::SerialPort::open(path, 9600)?),
            Wire::Simulated(wire) => Port::Simulated(wire.clone()),
        };
        let open = Self {
            name: config.name.clone(),
            end: config.end,
            port,
        };
        // Opening a port may raise both. The other computer is told that the
        // radio is quiet only after the radio accepted an unkey.
        let (rts, dtr) = match config.end {
            End::OtherComputer => (false, false),
            End::Contact(Input::Cts) => (true, false),
            End::Contact(Input::Dsr | Input::Dcd) => (false, true),
        };
        open.rts(rts)?;
        if let Port::Serial(port) = &open.port {
            port.set_dtr(dtr)?;
        }
        open.up()?;
        Ok(open)
    }

    fn rts(&self, up: bool) -> io::Result<()> {
        match &self.port {
            Port::Serial(port) => port.set_rts(up),
            Port::Simulated(wire) => {
                wire.works()?;
                wire.output.store(up, Ordering::SeqCst);
                Ok(())
            }
        }
    }

    fn up(&self) -> io::Result<bool> {
        match (&self.port, self.end) {
            (Port::Serial(port), End::OtherComputer | End::Contact(Input::Cts)) => port.read_cts(),
            (Port::Serial(port), End::Contact(Input::Dsr)) => port.read_dsr(),
            (Port::Serial(port), End::Contact(Input::Dcd)) => port.read_cd(),
            (Port::Simulated(wire), _) => {
                wire.works()?;
                Ok(wire.input.load(Ordering::SeqCst))
            }
        }
    }

    /// Why this wire does not let the station transmit.
    fn refuses(&self) -> Option<String> {
        let name = &self.name;
        match (self.up(), self.end) {
            (Ok(true), _) => None,
            (Ok(false), End::Contact(_)) => Some(format!("{name} is not ready")),
            (Ok(false), End::OtherComputer) => Some(format!(
                "{name} transmits, or its station or the cable is off"
            )),
            (Err(err), _) => Some(format!("the port of {name} cannot be read: {err}")),
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The wires of this station.
pub(crate) struct Interlocks {
    wires: Vec<Open>,
    /// Why a key was ended, until the station's loop took it.
    ended: Mutex<Option<String>>,
}

impl Interlocks {
    /// Open every wire.
    ///
    /// # Errors
    ///
    /// A port does not open or has no control lines.
    pub(crate) fn start(all: &[InterlockConfig]) -> io::Result<Arc<Self>> {
        let open = |config: &InterlockConfig| {
            Open::start(config)
                .map_err(|e| io::Error::new(e.kind(), format!("interlock {}: {e}", config.name)))
        };
        Ok(Arc::new(Self {
            wires: all.iter().map(open).collect::<io::Result<_>>()?,
            ended: Mutex::default(),
        }))
    }

    /// Look at the wires around every key of `ptt`. `real` is false when no
    /// radio is behind it, so that its unkey proves nothing.
    pub(crate) fn guard(
        self: &Arc<Self>,
        ptt: Box<dyn Ptt>,
        real: Arc<AtomicBool>,
    ) -> Box<dyn Ptt> {
        Box::new(Interlocked {
            ptt,
            all: Arc::clone(self),
            real,
        })
    }

    /// Why a key was ended since this was asked last.
    pub(crate) fn take_ended(&self) -> Option<String> {
        lock(&self.ended).take()
    }

    pub(crate) fn report(&self) -> Vec<InterlockReport> {
        self.wires
            .iter()
            .map(|wire| {
                let why = wire.refuses();
                InterlockReport {
                    name: wire.name.clone(),
                    ready: why.is_none(),
                    why: why.unwrap_or_default(),
                }
            })
            .collect()
    }

    fn others(&self) -> impl Iterator<Item = &Open> {
        self.wires.iter().filter(|w| w.end == End::OtherComputer)
    }

    fn look(&self) -> io::Result<()> {
        match self.wires.iter().find_map(Open::refuses) {
            Some(why) => Err(io::Error::new(ErrorKind::ResourceBusy, why)),
            None => Ok(()),
        }
    }
}

struct Interlocked {
    ptt: Box<dyn Ptt>,
    all: Arc<Interlocks>,
    real: Arc<AtomicBool>,
}

impl Ptt for Interlocked {
    fn set(&mut self, on: bool) -> io::Result<()> {
        if on {
            // Whoever asks while the other one transmits leaves its own line
            // alone.
            self.all.look()?;
            if self.all.others().next().is_some() {
                for other in self.all.others() {
                    other.rts(false)?;
                }
                thread::sleep(SETTLE);
                self.all.look()?;
            }
            lock(&self.all.ended).take();
            return self.ptt.set(true);
        }
        // The radio first: nothing here may delay it. A refused key comes by
        // here too, which puts the line up again.
        self.ptt.set(false)?;
        if self.real.load(Ordering::SeqCst) {
            for other in self.all.others() {
                // A line that stays down blocks the other one, and the report
                // says that the port fails.
                let _ = other.rts(true);
            }
        }
        Ok(())
    }

    fn describe(&self) -> String {
        self.ptt.describe()
    }

    fn still_keyed(&mut self) -> bool {
        // The other computer cannot have keyed while our line is down.
        let contacts = |w: &&Open| w.end != End::OtherComputer;
        let why = self.all.wires.iter().filter(contacts);
        if let Some(why) = why.filter_map(Open::refuses).next() {
            *lock(&self.all.ended) = Some(why);
            return false;
        }
        self.ptt.still_keyed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathom_rig::ptt::{FakePtt, PttSwitch};
    use std::time::Instant;

    fn station(end: End, wire: &Simulated, real: bool) -> (PttSwitch, FakePtt, Arc<Interlocks>) {
        let all = Interlocks::start(&[InterlockConfig {
            name: "Amplifier".into(),
            end,
            wire: Wire::Simulated(wire.clone()),
        }])
        .unwrap();
        let fake = FakePtt::new();
        let ptt = all.guard(Box::new(fake.clone()), Arc::new(AtomicBool::new(real)));
        let switch = PttSwitch::new(ptt, Duration::from_secs(20)).unwrap();
        (switch, fake, all)
    }

    #[test]
    fn a_contact_lets_the_station_key_and_ends_a_key_when_it_opens() {
        let wire = Simulated::new();
        let (switch, fake, all) = station(End::Contact(Input::Cts), &wire, true);
        assert!(wire.output(), "a bare contact needs a line that is up");
        let err = switch.key().map(drop).unwrap_err();
        assert_eq!(err.to_string(), "Amplifier is not ready");
        assert!(!all.report()[0].ready);
        assert!(fake.log().iter().all(|(on, _)| !on));

        wire.set_input(true);
        for pull in [false, true] {
            let guard = switch.key().unwrap();
            assert!(fake.is_keyed());
            thread::sleep(Duration::from_millis(250));
            assert!(guard.holds());
            if pull {
                wire.break_port(true);
            } else {
                wire.set_input(false);
            }
            let since = Instant::now();
            while fake.is_keyed() {
                assert!(since.elapsed() < Duration::from_secs(3));
                thread::sleep(Duration::from_millis(5));
            }
            assert!(all.take_ended().is_some());
            assert_eq!(all.take_ended(), None);
            wire.set_input(true);
        }
        assert!(switch.key().is_err(), "a port that is gone says no");
    }

    #[test]
    fn two_computers_never_transmit_at_once() {
        let (a, b) = Simulated::cable();
        let (one, fake_one, _all) = station(End::OtherComputer, &a, true);
        assert!(one.key().is_err(), "the other station does not run yet");
        let (two, fake_two, _all) = station(End::OtherComputer, &b, true);

        let guard = one.key().unwrap();
        assert!(!a.output());
        assert!(two.key().is_err());
        assert!(b.output(), "one that waits keeps its line up");
        assert!(guard.holds());
        drop(guard);
        drop(two.key().unwrap());

        // Both at once, many times over. Each looks while it is keyed.
        let both = AtomicBool::new(false);
        let keyed = |mine: &PttSwitch, other: &FakePtt, late: u64| {
            for n in 0..12 {
                thread::sleep(Duration::from_millis(n * late));
                if let Ok(guard) = mine.key() {
                    thread::sleep(Duration::from_millis(10));
                    both.fetch_or(other.is_keyed(), Ordering::SeqCst);
                    drop(guard);
                }
            }
        };
        thread::scope(|s| {
            s.spawn(|| keyed(&one, &fake_two, 5));
            s.spawn(|| keyed(&two, &fake_one, 3));
        });
        assert!(!both.load(Ordering::SeqCst));
    }

    #[test]
    fn a_line_goes_up_only_after_the_radio_accepted_the_unkey() {
        struct Stuck(Arc<AtomicBool>);
        impl Ptt for Stuck {
            fn set(&mut self, on: bool) -> io::Result<()> {
                if !on && self.0.load(Ordering::SeqCst) {
                    return Err(io::Error::other("no answer"));
                }
                Ok(())
            }
            fn describe(&self) -> String {
                "stuck".into()
            }
        }
        let wire = Simulated::new();
        wire.set_input(true);
        let config = InterlockConfig {
            name: "Bench".into(),
            end: End::OtherComputer,
            wire: Wire::Simulated(wire.clone()),
        };
        let all = Interlocks::start(&[config]).unwrap();
        assert!(!wire.output(), "nobody knows yet what the radio does");
        let stuck = Arc::new(AtomicBool::new(false));
        let ptt = all.guard(
            Box::new(Stuck(Arc::clone(&stuck))),
            Arc::new(AtomicBool::new(true)),
        );
        let switch = PttSwitch::new(ptt, Duration::from_secs(20)).unwrap();
        assert!(wire.output());
        let guard = switch.key().unwrap();
        stuck.store(true, Ordering::SeqCst);
        drop(guard);
        assert!(!wire.output());
        stuck.store(false, Ordering::SeqCst);
        switch.release().unwrap();
        assert!(wire.output());

        // Without a radio an unkey proves nothing.
        let _none = station(End::OtherComputer, &wire, false);
        assert!(!wire.output());
    }

    #[cfg(unix)]
    #[test]
    fn a_port_without_control_lines_is_refused() {
        // A pseudo terminal has none.
        let (near, _far) = serial2::SerialPort::pair().unwrap();
        let port = Open {
            name: "Relay".into(),
            end: End::Contact(Input::Dsr),
            port: Port::Serial(near),
        };
        assert!(port.refuses().unwrap().contains("cannot be read"));
    }
}
