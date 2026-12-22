//! Pass alerts for a program that keeps running.
//!
//! [`PassWatch`] is asked the time, as often as the caller likes, and
//! answers with the alerts that have fallen due since. It reads no clock, so
//! a test or a replay can step through a day in an instant.

use crate::{
    AlertKind, ElementSet, Observer, PassEnd, PassStart, PredictedPass, Predictor, SearchOptions,
    Warning, SAME_PASS_S,
};

/// Passes are searched this far either side of now, so that each one is
/// seen whole and judged by its true peak.
const SPAN_S: f64 = 43_200.0;
/// Time between searches.
const REPLAN_S: f64 = 600.0;
/// An alert found this late, as after the computer slept, is dropped.
const LATE_S: f64 = 60.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WatchOptions {
    /// How long before a pass begins to alert, seconds, up to an hour.
    pub lead_s: f64,
    /// Passes that peak lower are ignored, degrees.
    pub min_peak_deg: f64,
}

/// An alert that is due.
#[derive(Debug, Clone, PartialEq)]
pub struct PassAlert {
    /// `Aos` comes ahead of the pass by the lead, or at once for a satellite
    /// already up when the watch starts. `Los` comes as the pass ends.
    pub kind: AlertKind,
    pub name: Option<String>,
    pub pass: PredictedPass,
}

/// Watches the passes of several satellites over one observer. Each pass
/// gives at most one alert of each kind, also when new elements move it.
#[derive(Debug)]
pub struct PassWatch {
    observer: Observer,
    options: WatchOptions,
    satellites: Vec<Predictor>,
    passes: Vec<(Option<String>, PredictedPass)>,
    planned_at: Option<f64>,
    /// Satellite, kind and pass time of alerts already given.
    given: Vec<(u64, AlertKind, f64)>,
    warnings: Vec<(u64, Warning)>,
    failed: Vec<(u64, String)>,
}

impl PassWatch {
    /// # Errors
    ///
    /// When an option is out of range or an element set cannot be used.
    pub fn new(
        observer: Observer,
        options: WatchOptions,
        sets: Vec<ElementSet>,
    ) -> Result<Self, String> {
        if !(0.0..=3_600.0).contains(&options.lead_s) {
            return Err("the lead must be 0 to 60 minutes".into());
        }
        if !(0.0..=90.0).contains(&options.min_peak_deg) {
            return Err("minimum peak must be 0 to 90 degrees".into());
        }
        let mut watch = Self {
            observer,
            options,
            satellites: Vec::new(),
            passes: Vec::new(),
            planned_at: None,
            given: Vec::new(),
            warnings: Vec::new(),
            failed: Vec::new(),
        };
        watch.set_elements(sets)?;
        Ok(watch)
    }

    /// Use new elements from the next [`due`](Self::due). On an error the
    /// old ones stay.
    ///
    /// # Errors
    ///
    /// When an element set cannot be used.
    pub fn set_elements(&mut self, sets: Vec<ElementSet>) -> Result<(), String> {
        self.satellites = sets
            .into_iter()
            .map(|set| {
                let id = set.catalog_id();
                Predictor::new(set).map_err(|err| format!("{id}: {err}"))
            })
            .collect::<Result<_, _>>()?;
        self.planned_at = None;
        Ok(())
    }

    /// Reasons to treat the last search with care, by catalog number.
    pub fn warnings(&self) -> &[(u64, Warning)] {
        &self.warnings
    }

    /// Satellites the last search had to leave out, and why. The others are
    /// still watched.
    pub fn failed(&self) -> &[(u64, String)] {
        &self.failed
    }

    /// Alerts due at `utc` that have not been given, in time order. The time
    /// may jump either way, as when a clock is corrected.
    pub fn due(&mut self, utc: f64) -> Vec<PassAlert> {
        if self
            .planned_at
            .is_none_or(|t| !(t..t + REPLAN_S).contains(&utc))
        {
            self.plan(utc);
        }
        let mut due: Vec<(f64, PassAlert)> = Vec::new();
        for (name, pass) in &self.passes {
            let (start, end) = (pass.start.utc(), pass.end.utc());
            let rising = start - self.options.lead_s;
            let falling = matches!(pass.end, PassEnd::Lost(_));
            for (kind, at, wanted) in [
                (AlertKind::Aos, start, utc >= rising && utc < end),
                (
                    AlertKind::Los,
                    end,
                    falling && utc >= end && utc < end + LATE_S,
                ),
            ] {
                let given = self.given.iter().any(|(id, k, t)| {
                    *id == pass.catalog_id && *k == kind && (t - at).abs() < SAME_PASS_S
                });
                if wanted && !given {
                    self.given.push((pass.catalog_id, kind, at));
                    let alert = PassAlert {
                        kind,
                        name: name.clone(),
                        pass: *pass,
                    };
                    due.push((at, alert));
                }
            }
        }
        due.sort_by(|a, b| a.0.total_cmp(&b.0));
        due.into_iter().map(|(_, alert)| alert).collect()
    }

    fn plan(&mut self, utc: f64) {
        let mut passes = Vec::new();
        let mut warnings = Vec::new();
        self.failed.clear();
        for satellite in &self.satellites {
            let id = satellite.set().catalog_id();
            let search = match satellite.passes(
                &self.observer,
                utc - SPAN_S,
                utc + SPAN_S,
                &SearchOptions::default(),
            ) {
                Ok(search) => search,
                Err(err) => {
                    self.failed.push((id, err.to_string()));
                    continue;
                }
            };
            warnings.extend(search.warnings.into_iter().map(|w| (id, w)));
            let name = satellite.set().name().map(str::to_owned);
            passes.extend(
                search
                    .passes
                    .into_iter()
                    .filter(|p| p.peak.elevation_deg >= self.options.min_peak_deg)
                    .map(|p| (name.clone(), p)),
            );
        }
        self.passes = passes;
        self.warnings = warnings;
        self.planned_at = Some(utc);
        self.given
            .retain(|(_, _, t)| (t - utc).abs() < 2.0 * SPAN_S);
    }
}

impl PassAlert {
    /// True when the pass had begun before the search window, so its start
    /// is not known.
    pub fn start_unknown(&self) -> bool {
        matches!(self.pass.start, PassStart::AlreadyVisible(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import_tle;

    const T0: f64 = 1_222_038_000.0;

    fn sets(text: &str) -> Vec<ElementSet> {
        import_tle(text, "test", T0 as i64).sets
    }

    fn iss() -> Vec<ElementSet> {
        sets(include_str!("../../../examples/iss-2008.tle"))
    }

    fn observer() -> Observer {
        Observer::new(41.5, -73.0, 0.0, 0.0).unwrap()
    }

    fn watch(lead_s: f64, min_peak_deg: f64) -> PassWatch {
        let options = WatchOptions {
            lead_s,
            min_peak_deg,
        };
        PassWatch::new(observer(), options, iss()).unwrap()
    }

    fn truth(hours: f64) -> Vec<PredictedPass> {
        let set = iss().remove(0);
        Predictor::new(set)
            .unwrap()
            .passes(
                &observer(),
                T0,
                T0 + hours * 3_600.0,
                &SearchOptions::default(),
            )
            .unwrap()
            .passes
    }

    /// (kind, time given, alert) for each step from `from` to `to`.
    fn run(w: &mut PassWatch, from: f64, to: f64, step: f64) -> Vec<(f64, PassAlert)> {
        let mut out = Vec::new();
        let mut t = from;
        while t < to {
            out.extend(w.due(t).into_iter().map(|a| (t, a)));
            t += step;
        }
        out
    }

    #[test]
    fn every_pass_of_two_days_is_alerted_once_and_on_time() {
        let passes = truth(48.0);
        assert!(passes.len() > 8);
        let end = T0 + 48.0 * 3_600.0;
        let given = run(&mut watch(300.0, 0.0), T0, end, 7.0);
        let of = |kind| given.iter().filter(move |(_, a)| a.kind == kind);
        assert_eq!(of(AlertKind::Aos).count(), passes.len());
        assert_eq!(of(AlertKind::Los).count(), passes.len());
        for ((t, _), pass) in of(AlertKind::Aos).zip(&passes) {
            let late = t - (pass.start.utc() - 300.0);
            assert!((-0.1..7.1).contains(&late), "{late}");
        }
        for ((t, _), pass) in of(AlertKind::Los).zip(&passes) {
            let late = t - pass.end.utc();
            assert!((-0.1..7.1).contains(&late), "{late}");
        }
    }

    #[test]
    fn low_passes_are_left_out_also_when_started_halfway() {
        let passes = truth(24.0);
        let high = passes.iter().find(|p| p.peak.elevation_deg > 40.0).unwrap();
        let wanted = passes
            .iter()
            .filter(|p| p.peak.elevation_deg >= 40.0)
            .count();
        assert!(wanted < passes.len());
        let given = run(&mut watch(0.0, 40.0), T0, T0 + 86_400.0, 10.0);
        assert_eq!(given.len(), 2 * wanted);
        // Past the peak, what is left of the pass is below 40 degrees.
        let from = high.end.utc() - 60.0;
        let given = run(&mut watch(0.0, 40.0), from, from + 120.0, 5.0);
        let kinds: Vec<AlertKind> = given.iter().map(|(_, a)| a.kind).collect();
        assert_eq!(kinds, [AlertKind::Aos, AlertKind::Los]);
        assert!((given[0].1.pass.start.utc() - high.start.utc()).abs() < 0.1);
        assert!(!given[0].1.start_unknown());
    }

    #[test]
    fn new_elements_and_clock_jumps_do_not_repeat_an_alert() {
        let pass = truth(12.0)[0];
        let mut w = watch(300.0, 0.0);
        let at = pass.start.utc() - 299.0;
        assert_eq!(w.due(at).len(), 1);
        // The same orbit from an element set with another epoch moves the
        // pass by a little.
        let text = include_str!("../../../examples/iss-2008.tle");
        let line = text.lines().find(|l| l.starts_with("2 25544")).unwrap();
        let moved = line.replacen("15.72125391", "15.72325391", 1);
        assert_ne!(line, moved);
        let digits = |l: &str| -> u32 {
            l[..68]
                .chars()
                .map(|c| c.to_digit(10).unwrap_or(u32::from(c == '-')))
                .sum::<u32>()
                % 10
        };
        let moved = format!("{}{}", &moved[..68], digits(&moved));
        let new = sets(&text.replace(line, &moved));
        assert_eq!(new.len(), 1);
        w.set_elements(new).unwrap();
        assert!(w.due(at + 1.0).is_empty());
        assert!(w.due(at - 20.0).is_empty());
        assert!(w.due(at + 2.0).is_empty());
        let los = run(&mut w, at + 3.0, pass.end.utc() + 120.0, 5.0);
        assert_eq!(los.len(), 1);
        assert_eq!(los[0].1.kind, AlertKind::Los);
        assert!((los[0].1.pass.end.utc() - pass.end.utc()).abs() > 0.5);
    }

    #[test]
    fn alerts_missed_while_asleep_are_dropped() {
        let pass = truth(12.0)[0];
        let mut w = watch(300.0, 0.0);
        assert!(w.due(T0).is_empty());
        assert!(w.due(pass.end.utc() + 90.0).is_empty());
        // Woken during the pass, it still says that the satellite is up.
        let mut w = watch(300.0, 0.0);
        w.due(T0);
        let due = w.due(pass.peak_utc);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].kind, AlertKind::Aos);
    }

    #[test]
    fn bad_options_are_refused_and_stale_elements_are_reported() {
        for (lead_s, min_peak_deg) in [(-1.0, 0.0), (3_601.0, 0.0), (f64::NAN, 0.0), (0.0, 91.0)] {
            let options = WatchOptions {
                lead_s,
                min_peak_deg,
            };
            assert!(PassWatch::new(observer(), options, iss()).is_err());
        }
        let mut w = watch(0.0, 0.0);
        w.due(T0 + 40.0 * 86_400.0);
        assert!(w
            .warnings()
            .iter()
            .any(|(id, w)| *id == 25_544 && matches!(w, Warning::Elements(_))));
        assert!(w.failed().is_empty());
    }

    #[test]
    fn a_satellite_that_cannot_be_predicted_does_not_stop_the_rest() {
        // High drag brings this copy of the ISS down within days.
        let line = "1 25544U 98067A   08264.51782528 -.00002182  00000-0 -11606-4 0  2927";
        let falling = "1 25545U 98067B   08264.51782528  .02000000  00000-0  50000-1 0  2928";
        let text = include_str!("../../../examples/iss-2008.tle");
        let sum = |l: &str| -> u32 {
            l[..68]
                .chars()
                .map(|c| c.to_digit(10).unwrap_or(u32::from(c == '-')))
                .sum::<u32>()
                % 10
        };
        let second = text.lines().last().unwrap().replacen("25544", "25545", 1);
        let falling = format!("{}{}", &falling[..68], sum(falling));
        let second = format!("{}{}", &second[..68], sum(&second));
        assert!(text.contains(line));
        let both = sets(&format!(
            "{}\nFALLING\n{falling}\n{second}\n",
            text.trim_end()
        ));
        assert_eq!(both.len(), 2);
        let options = WatchOptions {
            lead_s: 0.0,
            min_peak_deg: 0.0,
        };
        let mut w = PassWatch::new(observer(), options, both).unwrap();
        let from = T0 + 20.0 * 86_400.0;
        let given = run(&mut w, from, from + 86_400.0, 30.0);
        let failed: Vec<u64> = w.failed().iter().map(|(id, _)| *id).collect();
        assert_eq!(failed, [25_545]);
        assert!(given.len() > 6);
        assert!(given.iter().all(|(_, a)| a.pass.catalog_id == 25_544));
    }
}
