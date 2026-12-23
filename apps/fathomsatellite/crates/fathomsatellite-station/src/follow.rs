//! Follow one pass with what the station lends.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use fathom_ipc::{
    Band, ClockSource, DialStep, PointStep, RotatorLimits, Session, SuiteEvent, TrackingGrant,
    TrackingRequest, TrackingStep,
};
use fathomsatellite_core::{
    plan_route, sent_hz, Approval, Conditions, ElementSet, Lease, Limits, Observer, Predictor,
    ReceiveTracker, Request, Rotator, Route, StopReason, TrackerConfig,
};
use serde::Serialize;

use crate::dial::Dial;
use crate::{join, ANSWER};

/// The antenna starts for the point of rise this long before it, seconds.
const EARLY_S: f64 = 90.0;
/// The longest the operator may take to answer at the station.
const ANSWERED_WITHIN: Duration = Duration::from_secs(65);
const MAX_HOLD_S: f64 = (TrackingRequest::MAX_HOLD_MS / 1000) as f64;
/// Doppler never moves a carrier further than this part of it for anything
/// in an Earth orbit.
const DOPPLER: f64 = 3e-5;
/// Room for the operator to tune around, Hz.
const ROOM_HZ: f64 = 10_000.0;

/// UTC Unix seconds, and seconds of a clock that never jumps.
pub type Now = Arc<dyn Fn() -> (f64, f64) + Send + Sync>;

/// One pass to follow.
#[derive(Debug, Clone)]
pub struct Plan {
    pub set: ElementSet,
    pub observer: Observer,
    /// The pass, UTC Unix seconds.
    pub start: f64,
    pub end: f64,
    /// The downlink to listen to, at the satellite. None leaves the radio
    /// alone.
    pub downlink_hz: Option<f64>,
    /// The whole passband around it, for the operator to tune in.
    pub passband: Option<(f64, f64)>,
    /// Mode to set at the start. None leaves it.
    pub mode: Option<String>,
    pub rotator: bool,
    /// How exact this computer's clock is, seconds, as the operator says.
    pub clock_s: Option<f64>,
}

impl Plan {
    fn target(&self) -> String {
        let name = self.set.name().unwrap_or_default();
        let name: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
        match name.trim() {
            "" => format!("satellite {}", self.set.catalog_id()),
            name => name.into(),
        }
    }

    fn fm(&self) -> bool {
        self.mode.as_deref().is_some_and(|m| m.contains("FM"))
    }

    /// Where the receiver may be tuned.
    fn band(&self) -> Option<Band> {
        let f = self.downlink_hz?;
        let (low, high) = self.passband.unwrap_or((f, f));
        let (low, high) = (low.min(f), high.max(f));
        let room = high * DOPPLER + ROOM_HZ;
        Some(Band {
            low_hz: (low - room).max(1.0) as u64,
            high_hz: (high + room) as u64,
        })
    }

    fn request(&self, now: f64) -> Result<TrackingRequest, String> {
        if !(self.end > self.start && self.end > now) {
            return Err("This pass is over.".into());
        }
        if self.start - now > MAX_HOLD_S / 2.0 {
            return Err(
                "Ask within 15 minutes of the rise. The station lends for at most 30 minutes."
                    .into(),
            );
        }
        if self
            .downlink_hz
            .is_some_and(|f| !(1e6..=100e9).contains(&f))
        {
            return Err("This downlink is not a frequency a radio can be set to.".into());
        }
        let hold = (self.end - now + ANSWERED_WITHIN.as_secs_f64()).min(MAX_HOLD_S);
        let request = TrackingRequest {
            request_id: format!("pass-{}-{:.0}", self.set.catalog_id(), now * 1000.0),
            target: self.target(),
            hold_ms: (hold * 1000.0) as u64,
            receive: self.band(),
            rotator: self.rotator,
            client: String::new(),
        };
        match request.problem() {
            None => Ok(request),
            Some(_) if request.receive.is_none() && !self.rotator => {
                Err("Choose the receiver, the rotator or both.".into())
            }
            Some(problem) => Err(format!("The station would not take this: {problem}")),
        }
    }
}

/// How far it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    /// Nothing is or was followed.
    #[default]
    Idle,
    /// The operator has to answer at the station.
    Asking,
    /// Allowed, before the rise.
    Waiting,
    Following,
    /// It ended, and does not come back.
    Over,
}

impl Phase {
    pub fn active(self) -> bool {
        matches!(self, Self::Asking | Self::Waiting | Self::Following)
    }
}

/// What the page shows.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub phase: Phase,
    pub satellite: Option<u64>,
    pub target: String,
    /// The dial the station last read, Hz.
    pub dial_hz: Option<u64>,
    /// What is heard there, at the satellite, Hz.
    pub downlink_hz: Option<f64>,
    /// Where the antenna is: azimuth, elevation.
    pub antenna: Option<(f64, f64)>,
    /// Something the operator should know, such as why it ended.
    pub note: String,
    /// When the station takes its equipment back, UTC Unix seconds.
    pub until: Option<f64>,
}

#[derive(Default)]
struct Shared {
    view: View,
    stop: bool,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Follows one pass at a time.
pub struct Follower {
    station: SocketAddr,
    now: Now,
    every: Duration,
    shared: Arc<Mutex<Shared>>,
}

impl Follower {
    /// `every` is the time between two looks at the orbit.
    pub fn new(station: SocketAddr, now: Now, every: Duration) -> Self {
        Self {
            station,
            now,
            every,
            shared: Arc::default(),
        }
    }

    /// Follow with this computer's clock and a look every second.
    pub fn at(station: SocketAddr) -> Self {
        let origin = Instant::now();
        let now = move || {
            let utc = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(f64::NAN, |t| t.as_secs_f64());
            (utc, origin.elapsed().as_secs_f64())
        };
        Self::new(station, Arc::new(now), Duration::from_secs(1))
    }

    pub fn station(&self) -> SocketAddr {
        self.station
    }

    pub fn view(&self) -> View {
        lock(&self.shared).view.clone()
    }

    /// Ask the station to lend what this pass needs. The rest is seen in
    /// [`view`](Self::view).
    ///
    /// # Errors
    ///
    /// Why nothing was asked.
    pub fn follow(&self, plan: Plan) -> Result<(), String> {
        let request = plan.request((self.now)().0)?;
        let mut shared = lock(&self.shared);
        if shared.view.phase.active() {
            return Err(format!("{} is still followed.", shared.view.target));
        }
        *shared = Shared {
            view: View {
                phase: Phase::Asking,
                satellite: Some(plan.set.catalog_id()),
                target: request.target.clone(),
                ..View::default()
            },
            stop: false,
        };
        drop(shared);
        let run = Run {
            station: self.station,
            now: Arc::clone(&self.now),
            every: self.every,
            shared: Arc::clone(&self.shared),
            dial: Dial::new(if plan.fm() { 5_000 } else { 0 }),
            stale: true,
            plan,
            request,
        };
        thread::spawn(move || {
            let shared = Arc::clone(&run.shared);
            let why = run.whole();
            let mut shared = lock(&shared);
            shared.view.phase = Phase::Over;
            shared.view.note = why;
            shared.view.until = None;
        });
        Ok(())
    }

    /// Stop at once and give everything back.
    pub fn stop(&self) {
        lock(&self.shared).stop = true;
    }
}

impl Drop for Follower {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Run {
    station: SocketAddr,
    now: Now,
    every: Duration,
    shared: Arc<Mutex<Shared>>,
    plan: Plan,
    request: TrackingRequest,
    dial: Dial,
    /// The rotator's place is not known.
    stale: bool,
}

/// What the station said that matters here.
enum Said {
    Nothing,
    Granted(TrackingGrant),
    /// The operator has turned the dial.
    Turned(u64),
    Ended(String),
}

/// The station's reason, as a sentence.
fn sentence(why: &str) -> String {
    let mut chars = why.trim().trim_end_matches('.').chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    format!("{}{}.", first.unwrap_or_default(), chars.as_str())
}

/// Where the antenna should be at `utc`, in the rotator's own degrees.
fn aim(route: &Route, utc: f64) -> Option<(f64, f64)> {
    let after = route.points.partition_point(|p| p.sky.utc <= utc);
    route.points[after.saturating_sub(1)].command
}

impl Run {
    fn whole(mut self) -> String {
        let mut session = match join(self.station, "fathomsatellite") {
            Ok(session) => session,
            Err(why) => return why,
        };
        let why = self.pass(&mut session);
        let _ = session.send(&SuiteEvent::TrackingRelease {
            request_id: self.request.request_id.clone(),
        });
        why
    }

    /// Better known than the operator's word, when the station has a
    /// reference of its own.
    fn clock(&self, session: &mut Session) -> Option<f64> {
        let reference = session.report(ANSWER).ok().and_then(|r| r.clock);
        reference
            .filter(|c| c.source == ClockSource::Gps && !c.stale)
            .and_then(|c| Some((c.offset_ms?.unsigned_abs() + c.uncertainty_ms?) as f64 / 1000.0))
            .or(self.plan.clock_s)
    }

    fn pass(&mut self, session: &mut Session) -> String {
        let api = fathom_ipc::ApiVersion::TRACKING;
        if !session.peer_api().supports(api) {
            return "This station is too old to lend its receiver. Update it.".into();
        }
        let lost = |e: std::io::Error| format!("The station was lost: {e}");
        let clock = self.clock(session);
        let request = self.request.clone();
        if let Err(e) = session.send(&SuiteEvent::TrackingRequest { request }) {
            return lost(e);
        }
        let asked = Instant::now();
        let grant = loop {
            if lock(&self.shared).stop {
                return "Stopped here before the station answered.".into();
            }
            if asked.elapsed() > ANSWERED_WITHIN {
                return "Nobody answered at the station.".into();
            }
            match self.hear(session) {
                Ok(Said::Granted(grant)) => break grant,
                Ok(Said::Ended(why)) => return why,
                Ok(_) => {}
                Err(e) => return lost(e),
            }
        };
        self.lent(session, &grant, clock)
    }

    fn conditions(&self, clock_uncertainty_s: Option<f64>, owner_connected: bool) -> Conditions {
        let (utc, monotonic_s) = (self.now)();
        Conditions {
            utc,
            monotonic_s,
            clock_uncertainty_s,
            owner_connected,
            // The station watches the rotator and says when it is stale.
            telemetry_utc: (!self.stale).then_some(utc),
        }
    }

    fn tracker(
        &self,
        grant: &TrackingGrant,
        now: &Conditions,
    ) -> Result<(ReceiveTracker, Route, f64), String> {
        let plan = &self.plan;
        let predictor = Predictor::new(plan.set.clone())?;
        let until = now.utc + grant.hold_ms as f64 / 1000.0;
        // A pass longer than the lease is followed as long as the lease lasts.
        let end = plan.end.min(until.floor());
        let start = plan.start - EARLY_S;
        let limits = grant.limits.unwrap_or_default();
        let sky = predictor
            .sky_track(&plan.observer, start.max(now.utc - 2.0), end + 2.0, 2.0)
            .map_err(|e| e.to_string())?;
        let route = plan_route(&sky, &rotator(&limits)).map_err(|e| e.to_string())?;
        let mut config = TrackerConfig::new(plan.observer, plan.downlink_hz.unwrap_or(1e8));
        config.rotator = plan.rotator;
        config.limits = Limits {
            // The route knows what the rotator can reach.
            min_elevation_deg: -90.0,
            tuning_step_hz: if plan.fm() { 500.0 } else { 20.0 },
            ..Limits::default()
        };
        let mut tracker = ReceiveTracker::new(predictor, config);
        let approval = Approval {
            id: grant.lease,
            catalog_id: plan.set.catalog_id(),
            aos_utc: start,
            los_utc: end,
            lease: Lease {
                id: grant.lease,
                expires_utc: until as i64,
            },
        };
        tracker
            .arm(approval, now)
            .map_err(|e| sentence(&e.to_string()))?;
        Ok((tracker, route, end))
    }

    fn lent(&mut self, session: &mut Session, grant: &TrackingGrant, clock: Option<f64>) -> String {
        let began = self.conditions(clock, true);
        let (mut tracker, route, end) = match self.tracker(grant, &began) {
            Ok(ready) => ready,
            Err(why) => return why,
        };
        let whole = end >= self.plan.end;
        let predictor = match Predictor::new(self.plan.set.clone()) {
            Ok(predictor) => predictor,
            Err(why) => return why,
        };
        lock(&self.shared).view.until = Some(end);
        let mut due = Instant::now();
        loop {
            // The orbit is looked at on time, and the station heard meanwhile.
            let heard = self.hear(session);
            if lock(&self.shared).stop {
                tracker.local_stop();
                return "Stopped here.".into();
            }
            match heard {
                Ok(Said::Ended(why)) => {
                    tracker.lease_revoked();
                    return why;
                }
                Ok(Said::Turned(hz)) => {
                    let utc = (self.now)().0;
                    let there = predictor
                        .look(&self.plan.observer, utc)
                        .ok()
                        .and_then(|look| sent_hz(hz as f64, look.range_rate_km_s).ok());
                    if let Some(there) = there {
                        tracker.retune(there);
                        self.plan.downlink_hz = Some(there);
                    }
                }
                Ok(_) => {}
                Err(e) => {
                    tracker.tick(&self.conditions(clock, false));
                    return format!("The station was lost: {e}");
                }
            }
            if Instant::now() < due {
                continue;
            }
            due = Instant::now() + self.every;
            let now = self.conditions(clock, true);
            let mut step = TrackingStep {
                lease: grant.lease,
                ..TrackingStep::default()
            };
            for request in tracker.tick(&now) {
                match request {
                    Request::Point { .. } => {
                        step.point =
                            aim(&route, now.utc).map(|(azimuth_deg, elevation_deg)| PointStep {
                                azimuth_deg,
                                elevation_deg,
                            });
                    }
                    Request::TuneReceiver { downlink_hz } => self.dial.want(downlink_hz as u64),
                    Request::Stop { reason } => {
                        return match reason {
                            StopReason::PassEnded if !whole => {
                                "The station lends for at most 30 minutes, and they are over."
                                    .into()
                            }
                            reason => sentence(&reason.to_string()),
                        }
                    }
                    Request::Release { .. } => {}
                }
            }
            if let Some(band) = self.request.receive {
                let first = self.dial.untouched();
                step.dial = self
                    .dial
                    .next(Instant::now())
                    .filter(|(_, to)| band.contains(*to))
                    .map(|(from_hz, to_hz)| DialStep {
                        from_hz,
                        to_hz,
                        mode: self.plan.mode.clone().filter(|_| first),
                    });
            }
            self.show(now.utc >= self.plan.start);
            // An empty step says that this app is still there.
            if let Err(e) = session.send(&SuiteEvent::TrackingStep { step }) {
                return format!("The station was lost: {e}");
            }
        }
    }

    fn show(&self, risen: bool) {
        let mut shared = lock(&self.shared);
        let view = &mut shared.view;
        view.phase = if risen {
            Phase::Following
        } else {
            Phase::Waiting
        };
        view.downlink_hz = self.plan.downlink_hz;
    }

    /// Wait a moment for the station.
    fn hear(&mut self, session: &mut Session) -> std::io::Result<Said> {
        let wait = (self.every / 4).min(Duration::from_millis(100));
        let Some(event) = session.recv_timeout(wait)? else {
            return Ok(Said::Nothing);
        };
        Ok(match event {
            SuiteEvent::TrackingGrant { grant } if grant.request_id == self.request.request_id => {
                Said::Granted(grant)
            }
            SuiteEvent::TrackingEnd { end } if end.request_id == self.request.request_id => {
                Said::Ended(sentence(&end.reason))
            }
            SuiteEvent::RigState { snapshot } if self.request.receive.is_some() => {
                let turned = self.dial.seen(snapshot.freq_hz);
                lock(&self.shared).view.dial_hz = self.dial.read();
                if turned {
                    Said::Turned(snapshot.freq_hz)
                } else {
                    Said::Nothing
                }
            }
            SuiteEvent::RotatorState { state } if self.request.rotator => {
                self.stale = state.stale;
                lock(&self.shared).view.antenna = Some((state.azimuth_deg, state.elevation_deg));
                Said::Nothing
            }
            _ => Said::Nothing,
        })
    }
}

fn rotator(limits: &RotatorLimits) -> Rotator {
    Rotator {
        min_azimuth_deg: limits.azimuth_deg.0,
        max_azimuth_deg: limits.azimuth_deg.1,
        min_elevation_deg: limits.elevation_deg.0,
        max_elevation_deg: limits.elevation_deg.1,
        azimuth_rate_deg_s: None,
        elevation_rate_deg_s: None,
    }
}
