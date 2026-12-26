// SPDX-License-Identifier: MIT

//! The gateway's session with the station: an ordinary client on loopback.
//!
//! [`Station::tune`] and [`Station::stop`] are the only ways in. [`Order`] can
//! only name a dial, a mode and a filter, and a stop can only end things.
//! Nothing here can ask for the lease or key.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathom_ipc::{
    open, ConnectOptions, Session, StationLink, StationReport, SuiteEvent, SuitePeer,
};
use fathom_pairing::http::lock;
use serde::Serialize;

use crate::aerial::AerialOrder;

const REFRESH: Duration = Duration::from_millis(500);
/// A report older than this says nothing about now.
const OLD: Duration = Duration::from_secs(3);
/// An order older than this is dropped.
pub(crate) const ORDER_LIFE: Duration = Duration::from_secs(2);
/// A stop older than this is dropped: the station was away meanwhile, and
/// losing it ends every transmission too.
const STOP_LIFE: Duration = Duration::from_secs(5);
const RETRY: Duration = Duration::from_secs(1);
const LOWEST_HZ: u64 = 10_000;
const HIGHEST_HZ: u64 = 250_000_000_000;
const MODES: [&str; 11] = [
    "USB", "LSB", "CW", "CWR", "AM", "FM", "PKTUSB", "PKTLSB", "RTTY", "RTTYR", "DATA",
];

/// The widths of the receive filter that can be asked for, in hertz.
const FILTERS: std::ops::RangeInclusive<i32> = 50..=20_000;

/// Set the dial, and the mode and the filter when they are given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Order {
    hz: u64,
    mode: Option<&'static str>,
    filter_hz: Option<i32>,
}

fn known(mode: &str) -> Option<&'static str> {
    MODES.iter().find(|known| **known == mode).copied()
}

impl Order {
    pub(crate) fn new(hz: u64, mode: Option<&str>, filter_hz: Option<i32>) -> Result<Self, String> {
        if !(LOWEST_HZ..=HIGHEST_HZ).contains(&hz) {
            return Err("This frequency is out of range".into());
        }
        let mode = match mode {
            None => None,
            Some(name) => Some(known(name).ok_or("This mode is not known")?),
        };
        if filter_hz.is_some_and(|hz| !FILTERS.contains(&hz)) {
            return Err("This filter is too narrow or too wide".into());
        }
        Ok(Self {
            hz,
            mode,
            filter_hz,
        })
    }

    fn event(&self) -> SuiteEvent {
        SuiteEvent::SetDial {
            freq_hz: self.hz,
            mode: self.mode.map(str::to_string),
            passband_hz: self.filter_hz,
        }
    }
}

/// Asked again just before the order goes to the station.
type StillAllowed = Box<dyn Fn() -> bool + Send>;

struct Queued {
    order: Order,
    at: Instant,
    allowed: StillAllowed,
}

/// What a viewer sees. Every field is chosen here, so one that is added to the
/// station's report stays in the station.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct View {
    pub dial_hz: u64,
    pub mode: String,
    /// The width of the receive filter. None when the radio does not tell it,
    /// and then it cannot be set either.
    pub filter_hz: Option<i32>,
    pub split_hz: Option<u64>,
    /// There is a radio, and it answers.
    pub radio: bool,
    /// The dial is too old to trust.
    pub stale: bool,
    pub transmitting: bool,
    /// Stopped until the operator at the station allows it again.
    pub stopped: bool,
    /// The kind of app that holds the transmitter, never its own name.
    pub by: Option<&'static str>,
    pub callsign: Option<String>,
}

fn view(report: &StationReport, callsign: Option<String>) -> View {
    let lease = report.lease.as_ref();
    View {
        dial_hz: report.rig.freq_hz,
        mode: report.rig.mode.clone(),
        filter_hz: Some(report.rig.passband_hz).filter(|hz| *hz > 0),
        split_hz: report.rig.split.then_some(report.rig.tx_freq_hz),
        radio: report.cat.radio != "none" && report.cat.answering,
        stale: report.cat.stale,
        transmitting: lease.is_some_and(|l| l.keyed),
        stopped: report.tx_stopped,
        by: lease.map(|l| {
            let peer = report.clients.iter().find(|c| c.client == l.client);
            peer.map_or("An app", |c| app(c.peer))
        }),
        callsign,
    }
}

fn app(peer: SuitePeer) -> &'static str {
    match peer {
        SuitePeer::FathomCw => "FathomCW",
        SuitePeer::FathomDigital => "FathomDigital",
        SuitePeer::FathomModem => "FathomModem",
        SuitePeer::FathomLogger => "FathomLogger",
        SuitePeer::FathomSatellite => "FathomSatellite",
        SuitePeer::FathomSdr => "FathomSDR",
        SuitePeer::WsjtX => "WSJT-X",
        SuitePeer::Station => "The station",
        SuitePeer::Plugin => "A plugin",
    }
}

/// The antenna, for a device that may use it. None when the station has
/// neither a rotator nor named sockets.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct AerialView {
    /// Where it points, in degrees. None without a rotator that answers.
    azimuth: Option<f64>,
    rotator: bool,
    turning: bool,
    /// Where it turns to.
    to: Option<f64>,
    /// How the last turn ended, or why it could not be.
    note: Option<String>,
    antenna: Option<String>,
    antennas: Vec<String>,
}

impl AerialView {
    /// Why an order cannot be carried out, before it goes to the station.
    pub(crate) fn fits(&self, order: &AerialOrder) -> Result<(), &'static str> {
        match order {
            AerialOrder::Stop => Ok(()),
            AerialOrder::Turn(_) if self.azimuth.is_none() => Err("The rotator is not answering"),
            AerialOrder::Turn(_) if self.turning => Err("The antenna is turning. Stop it first"),
            AerialOrder::Choose(name) if !self.antennas.contains(name) => {
                Err("The radio has no antenna of this name")
            }
            _ => Ok(()),
        }
    }
}

fn aerial(report: &StationReport) -> Option<AerialView> {
    let extras = report.extras.clone().unwrap_or_default();
    let turn = report.pointing.as_ref();
    let rotator = report.rotator.is_some();
    if !rotator && extras.antennas.is_empty() {
        return None;
    }
    Some(AerialView {
        azimuth: report
            .rotator
            .filter(|r| !r.stale)
            .map(|r| r.azimuth_deg.rem_euclid(360.0)),
        rotator,
        turning: turn.is_some_and(|t| t.turning),
        to: turn
            .filter(|t| t.turning)
            .and_then(|t| t.to)
            .map(|to| to.azimuth_deg.rem_euclid(360.0)),
        note: turn.filter(|t| t.over).and_then(|t| t.note.clone()),
        antenna: extras.antenna,
        antennas: extras.antennas,
    })
}

type Newest = Arc<Mutex<Option<(Instant, StationReport)>>>;
/// Who wants everything stopped, and since when.
type Halt = Arc<Mutex<Option<(Instant, String)>>>;

pub(crate) struct Station {
    newest: Newest,
    orders: SyncSender<Queued>,
    halt: Halt,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Station {
    pub(crate) fn start(addr: SocketAddr) -> std::io::Result<Self> {
        let (orders, inbox) = sync_channel(16);
        let newest = Newest::default();
        let halt = Halt::default();
        let stop = Arc::new(AtomicBool::new(false));
        let (newest_thread, stop_thread) = (Arc::clone(&newest), Arc::clone(&stop));
        let halt_thread = Arc::clone(&halt);
        let join = thread::Builder::new()
            .name("gateway-station".into())
            .spawn(move || {
                while !stop_thread.load(Ordering::SeqCst) {
                    if let Some(mut session) = connect(addr) {
                        serve(
                            &mut session,
                            &inbox,
                            &halt_thread,
                            &newest_thread,
                            &stop_thread,
                        );
                    }
                    *lock(&newest_thread) = None;
                    let again = Instant::now() + RETRY;
                    // Orders given while there was no station are not kept.
                    while Instant::now() < again && !stop_thread.load(Ordering::SeqCst) {
                        let _ = inbox.recv_timeout(Duration::from_millis(100));
                    }
                }
            })?;
        Ok(Self {
            newest,
            orders,
            halt,
            stop,
            join: Some(join),
        })
    }

    /// None when the station is not answering.
    pub(crate) fn view(&self, callsign: Option<String>) -> Option<View> {
        lock(&self.newest)
            .as_ref()
            .filter(|(at, _)| at.elapsed() < OLD)
            .map(|(_, report)| view(report, callsign))
    }

    pub(crate) fn aerial(&self) -> Option<AerialView> {
        lock(&self.newest)
            .as_ref()
            .filter(|(at, _)| at.elapsed() < OLD)
            .and_then(|(_, report)| aerial(report))
    }

    /// Stop the whole station at once, for the device called `by`. It goes
    /// before every order, and is not kept while there is no station.
    pub(crate) fn stop(&self, by: &str) -> Result<(), String> {
        self.view(None).ok_or("The station is not answering")?;
        *lock(&self.halt) = Some((Instant::now(), by.to_string()));
        Ok(())
    }

    pub(crate) fn tune(&self, mut order: Order, allowed: StillAllowed) -> Result<(), String> {
        let now = self.view(None).ok_or("The station is not answering")?;
        if !now.radio {
            return Err("The radio is not answering".into());
        }
        if now.transmitting {
            return Err("The radio is transmitting".into());
        }
        if order.filter_hz.is_some() {
            if now.filter_hz.is_none() {
                return Err("The filter of this radio cannot be set from here".into());
            }
            // The radio takes a filter only together with a mode.
            if order.mode.is_none() {
                order.mode = Some(known(&now.mode).ok_or("Choose a mode with the filter")?);
            }
        }
        self.orders
            .try_send(Queued {
                order,
                at: Instant::now(),
                allowed,
            })
            .map_err(|_| "The station is busy".into())
    }
}

impl Drop for Station {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn connect(addr: SocketAddr) -> Option<Session> {
    let link = open(&ConnectOptions {
        addr,
        peer: SuitePeer::Station,
        version: env!("CARGO_PKG_VERSION").into(),
        client: "gateway".into(),
        ..ConnectOptions::default()
    });
    match link {
        Ok(StationLink::Live(session)) => Some(session),
        _ => None,
    }
}

/// Until the station goes away or the gateway stops.
fn serve(
    session: &mut Session,
    inbox: &Receiver<Queued>,
    halt: &Halt,
    newest: &Newest,
    stop: &AtomicBool,
) {
    let mut next = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        let wanted = lock(halt).take();
        if let Some((_, by)) = wanted.filter(|(at, _)| at.elapsed() <= STOP_LIFE) {
            let client = String::new();
            if session
                .send(&SuiteEvent::StationStop { client, by })
                .is_err()
            {
                return;
            }
            // Orders given before the stop are dropped, and the page hears of
            // it at once.
            while inbox.try_recv().is_ok() {}
            next = Instant::now();
        }
        if Instant::now() >= next {
            next = Instant::now() + REFRESH;
            let Ok(report) = session.report(ORDER_LIFE) else {
                return;
            };
            *lock(newest) = Some((Instant::now(), report));
            // Spots and messages of other apps are not for the gateway.
            if session.drain().is_err() {
                return;
            }
        }
        let left = next.saturating_duration_since(Instant::now());
        match inbox.recv_timeout(left.min(Duration::from_millis(100))) {
            Ok(queued) => {
                if queued.at.elapsed() > ORDER_LIFE || !(queued.allowed)() {
                    continue;
                }
                if session.send(&queued.order.event()).is_err() {
                    return;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathom_ipc::{ApiVersion, CatHealth, ClientReport, LeaseReport, RigSnapshot};

    #[test]
    fn an_order_is_a_known_dial_and_mode() {
        let order = Order::new(14_025_000, Some("CW"), None).unwrap();
        assert!(matches!(
            order.event(),
            SuiteEvent::SetDial { freq_hz: 14_025_000, mode: Some(m), passband_hz: None } if m == "CW"
        ));
        assert!(Order::new(0, None, None).is_err());
        assert!(Order::new(u64::MAX, None, None).is_err());
        for width in [i32::MIN, 0, 49, 20_001] {
            assert!(Order::new(14_025_000, None, Some(width)).is_err());
        }
        assert!(Order::new(14_025_000, None, Some(500)).is_ok());
        for mode in ["", "cw", "CW\nT 1", "T"] {
            assert!(
                Order::new(14_025_000, Some(mode), None).is_err(),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn a_view_leaves_out_names_and_devices() {
        let report = StationReport {
            api: ApiVersion::CURRENT,
            version: "secret-version".into(),
            uptime_ms: 1,
            armed: true,
            max_key_ms: 1,
            watchdog_trips: 0,
            radio_reason: "secret-reason".into(),
            cat: CatHealth {
                radio: "secret-radio".into(),
                answering: true,
                last_answer_ms: Some(1),
                stale: false,
            },
            rig: RigSnapshot {
                freq_hz: 14_025_000,
                mode: "CW".into(),
                radio: "secret-radio".into(),
                ..RigSnapshot::default()
            },
            lease: Some(LeaseReport {
                client: "secret-laptop-tx".into(),
                lease: 1,
                keyed: true,
            }),
            clients: vec![ClientReport {
                client: "secret-laptop-tx".into(),
                peer: SuitePeer::FathomCw,
                version: "1".into(),
                api: ApiVersion::CURRENT,
                health: Vec::new(),
            }],
            audio: Vec::new(),
            audio_fault: Some("secret-card".into()),
            clock: None,
            tracking: None,
            rotator: None,
            pointing: None,
            setup: None,
            tx_stopped: false,
            forwards: Vec::new(),
            decoders: Vec::new(),
            events: Vec::new(),
            radios: Vec::new(),
            second: None,
            extras: None,
            interlocks: Vec::new(),
        };
        let shown = view(&report, None);
        assert_eq!((shown.dial_hz, shown.by), (14_025_000, Some("FathomCW")));
        assert!(shown.transmitting && shown.radio);
        let text = serde_json::to_string(&shown).unwrap();
        assert!(!text.contains("secret"), "{text}");
        assert!(text.contains("\"callsign\":null"));
    }
}
