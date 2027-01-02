//! Rotator route planning for one pass, as a preview.
//!
//! A rotator's azimuth runs over a mechanical range: 0 to 360° with the
//! stop at north, −180 to 180° with the stop at south, or more than a turn
//! (0 to 450°) with an overlap. A pass that crosses the stop forces an
//! unwind: a swing of a full turn while the satellite keeps moving.
//! Choosing where on the range to start, or pointing "the other way up"
//! with an elevation range past 90°, often avoids it.
//!
//! [`plan_route`] takes the sky positions of a pass and a [`Rotator`] and
//! tries three routes:
//!
//! - **Normal:** azimuth and elevation as seen.
//! - **Flip:** every point as `(azimuth + 180°, 180° − elevation)`, which
//!   points the same way. Needs elevation up to 180°.
//! - **Over the top:** each point either way, chosen to keep the antenna
//!   moving as little as possible. Through a near-overhead pass this holds
//!   the azimuth and carries the elevation past 90° instead of swinging the
//!   azimuth half a turn at the top.
//!
//! Each route is fitted to the azimuth range with the fewest unwinds, then
//! checked against the elevation range and, when given, the slew rates. The
//! route that loses pointing for the least time wins; ties go to the least
//! movement, then to Normal. Every issue says when pointing is lost.
//!
//! This is a plan for display. It never sends a request, and it does not
//! authorize motion: the station owner checks cable wrap, end stops and
//! slew limits and decides whether anything moves.

use std::fmt;

use crate::geometry::Observer;
use crate::predict::Predictor;
use crate::track::{sample_times, TrackError};

/// What the rotator can reach and how fast.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rotator {
    /// Mechanical azimuth range, degrees. Values beyond 0–360 describe
    /// the stop position and any overlap: −180 to 180 stops at south, 0 to
    /// 450 overlaps the first quarter turn.
    pub min_azimuth_deg: f64,
    pub max_azimuth_deg: f64,
    pub min_elevation_deg: f64,
    /// Above 90 the rotator can point past the zenith.
    pub max_elevation_deg: f64,
    /// Slew rates, degrees per second, when known.
    pub azimuth_rate_deg_s: Option<f64>,
    pub elevation_rate_deg_s: Option<f64>,
}

impl Rotator {
    /// # Errors
    ///
    /// [`RouteError::Rotator`] unless the azimuth range is 1–720° wide,
    /// the elevation range is ordered within −10 to 180°, and any rates are
    /// positive.
    pub fn check(self) -> Result<Self, RouteError> {
        let span = self.max_azimuth_deg - self.min_azimuth_deg;
        let rate_ok = |r: Option<f64>| r.is_none_or(|r| r.is_finite() && r > 0.0);
        let ok = self.min_azimuth_deg.is_finite()
            && span.is_finite()
            && (1.0..=720.0).contains(&span)
            && self.min_elevation_deg >= -10.0
            && self.max_elevation_deg <= 180.0
            && self.min_elevation_deg < self.max_elevation_deg
            && rate_ok(self.azimuth_rate_deg_s)
            && rate_ok(self.elevation_rate_deg_s);
        if ok {
            Ok(self)
        } else {
            Err(RouteError::Rotator)
        }
    }
}

/// Where the satellite is in the sky.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyPoint {
    /// UTC Unix seconds.
    pub utc: f64,
    /// 0 to <360, clockwise from true north.
    pub azimuth_deg: f64,
    pub elevation_deg: f64,
}

/// How the route points the antenna.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Flip,
    OverTheTop,
}

impl Mode {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Flip => "flip",
            Self::OverTheTop => "over the top",
        }
    }
}

/// Which axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Azimuth,
    Elevation,
}

/// Where pointing would be lost or the rotator must do something
/// unusual.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RouteIssue {
    /// The azimuth must swing a full turn here to stay in range. Pointing
    /// is lost for `seconds`, when the azimuth rate is known.
    Unwind {
        utc: f64,
        from_deg: f64,
        to_deg: f64,
        seconds: Option<f64>,
    },
    /// No mechanical azimuth reaches the satellite (a dead spot).
    AzimuthUnreachable { from_utc: f64, to_utc: f64 },
    /// The elevation is outside the rotator's range.
    ElevationLimit { from_utc: f64, to_utc: f64 },
    /// Following the satellite needs more than the axis's rate.
    TooFast {
        utc: f64,
        axis: Axis,
        needed_deg_s: f64,
    },
}

impl fmt::Display for RouteIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unwind {
                from_deg,
                to_deg,
                seconds,
                ..
            } => {
                write!(f, "unwind from {from_deg:.0}° to {to_deg:.0}°")?;
                match seconds {
                    Some(s) => write!(f, ", pointing lost {s:.0} s"),
                    None => write!(f, ", pointing lost while it turns"),
                }
            }
            Self::AzimuthUnreachable { .. } => f.write_str("azimuth outside the rotator's range"),
            Self::ElevationLimit { .. } => f.write_str("elevation outside the rotator's range"),
            Self::TooFast {
                axis, needed_deg_s, ..
            } => write!(
                f,
                "{} needs {needed_deg_s:.1}°/s",
                match axis {
                    Axis::Azimuth => "azimuth",
                    Axis::Elevation => "elevation",
                }
            ),
        }
    }
}

/// One planned rotator position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoutePoint {
    pub sky: SkyPoint,
    /// Mechanical azimuth and elevation, or `None` where the rotator cannot
    /// point at the satellite.
    pub command: Option<(f64, f64)>,
}

/// A planned route for one pass.
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    pub mode: Mode,
    pub points: Vec<RoutePoint>,
    /// Empty when the rotator can follow the whole pass.
    pub issues: Vec<RouteIssue>,
    /// Seconds without pointing, counting unknown unwind times as the gap
    /// between samples.
    pub lost_s: f64,
    /// Total azimuth and elevation movement, degrees.
    pub travel_deg: f64,
}

/// Why no route was planned.
#[derive(Debug, Clone, PartialEq)]
pub enum RouteError {
    /// See [`Rotator::check`].
    Rotator,
    /// Fewer than two sky points, or times not increasing.
    Points,
    Window(TrackError),
}

impl fmt::Display for RouteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rotator => f.write_str(
                "expected an azimuth range 1 to 720 degrees wide, an elevation range within -10 to 180 degrees, and positive rates",
            ),
            Self::Points => f.write_str("expected at least two sky points in time order"),
            Self::Window(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for RouteError {}

/// Signed shortest turn from `a` to `b`, degrees in (−180, 180].
fn turn(a: f64, b: f64) -> f64 {
    let d = (b - a).rem_euclid(360.0);
    if d > 180.0 {
        d - 360.0
    } else {
        d
    }
}

/// Plan the best route through `sky` for `rotator`.
///
/// # Errors
///
/// [`RouteError::Rotator`] for an invalid rotator, [`RouteError::Points`]
/// for fewer than two points or times out of order.
pub fn plan_route(sky: &[SkyPoint], rotator: &Rotator) -> Result<Route, RouteError> {
    let rotator = rotator.check()?;
    if sky.len() < 2
        || sky
            .windows(2)
            .any(|w| w[1].utc.partial_cmp(&w[0].utc) != Some(std::cmp::Ordering::Greater))
    {
        return Err(RouteError::Points);
    }
    let normal: Vec<(f64, f64)> = sky
        .iter()
        .map(|p| (p.azimuth_deg, p.elevation_deg))
        .collect();
    let flipped: Vec<(f64, f64)> = sky
        .iter()
        .map(|p| {
            (
                (p.azimuth_deg + 180.0).rem_euclid(360.0),
                180.0 - p.elevation_deg,
            )
        })
        .collect();
    let mut candidates = vec![evaluate(Mode::Normal, sky, &normal, &rotator)];
    if rotator.max_elevation_deg > 90.0 {
        candidates.push(evaluate(Mode::Flip, sky, &flipped, &rotator));
        let mixed = least_motion(&normal, &flipped, &rotator);
        if mixed != normal && mixed != flipped {
            candidates.push(evaluate(Mode::OverTheTop, sky, &mixed, &rotator));
        }
    }
    let best = candidates
        .into_iter()
        .min_by(|a, b| {
            a.lost_s
                .total_cmp(&b.lost_s)
                .then(a.issues.len().cmp(&b.issues.len()))
                .then(a.travel_deg.total_cmp(&b.travel_deg))
        })
        .expect("at least Normal");
    Ok(best)
}

/// Per point, normal or flipped, whichever keeps the total movement
/// least (a two-state shortest path). A flipped point is only allowed
/// where its elevation is in range.
fn least_motion(normal: &[(f64, f64)], flipped: &[(f64, f64)], r: &Rotator) -> Vec<(f64, f64)> {
    let allowed = |p: (f64, f64)| (r.min_elevation_deg..=r.max_elevation_deg).contains(&p.1);
    let opts = |i: usize| [normal[i], flipped[i]];
    let step = |a: (f64, f64), b: (f64, f64)| turn(a.0, b.0).abs() + (b.1 - a.1).abs();
    let n = normal.len();
    let mut cost = [0.0f64; 2];
    for (s, c) in cost.iter_mut().enumerate() {
        if !allowed(opts(0)[s]) && s == 1 {
            *c = f64::INFINITY;
        }
    }
    let mut from = vec![[0usize; 2]; n];
    #[allow(clippy::needless_range_loop)] // `i` also indexes the options.
    for i in 1..n {
        let mut next = [f64::INFINITY; 2];
        for s in 0..2 {
            if s == 1 && !allowed(opts(i)[1]) {
                continue;
            }
            for (p, &pc) in cost.iter().enumerate() {
                let c = pc + step(opts(i - 1)[p], opts(i)[s]);
                // Prefer staying in the same state, then normal, on ties.
                if c < next[s] - 1e-9 || ((c - next[s]).abs() <= 1e-9 && p == s) {
                    next[s] = c;
                    from[i][s] = p;
                }
            }
        }
        cost = next;
    }
    let mut s = if cost[1] < cost[0] - 1e-9 { 1 } else { 0 };
    let mut out = vec![(0.0, 0.0); n];
    for i in (0..n).rev() {
        out[i] = opts(i)[s];
        s = from[i][s];
    }
    out
}

/// Fit one route to the rotator and list its issues.
fn evaluate(mode: Mode, sky: &[SkyPoint], dirs: &[(f64, f64)], r: &Rotator) -> Route {
    let n = dirs.len();
    // Continuous azimuth: no step larger than half a turn.
    let mut track = vec![dirs[0].0; n];
    for i in 1..n {
        track[i] = track[i - 1] + turn(dirs[i - 1].0, dirs[i].0);
    }
    let (lo, hi) = (r.min_azimuth_deg, r.max_azimuth_deg);
    let fits = |x: f64| x >= lo - 1e-9 && x <= hi + 1e-9;
    // Whole turns that put point `i` in range.
    let turns_for = |x: f64| -> Vec<i64> {
        let first = ((lo - x) / 360.0).ceil() as i64;
        let last = ((hi - x) / 360.0).floor() as i64;
        (first..=last).collect()
    };
    // How many points from `i` fit with `k` turns.
    let run = |i: usize, k: i64| {
        track[i..]
            .iter()
            .take_while(|&&x| fits(x + 360.0 * k as f64))
            .count()
    };
    // Smallest distance to a stop over the run, to break ties.
    let margin = |i: usize, k: i64, len: usize| {
        track[i..i + len]
            .iter()
            .map(|&x| {
                let y = x + 360.0 * k as f64;
                (y - lo).min(hi - y)
            })
            .fold(f64::INFINITY, f64::min)
    };
    let choose = |i: usize| -> Option<i64> {
        turns_for(track[i]).into_iter().max_by(|&a, &b| {
            let (ra, rb) = (run(i, a), run(i, b));
            ra.cmp(&rb)
                .then(margin(i, a, ra).total_cmp(&margin(i, b, rb)))
        })
    };

    let mut issues = Vec::new();
    let mut points = Vec::with_capacity(n);
    let mut lost_s = 0.0;
    let mut k: Option<i64> = None;
    let mut unreachable: Option<f64> = None;
    let mut el_out: Option<f64> = None;
    let mut last_cmd: Option<(f64, f64, f64)> = None; // utc, az, el
    let mut travel = 0.0;
    let gap = |i: usize| {
        if i > 0 {
            sky[i].utc - sky[i - 1].utc
        } else {
            0.0
        }
    };
    for i in 0..n {
        let utc = sky[i].utc;
        let el = dirs[i].1;
        // Azimuth.
        let mut az = None;
        if let Some(kk) = k.filter(|&kk| fits(track[i] + 360.0 * kk as f64)) {
            az = Some(track[i] + 360.0 * kk as f64);
        } else if let Some(kk) = choose(i) {
            let to = track[i] + 360.0 * kk as f64;
            if let (Some(_), Some((_, from, _))) = (k, last_cmd) {
                let seconds = r.azimuth_rate_deg_s.map(|rate| (to - from).abs() / rate);
                lost_s += seconds.unwrap_or_else(|| gap(i));
                issues.push(RouteIssue::Unwind {
                    utc,
                    from_deg: from,
                    to_deg: to,
                    seconds,
                });
                travel += (to - from).abs();
                last_cmd = None;
            }
            k = Some(kk);
            az = Some(to);
        }
        match (az, unreachable) {
            (None, None) => unreachable = Some(utc),
            (Some(_), Some(from)) => {
                issues.push(RouteIssue::AzimuthUnreachable {
                    from_utc: from,
                    to_utc: utc,
                });
                unreachable = None;
            }
            _ => {}
        }
        // Elevation.
        let el_ok = (r.min_elevation_deg..=r.max_elevation_deg).contains(&el);
        match (el_ok, el_out) {
            (false, None) => el_out = Some(utc),
            (true, Some(from)) => {
                issues.push(RouteIssue::ElevationLimit {
                    from_utc: from,
                    to_utc: utc,
                });
                el_out = None;
            }
            _ => {}
        }
        let command = az.filter(|_| el_ok).map(|a| (a, el));
        match command {
            None => lost_s += gap(i),
            Some((a, e)) => {
                if let Some((t, pa, pe)) = last_cmd {
                    let dt = utc - t;
                    travel += (a - pa).abs() + (e - pe).abs();
                    for (axis, moved, rate) in [
                        (Axis::Azimuth, (a - pa).abs(), r.azimuth_rate_deg_s),
                        (Axis::Elevation, (e - pe).abs(), r.elevation_rate_deg_s),
                    ] {
                        if let Some(rate) = rate {
                            let needed = moved / dt;
                            if needed > rate * (1.0 + 1e-9) {
                                // Behind by the time the move takes beyond the step.
                                lost_s += moved / rate - dt;
                                issues.push(RouteIssue::TooFast {
                                    utc,
                                    axis,
                                    needed_deg_s: needed,
                                });
                            }
                        }
                    }
                }
                last_cmd = Some((utc, a, e));
            }
        }
        points.push(RoutePoint {
            sky: sky[i],
            command,
        });
    }
    let end = sky[n - 1].utc;
    if let Some(from) = unreachable {
        issues.push(RouteIssue::AzimuthUnreachable {
            from_utc: from,
            to_utc: end,
        });
    }
    if let Some(from) = el_out {
        issues.push(RouteIssue::ElevationLimit {
            from_utc: from,
            to_utc: end,
        });
    }
    Route {
        mode,
        points,
        issues,
        lost_s,
        travel_deg: travel,
    }
}

impl Predictor {
    /// Sky positions from `start` to `end` (UTC Unix seconds) every
    /// `step_s`, both ends included, for [`plan_route`].
    ///
    /// # Errors
    ///
    /// [`RouteError::Window`] for the step, the window length or
    /// propagation.
    pub fn sky_track(
        &self,
        observer: &Observer,
        start: f64,
        end: f64,
        step_s: f64,
    ) -> Result<Vec<SkyPoint>, RouteError> {
        sample_times(start, end, step_s)
            .map_err(RouteError::Window)?
            .into_iter()
            .map(|utc| {
                let look = self
                    .look(observer, utc)
                    .map_err(|e| RouteError::Window(TrackError::Propagation(e)))?;
                Ok(SkyPoint {
                    utc,
                    azimuth_deg: look.azimuth_deg,
                    elevation_deg: look.elevation_deg.max(0.0),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pass sampled every second, linear in azimuth (through `via`
    /// degrees of turn, signed) and a sine arch in elevation peaking at
    /// `peak` degrees.
    fn pass(start_az: f64, via: f64, peak: f64, secs: usize) -> Vec<SkyPoint> {
        (0..=secs)
            .map(|t| {
                let f = t as f64 / secs as f64;
                SkyPoint {
                    utc: 1_000.0 + t as f64,
                    azimuth_deg: (start_az + via * f).rem_euclid(360.0),
                    elevation_deg: peak * (std::f64::consts::PI * f).sin(),
                }
            })
            .collect()
    }

    /// An overhead pass: azimuth holds at `az` until the top, then jumps to
    /// the opposite side.
    fn overhead(az: f64, secs: usize) -> Vec<SkyPoint> {
        (0..=secs)
            .map(|t| {
                let f = t as f64 / secs as f64;
                let rising = f < 0.5;
                SkyPoint {
                    utc: 2_000.0 + t as f64,
                    azimuth_deg: if rising { az } else { (az + 180.0) % 360.0 },
                    elevation_deg: (90.0 * (std::f64::consts::PI * f).sin()).min(89.9),
                }
            })
            .collect()
    }

    fn rotator(lo: f64, hi: f64, max_el: f64) -> Rotator {
        Rotator {
            min_azimuth_deg: lo,
            max_azimuth_deg: hi,
            min_elevation_deg: 0.0,
            max_elevation_deg: max_el,
            azimuth_rate_deg_s: None,
            elevation_rate_deg_s: None,
        }
    }

    fn azimuths(route: &Route) -> Vec<f64> {
        route
            .points
            .iter()
            .filter_map(|p| p.command.map(|c| c.0))
            .collect()
    }

    #[test]
    fn north_crossing_on_a_north_stop_unwinds_once() {
        // 300° through north to 60°, low.
        let sky = pass(300.0, 120.0, 20.0, 120);
        let route = plan_route(&sky, &rotator(0.0, 360.0, 90.0)).unwrap();
        assert_eq!(route.mode, Mode::Normal);
        assert_eq!(route.issues.len(), 1, "{:?}", route.issues);
        let RouteIssue::Unwind {
            utc,
            from_deg,
            to_deg,
            seconds,
        } = route.issues[0]
        else {
            panic!("{:?}", route.issues)
        };
        // Only 300° fits at the start; the stop is reached at north, 60 s
        // in, and the next point needs a full turn back to 1°.
        assert!((utc - 1_061.0).abs() < 1e-9, "{utc}");
        assert!(
            (from_deg - 360.0).abs() < 1e-9 && (to_deg - 1.0).abs() < 1e-9,
            "{from_deg} -> {to_deg}"
        );
        assert_eq!(seconds, None);
        assert!(route.lost_s > 0.0);
    }

    #[test]
    fn north_crossing_fits_a_south_stop_and_an_overlap() {
        let sky = pass(300.0, 120.0, 20.0, 120);
        let south = plan_route(&sky, &rotator(-180.0, 180.0, 90.0)).unwrap();
        assert!(south.issues.is_empty(), "{:?}", south.issues);
        let az = azimuths(&south);
        assert!((az[0] + 60.0).abs() < 1e-9 && (az[az.len() - 1] - 60.0).abs() < 1e-9);
        // An overlap rotator 0..450 starts at 300 and runs on to 420.
        let overlap = plan_route(&sky, &rotator(0.0, 450.0, 90.0)).unwrap();
        assert!(overlap.issues.is_empty(), "{:?}", overlap.issues);
        let az = azimuths(&overlap);
        assert!((az[0] - 300.0).abs() < 1e-9 && (az[az.len() - 1] - 420.0).abs() < 1e-9);
    }

    #[test]
    fn a_south_stop_unwinds_on_a_south_crossing_and_flip_avoids_it() {
        // 150° through south to 210°.
        let sky = pass(150.0, 60.0, 30.0, 60);
        let route = plan_route(&sky, &rotator(-180.0, 180.0, 90.0)).unwrap();
        assert!(matches!(route.issues[..], [RouteIssue::Unwind { .. }]));
        // With elevation to 180 the flipped route runs 330 -> 30 instead:
        // through north, which this rotator can do.
        let route = plan_route(&sky, &rotator(-180.0, 180.0, 180.0)).unwrap();
        assert_eq!(route.mode, Mode::Flip);
        assert!(route.issues.is_empty(), "{:?}", route.issues);
        let first = route.points[0].command.unwrap();
        assert!((first.0 + 30.0).abs() < 1e-9 && (first.1 - 180.0).abs() < 1e-9);
    }

    #[test]
    fn an_overhead_pass_goes_over_the_top() {
        let sky = overhead(90.0, 200);
        // Without elevation past 90 the azimuth must swing half a turn at
        // the top: too fast for 6°/s.
        let mut slow = rotator(0.0, 360.0, 90.0);
        slow.azimuth_rate_deg_s = Some(6.0);
        slow.elevation_rate_deg_s = Some(6.0);
        let route = plan_route(&sky, &slow).unwrap();
        assert!(route.issues.iter().any(|i| matches!(
            i,
            RouteIssue::TooFast {
                axis: Axis::Azimuth,
                ..
            }
        )));
        // With elevation to 180 it holds one azimuth for the whole pass and
        // carries the elevation past the zenith instead.
        let mut flip = slow;
        flip.max_elevation_deg = 180.0;
        let route = plan_route(&sky, &flip).unwrap();
        assert_eq!(route.mode, Mode::OverTheTop);
        assert!(route.issues.is_empty(), "{:?}", route.issues);
        let az = azimuths(&route);
        assert!(az.iter().all(|&a| (a - az[0]).abs() < 1e-9), "{az:?}");
        assert!((az[0] - 90.0).abs() < 1e-9 || (az[0] - 270.0).abs() < 1e-9);
        assert!(route
            .points
            .iter()
            .any(|p| p.command.is_some_and(|c| c.1 > 95.0)));
        assert!(route.lost_s == 0.0);
    }

    #[test]
    fn dead_spots_and_elevation_limits_are_reported_with_times() {
        // 10..350: north is a dead spot.
        let sky = pass(300.0, 120.0, 60.0, 120);
        let route = plan_route(&sky, &rotator(10.0, 350.0, 50.0)).unwrap();
        let unreachable: Vec<_> = route
            .issues
            .iter()
            .filter_map(|i| match i {
                RouteIssue::AzimuthUnreachable { from_utc, to_utc } => Some((*from_utc, *to_utc)),
                _ => None,
            })
            .collect();
        // 350° is reached 50 s in and 10° 70 s in.
        assert_eq!(unreachable.len(), 1, "{:?}", route.issues);
        assert!(
            (unreachable[0].0 - 1_051.0).abs() <= 1.0 && (unreachable[0].1 - 1_070.0).abs() <= 1.0
        );
        // The arch passes 50° from about 31% to 69% of the pass.
        let el: Vec<_> = route
            .issues
            .iter()
            .filter_map(|i| match i {
                RouteIssue::ElevationLimit { from_utc, to_utc } => Some((*from_utc, *to_utc)),
                _ => None,
            })
            .collect();
        assert_eq!(el.len(), 1);
        assert!(
            (el[0].0 - 1_038.0).abs() <= 1.0 && (el[0].1 - 1_083.0).abs() <= 1.0,
            "{el:?}"
        );
        assert!(route.points.iter().any(|p| p.command.is_none()));
    }

    #[test]
    fn unwind_time_comes_from_the_rate() {
        let sky = pass(300.0, 120.0, 20.0, 120);
        let mut r = rotator(0.0, 360.0, 90.0);
        r.azimuth_rate_deg_s = Some(4.0);
        let route = plan_route(&sky, &r).unwrap();
        let RouteIssue::Unwind { seconds, .. } = route.issues[0] else {
            panic!()
        };
        assert!((seconds.unwrap() - 90.0).abs() < 1.0, "{seconds:?}");
        assert!(route.lost_s >= 89.0);
    }

    #[test]
    fn bad_input_is_refused() {
        let sky = pass(0.0, 10.0, 10.0, 10);
        assert_eq!(
            plan_route(&sky, &rotator(0.0, 0.5, 90.0)),
            Err(RouteError::Rotator)
        );
        assert_eq!(
            plan_route(&sky, &rotator(0.0, 360.0, 200.0)),
            Err(RouteError::Rotator)
        );
        let mut r = rotator(0.0, 360.0, 90.0);
        r.azimuth_rate_deg_s = Some(0.0);
        assert_eq!(plan_route(&sky, &r), Err(RouteError::Rotator));
        assert_eq!(
            plan_route(&sky[..1], &rotator(0.0, 360.0, 90.0)),
            Err(RouteError::Points)
        );
        let mut back = sky.clone();
        back.swap(1, 2);
        assert_eq!(
            plan_route(&back, &rotator(0.0, 360.0, 90.0)),
            Err(RouteError::Points)
        );
    }
}
