//! Sunlight on the satellite and at the station.
//!
//! The sun's place comes from the low-precision formulae of the Astronomical
//! Almanac, good to about 0.01 degrees between 1950 and 2050. The Earth is a
//! sphere of its equatorial radius, so the times of an eclipse are good to
//! some seconds.

use crate::geometry::{look, teme_to_ecef, Look, Observer};
use crate::predict::{Predictor, PropagationError, State};
use crate::track::{sample_times, TrackError};

const AU_KM: f64 = 149_597_870.7;
const SUN_RADIUS_KM: f64 = 695_700.0;
const EARTH_RADIUS_KM: f64 = 6378.137;

/// What reaches a satellite of the sun's light.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sunlight {
    Full,
    /// Part of the sun is behind the Earth.
    Partial,
    Eclipse,
}

/// The sun at UTC Unix seconds, km, in the frame of the satellite's state.
pub fn sun_km(utc: f64) -> [f64; 3] {
    let n = utc / 86_400.0 - 10_957.5;
    let mean_longitude = (280.460 + 0.985_647_4 * n).rem_euclid(360.0);
    let anomaly = (357.528 + 0.985_600_3 * n).to_radians();
    let longitude =
        (mean_longitude + 1.915 * anomaly.sin() + 0.020 * (2.0 * anomaly).sin()).to_radians();
    let obliquity = (23.439 - 0.000_000_4 * n).to_radians();
    let distance = AU_KM * (1.000_14 - 0.016_71 * anomaly.cos() - 0.000_14 * (2.0 * anomaly).cos());
    [
        distance * longitude.cos(),
        distance * obliquity.cos() * longitude.sin(),
        distance * obliquity.sin() * longitude.sin(),
    ]
}

/// Where the sun stands for `observer`, without refraction.
pub fn sun_look(observer: &Observer, utc: f64) -> Look {
    let (position, velocity) = teme_to_ecef(sun_km(utc), [0.0; 3], utc);
    look(observer, position, velocity)
}

impl State {
    pub fn sunlight(&self) -> Sunlight {
        let sun = sun_km(self.utc);
        let to_sun = [0, 1, 2].map(|i| sun[i] - self.teme_km[i]);
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let height = dot(self.teme_km, self.teme_km).sqrt();
        let distance = dot(to_sun, to_sun).sqrt();
        // Half the width of each disc, and the angle between their middles.
        let earth = (EARTH_RADIUS_KM / height).min(1.0).asin();
        let disc = (SUN_RADIUS_KM / distance).asin();
        let apart = (-dot(to_sun, self.teme_km) / (distance * height))
            .clamp(-1.0, 1.0)
            .acos();
        if apart >= earth + disc {
            Sunlight::Full
        } else if apart <= earth - disc {
            Sunlight::Eclipse
        } else {
            Sunlight::Partial
        }
    }
}

impl Predictor {
    /// Whether the satellite can be seen by eye: above the observer's mask,
    /// in full sunlight, with the sun more than `twilight_deg` below the
    /// station's horizon. Its brightness and the weather are not known.
    pub fn visible_to_eye(
        &self,
        observer: &Observer,
        utc: f64,
        twilight_deg: f64,
    ) -> Result<bool, PropagationError> {
        let state = self.state(utc)?;
        let up = look(observer, state.ecef_km, state.ecef_km_s).elevation_deg > observer.mask_deg;
        Ok(up
            && state.sunlight() == Sunlight::Full
            && sun_look(observer, utc).elevation_deg < -twilight_deg)
    }

    /// Times between `start` and `end` (UTC Unix seconds) at which it can be
    /// [seen by eye](Self::visible_to_eye). Ones shorter than five seconds
    /// may be missed.
    pub fn eye_windows(
        &self,
        observer: &Observer,
        start: f64,
        end: f64,
        twilight_deg: f64,
    ) -> Result<Vec<(f64, f64)>, TrackError> {
        let seen = |utc| {
            self.visible_to_eye(observer, utc, twilight_deg)
                .map_err(TrackError::Propagation)
        };
        let mut windows = Vec::new();
        let mut open: Option<f64> = None;
        let mut before: Option<f64> = None;
        for utc in sample_times(start, end, 5.0)? {
            let now = seen(utc)?;
            if now != open.is_some() {
                let mut edge = utc;
                if let Some(mut low) = before {
                    while edge - low > 0.1 {
                        let middle = 0.5 * (low + edge);
                        if seen(middle)? == now {
                            edge = middle;
                        } else {
                            low = middle;
                        }
                    }
                }
                match open.take() {
                    Some(from) => windows.push((from, edge)),
                    None => open = Some(edge),
                }
            }
            before = Some(utc);
        }
        windows.extend(open.map(|from| (from, end)));
        Ok(windows)
    }
}
