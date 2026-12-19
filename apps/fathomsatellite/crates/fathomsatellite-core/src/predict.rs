//! Propagation and pass search for one element set and one observer.

use std::fmt;

use crate::elements::{ElementSet, Freshness, FreshnessPolicy};
use crate::geometry::{look, teme_to_ecef, Look, Observer};

/// Propagation failed, for example because the orbit has decayed.
#[derive(Debug, Clone, PartialEq)]
pub struct PropagationError {
    /// UTC Unix seconds of the failed request.
    pub utc: f64,
    pub reason: String,
}

impl fmt::Display for PropagationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "propagation failed at {:.0}: {}", self.utc, self.reason)
    }
}

impl std::error::Error for PropagationError {}

/// SGP4 for one element set.
///
/// Uses the AFSPC-compatible constants (WGS72 gravity model), the model that
/// published TLE and OMM mean elements are fitted with and that the published
/// verification vectors use.
#[derive(Debug, Clone)]
pub struct Predictor {
    set: ElementSet,
    constants: sgp4::Constants,
}

/// State at one instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct State {
    /// UTC Unix seconds.
    pub utc: f64,
    /// TEME position, km, as SGP4 produced it.
    pub teme_km: [f64; 3],
    /// TEME velocity, km/s.
    pub teme_km_s: [f64; 3],
    /// Earth-fixed position, km.
    pub ecef_km: [f64; 3],
    /// Earth-fixed velocity, km/s.
    pub ecef_km_s: [f64; 3],
}

impl Predictor {
    pub fn new(set: ElementSet) -> Result<Self, String> {
        let constants = sgp4::Constants::from_elements_afspc_compatibility_mode(set.elements())
            .map_err(|err| err.to_string())?;
        Ok(Self { set, constants })
    }

    pub fn set(&self) -> &ElementSet {
        &self.set
    }

    /// Propagate to UTC Unix seconds. An error is returned, never a previous
    /// or substituted position.
    pub fn state(&self, utc: f64) -> Result<State, PropagationError> {
        let minutes = (utc - self.set.epoch_unix()) / 60.0;
        let prediction = self
            .constants
            .propagate_afspc_compatibility_mode(sgp4::MinutesSinceEpoch(minutes))
            .map_err(|err| PropagationError {
                utc,
                reason: err.to_string(),
            })?;
        let (ecef_km, ecef_km_s) = teme_to_ecef(prediction.position, prediction.velocity, utc);
        Ok(State {
            utc,
            teme_km: prediction.position,
            teme_km_s: prediction.velocity,
            ecef_km,
            ecef_km_s,
        })
    }

    /// Look angles from `observer` at `utc`.
    pub fn look(&self, observer: &Observer, utc: f64) -> Result<Look, PropagationError> {
        let state = self.state(utc)?;
        Ok(look(observer, state.ecef_km, state.ecef_km_s))
    }

    /// Passes above the observer's mask between `start` and `end` (UTC Unix
    /// seconds). A pass already in progress at `start` or still in progress
    /// at `end` is reported as such rather than clipped silently.
    pub fn passes(
        &self,
        observer: &Observer,
        start: f64,
        end: f64,
        options: &SearchOptions,
    ) -> Result<PassSearch, PropagationError> {
        let mut warnings = Vec::new();
        let freshness = self.set.freshness(start, options.freshness);
        if freshness.needs_warning() {
            warnings.push(Warning::Elements(freshness));
        }
        let end_freshness = self.set.freshness(end, options.freshness);
        if end_freshness != freshness && end_freshness.needs_warning() {
            warnings.push(Warning::Elements(end_freshness));
        }
        match options.clock_uncertainty_s {
            None => warnings.push(Warning::ClockUnknown),
            Some(s) if s > options.clock_limit_s => {
                warnings.push(Warning::ClockPoor { uncertainty_s: s })
            }
            Some(_) => {}
        }
        if end <= start {
            return Ok(PassSearch {
                passes: Vec::new(),
                warnings,
            });
        }

        let mask = observer.mask_deg;
        let el = |t: f64| self.look(observer, t).map(|l| l.elevation_deg - mask);
        let step = options.step_s.clamp(1.0, 120.0);

        let mut passes = Vec::new();
        let mut t0 = start;
        let mut e0 = el(t0)?;
        let mut open: Option<PassStart> = (e0 > 0.0).then_some(PassStart::AlreadyVisible(start));
        // Elevation two samples back, for spotting grazing maxima below the mask.
        let mut e_prev: Option<f64> = None;
        let mut t_prev = t0;
        while t0 < end {
            let t1 = (t0 + step).min(end);
            let e1 = el(t1)?;
            if e0 <= 0.0 && e1 > 0.0 {
                open = Some(PassStart::Acquired(refine(&el, t0, t1, e0)?));
            } else if e0 > 0.0 && e1 <= 0.0 {
                if let Some(begin) = open.take() {
                    let los = refine(&el, t0, t1, e0)?;
                    passes.push(self.finish(observer, begin, PassEnd::Lost(los), step)?);
                }
            } else if e0 <= 0.0 && e1 <= 0.0 {
                // A short grazing pass can fit between samples: look for a
                // local maximum near the mask and check its true peak.
                if let Some(ep) = e_prev {
                    if e0 > ep && e0 >= e1 && e0 > -options.graze_window_deg {
                        let (tm, em) = maximize(&el, t_prev, t1)?;
                        if em > 0.0 {
                            let aos = refine(&el, t_prev, tm, el(t_prev)?)?;
                            let los = refine(&el, tm, t1, em)?;
                            passes.push(self.finish(
                                observer,
                                PassStart::Acquired(aos),
                                PassEnd::Lost(los),
                                step,
                            )?);
                        }
                    }
                }
            }
            e_prev = Some(e0);
            t_prev = t0;
            t0 = t1;
            e0 = e1;
        }
        if let Some(begin) = open {
            passes.push(self.finish(observer, begin, PassEnd::StillVisible(end), step)?);
        }
        Ok(PassSearch { passes, warnings })
    }

    fn finish(
        &self,
        observer: &Observer,
        start: PassStart,
        end: PassEnd,
        step: f64,
    ) -> Result<PredictedPass, PropagationError> {
        let (a, b) = (start.utc(), end.utc());
        let (peak_utc, _) = highest(
            &|t| self.look(observer, t).map(|l| l.elevation_deg),
            a,
            b,
            step,
        )?;
        let peak = self.look(observer, peak_utc)?;
        Ok(PredictedPass {
            catalog_id: self.set.catalog_id(),
            start,
            end,
            peak_utc,
            peak,
            start_look: self.look(observer, a)?,
            end_look: self.look(observer, b)?,
        })
    }
}

/// Bisect a sign change of `f` in (a, b], where `f(a) = fa`, to 10 ms.
fn refine<F>(f: &F, mut a: f64, mut b: f64, fa: f64) -> Result<f64, PropagationError>
where
    F: Fn(f64) -> Result<f64, PropagationError>,
{
    let rising = fa <= 0.0;
    while b - a > 0.01 {
        let m = 0.5 * (a + b);
        let fm = f(m)?;
        if (fm > 0.0) == rising {
            b = m;
        } else {
            a = m;
        }
    }
    Ok(0.5 * (a + b))
}

/// The highest point of `f` on [a, b], ends included.
///
/// Elevation over a long pass can rise and fall more than once: a satellite
/// on a high, eccentric orbit seen from mid-latitudes climbs, sags while it
/// moves slowly near apogee, and climbs again. Sample every `step` seconds,
/// then refine around the highest sample. A pass cut off at the window edge
/// may still be rising there, so the ends are candidates too.
fn highest<F>(f: &F, a: f64, b: f64, step: f64) -> Result<(f64, f64), PropagationError>
where
    F: Fn(f64) -> Result<f64, PropagationError>,
{
    let samples = ((b - a) / step).ceil().max(1.0) as usize;
    let mut best = (a, f(a)?);
    for k in 1..=samples {
        let t = (a + k as f64 * step).min(b);
        let v = f(t)?;
        if v > best.1 {
            best = (t, v);
        }
    }
    let lo = (best.0 - step).max(a);
    let hi = (best.0 + step).min(b);
    if hi - lo > 0.1 {
        let inner = maximize(f, lo, hi)?;
        if inner.1 > best.1 {
            best = inner;
        }
    }
    Ok(best)
}

/// Golden-section search for the maximum of `f` on [a, b], to 0.1 s.
fn maximize<F>(f: &F, mut a: f64, mut b: f64) -> Result<(f64, f64), PropagationError>
where
    F: Fn(f64) -> Result<f64, PropagationError>,
{
    let g = (5f64.sqrt() - 1.0) / 2.0;
    let mut c = b - g * (b - a);
    let mut d = a + g * (b - a);
    let mut fc = f(c)?;
    let mut fd = f(d)?;
    while b - a > 0.1 {
        if fc > fd {
            b = d;
            d = c;
            fd = fc;
            c = b - g * (b - a);
            fc = f(c)?;
        } else {
            a = c;
            c = d;
            fc = fd;
            d = a + g * (b - a);
            fd = f(d)?;
        }
    }
    let t = 0.5 * (a + b);
    Ok((t, f(t)?))
}

/// Search settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SearchOptions {
    /// Coarse sampling step, seconds (1 to 120). Default 20.
    pub step_s: f64,
    /// Local maxima this close below the mask are checked for a grazing
    /// pass, degrees. Default 3.
    pub graze_window_deg: f64,
    pub freshness: FreshnessPolicy,
    /// Known clock uncertainty, seconds. `None` means unknown.
    pub clock_uncertainty_s: Option<f64>,
    /// Uncertainty above this is a poor clock, seconds. Default 1.
    pub clock_limit_s: f64,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            step_s: 20.0,
            graze_window_deg: 3.0,
            freshness: FreshnessPolicy::default(),
            clock_uncertainty_s: None,
            clock_limit_s: 1.0,
        }
    }
}

/// How a pass begins inside the search window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PassStart {
    /// Rose above the mask at this time.
    Acquired(f64),
    /// Already above the mask at the window start.
    AlreadyVisible(f64),
}

impl PassStart {
    pub fn utc(self) -> f64 {
        match self {
            Self::Acquired(t) | Self::AlreadyVisible(t) => t,
        }
    }
}

/// How a pass ends inside the search window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PassEnd {
    /// Fell below the mask at this time.
    Lost(f64),
    /// Still above the mask at the window end.
    StillVisible(f64),
}

impl PassEnd {
    pub fn utc(self) -> f64 {
        match self {
            Self::Lost(t) | Self::StillVisible(t) => t,
        }
    }
}

/// One predicted pass. Times are UTC Unix seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PredictedPass {
    pub catalog_id: u64,
    pub start: PassStart,
    pub end: PassEnd,
    /// Time of maximum elevation within the window.
    pub peak_utc: f64,
    pub peak: Look,
    pub start_look: Look,
    pub end_look: Look,
}

/// A reason to treat predictions with care.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Warning {
    Elements(Freshness),
    ClockUnknown,
    ClockPoor { uncertainty_s: f64 },
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Elements(Freshness::Fresh { .. }) => write!(f, "elements fresh"),
            Self::Elements(Freshness::Aging { age_days }) => {
                write!(f, "elements are {age_days:.1} days old")
            }
            Self::Elements(Freshness::Stale { age_days }) => {
                write!(f, "elements are stale: {age_days:.1} days old")
            }
            Self::Elements(Freshness::Future { age_days }) => write!(
                f,
                "element epoch is {:.1} days in the future; check the clock and data",
                -age_days
            ),
            Self::ClockUnknown => write!(f, "clock accuracy unknown"),
            Self::ClockPoor { uncertainty_s } => {
                write!(f, "clock uncertain by {uncertainty_s:.1} s")
            }
        }
    }
}

/// Passes found and the warnings that apply to all of them.
#[derive(Debug, Clone, PartialEq)]
pub struct PassSearch {
    pub passes: Vec<PredictedPass>,
    pub warnings: Vec<Warning>,
}
