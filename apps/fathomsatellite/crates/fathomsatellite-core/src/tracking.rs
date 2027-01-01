//! Armed receive tracking for one pass.
//!
//! [`ReceiveTracker`] turns a prediction into receive-only requests for a
//! station owner: where to point the antenna and where to tune the
//! receiver. It sends nothing itself, never asks for an uplink or
//! transmission, and holds no clock: the caller passes the time and the
//! station's condition on every [`tick`](ReceiveTracker::tick).
//!
//! Tracking must be armed with an operator's [`Approval`] for one pass,
//! under a lease from the station owner. Any loss stops it for good: the
//! owner, the clock, the elements, the rotator's telemetry, the lease, a
//! local stop or the end of the pass. A stop asks the owner to stop motion
//! and release the lease. Nothing resumes on reconnect; tracking again
//! needs a new approval.

use std::collections::BTreeSet;
use std::fmt;

use crate::elements::{Freshness, FreshnessPolicy};
use crate::geometry::Observer;
use crate::predict::Predictor;
use crate::tuning::heard_hz;

/// A lease on the station's receiver and rotator, granted by its owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lease {
    pub id: u64,
    /// UTC Unix seconds when the lease ends.
    pub expires_utc: i64,
}

/// An operator's approval to track one pass. Each approval arms once. Its
/// lease must last past the end of the pass.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Approval {
    /// Unique per approval.
    pub id: u64,
    pub catalog_id: u64,
    /// The pass, UTC Unix seconds.
    pub aos_utc: f64,
    pub los_utc: f64,
    pub lease: Lease,
}

/// What the antenna may do, and how small a change is worth a request.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    pub min_azimuth_deg: f64,
    pub max_azimuth_deg: f64,
    pub min_elevation_deg: f64,
    pub max_elevation_deg: f64,
    /// Pointing requests are sent when the target has moved this far.
    pub pointing_step_deg: f64,
    /// Tuning requests are sent when the downlink has moved this far.
    pub tuning_step_hz: f64,
    /// Tune in whole steps of this, Hz. Zero tunes to the hertz.
    pub tuning_grid_hz: f64,
    /// Where the whole steps are counted from, Hz. Behind a converter it is the
    /// converter's own frequency, so that the radio gets whole steps.
    pub tuning_grid_from_hz: f64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            min_azimuth_deg: 0.0,
            max_azimuth_deg: 360.0,
            min_elevation_deg: 0.0,
            max_elevation_deg: 90.0,
            pointing_step_deg: 1.0,
            tuning_step_hz: 10.0,
            tuning_grid_hz: 0.0,
            tuning_grid_from_hz: 0.0,
        }
    }
}

/// How the tracker judges its inputs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackerConfig {
    pub observer: Observer,
    /// The downlink to receive, at the satellite, Hz.
    pub downlink_at_satellite_hz: f64,
    /// Whether the lease has a rotator. Without one nothing is pointed and
    /// no telemetry is needed.
    pub rotator: bool,
    pub limits: Limits,
    pub freshness: FreshnessPolicy,
    /// Clock uncertainty above this stops tracking, seconds.
    pub clock_limit_s: f64,
    /// UTC moving this much more or less than the monotonic clock between
    /// ticks is a clock jump, seconds.
    pub max_clock_step_s: f64,
    /// Rotator telemetry older than this stops tracking, seconds.
    pub telemetry_timeout_s: f64,
    /// Tune for this long from now, seconds: a radio takes a moment to get
    /// there, and stays until the next step.
    pub lead_s: f64,
}

impl TrackerConfig {
    pub fn new(observer: Observer, downlink_at_satellite_hz: f64) -> Self {
        Self {
            observer,
            downlink_at_satellite_hz,
            rotator: true,
            limits: Limits::default(),
            freshness: FreshnessPolicy::default(),
            clock_limit_s: 1.0,
            max_clock_step_s: 2.0,
            telemetry_timeout_s: 10.0,
            lead_s: 0.0,
        }
    }
}

/// The station's condition at one tick, as the caller sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Conditions {
    /// UTC Unix seconds.
    pub utc: f64,
    /// A clock that never jumps, seconds from any origin.
    pub monotonic_s: f64,
    /// Known UTC uncertainty, seconds. `None` when unknown.
    pub clock_uncertainty_s: Option<f64>,
    /// Whether the station owner is connected.
    pub owner_connected: bool,
    /// UTC of the rotator's last position report, if any.
    pub telemetry_utc: Option<f64>,
}

/// A request for the station owner. All are receive-only.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Request {
    /// Point the antenna.
    Point {
        azimuth_deg: f64,
        elevation_deg: f64,
    },
    /// Tune the receiver to this downlink, Hz.
    TuneReceiver { downlink_hz: f64 },
    /// Stop any motion now.
    Stop { reason: StopReason },
    /// Give the lease back.
    Release { lease: Lease },
}

/// Why tracking stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    LocalStop,
    PassEnded,
    OwnerLost,
    LeaseRevoked,
    ClockJump,
    ClockUncertain,
    ElementsStale,
    TelemetryLost,
    Propagation,
}

impl fmt::Display for StopReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::LocalStop => "stopped locally",
            Self::PassEnded => "the pass ended",
            Self::OwnerLost => "the station owner was lost",
            Self::LeaseRevoked => "the station owner revoked the lease",
            Self::ClockJump => "the clock jumped",
            Self::ClockUncertain => "the clock is no longer trusted",
            Self::ElementsStale => "the orbital elements went stale",
            Self::TelemetryLost => "rotator telemetry was lost",
            Self::Propagation => "the orbit could not be propagated",
        })
    }
}

/// Why arming was refused. Nothing changes then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArmError {
    /// Already armed or tracking.
    Busy,
    /// The approval is for another satellite.
    WrongSatellite,
    /// This approval already armed once.
    ApprovalUsed,
    /// The pass has ended, or its window is empty.
    PassOver,
    /// The lease ends before the pass does.
    LeaseTooShort,
    ElementsStale,
    /// The clock's uncertainty is unknown or above the limit.
    ClockUntrusted,
    OwnerAbsent,
}

impl fmt::Display for ArmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Busy => "already armed",
            Self::WrongSatellite => "the approval is for another satellite",
            Self::ApprovalUsed => "this approval was already used; ask for a new one",
            Self::PassOver => "the pass is over",
            Self::LeaseTooShort => "the lease ends before the pass",
            Self::ElementsStale => "the orbital elements are stale",
            Self::ClockUntrusted => "the clock's accuracy is unknown or too poor",
            Self::OwnerAbsent => "the station owner is not connected",
        })
    }
}

impl std::error::Error for ArmError {}

/// Where the tracker is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackPhase {
    /// Never armed.
    Idle,
    /// Armed, waiting for acquisition.
    Armed,
    /// In the pass, sending requests.
    Tracking,
    /// Stopped for good; arming again needs a new approval.
    Stopped(StopReason),
}

/// Receive tracking for one satellite.
#[derive(Debug, Clone)]
pub struct ReceiveTracker {
    predictor: Predictor,
    config: TrackerConfig,
    phase: TrackPhase,
    approval: Option<Approval>,
    used: BTreeSet<u64>,
    /// UTC and monotonic time at the last arm or tick.
    last: Option<(f64, f64)>,
    last_point: Option<(f64, f64)>,
    last_tune: Option<f64>,
}

impl ReceiveTracker {
    pub fn new(predictor: Predictor, config: TrackerConfig) -> Self {
        Self {
            predictor,
            config,
            phase: TrackPhase::Idle,
            approval: None,
            used: BTreeSet::new(),
            last: None,
            last_point: None,
            last_tune: None,
        }
    }

    pub fn phase(&self) -> TrackPhase {
        self.phase
    }

    /// Follow another downlink of the same satellite from the next tick on,
    /// such as when the operator has turned the dial. This never arms.
    pub fn retune(&mut self, downlink_at_satellite_hz: f64) {
        self.config.downlink_at_satellite_hz = downlink_at_satellite_hz;
        self.last_tune = None;
    }

    /// Arm for the approved pass.
    ///
    /// # Errors
    ///
    /// See [`ArmError`]. A refusal changes nothing.
    pub fn arm(&mut self, approval: Approval, now: &Conditions) -> Result<(), ArmError> {
        if matches!(self.phase, TrackPhase::Armed | TrackPhase::Tracking) {
            return Err(ArmError::Busy);
        }
        if approval.catalog_id != self.predictor.set().catalog_id() {
            return Err(ArmError::WrongSatellite);
        }
        if self.used.contains(&approval.id) {
            return Err(ArmError::ApprovalUsed);
        }
        if !(approval.los_utc > approval.aos_utc && now.utc < approval.los_utc) {
            return Err(ArmError::PassOver);
        }
        if (approval.lease.expires_utc as f64) < approval.los_utc {
            return Err(ArmError::LeaseTooShort);
        }
        if self.elements_stale(now.utc) {
            return Err(ArmError::ElementsStale);
        }
        if !self.clock_trusted(now) {
            return Err(ArmError::ClockUntrusted);
        }
        if !now.owner_connected {
            return Err(ArmError::OwnerAbsent);
        }
        self.used.insert(approval.id);
        self.approval = Some(approval);
        self.phase = TrackPhase::Armed;
        self.last = Some((now.utc, now.monotonic_s));
        self.last_point = None;
        self.last_tune = None;
        Ok(())
    }

    /// Take the station's condition and return the requests it calls for.
    /// After a stop this returns nothing, whatever the conditions.
    pub fn tick(&mut self, now: &Conditions) -> Vec<Request> {
        if !matches!(self.phase, TrackPhase::Armed | TrackPhase::Tracking) {
            return Vec::new();
        }
        let approval = self.approval.expect("armed with an approval");
        let (last_utc, last_mono) = self.last.expect("armed at a time");
        self.last = Some((now.utc, now.monotonic_s));
        let drift = (now.utc - last_utc) - (now.monotonic_s - last_mono);
        let stop = if !now.owner_connected {
            Some(StopReason::OwnerLost)
        } else if !drift.is_finite() || drift.abs() > self.config.max_clock_step_s {
            Some(StopReason::ClockJump)
        } else if !self.clock_trusted(now) {
            Some(StopReason::ClockUncertain)
        } else if now.utc >= approval.los_utc {
            Some(StopReason::PassEnded)
        } else if self.elements_stale(now.utc) {
            Some(StopReason::ElementsStale)
        } else if self.config.rotator && now.utc >= approval.aos_utc && !self.telemetry_current(now)
        {
            Some(StopReason::TelemetryLost)
        } else {
            None
        };
        if let Some(reason) = stop {
            return self.stop(reason);
        }
        if now.utc < approval.aos_utc {
            return Vec::new();
        }
        self.phase = TrackPhase::Tracking;
        let Ok(look) = self.predictor.look(&self.config.observer, now.utc) else {
            return self.stop(StopReason::Propagation);
        };
        let ahead = self
            .predictor
            .look(&self.config.observer, now.utc + self.config.lead_s);
        let Ok(ahead) = ahead else {
            return self.stop(StopReason::Propagation);
        };
        let Ok(mut downlink_hz) =
            heard_hz(self.config.downlink_at_satellite_hz, ahead.range_rate_km_s)
        else {
            return self.stop(StopReason::Propagation);
        };
        let limits = self.config.limits;
        if limits.tuning_grid_hz > 0.0 {
            let from = limits.tuning_grid_from_hz;
            let steps = ((downlink_hz - from) / limits.tuning_grid_hz).round();
            downlink_hz = from + steps * limits.tuning_grid_hz;
        }
        let mut requests = Vec::new();
        let reachable = self.config.rotator
            && (limits.min_azimuth_deg..=limits.max_azimuth_deg).contains(&look.azimuth_deg)
            && (limits.min_elevation_deg..=limits.max_elevation_deg).contains(&look.elevation_deg);
        let moved = self.last_point.is_none_or(|(az, el)| {
            let daz = (look.azimuth_deg - az + 180.0).rem_euclid(360.0) - 180.0;
            daz.abs() >= limits.pointing_step_deg
                || (look.elevation_deg - el).abs() >= limits.pointing_step_deg
        });
        if reachable && moved {
            self.last_point = Some((look.azimuth_deg, look.elevation_deg));
            requests.push(Request::Point {
                azimuth_deg: look.azimuth_deg,
                elevation_deg: look.elevation_deg,
            });
        }
        if self
            .last_tune
            .is_none_or(|f| (downlink_hz - f).abs() >= limits.tuning_step_hz)
        {
            self.last_tune = Some(downlink_hz);
            requests.push(Request::TuneReceiver { downlink_hz });
        }
        requests
    }

    /// The operator stopped tracking here.
    pub fn local_stop(&mut self) -> Vec<Request> {
        self.stop_if_active(StopReason::LocalStop)
    }

    /// The station owner took the lease back.
    pub fn lease_revoked(&mut self) -> Vec<Request> {
        self.stop_if_active(StopReason::LeaseRevoked)
    }

    fn stop_if_active(&mut self, reason: StopReason) -> Vec<Request> {
        if matches!(self.phase, TrackPhase::Armed | TrackPhase::Tracking) {
            self.stop(reason)
        } else {
            Vec::new()
        }
    }

    fn stop(&mut self, reason: StopReason) -> Vec<Request> {
        self.phase = TrackPhase::Stopped(reason);
        let lease = self.approval.take().expect("armed with an approval").lease;
        vec![Request::Stop { reason }, Request::Release { lease }]
    }

    fn elements_stale(&self, utc: f64) -> bool {
        matches!(
            self.predictor.set().freshness(utc, self.config.freshness),
            Freshness::Stale { .. } | Freshness::Future { .. }
        )
    }

    fn clock_trusted(&self, now: &Conditions) -> bool {
        now.clock_uncertainty_s
            .is_some_and(|u| u.is_finite() && u <= self.config.clock_limit_s)
    }

    fn telemetry_current(&self, now: &Conditions) -> bool {
        now.telemetry_utc.is_some_and(|t| {
            let age = now.utc - t;
            age.is_finite()
                && age >= -self.config.max_clock_step_s
                && age <= self.config.telemetry_timeout_s
        })
    }
}
