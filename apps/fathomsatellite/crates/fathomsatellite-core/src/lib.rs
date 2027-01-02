//! Offline scheduling and first-order frequency previews for supplied pass
//! data, pass prediction from imported orbital elements, and ground tracks,
//! footprints and pass alerts for map and list views, and Doppler previews
//! for linear transponders, and armed receive tracking that stops for good on
//! any loss, and reviewed contact handoff to Logger.
//!
//! The library performs no I/O and reads no clock. Callers pass element text,
//! the observer and UTC times explicitly.

mod elements;
mod geometry;
mod handoff;
mod mutual;
mod predict;
mod route;
mod sun;
mod track;
mod tracking;
mod transmitters;
mod tuning;
mod watch;

pub use elements::{
    import_elements, import_omm_csv, import_omm_json, import_tle, ContentDigest, ElementSet,
    Freshness, FreshnessPolicy, Import, ImportError,
};
pub use geometry::{gmst, look, teme_to_ecef, Look, Observer};
pub use handoff::{ContactDraft, ContactHandoff, HandoffError, HandoffQueue};
pub use mutual::SharedWindow;
pub use predict::{
    PassEnd, PassSearch, PassStart, PredictedPass, Predictor, PropagationError, SearchOptions,
    State, Warning,
};
pub use route::{
    plan_route, Axis, Mode, Rotator, Route, RouteError, RouteIssue, RoutePoint, SkyPoint,
};
pub use sun::{sun_km, sun_look, Sunlight};
pub use track::{
    geodetic, ground_distance_km, split_at_antimeridian, wrap_longitude, Alert, AlertBook,
    AlertKind, AlertPlan, Footprint, GroundPoint, SubPoint, TrackError, MAX_TRACK_POINTS,
    MEAN_EARTH_RADIUS_KM, SAME_PASS_S,
};
pub use tracking::{
    Approval, ArmError, Conditions, Lease, Limits, ReceiveTracker, Request, StopReason, TrackPhase,
    TrackerConfig,
};
pub use transmitters::{import_transmitters, Band, Kind, Transmitter, Transmitters};
pub use tuning::{
    heard_hz, sent_hz, Calibration, DopplerOptions, DopplerPoint, Strategy, Transponder,
    TuningError,
};
pub use watch::{PassAlert, PassWatch, WatchOptions};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Upcoming,
    Visible,
    Ended,
}

/// UTC Unix seconds. Acquisition is inclusive and loss of signal is exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pass {
    aos: i64,
    los: i64,
}

impl Pass {
    pub fn new(aos: i64, los: i64) -> Result<Self, &'static str> {
        if aos >= los {
            return Err("loss of signal must follow acquisition");
        }
        Ok(Self { aos, los })
    }

    /// Acquisition and loss of signal in UTC Unix seconds.
    pub fn window(self) -> (i64, i64) {
        (self.aos, self.los)
    }

    pub fn phase(self, utc: i64) -> Phase {
        if utc < self.aos {
            Phase::Upcoming
        } else if utc < self.los {
            Phase::Visible
        } else {
            Phase::Ended
        }
    }
}

/// Prefer an ongoing pass, then the earliest upcoming pass, independent of input order.
pub fn next_pass(passes: &[Pass], utc: i64) -> Option<Pass> {
    passes
        .iter()
        .copied()
        .filter(|p| p.los > utc)
        .min_by_key(|p| (p.aos, p.los))
}

/// Received carrier in Hz. Positive radial speed means the satellite is receding.
/// Limit the approximation to Earth satellite speeds and round to the nearest Hz.
pub fn downlink_hz(nominal_hz: u64, range_rate_mps: i32) -> Result<u64, &'static str> {
    if nominal_hz == 0 || range_rate_mps.unsigned_abs() > 12_000 {
        return Err("expected a positive carrier and a range rate within +/-12000 m/s");
    }
    const C: i128 = 299_792_458;
    let scaled = i128::from(nominal_hz) * (C - i128::from(range_rate_mps));
    u64::try_from((scaled + C / 2) / C).map_err(|_| "corrected frequency outside u64 range")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interval_edges() {
        let p = Pass::new(10, 20).unwrap();
        assert_eq!(p.phase(9), Phase::Upcoming);
        assert_eq!(p.phase(10), Phase::Visible);
        assert_eq!(p.phase(19), Phase::Visible);
        assert_eq!(p.phase(20), Phase::Ended);
        assert!(Pass::new(5, 5).is_err());
        assert!(Pass::new(6, 5).is_err());
    }

    #[test]
    fn unsorted_schedule() {
        let first = Pass::new(10, 20).unwrap();
        let second = Pass::new(30, 40).unwrap();
        let schedule = [second, first];
        assert_eq!(next_pass(&schedule, 5).unwrap().window(), (10, 20));
        assert_eq!(next_pass(&schedule, 15), Some(first));
        assert_eq!(next_pass(&schedule, 20), Some(second));
        assert_eq!(next_pass(&schedule, 40), None);
        assert_eq!(next_pass(&[], 0), None);
    }

    #[test]
    fn doppler_sign_and_rounding() {
        assert_eq!(downlink_hz(145_800_000, -5000), Ok(145_802_432));
        assert_eq!(downlink_hz(145_800_000, 5000), Ok(145_797_568));
        assert_eq!(downlink_hz(145_800_000, 0), Ok(145_800_000));
    }

    #[test]
    fn invalid_measurements() {
        assert!(downlink_hz(0, 0).is_err());
        assert!(downlink_hz(1, i32::MIN).is_err());
        assert!(downlink_hz(u64::MAX, -1).is_err());
    }
}
