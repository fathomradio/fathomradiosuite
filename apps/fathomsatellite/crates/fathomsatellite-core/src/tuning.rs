//! Doppler and transponder previews for duplex operation.
//!
//! A linear transponder receives a band of uplink frequencies and repeats
//! it on a band of downlink frequencies, either in the same order or
//! inverted. Operators keep one frequency fixed at the satellite and let
//! both ends of the link move with Doppler. This module computes, over a
//! pass, the downlink heard on the ground and the uplink that would arrive
//! at the satellite on the chosen passband frequency.
//!
//! Everything here is a preview for display. Nothing tunes, keys or sends a
//! command to a radio, and a predicted frequency must never become an
//! uplink command without the station owner's authorization.

use std::fmt;

use crate::geometry::Observer;
use crate::predict::Predictor;
use crate::track::{sample_times, TrackError};

/// Speed of light, m/s.
const C_M_S: f64 = 299_792_458.0;
/// The first-order Doppler model is limited to Earth satellite speeds.
const MAX_RANGE_RATE_KM_S: f64 = 12.0;

/// A linear transponder: `uplink.0` is repeated on `downlink.0` and
/// `uplink.1` on `downlink.1`. A downlink written high to low is an
/// inverting transponder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transponder {
    uplink: (u64, u64),
    downlink: (u64, u64),
}

impl Transponder {
    /// # Errors
    ///
    /// [`TuningError::Transponder`] unless the uplink runs low to high and
    /// both passbands are positive frequencies of the same nonzero width.
    pub fn new(uplink: (u64, u64), downlink: (u64, u64)) -> Result<Self, TuningError> {
        let up_width = uplink.1.checked_sub(uplink.0).filter(|w| *w > 0);
        let down_width = downlink.0.abs_diff(downlink.1);
        match up_width {
            Some(width)
                if uplink.0 > 0 && downlink.0.min(downlink.1) > 0 && width == down_width =>
            {
                Ok(Self { uplink, downlink })
            }
            _ => Err(TuningError::Transponder),
        }
    }

    /// Uplink passband, low to high, Hz.
    pub fn uplink(&self) -> (u64, u64) {
        self.uplink
    }

    /// Downlink passband, in the order the uplink maps onto it, Hz.
    pub fn downlink(&self) -> (u64, u64) {
        self.downlink
    }

    /// True when the downlink runs high to low: upper sideband up comes
    /// down as lower sideband, and the two Doppler shifts partly cancel.
    pub fn inverting(&self) -> bool {
        self.downlink.1 < self.downlink.0
    }

    /// The downlink, at the satellite, for an uplink received at the
    /// satellite. `None` outside the passband.
    pub fn downlink_for(&self, uplink_hz: f64) -> Option<f64> {
        let (lo, hi) = (self.uplink.0 as f64, self.uplink.1 as f64);
        if !(lo..=hi).contains(&uplink_hz) {
            return None;
        }
        let along = uplink_hz - lo;
        Some(if self.inverting() {
            self.downlink.0 as f64 - along
        } else {
            self.downlink.0 as f64 + along
        })
    }

    /// The uplink, at the satellite, that comes down on `downlink_hz` at
    /// the satellite. `None` outside the passband.
    pub fn uplink_for(&self, downlink_hz: f64) -> Option<f64> {
        let (a, b) = (self.downlink.0 as f64, self.downlink.1 as f64);
        if !(a.min(b)..=a.max(b)).contains(&downlink_hz) {
            return None;
        }
        let along = (downlink_hz - a).abs();
        Some(self.uplink.0 as f64 + along)
    }
}

/// Why a preview was not computed.
#[derive(Debug, Clone, PartialEq)]
pub enum TuningError {
    /// The passbands are not a linear transponder (see [`Transponder::new`]).
    Transponder,
    /// The chosen frequency is outside the downlink passband.
    OutsidePassband,
    /// The range rate is beyond Earth satellite speeds.
    RangeRate,
    /// The time window or step, or propagation, failed.
    Window(TrackError),
}

impl fmt::Display for TuningError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transponder => write!(
                f,
                "expected an uplink running low to high and a downlink of the same width"
            ),
            Self::OutsidePassband => write!(f, "the frequency is outside the downlink passband"),
            Self::RangeRate => write!(f, "the range rate is beyond ±12 km/s"),
            Self::Window(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for TuningError {}

/// The carrier heard on the ground from `at_satellite_hz` sent by a
/// satellite with this range rate (positive receding), first order.
///
/// # Errors
///
/// [`TuningError::RangeRate`] beyond ±12 km/s.
pub fn heard_hz(at_satellite_hz: f64, range_rate_km_s: f64) -> Result<f64, TuningError> {
    let beta = beta(range_rate_km_s)?;
    Ok(at_satellite_hz * (1.0 - beta))
}

/// The ground carrier that a satellite with this range rate receives as
/// `at_satellite_hz`, first order. The inverse of [`heard_hz`] for the
/// other direction of the link.
///
/// # Errors
///
/// [`TuningError::RangeRate`] beyond ±12 km/s.
pub fn sent_hz(at_satellite_hz: f64, range_rate_km_s: f64) -> Result<f64, TuningError> {
    let beta = beta(range_rate_km_s)?;
    Ok(at_satellite_hz / (1.0 - beta))
}

fn beta(range_rate_km_s: f64) -> Result<f64, TuningError> {
    if range_rate_km_s.is_finite() && range_rate_km_s.abs() <= MAX_RANGE_RATE_KM_S {
        Ok(range_rate_km_s * 1000.0 / C_M_S)
    } else {
        Err(TuningError::RangeRate)
    }
}

/// Ground frequencies at one instant, keeping one frequency fixed at the
/// satellite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DopplerPoint {
    /// UTC Unix seconds.
    pub utc: f64,
    pub elevation_deg: f64,
    /// Positive when receding.
    pub range_rate_km_s: f64,
    /// Where the downlink is heard on the ground, Hz.
    pub downlink_hz: f64,
    /// The ground frequency that would arrive at the satellite on the
    /// matching uplink, Hz. A preview only.
    pub uplink_hz: f64,
}

impl DopplerPoint {
    /// Ground downlink minus the downlink at the satellite, Hz.
    pub fn downlink_shift_hz(&self, at_satellite_hz: f64) -> f64 {
        self.downlink_hz - at_satellite_hz
    }
}

impl Predictor {
    /// Ground frequencies for one frequency at the satellite, from `start`
    /// to `end` (UTC Unix seconds) every `step_s` seconds, both ends
    /// included. `downlink_at_satellite_hz` picks the spot in the downlink
    /// passband; the matching uplink follows from the transponder. Points
    /// below the horizon are included with their elevation, so callers
    /// choose what to show.
    ///
    /// # Errors
    ///
    /// [`TuningError::OutsidePassband`] for a frequency outside the
    /// downlink, [`TuningError::RangeRate`] for an implausible state, and
    /// [`TuningError::Window`] for the step, the window length or
    /// propagation.
    pub fn doppler_preview(
        &self,
        observer: &Observer,
        transponder: &Transponder,
        downlink_at_satellite_hz: f64,
        start: f64,
        end: f64,
        step_s: f64,
    ) -> Result<Vec<DopplerPoint>, TuningError> {
        let uplink_at_satellite = transponder
            .uplink_for(downlink_at_satellite_hz)
            .ok_or(TuningError::OutsidePassband)?;
        sample_times(start, end, step_s)
            .map_err(TuningError::Window)?
            .into_iter()
            .map(|utc| {
                let look = self
                    .look(observer, utc)
                    .map_err(|err| TuningError::Window(TrackError::Propagation(err)))?;
                Ok(DopplerPoint {
                    utc,
                    elevation_deg: look.elevation_deg,
                    range_rate_km_s: look.range_rate_km_s,
                    downlink_hz: heard_hz(downlink_at_satellite_hz, look.range_rate_km_s)?,
                    uplink_hz: sent_hz(uplink_at_satellite, look.range_rate_km_s)?,
                })
            })
            .collect()
    }
}
