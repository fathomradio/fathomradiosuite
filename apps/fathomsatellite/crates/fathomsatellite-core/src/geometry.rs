//! Reference frames and look angles.
//!
//! SGP4 output is TEME (true equator, mean equinox) in kilometres and km/s.
//! It is rotated into an Earth-fixed frame with the IAU 1982 Greenwich mean
//! sidereal time, as in Vallado et al., "Revisiting Spacetrack Report #3"
//! (AIAA 2006-6753). Polar motion and the UT1−UTC difference are ignored;
//! both are far below what amateur pointing and Doppler need.

use std::f64::consts::TAU;

/// WGS84 semi-major axis, km.
const WGS84_A_KM: f64 = 6378.137;
/// WGS84 flattening.
const WGS84_F: f64 = 1.0 / 298.257_223_563;
/// Earth rotation rate, rad/s.
const EARTH_RATE: f64 = 7.292_115_146_706_979e-5;

/// A ground station: WGS84 geodetic position and a horizon mask.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Observer {
    pub latitude_deg: f64,
    pub longitude_deg: f64,
    pub height_m: f64,
    /// Elevation a pass must exceed to count, degrees. Default 0.
    pub mask_deg: f64,
}

impl Observer {
    /// Checked constructor: latitude ±90°, longitude ±180°, height between
    /// −500 m and 10 km, mask between −5° and 60°.
    pub fn new(
        latitude_deg: f64,
        longitude_deg: f64,
        height_m: f64,
        mask_deg: f64,
    ) -> Result<Self, &'static str> {
        let ok = latitude_deg.abs() <= 90.0
            && longitude_deg.abs() <= 180.0
            && (-500.0..=10_000.0).contains(&height_m)
            && (-5.0..=60.0).contains(&mask_deg);
        if !ok {
            return Err("observer outside latitude, longitude, height or mask limits");
        }
        Ok(Self {
            latitude_deg,
            longitude_deg,
            height_m,
            mask_deg,
        })
    }

    /// Earth-fixed position, km.
    pub fn ecef_km(&self) -> [f64; 3] {
        let lat = self.latitude_deg.to_radians();
        let lon = self.longitude_deg.to_radians();
        let h = self.height_m / 1000.0;
        let e2 = WGS84_F * (2.0 - WGS84_F);
        let n = WGS84_A_KM / (1.0 - e2 * lat.sin().powi(2)).sqrt();
        [
            (n + h) * lat.cos() * lon.cos(),
            (n + h) * lat.cos() * lon.sin(),
            (n * (1.0 - e2) + h) * lat.sin(),
        ]
    }
}

/// Greenwich mean sidereal time (IAU 1982), radians, for UTC Unix seconds.
pub fn gmst(utc: f64) -> f64 {
    let jd = utc / 86_400.0 + 2_440_587.5;
    let t = (jd - 2_451_545.0) / 36_525.0;
    let seconds = -6.2e-6 * t.powi(3)
        + 0.093_104 * t.powi(2)
        + (876_600.0 * 3600.0 + 8_640_184.812_866) * t
        + 67_310.548_41;
    (seconds.to_radians() / 240.0).rem_euclid(TAU)
}

/// Rotate a TEME state into the Earth-fixed frame. Velocity includes the
/// frame rotation, so it is the velocity a ground observer sees.
pub fn teme_to_ecef(position: [f64; 3], velocity: [f64; 3], utc: f64) -> ([f64; 3], [f64; 3]) {
    let theta = gmst(utc);
    let (s, c) = theta.sin_cos();
    let r = [
        c * position[0] + s * position[1],
        -s * position[0] + c * position[1],
        position[2],
    ];
    let v = [
        c * velocity[0] + s * velocity[1] + EARTH_RATE * r[1],
        -s * velocity[0] + c * velocity[1] - EARTH_RATE * r[0],
        velocity[2],
    ];
    (r, v)
}

/// Where to point and how fast the range is changing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    /// Degrees clockwise from true north, 0 to <360.
    pub azimuth_deg: f64,
    pub elevation_deg: f64,
    pub range_km: f64,
    /// Positive when the satellite is receding.
    pub range_rate_km_s: f64,
}

/// Look angles from an observer to an Earth-fixed state.
pub fn look(observer: &Observer, ecef_km: [f64; 3], ecef_km_s: [f64; 3]) -> Look {
    let site = observer.ecef_km();
    let d = [
        ecef_km[0] - site[0],
        ecef_km[1] - site[1],
        ecef_km[2] - site[2],
    ];
    let lat = observer.latitude_deg.to_radians();
    let lon = observer.longitude_deg.to_radians();
    let (sl, cl) = lat.sin_cos();
    let (so, co) = lon.sin_cos();
    let east = -so * d[0] + co * d[1];
    let north = -sl * co * d[0] - sl * so * d[1] + cl * d[2];
    let up = cl * co * d[0] + cl * so * d[1] + sl * d[2];
    let range = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let horizontal = east.hypot(north);
    let elevation = up.atan2(horizontal).to_degrees();
    let azimuth = if horizontal < 1e-9 {
        0.0
    } else {
        east.atan2(north).to_degrees().rem_euclid(360.0)
    };
    let range_rate = if range > 0.0 {
        (d[0] * ecef_km_s[0] + d[1] * ecef_km_s[1] + d[2] * ecef_km_s[2]) / range
    } else {
        0.0
    };
    Look {
        azimuth_deg: azimuth,
        elevation_deg: elevation,
        range_km: range,
        range_rate_km_s: range_rate,
    }
}
