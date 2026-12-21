//! Doppler and transponder previews for duplex operation.
//!
//! A linear transponder receives a band of uplink frequencies and repeats
//! it on a band of downlink frequencies, either in the same order or
//! inverted. This module computes, over a pass, the downlink heard on the
//! ground and the ground uplink for one of three [`Strategy`] choices:
//! keep the frequency fixed at the satellite and move both ends, or hold
//! the ground downlink or the ground uplink still and move the other.
//! [`Calibration`] offsets turn the true frequencies into what the
//! station's dials would read.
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
    /// A calibration offset is not a finite number of Hz.
    Calibration,
    /// Holding one ground frequency moves the link out of the passband at
    /// this time (UTC Unix seconds).
    LeavesPassband { utc: f64 },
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
            Self::Calibration => write!(f, "calibration offsets must be finite numbers of Hz"),
            Self::LeavesPassband { utc } => write!(
                f,
                "holding that ground frequency moves the link out of the passband at {utc} s"
            ),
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

/// Which side of the link stays still.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Strategy {
    /// The frequency at the satellite stays fixed; both ground
    /// frequencies follow Doppler. The usual way to work a linear
    /// transponder, and the only one that keeps a QSO on one spot in the
    /// passband.
    #[default]
    Satellite,
    /// The ground downlink stays on the listening frequency; only the
    /// uplink moves, so the spot at the satellite drifts.
    HoldDownlink,
    /// The ground uplink stays on the frequency matching the listening
    /// frequency; only the downlink moves.
    HoldUplink,
}

impl Strategy {
    /// A short label for output.
    pub fn label(self) -> &'static str {
        match self {
            Self::Satellite => "satellite fixed",
            Self::HoldDownlink => "downlink held",
            Self::HoldUplink => "uplink held",
        }
    }
}

/// Measured station offsets, dial minus true frequency, Hz. A radio whose
/// dial reads 600 Hz high when it receives a known carrier has a downlink
/// offset of +600. An offset for a satellite transmitter that sits off its
/// nominal frequency belongs here too, measured the same way.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Calibration {
    pub uplink_hz: f64,
    pub downlink_hz: f64,
}

/// How to compute a preview.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DopplerOptions {
    pub strategy: Strategy,
    pub calibration: Calibration,
}

/// Ground frequencies at one instant.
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
    /// The downlink at the satellite, Hz. Fixed under
    /// [`Strategy::Satellite`]; drifts otherwise.
    pub downlink_at_satellite_hz: f64,
    /// The uplink arriving at the satellite, Hz.
    pub uplink_at_satellite_hz: f64,
    /// `downlink_hz` as the station's dial would read it, with its
    /// calibration offset.
    pub downlink_dial_hz: f64,
    /// `uplink_hz` as the station's dial would read it.
    pub uplink_dial_hz: f64,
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
        self.doppler_preview_with(
            observer,
            transponder,
            downlink_at_satellite_hz,
            start,
            end,
            step_s,
            &DopplerOptions::default(),
        )
    }

    /// [`Predictor::doppler_preview`] with a choice of [`Strategy`] and
    /// [`Calibration`]. `listen_hz` is a frequency in the downlink
    /// passband: the one fixed at the satellite, or the ground downlink
    /// held under [`Strategy::HoldDownlink`]. Under
    /// [`Strategy::HoldUplink`] the held ground uplink is the passband
    /// uplink matching `listen_hz`. Calibration only shifts the dial
    /// figures; the true frequencies and the link do not change.
    ///
    /// # Errors
    ///
    /// As [`Predictor::doppler_preview`], plus
    /// [`TuningError::Calibration`] for a non-finite offset and
    /// [`TuningError::LeavesPassband`] when a held ground frequency
    /// drives the link out of the passband.
    #[allow(clippy::too_many_arguments)]
    pub fn doppler_preview_with(
        &self,
        observer: &Observer,
        transponder: &Transponder,
        listen_hz: f64,
        start: f64,
        end: f64,
        step_s: f64,
        options: &DopplerOptions,
    ) -> Result<Vec<DopplerPoint>, TuningError> {
        let cal = options.calibration;
        if !(cal.uplink_hz.is_finite() && cal.downlink_hz.is_finite()) {
            return Err(TuningError::Calibration);
        }
        let matching_uplink = transponder
            .uplink_for(listen_hz)
            .ok_or(TuningError::OutsidePassband)?;
        sample_times(start, end, step_s)
            .map_err(TuningError::Window)?
            .into_iter()
            .map(|utc| {
                let look = self
                    .look(observer, utc)
                    .map_err(|err| TuningError::Window(TrackError::Propagation(err)))?;
                let rate = look.range_rate_km_s;
                let leaves = TuningError::LeavesPassband { utc };
                let (down_sat, up_sat) = match options.strategy {
                    Strategy::Satellite => (listen_hz, matching_uplink),
                    Strategy::HoldDownlink => {
                        // Sent at the satellite so it is heard on listen_hz.
                        let down_sat = sent_hz(listen_hz, rate)?;
                        (down_sat, transponder.uplink_for(down_sat).ok_or(leaves)?)
                    }
                    Strategy::HoldUplink => {
                        // The held ground uplink as the satellite hears it.
                        let up_sat = heard_hz(matching_uplink, rate)?;
                        (transponder.downlink_for(up_sat).ok_or(leaves)?, up_sat)
                    }
                };
                let downlink_hz = heard_hz(down_sat, rate)?;
                let uplink_hz = sent_hz(up_sat, rate)?;
                Ok(DopplerPoint {
                    utc,
                    elevation_deg: look.elevation_deg,
                    range_rate_km_s: rate,
                    downlink_hz,
                    uplink_hz,
                    downlink_at_satellite_hz: down_sat,
                    uplink_at_satellite_hz: up_sat,
                    downlink_dial_hz: downlink_hz + cal.downlink_hz,
                    uplink_dial_hz: uplink_hz + cal.uplink_hz,
                })
            })
            .collect()
    }
}
