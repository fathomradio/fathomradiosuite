//! Ground tracks, footprints and pass alerts for map and list views.
//!
//! Everything here is plain geometry on positions the predictor already
//! gives, so it runs offline and without map data. Map layers get lines
//! already split where they cross the antimeridian (±180° longitude) and
//! footprints that say whether they cover a pole, so no renderer draws a
//! stripe across the whole map.

use std::fmt;

use crate::elements::ContentDigest;
use crate::predict::{PassEnd, PassStart, PredictedPass, Predictor, PropagationError, State};

/// WGS84 semi-major axis, km.
const WGS84_A_KM: f64 = 6378.137;
/// WGS84 flattening.
const WGS84_F: f64 = 1.0 / 298.257_223_563;
/// Mean Earth radius, km, for footprints on a sphere.
pub const MEAN_EARTH_RADIUS_KM: f64 = 6371.0088;
/// Most points one ground track may hold.
pub const MAX_TRACK_POINTS: usize = 100_000;

/// A point on the ground: WGS84 geodetic latitude and longitude, degrees.
/// Longitude is in [-180, 180).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundPoint {
    pub latitude_deg: f64,
    pub longitude_deg: f64,
}

/// The point below the satellite at one instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SubPoint {
    /// UTC Unix seconds.
    pub utc: f64,
    pub ground: GroundPoint,
    /// Height above the WGS84 ellipsoid, km.
    pub altitude_km: f64,
}

/// Why a ground track was not computed.
#[derive(Debug, Clone, PartialEq)]
pub enum TrackError {
    /// The step must be at least one second.
    Step,
    /// The window would need more than [`MAX_TRACK_POINTS`] points.
    TooLong {
        points: usize,
    },
    Propagation(PropagationError),
}

impl fmt::Display for TrackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Step => write!(f, "the track step must be at least 1 s"),
            Self::TooLong { points } => write!(
                f,
                "the track would need {points} points; the limit is {MAX_TRACK_POINTS}"
            ),
            Self::Propagation(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for TrackError {}

/// Longitude wrapped into [-180, 180).
pub fn wrap_longitude(deg: f64) -> f64 {
    (deg + 180.0).rem_euclid(360.0) - 180.0
}

/// WGS84 geodetic latitude, longitude (degrees) and height (km) of an
/// Earth-fixed position in km. Iterates to well under a millimetre, and is
/// stable at the poles.
pub fn geodetic(ecef_km: [f64; 3]) -> (GroundPoint, f64) {
    let [x, y, z] = ecef_km;
    let e2 = WGS84_F * (2.0 - WGS84_F);
    let p = x.hypot(y);
    let longitude = y.atan2(x);
    let mut latitude = z.atan2(p * (1.0 - e2));
    let mut height = 0.0;
    for _ in 0..8 {
        let sin = latitude.sin();
        let n = WGS84_A_KM / (1.0 - e2 * sin * sin).sqrt();
        // This form of the height has no division by cos(latitude).
        height = p * latitude.cos() + z * sin - WGS84_A_KM * (1.0 - e2 * sin * sin).sqrt();
        latitude = z.atan2(p * (1.0 - e2 * n / (n + height)));
    }
    (
        GroundPoint {
            latitude_deg: latitude.to_degrees(),
            longitude_deg: wrap_longitude(longitude.to_degrees()),
        },
        height,
    )
}

/// Distance over the ground between two points on a sphere of the mean Earth
/// radius, km.
pub fn ground_distance_km(a: GroundPoint, b: GroundPoint) -> f64 {
    let (la, lb) = (a.latitude_deg.to_radians(), b.latitude_deg.to_radians());
    let half_lat = (lb - la) / 2.0;
    let half_lon = (b.longitude_deg - a.longitude_deg).to_radians() / 2.0;
    let h = half_lat.sin().powi(2) + la.cos() * lb.cos() * half_lon.sin().powi(2);
    2.0 * MEAN_EARTH_RADIUS_KM * h.sqrt().min(1.0).asin()
}

impl State {
    /// Speed along the orbit, km/s, before the Earth's rotation is taken off.
    pub fn speed_km_s(&self) -> f64 {
        let [x, y, z] = self.teme_km_s;
        x.hypot(y).hypot(z)
    }

    /// Direction in which the point below the satellite moves, degrees
    /// clockwise from true north, 0 to <360.
    pub fn heading_deg(&self) -> f64 {
        let ground = geodetic(self.ecef_km).0;
        let (sl, cl) = ground.latitude_deg.to_radians().sin_cos();
        let (so, co) = ground.longitude_deg.to_radians().sin_cos();
        let [x, y, z] = self.ecef_km_s;
        let east = -so * x + co * y;
        let north = -sl * co * x - sl * so * y + cl * z;
        east.atan2(north).to_degrees().rem_euclid(360.0)
    }
}

impl Predictor {
    /// Points below the satellite from `start` to `end` (UTC Unix seconds)
    /// every `step_s` seconds, both ends included. Use [`split_at_antimeridian`]
    /// to draw them.
    pub fn ground_track(
        &self,
        start: f64,
        end: f64,
        step_s: f64,
    ) -> Result<Vec<SubPoint>, TrackError> {
        sample_times(start, end, step_s)?
            .into_iter()
            .map(|utc| {
                let state = self.state(utc).map_err(TrackError::Propagation)?;
                let (ground, altitude_km) = geodetic(state.ecef_km);
                Ok(SubPoint {
                    utc,
                    ground,
                    altitude_km,
                })
            })
            .collect()
    }
}

/// Times from `start` to `end` every `step_s` seconds, both ends included.
/// Empty when `end` is before `start`.
pub(crate) fn sample_times(start: f64, end: f64, step_s: f64) -> Result<Vec<f64>, TrackError> {
    // NaN fails both comparisons, so it is refused too.
    if step_s.is_nan() || step_s < 1.0 {
        return Err(TrackError::Step);
    }
    if start.is_nan() || end.is_nan() || end < start {
        return Ok(Vec::new());
    }
    let steps = ((end - start) / step_s).ceil();
    let points = steps as usize + 1;
    if !steps.is_finite() || points > MAX_TRACK_POINTS {
        return Err(TrackError::TooLong {
            points: if steps.is_finite() {
                points
            } else {
                usize::MAX
            },
        });
    }
    Ok((0..points)
        .map(|i| (start + i as f64 * step_s).min(end))
        .collect())
}

/// Split a line into pieces that never cross the antimeridian. Where a step
/// crosses it, the latitude of the crossing is interpolated, one piece ends
/// at ±180° and the next starts at the other side, so a map draws two short
/// pieces instead of a line across the whole world. A step counts as
/// crossing when the longitude jumps by more than 180°.
pub fn split_at_antimeridian(points: &[GroundPoint]) -> Vec<Vec<GroundPoint>> {
    let mut pieces: Vec<Vec<GroundPoint>> = Vec::new();
    let mut current: Vec<GroundPoint> = Vec::new();
    for &point in points {
        if let Some(&last) = current.last() {
            let jump = point.longitude_deg - last.longitude_deg;
            if jump.abs() > 180.0 {
                // Going east over +180 shows as a jump down, and west as up.
                let edge = if jump < 0.0 { 180.0 } else { -180.0 };
                let unwrapped = point.longitude_deg + if jump < 0.0 { 360.0 } else { -360.0 };
                let t = (edge - last.longitude_deg) / (unwrapped - last.longitude_deg);
                let latitude = last.latitude_deg + t * (point.latitude_deg - last.latitude_deg);
                current.push(GroundPoint {
                    latitude_deg: latitude,
                    longitude_deg: edge,
                });
                pieces.push(std::mem::take(&mut current));
                current.push(GroundPoint {
                    latitude_deg: latitude,
                    longitude_deg: -edge,
                });
            }
        }
        current.push(point);
    }
    if !current.is_empty() {
        pieces.push(current);
    }
    pieces
}

/// The area that sees the satellite above a mask elevation, on a sphere of
/// [`MEAN_EARTH_RADIUS_KM`].
#[derive(Debug, Clone, PartialEq)]
pub struct Footprint {
    pub center: GroundPoint,
    /// Earth central angle from the centre to the edge, degrees.
    pub radius_deg: f64,
    /// Ground distance from the centre to the edge, km.
    pub radius_km: f64,
    /// The edge, starting due north of the centre and going clockwise.
    pub edge: Vec<GroundPoint>,
    pub covers_north_pole: bool,
    pub covers_south_pole: bool,
}

impl Footprint {
    /// Where the satellite at `sub` is at least `mask_deg` above the
    /// horizon, with `points` points on the edge (at least 8). The ground
    /// is a sphere, which is within about 0.3% of the ellipsoid's distances.
    pub fn new(sub: &SubPoint, mask_deg: f64, points: usize) -> Self {
        let mask = mask_deg.clamp(0.0, 89.0).to_radians();
        let ratio = MEAN_EARTH_RADIUS_KM / (MEAN_EARTH_RADIUS_KM + sub.altitude_km.max(0.0));
        let lambda = ((ratio * mask.cos()).clamp(-1.0, 1.0).acos() - mask).max(0.0);
        let (lat0, lon0) = (
            sub.ground.latitude_deg.to_radians(),
            sub.ground.longitude_deg.to_radians(),
        );
        let points = points.max(8);
        let edge = (0..points)
            .map(|i| {
                let bearing = i as f64 / points as f64 * std::f64::consts::TAU;
                let lat = (lat0.sin() * lambda.cos() + lat0.cos() * lambda.sin() * bearing.cos())
                    .clamp(-1.0, 1.0)
                    .asin();
                let lon = lon0
                    + (bearing.sin() * lambda.sin() * lat0.cos())
                        .atan2(lambda.cos() - lat0.sin() * lat.sin());
                GroundPoint {
                    latitude_deg: lat.to_degrees(),
                    longitude_deg: wrap_longitude(lon.to_degrees()),
                }
            })
            .collect();
        let radius_deg = lambda.to_degrees();
        Self {
            center: sub.ground,
            radius_deg,
            radius_km: lambda * MEAN_EARTH_RADIUS_KM,
            edge,
            covers_north_pole: 90.0 - sub.ground.latitude_deg < radius_deg,
            covers_south_pole: 90.0 + sub.ground.latitude_deg < radius_deg,
        }
    }

    /// The edge as a closed line split at the antimeridian.
    pub fn edge_pieces(&self) -> Vec<Vec<GroundPoint>> {
        let mut closed = self.edge.clone();
        closed.extend(self.edge.first().copied());
        split_at_antimeridian(&closed)
    }
}

/// Whether an alert is for acquisition or loss of signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AlertKind {
    Aos,
    Los,
}

/// One pass alert. `observer` is the caller's label for the observer, such
/// as "home": alerts never hold coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct Alert {
    pub observer: String,
    pub catalog_id: u64,
    pub kind: AlertKind,
    /// When to alert, UTC Unix seconds.
    pub utc: f64,
    /// The element set the time came from.
    pub digest: ContentDigest,
}

/// What changed after [`AlertBook::plan`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AlertPlan {
    /// Alerts for passes not alerted before.
    pub added: Vec<Alert>,
    /// Alerts for the same pass whose time changed with new elements.
    pub moved: Vec<Alert>,
    /// Alerts for passes the latest elements no longer predict.
    pub withdrawn: Vec<Alert>,
}

/// Pending alerts, one per pass, observer, satellite and kind.
#[derive(Debug, Clone, Default)]
pub struct AlertBook {
    pending: Vec<Alert>,
}

/// Two alert times this close belong to the same pass, seconds. Passes of
/// one satellite over one observer are at least tens of minutes apart.
pub const SAME_PASS_S: f64 = 300.0;

impl AlertBook {
    pub fn new() -> Self {
        Self::default()
    }

    /// Alerts not yet withdrawn or dropped.
    pub fn pending(&self) -> &[Alert] {
        &self.pending
    }

    /// Bring the alerts for `observer` and the satellite in `passes` up to
    /// date with a search made from the element set `digest`, covering
    /// `start` to `end`. A pass already alerted is not alerted again. When
    /// the elements change, its time moves instead, and a pending alert in
    /// the window that the new search no longer predicts is withdrawn. An
    /// AOS is alerted only for a pass that rises inside the window, and an
    /// LOS only for one that sets inside it.
    pub fn plan(
        &mut self,
        observer: &str,
        catalog_id: u64,
        digest: ContentDigest,
        start: f64,
        end: f64,
        passes: &[PredictedPass],
    ) -> AlertPlan {
        let mut wanted = Vec::new();
        for pass in passes.iter().filter(|p| p.catalog_id == catalog_id) {
            if let PassStart::Acquired(t) = pass.start {
                wanted.push((AlertKind::Aos, t));
            }
            if let PassEnd::Lost(t) = pass.end {
                wanted.push((AlertKind::Los, t));
            }
        }
        let mut plan = AlertPlan::default();
        let ours = |a: &Alert| a.observer == observer && a.catalog_id == catalog_id;
        let mut matched = vec![false; self.pending.len()];
        for (kind, utc) in wanted {
            let existing = self.pending.iter().enumerate().position(|(i, a)| {
                !matched[i] && ours(a) && a.kind == kind && (a.utc - utc).abs() < SAME_PASS_S
            });
            match existing {
                Some(i) => {
                    matched[i] = true;
                    let alert = &mut self.pending[i];
                    if alert.digest != digest {
                        alert.digest = digest;
                        if alert.utc != utc {
                            alert.utc = utc;
                            plan.moved.push(alert.clone());
                        }
                    }
                }
                None => {
                    let alert = Alert {
                        observer: observer.to_owned(),
                        catalog_id,
                        kind,
                        utc,
                        digest,
                    };
                    plan.added.push(alert.clone());
                    self.pending.push(alert);
                    matched.push(true);
                }
            }
        }
        let mut kept = Vec::with_capacity(self.pending.len());
        for (alert, matched) in self.pending.drain(..).zip(matched) {
            let in_window = (start..=end).contains(&alert.utc);
            if !matched && ours(&alert) && in_window {
                plan.withdrawn.push(alert);
            } else {
                kept.push(alert);
            }
        }
        self.pending = kept;
        plan
    }

    /// Remove and return the alerts due at or before `utc`, in time order.
    pub fn take_due(&mut self, utc: f64) -> Vec<Alert> {
        let (mut due, kept): (Vec<Alert>, Vec<Alert>) =
            self.pending.drain(..).partition(|a| a.utc <= utc);
        self.pending = kept;
        due.sort_by(|a, b| a.utc.total_cmp(&b.utc));
        due
    }
}
