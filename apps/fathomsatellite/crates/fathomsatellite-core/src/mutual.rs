//! When two stations see the same satellite.

use crate::geometry::{Look, Observer};
use crate::predict::{Predictor, PropagationError, SearchOptions};
use crate::track::{ground_distance_km, GroundPoint, MEAN_EARTH_RADIUS_KM};

/// Earth's gravitational parameter, km³/s².
const MU: f64 = 398_600.441_8;
/// Allowance for the round Earth and for stations above sea level, km.
const MARGIN_KM: f64 = 100.0;

/// A stretch in which a second station has the satellite above its mask.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SharedWindow {
    /// UTC Unix seconds.
    pub start: f64,
    pub end: f64,
    /// The highest the second station sees it within the window.
    pub peak: Look,
}

impl Predictor {
    /// Windows of at least `min_s` seconds in which `partner` has the
    /// satellite above its mask, within one pass of the first station from
    /// `start` to `end`. That station's own mask is already in its pass.
    pub fn shared_windows(
        &self,
        partner: &Observer,
        start: f64,
        end: f64,
        min_s: f64,
    ) -> Result<Vec<SharedWindow>, PropagationError> {
        let search = self.passes(partner, start, end, &SearchOptions::default())?;
        let windows = search.passes.iter().map(|pass| SharedWindow {
            start: pass.start.utc(),
            end: pass.end.utc(),
            peak: pass.peak,
        });
        Ok(windows.filter(|w| w.end - w.start >= min_s).collect())
    }

    /// Height of the highest point of the orbit, km, from the mean elements.
    pub fn apogee_km(&self) -> f64 {
        let elements = self.set().elements();
        let per_second = elements.mean_motion * std::f64::consts::TAU / 86_400.0;
        let semi_major = (MU / (per_second * per_second)).cbrt();
        semi_major * (1.0 + elements.eccentricity) - MEAN_EARTH_RADIUS_KM
    }

    /// Whether the orbit is ever high enough for both stations to have the
    /// satellite above their masks at once.
    pub fn can_be_shared(&self, a: &Observer, b: &Observer) -> bool {
        let ratio = MEAN_EARTH_RADIUS_KM / (MEAN_EARTH_RADIUS_KM + self.apogee_km().max(0.0));
        let reach = |observer: &Observer| {
            let mask = observer.mask_deg.to_radians();
            ((ratio * mask.cos()).acos() - mask).max(0.0) * MEAN_EARTH_RADIUS_KM
        };
        let place = |observer: &Observer| GroundPoint {
            latitude_deg: observer.latitude_deg,
            longitude_deg: observer.longitude_deg,
        };
        ground_distance_km(place(a), place(b)) <= reach(a) + reach(b) + MARGIN_KM
    }
}
